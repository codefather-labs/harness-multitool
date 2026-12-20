//! Native Cross-Platform Computer Use Engine (CON-250).
//!
//! Combines OS Accessibility Trees (`[u1]..[uN]` semantic refs) with pure-Rust annotated
//! logical-coordinate screenshots (x/y ruler grid, Set-of-Mark overlays, last-click crosshair,
//! crop zoom), optional window lock, post-action auto-screenshot, and an Emergency Kill-Switch.

pub mod annotate;
pub mod backend;
pub mod types;

use std::collections::HashMap;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;

use base64::Engine;
use serde_json::{Value, json};

use crate::annotate::render_annotated_png;
use crate::backend::{ComputerBackend, NativeBackend};
use crate::types::{A11yNode, AnnotateOptions, ComputerStatus, InputAction, LogicalSpace, MouseButton, Rect};

struct CachedState {
    space: LogicalSpace,
    refs: HashMap<String, A11yNode>,
    last_click: Option<(i32, i32)>,
    locked_window: Option<(String, Rect)>,
}

impl Default for CachedState {
    fn default() -> Self {
        Self {
            space: LogicalSpace::from_physical(0, 0, 1920, 1080, None),
            refs: HashMap::new(),
            last_click: None,
            locked_window: None,
        }
    }
}

/// Stateful Computer Use service hosted inside `multitool-daemon` (CON-250).
pub struct ComputerService {
    backend: Arc<dyn ComputerBackend>,
    stopped: AtomicBool,
    state: Mutex<CachedState>,
}

impl ComputerService {
    pub fn native() -> Self {
        Self::with_backend(Arc::new(NativeBackend::new()))
    }

    pub fn with_backend(backend: Arc<dyn ComputerBackend>) -> Self {
        Self {
            backend,
            stopped: AtomicBool::new(false),
            state: Mutex::new(CachedState::default()),
        }
    }

    /// Emergency Kill-Switch: immediately blocks all `computer_act` mutations until `resume()`.
    pub fn stop(&self) -> Value {
        self.stopped.store(true, Ordering::SeqCst);
        json!({ "ok": true, "stopped": true })
    }

    /// Re-enables `computer_act` after an emergency stop.
    pub fn resume(&self) -> Value {
        self.stopped.store(false, Ordering::SeqCst);
        json!({ "ok": true, "stopped": false })
    }

    pub fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::SeqCst)
    }

    pub fn status(&self) -> ComputerStatus {
        let info = self.backend.info();
        let displays_count = self.backend.displays().map(|d| d.len()).unwrap_or(0);
        let st = self.state.lock().expect("computer state");
        ComputerStatus {
            available: info.available,
            os: info.os,
            backend: info.backend,
            display_server: info.display_server,
            screenshot_driver: info.screenshot_driver,
            input_driver: info.input_driver,
            a11y_driver: info.a11y_driver,
            stopped: self.is_stopped(),
            locked_window: st.locked_window.as_ref().map(|(id, _)| id.clone()),
            displays_count,
            cached_refs: st.refs.len(),
            note: info.note,
        }
    }

    /// Unified dispatcher for `POST /computer/call` (`op` + `params`).
    pub fn call(&self, op: &str, params: &Value) -> Result<Value, String> {
        match op {
            "displays" => self.op_displays(),
            "windows" => self.op_windows(params),
            "read" => self.op_read(params),
            "screenshot" => self.op_screenshot(params),
            "act" => self.op_act(params),
            "wait" => self.op_wait(params),
            "status" => Ok(serde_json::to_value(self.status()).unwrap_or_else(|_| json!({}))),
            "stop" => Ok(self.stop()),
            "resume" => Ok(self.resume()),
            other => Err(format!("unknown computer op: {other}")),
        }
    }

    fn op_displays(&self) -> Result<Value, String> {
        let displays = self.backend.displays()?;
        if let Some(primary) = displays.iter().find(|d| d.primary).or_else(|| displays.first()) {
            let mut st = self.state.lock().expect("computer state");
            st.space = LogicalSpace::from_physical(primary.x, primary.y, primary.width, primary.height, None);
        }
        let logical = self.state.lock().expect("computer state").space;
        Ok(json!({
            "displays": displays,
            "logical_space": logical,
        }))
    }

    fn op_windows(&self, params: &Value) -> Result<Value, String> {
        let action = params["action"].as_str().unwrap_or("list");
        let windows = self.backend.windows()?;
        match action {
            "list" => {
                let locked = self.state.lock().expect("computer state").locked_window.as_ref().map(|(id, _)| id.clone());
                Ok(json!({ "windows": windows, "locked_window": locked }))
            }
            "lock" => {
                let target = params["window_id"].as_str().or_else(|| params["app"].as_str()).ok_or("window_id or app is required for lock")?;
                let win = windows
                    .iter()
                    .find(|w| w.id == target || w.app.eq_ignore_ascii_case(target) || w.title.to_lowercase().contains(&target.to_lowercase()))
                    .ok_or_else(|| format!("window not found: {target}"))?;
                self.state.lock().expect("computer state").locked_window = Some((win.id.clone(), win.bounds));
                Ok(json!({ "ok": true, "locked_window": win }))
            }
            "unlock" => {
                self.state.lock().expect("computer state").locked_window = None;
                Ok(json!({ "ok": true, "locked_window": Value::Null }))
            }
            "focus" => {
                if self.is_stopped() {
                    return Err("Computer Use is paused by Emergency Kill-Switch. Call computer resume to continue.".into());
                }
                let target = params["window_id"].as_str().ok_or("window_id is required for focus")?;
                self.backend.act(&InputAction::FocusWindow { window_id: target.to_string() })?;
                Ok(json!({ "ok": true, "focused": target }))
            }
            other => Err(format!("unknown windows action: {other}")),
        }
    }

    fn op_read(&self, params: &Value) -> Result<Value, String> {
        let window_id = params["window_id"].as_str();
        let raw_nodes = self.backend.read_a11y(window_id)?;
        let displays = self.backend.displays().unwrap_or_default();
        let mut st = self.state.lock().expect("computer state");
        if let Some(primary) = displays.iter().find(|d| d.primary).or_else(|| displays.first()) {
            st.space = LogicalSpace::from_physical(primary.x, primary.y, primary.width, primary.height, None);
        }
        let space = st.space;
        st.refs.clear();
        let mut logical_nodes = Vec::with_capacity(raw_nodes.len());
        for (idx, mut node) in raw_nodes.into_iter().enumerate() {
            if node.r#ref.is_empty() {
                node.r#ref = format!("u{}", idx + 1);
            }
            node.bounds = space.physical_rect_to_logical(node.bounds);
            st.refs.insert(node.r#ref.clone(), node.clone());
            logical_nodes.push(node);
        }
        let mut lines = Vec::with_capacity(logical_nodes.len());
        for n in &logical_nodes {
            let (cx, cy) = n.bounds.center();
            let val = n.value.as_deref().map(|v| format!(" = \"{v}\"")).unwrap_or_default();
            lines.push(format!("[{}] {} \"{}\" ({}, {} {}x{} center={},{})", n.r#ref, n.role, n.name, n.bounds.x, n.bounds.y, n.bounds.w, n.bounds.h, cx, cy) + &val);
        }
        Ok(json!({
            "elements": logical_nodes,
            "tree": lines.join("\n"),
            "count": logical_nodes.len(),
            "logical_space": space,
        }))
    }

    fn op_screenshot(&self, params: &Value) -> Result<Value, String> {
        let display_id = params["display_id"].as_str();
        let window_id = params["window_id"].as_str();
        let grid = params["grid"].as_bool().unwrap_or(true);
        let grid_step = params["grid_step"].as_u64().unwrap_or(100) as u32;
        let som = params["som"].as_bool().unwrap_or(true);
        let logical_width = params["logical_width"].as_u64().map(|v| v as u32);
        let region = parse_region(&params["region"]);

        let raw = self.backend.capture_png(display_id, window_id)?;

        // Refresh a11y nodes for Set-of-Mark if requested (and update ref cache cleanly).
        let som_nodes = if som {
            let nodes = self.backend.read_a11y(window_id).unwrap_or_default();
            let space = LogicalSpace::from_physical(
                raw.origin_x,
                raw.origin_y,
                image::load_from_memory(&raw.png_bytes).map(|i| i.width()).unwrap_or(1920),
                image::load_from_memory(&raw.png_bytes).map(|i| i.height()).unwrap_or(1080),
                logical_width,
            );
            let mut st = self.state.lock().expect("computer state");
            st.refs.clear();
            let mut mapped = Vec::with_capacity(nodes.len());
            for (idx, mut n) in nodes.into_iter().enumerate() {
                if n.r#ref.is_empty() {
                    n.r#ref = format!("u{}", idx + 1);
                }
                n.bounds = space.physical_rect_to_logical(n.bounds);
                st.refs.insert(n.r#ref.clone(), n.clone());
                mapped.push(n);
            }
            mapped
        } else {
            Vec::new()
        };

        let last_click = self.state.lock().expect("computer state").last_click;
        let opts = AnnotateOptions {
            grid,
            grid_step,
            som_nodes: som_nodes.clone(),
            last_click,
            region,
            logical_width,
        };
        let rendered = render_annotated_png(&raw.png_bytes, raw.origin_x, raw.origin_y, &opts)?;
        self.state.lock().expect("computer state").space = rendered.space;

        let png_base64 = base64::engine::general_purpose::STANDARD.encode(&rendered.png_bytes);
        Ok(json!({
            "png_base64": png_base64,
            "width": rendered.output_width,
            "height": rendered.output_height,
            "crop_origin": [rendered.crop_origin.0, rendered.crop_origin.1],
            "logical_space": rendered.space,
            "grid": grid,
            "som_count": som_nodes.len(),
            "last_click": last_click,
        }))
    }

    fn resolve_logical_point(&self, params: &Value) -> Result<(i32, i32), String> {
        if let Some(r) = params["ref"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
            let st = self.state.lock().expect("computer state");
            let node = st.refs.get(r).ok_or_else(|| format!("unknown element ref '{r}' — run computer_read or computer_screenshot(som=true) first"))?;
            return Ok(node.bounds.center());
        }
        let x = params["x"].as_i64().ok_or("either `ref` or `(x, y)` is required")? as i32;
        let y = params["y"].as_i64().ok_or("either `ref` or `(x, y)` is required")? as i32;
        Ok((x, y))
    }

    fn check_window_lock(&self, px: i32, py: i32) -> Result<(), String> {
        let st = self.state.lock().expect("computer state");
        if let Some((ref id, bounds)) = st.locked_window
            && !bounds.contains(px, py)
        {
            return Err(format!(
                "blocked: target ({px}, {py}) is outside locked window '{id}' ({},{} {}x{})",
                bounds.x, bounds.y, bounds.w, bounds.h
            ));
        }
        Ok(())
    }

    fn op_act(&self, params: &Value) -> Result<Value, String> {
        if self.is_stopped() {
            return Err("Computer Use is paused by Emergency Kill-Switch. Call computer resume to continue.".into());
        }
        let action = params["action"].as_str().ok_or("action is required")?;
        let space = self.state.lock().expect("computer state").space;

        match action {
            "click" | "double_click" | "right_click" | "middle_click" => {
                let (lx, ly) = self.resolve_logical_point(params)?;
                let (px, py) = space.logical_to_physical(lx, ly);
                self.check_window_lock(px, py)?;
                let (button, count) = match action {
                    "double_click" => (MouseButton::Left, 2),
                    "right_click" => (MouseButton::Right, 1),
                    "middle_click" => (MouseButton::Middle, 1),
                    _ => (MouseButton::Left, 1),
                };
                self.backend.act(&InputAction::Click { x: px, y: py, button, count })?;
                self.state.lock().expect("computer state").last_click = Some((lx, ly));
            }
            "move" => {
                let (lx, ly) = self.resolve_logical_point(params)?;
                let (px, py) = space.logical_to_physical(lx, ly);
                self.check_window_lock(px, py)?;
                self.backend.act(&InputAction::Move { x: px, y: py })?;
            }
            "drag" => {
                let (lx, ly) = self.resolve_logical_point(params)?;
                let to_lx = params["to_x"].as_i64().ok_or("to_x is required for drag")? as i32;
                let to_ly = params["to_y"].as_i64().ok_or("to_y is required for drag")? as i32;
                let (px, py) = space.logical_to_physical(lx, ly);
                let (tpx, tpy) = space.logical_to_physical(to_lx, to_ly);
                self.check_window_lock(px, py)?;
                self.check_window_lock(tpx, tpy)?;
                self.backend.act(&InputAction::Drag { from_x: px, from_y: py, to_x: tpx, to_y: tpy, button: MouseButton::Left })?;
                self.state.lock().expect("computer state").last_click = Some((to_lx, to_ly));
            }
            "scroll" => {
                let (lx, ly) = self.resolve_logical_point(params).unwrap_or((space.logical_width as i32 / 2, space.logical_height as i32 / 2));
                let (px, py) = space.logical_to_physical(lx, ly);
                let dx = params["delta_x"].as_i64().unwrap_or(0) as i32;
                let dy = params["delta_y"].as_i64().unwrap_or(3) as i32;
                self.backend.act(&InputAction::Scroll { x: px, y: py, delta_x: dx, delta_y: dy })?;
            }
            "type" => {
                let text = params["text"].as_str().ok_or("text is required for type")?;
                self.backend.act(&InputAction::Type { text: text.to_string() })?;
            }
            "press_key" | "hotkey" => {
                let key = params["key"].as_str().ok_or("key is required for press_key/hotkey")?;
                let modifiers: Vec<String> = params["modifiers"]
                    .as_array()
                    .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
                    .unwrap_or_default();
                self.backend.act(&InputAction::PressKey { key: key.to_string(), modifiers })?;
            }
            "focus_window" => {
                let window_id = params["window_id"].as_str().ok_or("window_id is required for focus_window")?;
                self.backend.act(&InputAction::FocusWindow { window_id: window_id.to_string() })?;
            }
            other => return Err(format!("unknown computer_act action: {other}")),
        }

        let mut out = json!({
            "ok": true,
            "action": action,
            "last_click": self.state.lock().expect("computer state").last_click,
        });

        if params["auto_screenshot"].as_bool().unwrap_or(false) {
            let settle_ms = params["settle_ms"].as_u64().unwrap_or(200).min(3000);
            if settle_ms > 0 {
                std::thread::sleep(Duration::from_millis(settle_ms));
            }
            let shot = self.op_screenshot(&json!({ "grid": true, "som": true }))?;
            out["screenshot"] = shot;
        }
        Ok(out)
    }

    fn op_wait(&self, params: &Value) -> Result<Value, String> {
        let ms = params["ms"].as_u64().unwrap_or(500).min(15_000);
        if ms > 0 {
            std::thread::sleep(Duration::from_millis(ms));
        }
        if params["screenshot"].as_bool().unwrap_or(false) {
            let shot = self.op_screenshot(&json!({ "grid": true, "som": true }))?;
            return Ok(json!({ "ok": true, "waited_ms": ms, "screenshot": shot }));
        }
        Ok(json!({ "ok": true, "waited_ms": ms }))
    }
}

fn parse_region(v: &Value) -> Option<Rect> {
    let obj = v.as_object()?;
    Some(Rect {
        x: obj.get("x")?.as_i64()? as i32,
        y: obj.get("y")?.as_i64()? as i32,
        w: obj.get("w")?.as_u64()? as u32,
        h: obj.get("h")?.as_u64()? as u32,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::MockComputerBackend;

    #[test]
    fn logical_space_maps_hidpi_and_multi_monitor_accurately() {
        let space = LogicalSpace::from_physical(1920, 0, 2560, 1440, Some(1280));
        assert_eq!((space.logical_width, space.logical_height), (1280, 720));
        assert_eq!(space.logical_to_physical(640, 360), (1920 + 1280, 720));
        assert_eq!(space.physical_to_logical(1920 + 1280, 720), (640, 360));
    }

    #[test]
    fn annotated_screenshot_renders_grid_som_crosshair_and_crop() {
        let backend = Arc::new(MockComputerBackend::default());
        let svc = ComputerService::with_backend(backend.clone());

        // Read a11y tree -> populates [u1], [u2] in logical 1280x720 coordinates.
        let read = svc.call("read", &json!({})).unwrap();
        assert_eq!(read["count"], 2, "{read}");
        assert!(read["tree"].as_str().unwrap().contains("[u1] button \"Submit\""), "{read}");

        // Click by semantic ref `u1` (physical 400..560, 300..364 -> center 480, 332 -> logical 240, 166).
        let act = svc.call("act", &json!({ "action": "click", "ref": "u1", "auto_screenshot": true, "settle_ms": 0 })).unwrap();
        assert_eq!(act["ok"], true);
        assert!(act["screenshot"]["png_base64"].as_str().unwrap().len() > 200);
        let recorded = backend.recorded_actions.lock().unwrap();
        assert_eq!(recorded.len(), 1);
        match &recorded[0] {
            InputAction::Click { x, y, button, count } => {
                assert_eq!((*x, *y, *button, *count), (480, 332, MouseButton::Left, 1));
            }
            other => panic!("expected click, got {other:?}"),
        }

        // Crop zoom screenshot in logical space.
        let cropped = svc
            .call("screenshot", &json!({ "grid": true, "som": true, "region": { "x": 100, "y": 50, "w": 400, "h": 300 } }))
            .unwrap();
        assert_eq!(cropped["width"], 400);
        assert_eq!(cropped["height"], 300);
    }

    #[test]
    fn window_lock_and_emergency_kill_switch_block_unsafe_actions() {
        let backend = Arc::new(MockComputerBackend::default());
        let svc = ComputerService::with_backend(backend);
        let _ = svc.call("displays", &json!({})).unwrap();

        // Lock to Calculator window (physical 200..1000, 120..720).
        let locked = svc.call("windows", &json!({ "action": "lock", "app": "Calculator" })).unwrap();
        assert_eq!(locked["ok"], true);

        // Click outside locked window (logical 10, 10 -> physical 20, 20) is refused!
        let outside = svc.call("act", &json!({ "action": "click", "x": 10, "y": 10 }));
        assert!(outside.is_err(), "expected outside-window click to be blocked");

        // Click inside locked window (logical 300, 200 -> physical 600, 400) succeeds!
        let inside = svc.call("act", &json!({ "action": "click", "x": 300, "y": 200 }));
        assert!(inside.is_ok(), "{inside:?}");

        // Emergency Kill-Switch blocks all actions until resumed.
        svc.stop();
        assert!(svc.is_stopped());
        let blocked = svc.call("act", &json!({ "action": "type", "text": "nope" }));
        assert!(blocked.is_err());

        svc.resume();
        assert!(!svc.is_stopped());
        assert!(svc.call("act", &json!({ "action": "type", "text": "ok" })).is_ok());
    }
}
