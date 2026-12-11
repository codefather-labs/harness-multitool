//! Native Chrome browser tools on the `harness` MCP server and own loop (CON-233, IF-29).
//!
//! Seven compact tools (`chrome_tabs`, `chrome_navigate`, `chrome_read`, `chrome_act`,
//! `chrome_eval`, `chrome_screenshot`, `chrome_observe`) route through `multitool-daemon`
//! (`POST /chrome/call`) to `multitool chrome native-host` and the MV3 extension, giving every
//! adapter (Claude Code, Codex, Antigravity, Ollama, own loop) native live browser control.

use std::path::{Component, Path, PathBuf};

use base64::Engine;
use harness_api::*;
use harness_daemon::client::Client;
use serde_json::{Value, json};

pub const CHROME_TOOLS: &[&str] = &[
    "chrome_tabs",
    "chrome_navigate",
    "chrome_read",
    "chrome_act",
    "chrome_eval",
    "chrome_screenshot",
    "chrome_observe",
];

pub struct ChromeTool {
    pub name: &'static str,
    pub client: Client,
    pub data_dir: PathBuf,
    pub root: String,
}

impl ChromeTool {
    fn op_name(&self) -> &'static str {
        self.name.strip_prefix("chrome_").unwrap_or(self.name)
    }

    fn save_screenshot(&self, input: &Value, result: &Value) -> Result<Value, String> {
        let b64 = result["png_base64"].as_str().ok_or("Chrome extension returned no png_base64")?;
        let bytes = base64::engine::general_purpose::STANDARD.decode(b64).map_err(|e| format!("invalid screenshot base64: {e}"))?;
        let path = resolve_screenshot_path(&self.data_dir, &self.root, input["save_path"].as_str())?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("create {}: {e}", parent.display()))?;
        }
        std::fs::write(&path, &bytes).map_err(|e| format!("write {}: {e}", path.display()))?;
        Ok(json!({
            "path": path.to_string_lossy(),
            "bytes": bytes.len(),
            "tab_id": result["tab_id"],
            "url": result["url"],
            "full_page": result["full_page"],
        }))
    }
}

fn resolve_screenshot_path(data_dir: &Path, root: &str, requested: Option<&str>) -> Result<PathBuf, String> {
    let Some(raw) = requested.map(str::trim).filter(|s| !s.is_empty()) else {
        let dir = data_dir.join("chrome-screenshots");
        let name = format!("shot-{}.png", uuid::Uuid::new_v4());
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

impl Tool for ChromeTool {
    fn spec(&self) -> ToolSpec {
        let (description, schema) = match self.name {
            "chrome_tabs" => (
                "List, open, close, or activate tabs in the user's live Chrome browser via Multitool's native extension (CON-233).",
                json!({
                    "type": "object",
                    "properties": {
                        "action": {"type": "string", "enum": ["list", "open", "close", "activate"]},
                        "tab_id": {"type": "integer"},
                        "url": {"type": "string"}
                    }
                }),
            ),
            "chrome_navigate" => (
                "Navigate a live Chrome tab (goto URL, back, forward, or reload) and wait for page load (CON-233).",
                json!({
                    "type": "object",
                    "properties": {
                        "tab_id": {"type": "integer"},
                        "action": {"type": "string", "enum": ["goto", "back", "forward", "reload"]},
                        "url": {"type": "string"},
                        "timeout_ms": {"type": "integer"}
                    }
                }),
            ),
            "chrome_read" => (
                "Read a live Chrome tab as a compact interactive DOM tree with element refs [e1]..[eN], plain text, or HTML (CON-233).",
                json!({
                    "type": "object",
                    "properties": {
                        "tab_id": {"type": "integer"},
                        "mode": {"type": "string", "enum": ["tree", "text", "html"]},
                        "selector": {"type": "string"},
                        "max_chars": {"type": "integer"}
                    }
                }),
            ),
            "chrome_act" => (
                "Interact with a live Chrome tab: click, double_click, right_click, hover, fill, type, press_key, scroll, select, or wait by ref (from chrome_read), CSS selector, or (x, y) (CON-233).",
                json!({
                    "type": "object",
                    "properties": {
                        "tab_id": {"type": "integer"},
                        "action": {"type": "string", "enum": ["click", "double_click", "right_click", "hover", "fill", "type", "press_key", "scroll", "select", "wait"]},
                        "ref": {"type": "string"},
                        "selector": {"type": "string"},
                        "x": {"type": "number"},
                        "y": {"type": "number"},
                        "text": {"type": "string"},
                        "value": {"type": "string"},
                        "key": {"type": "string"},
                        "delta_x": {"type": "number"},
                        "delta_y": {"type": "number"},
                        "timeout_ms": {"type": "integer"}
                    },
                    "required": ["action"]
                }),
            ),
            "chrome_eval" => (
                "Evaluate JavaScript in a live Chrome tab's MAIN world and return the JSON-serializable result (CON-233).",
                json!({
                    "type": "object",
                    "properties": {
                        "tab_id": {"type": "integer"},
                        "script": {"type": "string"}
                    },
                    "required": ["script"]
                }),
            ),
            "chrome_screenshot" => (
                "Capture a PNG screenshot of a live Chrome tab (visible viewport or full_page), save it to disk, and return its path (CON-233).",
                json!({
                    "type": "object",
                    "properties": {
                        "tab_id": {"type": "integer"},
                        "full_page": {"type": "boolean"},
                        "save_path": {"type": "string"}
                    }
                }),
            ),
            "chrome_observe" => (
                "Inspect console logs, network requests, or cookies for a live Chrome tab (CON-233).",
                json!({
                    "type": "object",
                    "properties": {
                        "tab_id": {"type": "integer"},
                        "kind": {"type": "string", "enum": ["console", "network", "cookies"]},
                        "clear": {"type": "boolean"},
                        "limit": {"type": "integer"}
                    }
                }),
            ),
            _ => ("Native Chrome browser tool (CON-233).", json!({"type": "object", "properties": {}})),
        };
        ToolSpec { name: self.name.to_string(), description: description.to_string(), schema }
    }

    fn capabilities(&self, input: &Value) -> Result<Vec<Capability>, String> {
        // CON-61: mutating, JS-evaluating, and cookie-reading calls declare explicit capabilities.
        let need = match self.name {
            "chrome_tabs" => {
                let action = input["action"].as_str().unwrap_or("list");
                (action != "list").then(|| format!("chrome:tabs:{action}"))
            }
            "chrome_navigate" => Some(format!("chrome:navigate:{}", input["url"].as_str().or_else(|| input["action"].as_str()).unwrap_or("goto"))),
            "chrome_act" => Some(format!("chrome:act:{}", input["action"].as_str().unwrap_or("act"))),
            "chrome_eval" => Some("chrome:eval".to_string()),
            "chrome_observe" if input["kind"].as_str() == Some("cookies") => Some("chrome:cookies".to_string()),
            _ => None,
        };
        Ok(need.into_iter().map(Capability::Command).collect())
    }

    fn execute<'a>(&'a self, input: &'a Value, _cx: &'a ToolContext) -> BoxFuture<'a, ToolOutput> {
        let timeout_ms = input["timeout_ms"].as_u64();
        let output = match self.client.chrome_call(self.op_name(), input, timeout_ms) {
            Ok(result) if self.name == "chrome_screenshot" => match self.save_screenshot(input, &result) {
                Ok(saved) => ToolOutput::ok(saved.to_string()),
                Err(e) => ToolOutput::error(e),
            },
            Ok(result) => ToolOutput::ok(result.to_string()),
            Err(error) => ToolOutput::error(error),
        };
        Box::pin(std::future::ready(output))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screenshot_path_stays_inside_project_or_data_dir() {
        let data = Path::new("/tmp/mt-data");
        let root = "/work/proj";
        let default = resolve_screenshot_path(data, root, None).unwrap();
        assert!(default.starts_with(data.join("chrome-screenshots")));
        let rel = resolve_screenshot_path(data, root, Some("shots/a.png")).unwrap();
        assert_eq!(rel, PathBuf::from("/work/proj/shots/a.png"));
        assert!(resolve_screenshot_path(data, root, Some("../etc/passwd")).is_err());
        assert!(resolve_screenshot_path(data, root, Some("/etc/passwd")).is_err());
    }
}
