//! Native Cross-Platform Computer Use tools on the `harness` MCP server and own loop (CON-250).
//!
//! Six compact tools (`computer_displays`, `computer_windows`, `computer_read`,
//! `computer_screenshot`, `computer_act`, `computer_wait`) route through `multitool-daemon`
//! (`POST /computer/call`), giving every adapter (Antigravity, Claude Code, Codex, OpenCode,
//! Ollama, own loop) native hybrid Accessibility + Annotated Vision desktop control by default.

use std::path::{Component, Path, PathBuf};

use base64::Engine;
use harness_api::*;
use harness_daemon::client::Client;
use serde_json::{Value, json};

pub const COMPUTER_TOOLS: &[&str] = &[
    "computer_displays",
    "computer_windows",
    "computer_read",
    "computer_screenshot",
    "computer_act",
    "computer_wait",
];

pub struct ComputerTool {
    pub name: &'static str,
    pub client: Client,
    pub data_dir: PathBuf,
    pub root: String,
}

impl ComputerTool {
    fn op_name(&self) -> &'static str {
        self.name.strip_prefix("computer_").unwrap_or(self.name)
    }

    fn persist_png(&self, requested_path: Option<&str>, result: &Value) -> Result<Value, String> {
        let b64 = result["png_base64"].as_str().ok_or("computer service returned no png_base64")?;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(b64)
            .map_err(|e| format!("invalid computer screenshot base64: {e}"))?;
        let path = resolve_screenshot_path(&self.data_dir, &self.root, requested_path)?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("create {}: {e}", parent.display()))?;
        }
        std::fs::write(&path, &bytes).map_err(|e| format!("write {}: {e}", path.display()))?;
        Ok(json!({
            "path": path.to_string_lossy(),
            "bytes": bytes.len(),
            "width": result["width"],
            "height": result["height"],
            "crop_origin": result["crop_origin"],
            "logical_space": result["logical_space"],
            "grid": result["grid"],
            "som_count": result["som_count"],
            "last_click": result["last_click"],
        }))
    }
}

fn resolve_screenshot_path(data_dir: &Path, root: &str, requested: Option<&str>) -> Result<PathBuf, String> {
    let Some(raw) = requested.map(str::trim).filter(|s| !s.is_empty()) else {
        let dir = data_dir.join("computer-screenshots");
        let name = format!("cu-{}.png", uuid::Uuid::new_v4());
        return Ok(dir.join(name));
    };
    let req = Path::new(raw);
    if req.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err("save_path cannot contain '..'".to_string());
    }
    let root_path = Path::new(root);
    let candidate = if req.is_absolute() { req.to_path_buf() } else { root_path.join(req) };
    if !candidate.starts_with(root_path) && !candidate.starts_with(data_dir) {
        return Err("save_path must stay inside the project root or multitool data dir".to_string());
    }
    Ok(candidate)
}

impl Tool for ComputerTool {
    fn spec(&self) -> ToolSpec {
        let (description, schema) = match self.name {
            "computer_displays" => (
                "List connected displays and the active logical coordinate space (default width 1280) for native Computer Use (CON-250).",
                json!({ "type": "object", "properties": {} }),
            ),
            "computer_windows" => (
                "List desktop windows, focus a window, or lock/unlock Computer Use actions to a specific window (CON-250).",
                json!({
                    "type": "object",
                    "properties": {
                        "action": {"type": "string", "enum": ["list", "focus", "lock", "unlock"]},
                        "window_id": {"type": "string"},
                        "app": {"type": "string"}
                    }
                }),
            ),
            "computer_read" => (
                "Read the OS Accessibility tree of the active desktop window as compact semantic refs [u1]..[uN] with roles, labels, and logical bounds (CON-250).",
                json!({
                    "type": "object",
                    "properties": {
                        "window_id": {"type": "string"}
                    }
                }),
            ),
            "computer_screenshot" => (
                "Capture a desktop/window PNG screenshot in logical coordinates with optional x/y coordinate ruler grid, Set-of-Mark [u1]..[uN] badges, last-click crosshair, and region crop zoom; saves to disk and returns its path (CON-250).",
                json!({
                    "type": "object",
                    "properties": {
                        "display_id": {"type": "string"},
                        "window_id": {"type": "string"},
                        "grid": {"type": "boolean", "description": "Draw x/y coordinate ruler grid (default true)."},
                        "grid_step": {"type": "integer", "description": "Grid spacing in logical pixels (default 100)."},
                        "som": {"type": "boolean", "description": "Overlay Set-of-Mark [u1]..[uN] badges on Accessibility elements (default true)."},
                        "logical_width": {"type": "integer", "description": "Target logical width (default 1280)."},
                        "region": {
                            "type": "object",
                            "properties": {
                                "x": {"type": "integer"},
                                "y": {"type": "integer"},
                                "w": {"type": "integer"},
                                "h": {"type": "integer"}
                            },
                            "required": ["x", "y", "w", "h"]
                        },
                        "save_path": {"type": "string"}
                    }
                }),
            ),
            "computer_act" => (
                "Perform a native desktop input action: click, double_click, right_click, middle_click, move, drag, scroll, type, press_key, hotkey, or focus_window by semantic ref [uN] (from computer_read / Set-of-Mark) or logical (x, y) coordinates. Set auto_screenshot=true to capture a post-action screenshot in the same call (CON-250).",
                json!({
                    "type": "object",
                    "required": ["action"],
                    "properties": {
                        "action": {"type": "string", "enum": ["click", "double_click", "right_click", "middle_click", "move", "drag", "scroll", "type", "press_key", "hotkey", "focus_window"]},
                        "ref": {"type": "string", "description": "Element ref from computer_read / Set-of-Mark, e.g. u14"},
                        "x": {"type": "integer"},
                        "y": {"type": "integer"},
                        "to_x": {"type": "integer"},
                        "to_y": {"type": "integer"},
                        "delta_x": {"type": "integer"},
                        "delta_y": {"type": "integer"},
                        "text": {"type": "string"},
                        "key": {"type": "string"},
                        "modifiers": {"type": "array", "items": {"type": "string"}},
                        "window_id": {"type": "string"},
                        "auto_screenshot": {"type": "boolean"},
                        "settle_ms": {"type": "integer"}
                    }
                }),
            ),
            "computer_wait" => (
                "Wait for UI transitions to settle (ms) and optionally capture a fresh annotated screenshot (CON-250).",
                json!({
                    "type": "object",
                    "properties": {
                        "ms": {"type": "integer"},
                        "screenshot": {"type": "boolean"}
                    }
                }),
            ),
            _ => ("Native Computer Use tool (CON-250).", json!({"type": "object"})),
        };
        ToolSpec {
            name: self.name.to_string(),
            description: description.to_string(),
            schema,
        }
    }

    fn capabilities(&self, input: &Value) -> Result<Vec<Capability>, String> {
        match self.name {
            "computer_displays" | "computer_read" | "computer_screenshot" | "computer_wait" => Ok(Vec::new()),
            "computer_windows" => {
                let action = input["action"].as_str().unwrap_or("list");
                if action == "list" {
                    Ok(Vec::new())
                } else {
                    Ok(vec![Capability::Command(format!("computer_windows: {action}"))])
                }
            }
            "computer_act" => {
                let action = input["action"].as_str().unwrap_or("act");
                let target = input["ref"]
                    .as_str()
                    .map(|r| format!("ref={r}"))
                    .or_else(|| Some(format!("({},{})", input["x"].as_i64()?, input["y"].as_i64()?)))
                    .unwrap_or_default();
                let desc = if target.is_empty() {
                    format!("computer_act: {action}")
                } else {
                    format!("computer_act: {action} {target}")
                };
                Ok(vec![Capability::Command(desc)])
            }
            _ => Ok(Vec::new()),
        }
    }

    fn execute<'a>(&'a self, input: &'a Value, _cx: &'a ToolContext) -> BoxFuture<'a, ToolOutput> {
        let result = match self.client.computer_call(self.op_name(), input) {
            Ok(res) if self.name == "computer_screenshot" => match self.persist_png(input["save_path"].as_str(), &res) {
                Ok(saved) => ToolOutput::ok(saved.to_string()),
                Err(e) => ToolOutput::error(e),
            },
            Ok(mut res) if (self.name == "computer_act" || self.name == "computer_wait") && res["screenshot"].is_object() => {
                let shot = res["screenshot"].clone();
                match self.persist_png(None, &shot) {
                    Ok(saved) => {
                        res["screenshot"] = saved;
                        ToolOutput::ok(res.to_string())
                    }
                    Err(e) => ToolOutput::error(e),
                }
            }
            Ok(res) => ToolOutput::ok(res.to_string()),
            Err(e) => ToolOutput::error(e),
        };
        Box::pin(std::future::ready(result))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn computer_tools_gate_act_and_persist_screenshots() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = harness_daemon::Daemon::start(dir.path(), 0).unwrap();
        let mock = Arc::new(harness_computer_use::backend::MockComputerBackend::default());
        daemon.set_computer_service(Arc::new(harness_computer_use::ComputerService::with_backend(mock)));
        let client = Client::find(dir.path()).unwrap();

        let act_tool = ComputerTool {
            name: "computer_act",
            client: client.clone(),
            data_dir: dir.path().to_path_buf(),
            root: dir.path().to_string_lossy().to_string(),
        };
        let caps = act_tool.capabilities(&json!({"action": "click", "ref": "u1"})).unwrap();
        assert_eq!(caps.len(), 1, "computer_act must require Command capability");

        let shot_tool = ComputerTool {
            name: "computer_screenshot",
            client: client.clone(),
            data_dir: dir.path().to_path_buf(),
            root: dir.path().to_string_lossy().to_string(),
        };
        assert!(shot_tool.capabilities(&json!({})).unwrap().is_empty());

        let platform = harness_platform_native::platform(dir.path().to_path_buf());
        let root_str = dir.path().to_string_lossy().to_string();
        let cx = ToolContext { platform, granted: Vec::new(), root: root_str };
        let out = pollster::block_on(shot_tool.execute(&json!({"grid": true, "som": true}), &cx));
        assert!(!out.is_error, "{out:?}");
        let v: Value = serde_json::from_str(&out.text).unwrap();
        let path = Path::new(v["path"].as_str().unwrap());
        assert!(path.exists(), "screenshot file must exist at {}", path.display());
    }
}
