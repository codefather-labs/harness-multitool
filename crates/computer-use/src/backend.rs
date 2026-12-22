//! Cross-platform `ComputerBackend` trait, `MockComputerBackend` (for deterministic CI),
//! and `NativeBackend` drivers for macOS, Windows, and Linux (Wayland & X11) (CON-250).

use std::sync::Mutex;

use crate::annotate::solid_png;
use crate::types::{A11yNode, DisplayInfo, InputAction, Rect, WindowInfo};

/// Raw screenshot returned by an OS backend in physical display coordinates.
pub struct RawCapture {
    pub png_bytes: Vec<u8>,
    pub origin_x: i32,
    pub origin_y: i32,
}

/// Capabilities reported by a `ComputerBackend`.
#[derive(Debug, Clone)]
pub struct BackendInfo {
    pub os: String,
    pub backend: String,
    pub display_server: String,
    pub screenshot_driver: String,
    pub input_driver: String,
    pub a11y_driver: String,
    pub available: bool,
    pub note: Option<String>,
}

/// Pluggable OS automation backend.
pub trait ComputerBackend: Send + Sync {
    fn info(&self) -> BackendInfo;
    fn displays(&self) -> Result<Vec<DisplayInfo>, String>;
    fn windows(&self) -> Result<Vec<WindowInfo>, String>;
    fn read_a11y(&self, window_id: Option<&str>) -> Result<Vec<A11yNode>, String>;
    fn capture_png(&self, display_id: Option<&str>, window_id: Option<&str>) -> Result<RawCapture, String>;
    fn act(&self, action: &InputAction) -> Result<(), String>;
}

/// Deterministic in-memory backend for cross-platform unit & integration tests.
pub struct MockComputerBackend {
    pub displays: Vec<DisplayInfo>,
    pub windows: Vec<WindowInfo>,
    pub a11y_nodes: Vec<A11yNode>,
    pub recorded_actions: Mutex<Vec<InputAction>>,
}

impl Default for MockComputerBackend {
    fn default() -> Self {
        Self {
            displays: vec![DisplayInfo {
                id: "display-0".into(),
                name: "Primary HiDPI".into(),
                primary: true,
                x: 0,
                y: 0,
                width: 2560,
                height: 1440,
                scale_factor: 2.0,
            }],
            windows: vec![WindowInfo {
                id: "win-1".into(),
                app: "Calculator".into(),
                title: "Calculator".into(),
                bounds: Rect { x: 200, y: 120, w: 800, h: 600 },
                focused: true,
            }],
            a11y_nodes: vec![
                A11yNode {
                    r#ref: "u1".into(),
                    role: "button".into(),
                    name: "Submit".into(),
                    value: None,
                    bounds: Rect { x: 400, y: 300, w: 160, h: 64 },
                    focused: false,
                    enabled: true,
                },
                A11yNode {
                    r#ref: "u2".into(),
                    role: "textfield".into(),
                    name: "Search".into(),
                    value: Some("hello".into()),
                    bounds: Rect { x: 400, y: 180, w: 400, h: 48 },
                    focused: true,
                    enabled: true,
                },
            ],
            recorded_actions: Mutex::new(Vec::new()),
        }
    }
}

impl ComputerBackend for MockComputerBackend {
    fn info(&self) -> BackendInfo {
        BackendInfo {
            os: std::env::consts::OS.to_string(),
            backend: "mock".into(),
            display_server: "mock".into(),
            screenshot_driver: "mock-png".into(),
            input_driver: "mock-input".into(),
            a11y_driver: "mock-a11y".into(),
            available: true,
            note: None,
        }
    }

    fn displays(&self) -> Result<Vec<DisplayInfo>, String> {
        Ok(self.displays.clone())
    }

    fn windows(&self) -> Result<Vec<WindowInfo>, String> {
        Ok(self.windows.clone())
    }

    fn read_a11y(&self, _window_id: Option<&str>) -> Result<Vec<A11yNode>, String> {
        Ok(self.a11y_nodes.clone())
    }

    fn capture_png(&self, display_id: Option<&str>, _window_id: Option<&str>) -> Result<RawCapture, String> {
        let d = display_id
            .and_then(|id| self.displays.iter().find(|d| d.id == id))
            .or_else(|| self.displays.first())
            .ok_or("no displays")?;
        Ok(RawCapture {
            png_bytes: solid_png(d.width, d.height, [18, 21, 26, 255]),
            origin_x: d.x,
            origin_y: d.y,
        })
    }

    fn act(&self, action: &InputAction) -> Result<(), String> {
        self.recorded_actions.lock().expect("recorded_actions").push(action.clone());
        Ok(())
    }
}

/// Native OS backend using built-in platform tools & accessibility bridges (zero C/GTK build deps).
pub struct NativeBackend;

impl NativeBackend {
    pub fn new() -> Self {
        Self
    }
}

impl Default for NativeBackend {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(target_os = "linux")]
mod os_impl {
    use std::process::Command;

    use crate::types::{A11yNode, DisplayInfo, InputAction, MouseButton, Rect, WindowInfo};

    use super::{BackendInfo, RawCapture};

    fn has_bin(name: &str) -> bool {
        Command::new("which")
            .arg(name)
            .output()
            .is_ok_and(|o| o.status.success())
    }

    fn detect_display_server() -> &'static str {
        if std::env::var_os("WAYLAND_DISPLAY").is_some() {
            "wayland"
        } else if std::env::var_os("DISPLAY").is_some() {
            "x11"
        } else {
            "headless"
        }
    }

    fn pick_screenshot_driver(ds: &str) -> &'static str {
        if ds == "wayland" {
            if has_bin("grim") {
                return "grim";
            }
            if has_bin("gnome-screenshot") {
                return "gnome-screenshot";
            }
            if has_bin("spectacle") {
                return "spectacle";
            }
        }
        if has_bin("scrot") {
            return "scrot";
        }
        if has_bin("import") {
            return "imagemagick-import";
        }
        if has_bin("gnome-screenshot") {
            return "gnome-screenshot";
        }
        "none"
    }

    fn pick_input_driver(ds: &str) -> &'static str {
        if ds == "wayland" {
            if has_bin("ydotool") {
                return "ydotool";
            }
            if has_bin("dotool") {
                return "dotool";
            }
        }
        if has_bin("xdotool") {
            return "xdotool";
        }
        if has_bin("ydotool") {
            return "ydotool";
        }
        "none"
    }

    pub fn info() -> BackendInfo {
        let ds = detect_display_server();
        let shot = pick_screenshot_driver(ds);
        let inp = pick_input_driver(ds);
        let a11y = if has_bin("python3") { "at-spi2" } else { "none" };
        let available = ds != "headless" && shot != "none";
        let note = if ds == "headless" {
            Some("No DISPLAY or WAYLAND_DISPLAY detected.".into())
        } else if inp == "none" {
            Some(if ds == "wayland" {
                "Screenshots ready; install `ydotool` (Wayland) or `xdotool` (XWayland) to enable mouse/keyboard input.".into()
            } else {
                "Screenshots ready; install `xdotool` to enable mouse/keyboard input.".into()
            })
        } else {
            None
        };
        BackendInfo {
            os: "linux".into(),
            backend: "native-linux".into(),
            display_server: ds.into(),
            screenshot_driver: shot.into(),
            input_driver: inp.into(),
            a11y_driver: a11y.into(),
            available,
            note,
        }
    }

    pub fn displays() -> Result<Vec<DisplayInfo>, String> {
        let out = Command::new("xrandr").arg("--current").output();
        if let Ok(o) = out
            && o.status.success()
        {
            let text = String::from_utf8_lossy(&o.stdout);
            let mut list = Vec::new();
            for line in text.lines() {
                if !line.contains(" connected") {
                    continue;
                }
                let mut parts = line.split_whitespace();
                let name = parts.next().unwrap_or("display").to_string();
                let primary = line.contains(" primary ");
                if let Some(geom) = line
                    .split_whitespace()
                    .find(|tok| tok.contains('x') && tok.contains('+'))
                {
                    let mut segs = geom.split('+');
                    let wh = segs.next().unwrap_or("");
                    let x = segs.next().and_then(|s| s.parse::<i32>().ok()).unwrap_or(0);
                    let y = segs.next().and_then(|s| s.parse::<i32>().ok()).unwrap_or(0);
                    let mut wh_parts = wh.split('x');
                    let w = wh_parts.next().and_then(|s| s.parse::<u32>().ok()).unwrap_or(1920);
                    let h = wh_parts.next().and_then(|s| s.parse::<u32>().ok()).unwrap_or(1080);
                    list.push(DisplayInfo {
                        id: format!("display-{}", list.len()),
                        name,
                        primary,
                        x,
                        y,
                        width: w,
                        height: h,
                        scale_factor: 1.0,
                    });
                }
            }
            if !list.is_empty() {
                return Ok(list);
            }
        }
        Ok(vec![DisplayInfo {
            id: "display-0".into(),
            name: "Primary".into(),
            primary: true,
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
            scale_factor: 1.0,
        }])
    }

    pub fn windows() -> Result<Vec<WindowInfo>, String> {
        if has_bin("wmctrl") {
            let out = Command::new("wmctrl").args(["-lGpx"]).output().map_err(|e| format!("wmctrl: {e}"))?;
            if out.status.success() {
                let text = String::from_utf8_lossy(&out.stdout);
                let mut list = Vec::new();
                for line in text.lines() {
                    let cols: Vec<&str> = line.split_whitespace().collect();
                    if cols.len() < 9 {
                        continue;
                    }
                    let id = cols[0].to_string();
                    let x = cols[3].parse::<i32>().unwrap_or(0);
                    let y = cols[4].parse::<i32>().unwrap_or(0);
                    let w = cols[5].parse::<u32>().unwrap_or(100);
                    let h = cols[6].parse::<u32>().unwrap_or(100);
                    let app = cols[7].to_string();
                    let title = cols[8..].join(" ");
                    list.push(WindowInfo { id, app, title, bounds: Rect { x, y, w, h }, focused: false });
                }
                return Ok(list);
            }
        }
        Ok(Vec::new())
    }

    pub fn read_a11y(_window_id: Option<&str>) -> Result<Vec<A11yNode>, String> {
        if !has_bin("python3") {
            return Ok(Vec::new());
        }
        // Best-effort AT-SPI2 walk via PyGObject (gracefully returns [] if pyatspi/Atspi not installed).
        let script = r#"
import json
try:
    import gi
    gi.require_version('Atspi', '2.0')
    from gi.repository import Atspi
    desktop = Atspi.get_desktop(0)
    nodes = []
    def walk(acc, depth=0):
        if len(nodes) >= 60 or depth > 6:
            return
        try:
            role = acc.get_role_name()
            name = acc.get_name() or ""
            comp = acc.get_component_iface()
            if comp and role in ("push button","text","entry","menu item","check box","radio button","link","page tab","combo box"):
                ext = comp.get_extents(Atspi.CoordType.SCREEN)
                if ext.width > 4 and ext.height > 4 and ext.x >= 0 and ext.y >= 0:
                    nodes.append({
                        "ref": f"u{len(nodes)+1}",
                        "role": role,
                        "name": name[:80],
                        "bounds": {"x": ext.x, "y": ext.y, "w": ext.width, "h": ext.height},
                        "focused": False,
                        "enabled": True
                    })
            for i in range(min(acc.get_child_count(), 30)):
                ch = acc.get_child_at_index(i)
                if ch:
                    walk(ch, depth + 1)
        except Exception:
            pass
    for i in range(min(desktop.get_child_count(), 12)):
        app = desktop.get_child_at_index(i)
        if app:
            walk(app, 0)
    print(json.dumps(nodes))
except Exception:
    print("[]")
"#;
        let out = Command::new("python3").args(["-c", script]).output();
        if let Ok(o) = out
            && o.status.success()
            && let Ok(nodes) = serde_json::from_slice::<Vec<A11yNode>>(&o.stdout)
        {
            return Ok(nodes);
        }
        Ok(Vec::new())
    }

    pub fn capture_png(_display_id: Option<&str>, _window_id: Option<&str>) -> Result<RawCapture, String> {
        let ds = detect_display_server();
        let driver = pick_screenshot_driver(ds);
        let tmp = std::env::temp_dir().join(format!("multitool-cu-{}.png", std::process::id()));
        let status = match driver {
            "grim" => Command::new("grim").arg(&tmp).status(),
            "gnome-screenshot" => Command::new("gnome-screenshot").args(["-f"]).arg(&tmp).status(),
            "spectacle" => Command::new("spectacle").args(["-b", "-n", "-o"]).arg(&tmp).status(),
            "scrot" => Command::new("scrot").arg("-o").arg(&tmp).status(),
            "imagemagick-import" => Command::new("import").args(["-window", "root"]).arg(&tmp).status(),
            _ => return Err("No Linux screenshot tool found (install `grim` on Wayland or `scrot` on X11).".into()),
        }
        .map_err(|e| format!("{driver}: {e}"))?;
        if !status.success() {
            return Err(format!("{driver} failed with exit status {status}"));
        }
        let png_bytes = std::fs::read(&tmp).map_err(|e| format!("read screenshot: {e}"))?;
        let _ = std::fs::remove_file(&tmp);
        Ok(RawCapture { png_bytes, origin_x: 0, origin_y: 0 })
    }

    pub fn act(action: &InputAction) -> Result<(), String> {
        let ds = detect_display_server();
        let driver = pick_input_driver(ds);
        match driver {
            "xdotool" => act_xdotool(action),
            "ydotool" => act_ydotool(action),
            _ => Err(format!(
                "No Linux input driver installed for {ds}. Install `ydotool` (Wayland) or `xdotool` (X11)."
            )),
        }
    }

    fn act_xdotool(action: &InputAction) -> Result<(), String> {
        let run = |args: &[&str]| -> Result<(), String> {
            let st = Command::new("xdotool").args(args).status().map_err(|e| format!("xdotool: {e}"))?;
            if st.success() { Ok(()) } else { Err(format!("xdotool exited {st}")) }
        };
        match action {
            InputAction::Move { x, y } => run(&["mousemove", &x.to_string(), &y.to_string()]),
            InputAction::Click { x, y, button, count } => {
                let btn = match button { MouseButton::Left => "1", MouseButton::Middle => "2", MouseButton::Right => "3" };
                run(&["mousemove", "--sync", &x.to_string(), &y.to_string(), "click", "--repeat", &count.max(&1).to_string(), btn])
            }
            InputAction::Drag { from_x, from_y, to_x, to_y, button } => {
                let btn = match button { MouseButton::Left => "1", MouseButton::Middle => "2", MouseButton::Right => "3" };
                run(&["mousemove", "--sync", &from_x.to_string(), &from_y.to_string(), "mousedown", btn, "mousemove", "--sync", &to_x.to_string(), &to_y.to_string(), "mouseup", btn])
            }
            InputAction::Scroll { x, y, delta_y, .. } => {
                let btn = if *delta_y < 0 { "4" } else { "5" };
                let reps = delta_y.abs().clamp(1, 20).to_string();
                run(&["mousemove", "--sync", &x.to_string(), &y.to_string(), "click", "--repeat", &reps, btn])
            }
            InputAction::Type { text } => run(&["type", "--clearmodifiers", "--delay", "12", text]),
            InputAction::PressKey { key, modifiers } => {
                let combo = if modifiers.is_empty() { key.clone() } else { format!("{}+{key}", modifiers.join("+")) };
                run(&["key", "--clearmodifiers", &combo])
            }
            InputAction::FocusWindow { window_id } => run(&["windowactivate", "--sync", window_id]),
        }
    }

    fn act_ydotool(action: &InputAction) -> Result<(), String> {
        let run = |args: &[&str]| -> Result<(), String> {
            let st = Command::new("ydotool").args(args).status().map_err(|e| format!("ydotool: {e}"))?;
            if st.success() { Ok(()) } else { Err(format!("ydotool exited {st}")) }
        };
        match action {
            InputAction::Move { x, y } => run(&["mousemove", "--absolute", "-x", &x.to_string(), "-y", &y.to_string()]),
            InputAction::Click { x, y, button, count } => {
                run(&["mousemove", "--absolute", "-x", &x.to_string(), "-y", &y.to_string()])?;
                let code = match button { MouseButton::Left => "0xC0", MouseButton::Right => "0xC1", MouseButton::Middle => "0xC2" };
                for _ in 0..(*count).max(1) {
                    run(&["click", code])?;
                }
                Ok(())
            }
            InputAction::Type { text } => run(&["type", text]),
            InputAction::Scroll { delta_y, .. } => {
                let steps = (-*delta_y).clamp(-10, 10).to_string();
                run(&["mousemove", "-w", "-y", &steps])
            }
            InputAction::Drag { from_x, from_y, to_x, to_y, .. } => {
                run(&["mousemove", "--absolute", "-x", &from_x.to_string(), "-y", &from_y.to_string()])?;
                run(&["click", "0x40"])?;
                run(&["mousemove", "--absolute", "-x", &to_x.to_string(), "-y", &to_y.to_string()])?;
                run(&["click", "0x80"])
            }
            InputAction::PressKey { key, .. } => run(&["key", key]),
            InputAction::FocusWindow { .. } => Ok(()),
        }
    }
}

#[cfg(target_os = "macos")]
mod os_impl {
    use std::process::Command;

    use crate::types::{A11yNode, DisplayInfo, InputAction, MouseButton, WindowInfo};

    use super::{BackendInfo, RawCapture};

    pub fn info() -> BackendInfo {
        BackendInfo {
            os: "macos".into(),
            backend: "native-macos".into(),
            display_server: "quartz".into(),
            screenshot_driver: "screencapture".into(),
            input_driver: "cgevent-jxa".into(),
            a11y_driver: "axuielement-jxa".into(),
            available: true,
            note: Some("Requires macOS Screen Recording & Accessibility permissions for the terminal/Ultimatool.".into()),
        }
    }

    pub fn displays() -> Result<Vec<DisplayInfo>, String> {
        let jxa = r#"
ObjC.import('AppKit');
var out = [];
var screens = $.NSScreen.screens;
for (var i = 0; i < screens.count; i++) {
  var s = screens.objectAtIndex(i);
  var f = s.frame;
  out.push({id: "display-" + i, name: "Display " + i, primary: i === 0, x: Math.round(f.origin.x), y: Math.round(f.origin.y), width: Math.round(f.size.width), height: Math.round(f.size.height), scale_factor: s.backingScaleFactor});
}
JSON.stringify(out);
"#;
        let out = Command::new("osascript").args(["-l", "JavaScript", "-e", jxa]).output();
        if let Ok(o) = out
            && o.status.success()
            && let Ok(list) = serde_json::from_slice::<Vec<DisplayInfo>>(&o.stdout)
            && !list.is_empty()
        {
            return Ok(list);
        }
        Ok(vec![DisplayInfo {
            id: "display-0".into(),
            name: "Main Display".into(),
            primary: true,
            x: 0,
            y: 0,
            width: 1440,
            height: 900,
            scale_factor: 2.0,
        }])
    }

    pub fn windows() -> Result<Vec<WindowInfo>, String> {
        let jxa = r#"
var se = Application('System Events');
var out = [];
se.processes.whose({backgroundOnly: false})().forEach(function(p) {
  try {
    var pname = p.name();
    p.windows().forEach(function(w, idx) {
      try {
        var pos = w.position();
        var sz = w.size();
        out.push({id: pname + ":" + idx, app: pname, title: w.name() || pname, bounds: {x: pos[0], y: pos[1], w: sz[0], h: sz[1]}, focused: p.frontmost()});
      } catch (e) {}
    });
  } catch (e) {}
});
JSON.stringify(out);
"#;
        let out = Command::new("osascript").args(["-l", "JavaScript", "-e", jxa]).output();
        if let Ok(o) = out
            && o.status.success()
            && let Ok(list) = serde_json::from_slice::<Vec<WindowInfo>>(&o.stdout)
        {
            return Ok(list);
        }
        Ok(Vec::new())
    }

    pub fn read_a11y(_window_id: Option<&str>) -> Result<Vec<A11yNode>, String> {
        let jxa = r#"
var se = Application('System Events');
var front = se.processes.whose({frontmost: true})[0];
var out = [];
try {
  var win = front.windows[0];
  var elems = win.entireContents();
  for (var i = 0; i < elems.length && out.length < 60; i++) {
    try {
      var e = elems[i];
      var role = e.role();
      if (role === 'AXButton' || role === 'AXTextField' || role === 'AXTextArea' || role === 'AXCheckBox' || role === 'AXMenuItem' || role === 'AXLink') {
        var pos = e.position();
        var sz = e.size();
        if (sz[0] > 4 && sz[1] > 4) {
          out.push({ref: "u" + (out.length + 1), role: role, name: String(e.title() || e.description() || ""), bounds: {x: pos[0], y: pos[1], w: sz[0], h: sz[1]}, focused: false, enabled: true});
        }
      }
    } catch (err) {}
  }
} catch (err) {}
JSON.stringify(out);
"#;
        let out = Command::new("osascript").args(["-l", "JavaScript", "-e", jxa]).output();
        if let Ok(o) = out
            && o.status.success()
            && let Ok(nodes) = serde_json::from_slice::<Vec<A11yNode>>(&o.stdout)
        {
            return Ok(nodes);
        }
        Ok(Vec::new())
    }

    pub fn capture_png(_display_id: Option<&str>, _window_id: Option<&str>) -> Result<RawCapture, String> {
        let tmp = std::env::temp_dir().join(format!("multitool-cu-{}.png", std::process::id()));
        let status = Command::new("screencapture")
            .args(["-x", "-t", "png"])
            .arg(&tmp)
            .status()
            .map_err(|e| format!("screencapture: {e}"))?;
        if !status.success() {
            return Err(format!("screencapture failed ({status}) — grant Screen Recording permission in System Settings."));
        }
        let png_bytes = std::fs::read(&tmp).map_err(|e| format!("read screenshot: {e}"))?;
        let _ = std::fs::remove_file(&tmp);
        Ok(RawCapture { png_bytes, origin_x: 0, origin_y: 0 })
    }

    pub fn act(action: &InputAction) -> Result<(), String> {
        let script = match action {
            InputAction::Move { x, y } => format!(
                "ObjC.import('CoreGraphics'); var p = $.CGPointMake({x},{y}); var e = $.CGEventCreateMouseEvent(null, $.kCGEventMouseMoved, p, 0); $.CGEventPost($.kCGHIDEventTap, e);"
            ),
            InputAction::Click { x, y, button, count } => {
                let (down, up, btn) = match button {
                    MouseButton::Left => ("$.kCGEventLeftMouseDown", "$.kCGEventLeftMouseUp", "$.kCGMouseButtonLeft"),
                    MouseButton::Right => ("$.kCGEventRightMouseDown", "$.kCGEventRightMouseUp", "$.kCGMouseButtonRight"),
                    MouseButton::Middle => ("$.kCGEventOtherMouseDown", "$.kCGEventOtherMouseUp", "$.kCGMouseButtonCenter"),
                };
                format!(
                    "ObjC.import('CoreGraphics'); var p = $.CGPointMake({x},{y}); for (var i=0;i<{};i++) {{ var d = $.CGEventCreateMouseEvent(null, {down}, p, {btn}); $.CGEventSetIntegerValueField(d, $.kCGMouseEventClickState, i+1); $.CGEventPost($.kCGHIDEventTap, d); var u = $.CGEventCreateMouseEvent(null, {up}, p, {btn}); $.CGEventSetIntegerValueField(u, $.kCGMouseEventClickState, i+1); $.CGEventPost($.kCGHIDEventTap, u); }}",
                    (*count).max(1)
                )
            }
            InputAction::Type { text } => {
                let escaped = serde_json::to_string(text).unwrap_or_else(|_| "\"\"".into());
                format!("Application('System Events').keystroke({escaped});")
            }
            InputAction::PressKey { key, .. } => {
                let escaped = serde_json::to_string(key).unwrap_or_else(|_| "\"\"".into());
                format!("Application('System Events').keystroke({escaped});")
            }
            InputAction::Scroll { delta_y, .. } => format!(
                "ObjC.import('CoreGraphics'); var e = $.CGEventCreateScrollWheelEvent(null, $.kCGScrollEventUnitLine, 1, {}); $.CGEventPost($.kCGHIDEventTap, e);",
                -*delta_y
            ),
            InputAction::Drag { from_x, from_y, to_x, to_y, .. } => format!(
                "ObjC.import('CoreGraphics'); var p1 = $.CGPointMake({from_x},{from_y}); var p2 = $.CGPointMake({to_x},{to_y}); $.CGEventPost($.kCGHIDEventTap, $.CGEventCreateMouseEvent(null, $.kCGEventLeftMouseDown, p1, $.kCGMouseButtonLeft)); $.CGEventPost($.kCGHIDEventTap, $.CGEventCreateMouseEvent(null, $.kCGEventLeftMouseDragged, p2, $.kCGMouseButtonLeft)); $.CGEventPost($.kCGHIDEventTap, $.CGEventCreateMouseEvent(null, $.kCGEventLeftMouseUp, p2, $.kCGMouseButtonLeft));"
            ),
            InputAction::FocusWindow { window_id } => {
                let app = window_id.split(':').next().unwrap_or(window_id);
                let escaped = serde_json::to_string(app).unwrap_or_else(|_| "\"\"".into());
                format!("Application({escaped}).activate();")
            }
        };
        let status = Command::new("osascript")
            .args(["-l", "JavaScript", "-e", &script])
            .status()
            .map_err(|e| format!("osascript: {e}"))?;
        if status.success() { Ok(()) } else { Err(format!("macOS input action failed ({status})")) }
    }
}

#[cfg(target_os = "windows")]
mod os_impl {
    use std::process::Command;

    use crate::types::{A11yNode, DisplayInfo, InputAction, MouseButton, WindowInfo};

    use super::{BackendInfo, RawCapture};

    pub fn info() -> BackendInfo {
        BackendInfo {
            os: "windows".into(),
            backend: "native-windows".into(),
            display_server: "win32".into(),
            screenshot_driver: "dotnet-drawing".into(),
            input_driver: "win32-user32".into(),
            a11y_driver: "uiautomation".into(),
            available: true,
            note: None,
        }
    }

    pub fn displays() -> Result<Vec<DisplayInfo>, String> {
        let ps = r#"
Add-Type -AssemblyName System.Windows.Forms
$i = 0
$out = @()
foreach ($s in [System.Windows.Forms.Screen]::AllScreens) {
  $out += @{id="display-$i"; name=$s.DeviceName; primary=$s.Primary; x=$s.Bounds.X; y=$s.Bounds.Y; width=$s.Bounds.Width; height=$s.Bounds.Height; scale_factor=1.0}
  $i++
}
$out | ConvertTo-Json -Compress
"#;
        let mut cmd = Command::new("powershell");
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        let out = cmd.args(["-NoProfile", "-Command", ps]).output();
        if let Ok(o) = out
            && o.status.success()
        {
            if let Ok(list) = serde_json::from_slice::<Vec<DisplayInfo>>(&o.stdout) {
                return Ok(list);
            }
            if let Ok(single) = serde_json::from_slice::<DisplayInfo>(&o.stdout) {
                return Ok(vec![single]);
            }
        }
        Ok(vec![DisplayInfo {
            id: "display-0".into(),
            name: "Primary".into(),
            primary: true,
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
            scale_factor: 1.0,
        }])
    }

    pub fn windows() -> Result<Vec<WindowInfo>, String> {
        Ok(Vec::new())
    }

    pub fn read_a11y(_window_id: Option<&str>) -> Result<Vec<A11yNode>, String> {
        let ps = r#"
Add-Type -AssemblyName UIAutomationClient
$root = [System.Windows.Automation.AutomationElement]::FocusedElement
if (-not $root) { "[]"; exit 0 }
$cond = [System.Windows.Automation.Condition]::TrueCondition
$nodes = @()
$kids = $root.FindAll([System.Windows.Automation.TreeScope]::Subtree, $cond)
for ($i = 0; $i -lt [Math]::Min($kids.Count, 40); $i++) {
  $el = $kids.Item($i)
  $r = $el.Current.BoundingRectangle
  if ($r.Width -gt 4 -and $r.Height -gt 4 -and -not [double]::IsInfinity($r.X)) {
    $nodes += @{ref="u$($nodes.Count+1)"; role=$el.Current.ControlType.ProgrammaticName; name=$el.Current.Name; bounds=@{x=[int]$r.X; y=[int]$r.Y; w=[int]$r.Width; h=[int]$r.Height}; focused=$el.Current.HasKeyboardFocus; enabled=$el.Current.IsEnabled}
  }
}
if ($nodes.Count -eq 0) { "[]" } else { ConvertTo-Json -InputObject @($nodes) -Compress }
"#;
        let mut cmd = Command::new("powershell");
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        let out = cmd.args(["-NoProfile", "-Command", ps]).output();
        if let Ok(o) = out
            && o.status.success()
            && let Ok(nodes) = serde_json::from_slice::<Vec<A11yNode>>(&o.stdout)
        {
            return Ok(nodes);
        }
        Ok(Vec::new())
    }

    pub fn capture_png(_display_id: Option<&str>, _window_id: Option<&str>) -> Result<RawCapture, String> {
        let tmp = std::env::temp_dir().join(format!("multitool-cu-{}.png", std::process::id()));
        let ps = format!(
            "Add-Type -AssemblyName System.Windows.Forms,System.Drawing; $b=[System.Windows.Forms.Screen]::PrimaryScreen.Bounds; $bmp=New-Object System.Drawing.Bitmap $b.Width,$b.Height; $g=[System.Drawing.Graphics]::FromImage($bmp); $g.CopyFromScreen($b.Location,[System.Drawing.Point]::Empty,$b.Size); $bmp.Save('{}',[System.Drawing.Imaging.ImageFormat]::Png); $g.Dispose(); $bmp.Dispose();",
            tmp.to_string_lossy().replace('\'', "''")
        );
        let mut cmd = Command::new("powershell");
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        let status = cmd
            .args(["-NoProfile", "-Command", &ps])
            .status()
            .map_err(|e| format!("powershell capture: {e}"))?;
        if !status.success() {
            return Err(format!("Windows screen capture failed ({status})"));
        }
        let png_bytes = std::fs::read(&tmp).map_err(|e| format!("read screenshot: {e}"))?;
        let _ = std::fs::remove_file(&tmp);
        Ok(RawCapture { png_bytes, origin_x: 0, origin_y: 0 })
    }

    pub fn act(action: &InputAction) -> Result<(), String> {
        let ps = match action {
            InputAction::Move { x, y } => format!(
                "Add-Type -TypeDefinition 'using System.Runtime.InteropServices; public class U{{[DllImport(\"user32.dll\")] public static extern bool SetCursorPos(int X,int Y);}}'; [U]::SetCursorPos({x},{y}) | Out-Null"
            ),
            InputAction::Click { x, y, button, count } => {
                let (d, u) = match button {
                    MouseButton::Left => ("0x02", "0x04"),
                    MouseButton::Right => ("0x08", "0x10"),
                    MouseButton::Middle => ("0x20", "0x40"),
                };
                format!(
                    "Add-Type -TypeDefinition 'using System.Runtime.InteropServices; public class U{{[DllImport(\"user32.dll\")] public static extern bool SetCursorPos(int X,int Y); [DllImport(\"user32.dll\")] public static extern void mouse_event(uint f,uint x,uint y,uint d,int e);}}'; [U]::SetCursorPos({x},{y}) | Out-Null; for($i=0;$i -lt {};$i++){{[U]::mouse_event({d},0,0,0,0); [U]::mouse_event({u},0,0,0,0)}}",
                    (*count).max(1)
                )
            }
            InputAction::Type { text } => {
                let escaped = text.replace('\'', "''");
                format!("Add-Type -AssemblyName System.Windows.Forms; [System.Windows.Forms.SendKeys]::SendWait('{escaped}')")
            }
            InputAction::PressKey { key, .. } => {
                let escaped = key.replace('\'', "''");
                format!("Add-Type -AssemblyName System.Windows.Forms; [System.Windows.Forms.SendKeys]::SendWait('{escaped}')")
            }
            InputAction::Scroll { x, y, delta_y, .. } => format!(
                "Add-Type -TypeDefinition 'using System.Runtime.InteropServices; public class U{{[DllImport(\"user32.dll\")] public static extern bool SetCursorPos(int X,int Y); [DllImport(\"user32.dll\")] public static extern void mouse_event(uint f,uint x,uint y,int d,int e);}}'; [U]::SetCursorPos({x},{y}) | Out-Null; [U]::mouse_event(0x0800,0,0,{},0)",
                -*delta_y * 120
            ),
            InputAction::Drag { from_x, from_y, to_x, to_y, .. } => format!(
                "Add-Type -TypeDefinition 'using System.Runtime.InteropServices; public class U{{[DllImport(\"user32.dll\")] public static extern bool SetCursorPos(int X,int Y); [DllImport(\"user32.dll\")] public static extern void mouse_event(uint f,uint x,uint y,uint d,int e);}}'; [U]::SetCursorPos({from_x},{from_y}) | Out-Null; [U]::mouse_event(0x02,0,0,0,0); [U]::SetCursorPos({to_x},{to_y}) | Out-Null; [U]::mouse_event(0x04,0,0,0,0)"
            ),
            InputAction::FocusWindow { .. } => "exit 0".into(),
        };
        let mut cmd = Command::new("powershell");
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        let status = cmd
            .args(["-NoProfile", "-Command", &ps])
            .status()
            .map_err(|e| format!("powershell input: {e}"))?;
        if status.success() { Ok(()) } else { Err(format!("Windows input action failed ({status})")) }
    }
}

impl ComputerBackend for NativeBackend {
    fn info(&self) -> BackendInfo {
        os_impl::info()
    }
    fn displays(&self) -> Result<Vec<DisplayInfo>, String> {
        os_impl::displays()
    }
    fn windows(&self) -> Result<Vec<WindowInfo>, String> {
        os_impl::windows()
    }
    fn read_a11y(&self, window_id: Option<&str>) -> Result<Vec<A11yNode>, String> {
        os_impl::read_a11y(window_id)
    }
    fn capture_png(&self, display_id: Option<&str>, window_id: Option<&str>) -> Result<RawCapture, String> {
        os_impl::capture_png(display_id, window_id)
    }
    fn act(&self, action: &InputAction) -> Result<(), String> {
        os_impl::act(action)
    }
}
