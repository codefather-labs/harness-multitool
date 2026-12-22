//! OpenCode CLI (`opencode`) as a native delegate adapter over ACP (`opencode acp`, CON-236,
//! journal#1805): the harness runs the unmodified `opencode` binary and logs what it does. It never
//! extracts, spoofs, or replays OpenCode Zen keys or user provider credentials (CON-56, CON-57).
//!
//! One live `opencode acp` process is kept across turns of a session (`Live`), passing per-session
//! stdio MCP servers (`harness` and `mode`, omitting `"type"` per `anomalyco/opencode` v2.5.1
//! `supported_mcp_servers`), model selection via `session/set_config_option`, interactive permission
//! prompts (`session/request_permission`), and clean turn cancellation (`session/cancel`).

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use harness_api::event::Event;
use harness_api::*;
use serde_json::{Value, json};

pub const NAME: &str = "opencode";

/// Optional environment variable pointing at a profile's isolated OpenCode XDG root directory.
pub const OPENCODE_DIR_VAR: &str = "MULTITOOL_OPENCODE_DIR";

/// Default free OpenCode Zen model when none is configured.
pub const DEFAULT_MODEL: &str = "opencode/big-pickle";

/// Official install hint shown when `opencode` is not installed on PATH.
pub const INSTALL_HINT: &str = "curl -fsSL https://opencode.ai/install | bash";

/// Built-in fallback list of OpenCode Zen free models (verified from `https://opencode.ai/zen/v1/models`,
/// journal#2614). Free models are usable inside the unmodified `opencode` binary without an API key;
/// OpenCode Zen logs prompts/responses on free models to improve OpenCode.
pub const FREE_MODELS: &[(&str, &str)] = &[
    ("opencode/big-pickle", "Big Pickle (Free)"),
    ("opencode/mimo-v2.6-flash-free", "MiMo v2.6 Flash (Free)"),
    ("opencode/deepseek-v4.1-flash-free", "DeepSeek v4.1 Flash (Free)"),
    ("opencode/iceman-free", "Iceman (Free)"),
    ("opencode/nemotron-3.5-super-vl-free", "Nemotron 3.5 Super VL (Free)"),
    ("opencode/jev-1.13-free", "Jev 1.13 (Free)"),
    ("opencode/nemotron-3.5-lightning-free", "Nemotron 3.5 Lightning (Free)"),
    ("opencode/hy4-flash-free", "HY4 Flash (Free)"),
    ("opencode/subq-savant-1.4-free", "SubQ Savant 1.4 (Free)"),
    ("opencode/muse-ember-1.1-free", "Muse Ember 1.1 (Free)"),
    ("opencode/flint-v1.1-free", "Flint 1.1 (Free)"),
];

/// Variables passed down to the harness's stdio MCP servers so they locate the right daemon and profile setup.
const SERVER_VARS: [&str; 8] = [
    "XDG_DATA_HOME",
    "XDG_CONFIG_HOME",
    "MULTITOOL_HOME",
    "MULTITOOL_USERS_CLAUDE_JSON",
    "CLAUDE_CONFIG_DIR",
    "CODEX_HOME",
    "MULTITOOL_AGY_GEMINI_DIR",
    OPENCODE_DIR_VAR,
];

/// One stdio MCP server discovered by `harness-tools-mcp`, filtered by `Settings > Tools` (`mcp_off`, CON-201).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredMcp {
    pub name: String,
    pub command: String,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
}

/// Callback asking the daemon (user tab card / Telegram, or orchestrator master for a slave) whether
/// `(tool_name, input)` may execute. Periodically checks `stopped()` while waiting.
pub type PermissionGate = Arc<dyn Fn(&str, &Value, &dyn Fn() -> bool) -> Result<(), String> + Send + Sync>;

const INTERRUPT_WAIT: Duration = Duration::from_secs(2);
#[cfg(unix)]
const ENDING: Duration = Duration::from_secs(3);

/// Context window in tokens for an OpenCode `provider/model` id.
pub fn model_context_window(model: &str) -> u64 {
    let m = model.trim().to_ascii_lowercase();
    if m.contains("gemini") {
        1_048_576
    } else if m.contains("gpt-5") || m.contains("codex") {
        400_000
    } else {
        200_000
    }
}

/// Parses `opencode models` stdout (`providerID/modelID` lines) into `(model_id, label)` pairs.
pub fn parse_models_output(output: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for raw_line in output.lines() {
        let segment = raw_line.rsplit('\r').next().unwrap_or(raw_line).trim();
        let cleaned = strip_ansi(segment);
        let id = cleaned.split_whitespace().next().unwrap_or_default().trim();
        if id.is_empty() || !id.contains('/') {
            continue;
        }
        if !id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '-' | '_' | '.' | ':')) {
            continue;
        }
        if out.iter().any(|(existing, _)| existing == id) {
            continue;
        }
        let label = FREE_MODELS
            .iter()
            .find(|(free_id, _)| *free_id == id)
            .map(|(_, l)| (*l).to_string())
            .unwrap_or_else(|| {
                if id.ends_with("-free") {
                    format!("{id} (Free)")
                } else {
                    id.to_string()
                }
            });
        out.push((id.to_string(), label));
    }
    out
}

fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' && chars.peek() == Some(&'[') {
            let _ = chars.next();
            for ch in chars.by_ref() {
                if ch.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Runs `<bin> models` and returns `(model_id, label)` pairs, falling back to `FREE_MODELS` when
/// the command fails or returns no models.
pub fn list_models(bin: &str, env: Option<&BTreeMap<String, String>>) -> Vec<(String, String)> {
    let mut command = Command::new(harness_platform_native::scope::program_path(bin));
    harness_platform_native::no_window(&mut command);
    command.arg("models").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    if let Some(base) = env {
        command.env_clear();
        command.envs(base.iter());
        harness_platform_native::scope::keep_bus(&mut command, base);
    }
    if let Ok(out) = command.output()
        && out.status.success()
    {
        let parsed = parse_models_output(&String::from_utf8_lossy(&out.stdout));
        if !parsed.is_empty() {
            return parsed;
        }
    }
    FREE_MODELS.iter().map(|(id, label)| ((*id).to_string(), (*label).to_string())).collect()
}

/// What one ACP notification or prompt response maps to in the harness's event log.
#[derive(Debug, PartialEq)]
pub enum Mapped {
    Event(Event),
    End(Result<(), String>),
}

/// Normalizes OpenCode MCP tool names (`harness_<tool>`, `mode_<tool>`, `<server>_<tool>` for
/// known MCP servers, or `mcp__<server>__<tool>`) into canonical `mcp__<server>__<tool>` form
/// so the TUI renders the server badge cleanly (CON-191, CON-237).
pub fn normalize_tool_name(raw_name: &str) -> String {
    normalize_tool_name_with_servers(raw_name, &[])
}

pub fn normalize_tool_name_with_servers(raw_name: &str, known_servers: &[String]) -> String {
    if raw_name.starts_with("mcp__") {
        return raw_name.to_string();
    }
    if let Some(rest) = raw_name.strip_prefix("harness_").filter(|s| !s.is_empty()) {
        return format!("mcp__harness__{rest}");
    }
    if let Some(rest) = raw_name.strip_prefix("mode_").filter(|s| !s.is_empty()) {
        return format!("mcp__mode__{rest}");
    }
    for srv in known_servers {
        if let Some(rest) = raw_name.strip_prefix(srv.as_str()).and_then(|s| s.strip_prefix('_')).filter(|s| !s.is_empty()) {
            return format!("mcp__{srv}__{rest}");
        }
    }
    if let Some((srv, rest)) = raw_name.split_once("__").filter(|(s, t)| !s.is_empty() && !t.is_empty()) {
        return format!("mcp__{srv}__{rest}");
    }
    raw_name.to_string()
}

/// Turns ACP `session/update` notifications and `session/prompt` responses into log events.
#[derive(Default)]
pub struct Mapper {
    turn: u32,
    model: String,
    started: bool,
    pub interrupted: bool,
    seen_calls: HashSet<String>,
    completed_calls: HashSet<String>,
    last_used_tokens: Option<u64>,
    last_window_tokens: Option<u64>,
    error_probe: String,
    probe_released: bool,
    known_mcp_servers: Vec<String>,
}

impl Mapper {
    pub fn new(turn: u32, model: &str) -> Self {
        Mapper { turn, model: model.to_string(), ..Default::default() }
    }

    pub fn with_mcp_servers(mut self, servers: Vec<String>) -> Self {
        self.known_mcp_servers = servers;
        self
    }

    fn ensure_started(&mut self, out: &mut Vec<Mapped>) {
        if !self.started {
            self.started = true;
            out.push(Mapped::Event(Event::TurnStarted {
                turn: self.turn,
                provider: NAME.to_string(),
                model: self.model.clone(),
            }));
            if self.last_window_tokens.is_none() && !self.model.is_empty() {
                let tokens = model_context_window(&self.model);
                self.last_window_tokens = Some(tokens);
                out.push(Mapped::Event(Event::ContextWindow { tokens }));
            }
        }
    }

    fn flush_probe(&mut self, out: &mut Vec<Mapped>) {
        if !self.probe_released {
            self.probe_released = true;
            if !self.error_probe.is_empty() {
                self.ensure_started(out);
                let text = std::mem::take(&mut self.error_probe);
                out.push(Mapped::Event(Event::TextDelta { text }));
            }
        }
    }

    /// Maps one JSON-RPC line from `opencode acp` (`session/update` notification or `prompt_id` response).
    pub fn message(&mut self, msg: &Value, prompt_id: Option<u64>) -> Vec<Mapped> {
        let mut out = Vec::new();
        if msg["method"].as_str() == Some("session/update") {
            let update = &msg["params"]["update"];
            self.apply_update(update, &mut out);
            return out;
        }
        if let Some(pid) = prompt_id
            && msg["id"].as_u64() == Some(pid)
        {
            if !msg["error"].is_null() {
                let err_msg = msg["error"]["message"].as_str().unwrap_or("OpenCode reported an error").to_string();
                if self.interrupted {
                    self.flush_probe(&mut out);
                    self.finish_turn(&Value::Null, StopReason::EndTurn, &mut out);
                    out.push(Mapped::End(Ok(())));
                } else if harness_api::is_prompt_too_long(&err_msg) {
                    self.error_probe.clear();
                    self.probe_released = false;
                    self.started = false;
                    out.push(Mapped::End(Err(format!("{} {err_msg}", harness_api::PROMPT_TOO_LONG_PREFIX))));
                } else {
                    self.flush_probe(&mut out);
                    out.push(Mapped::Event(Event::Error { source: NAME.to_string(), message: err_msg.clone() }));
                    out.push(Mapped::End(Err(err_msg)));
                }
                return out;
            }
            if !self.probe_released && !self.error_probe.is_empty() && harness_api::is_prompt_too_long(&self.error_probe) {
                let detail = std::mem::take(&mut self.error_probe).trim().to_string();
                self.probe_released = false;
                self.started = false;
                out.push(Mapped::End(Err(format!("{} {detail}", harness_api::PROMPT_TOO_LONG_PREFIX))));
                return out;
            }
            self.flush_probe(&mut out);
            let result = &msg["result"];
            let stop = match result["stopReason"].as_str() {
                Some("max_tokens") => StopReason::MaxTokens,
                Some("end_turn" | "cancelled") | None => StopReason::EndTurn,
                Some(other) => StopReason::Other(other.to_string()),
            };
            self.finish_turn(&result["usage"], stop, &mut out);
            out.push(Mapped::End(Ok(())));
        }
        out
    }

    fn finish_turn(&mut self, u: &Value, stop: StopReason, out: &mut Vec<Mapped>) {
        self.ensure_started(out);
        let n = |k: &str| u[k].as_u64().unwrap_or(0);
        let output = n("outputTokens") + n("thoughtTokens");
        let cache_write = n("cachedWriteTokens");
        let (input, cache_read) = match self.last_used_tokens.take() {
            Some(used) if used > 0 => {
                let prompt = used.saturating_sub(output).saturating_sub(cache_write);
                let cr = n("cachedReadTokens").min(prompt);
                (prompt.saturating_sub(cr), cr)
            }
            _ => (n("inputTokens"), n("cachedReadTokens")),
        };
        let usage = Usage { input, output, cache_read, cache_write };
        out.push(Mapped::Event(Event::TurnFinished { turn: self.turn, stop, usage, cost_micro_usd: None }));
        self.started = false;
        self.probe_released = false;
        self.error_probe.clear();
        self.turn += 1;
    }

    fn apply_update(&mut self, update: &Value, out: &mut Vec<Mapped>) {
        let kind = update["sessionUpdate"].as_str().unwrap_or_default();
        match kind {
            "agent_thought_chunk" => {
                self.flush_probe(out);
                self.ensure_started(out);
                if let Some(text) = update["content"]["text"].as_str().filter(|t| !t.is_empty()) {
                    out.push(Mapped::Event(Event::ThinkingDelta { text: text.to_string() }));
                }
            }
            "agent_message_chunk" => {
                if let Some(text) = update["content"]["text"].as_str().filter(|t| !t.is_empty()) {
                    if !self.probe_released {
                        self.error_probe.push_str(text);
                        let trimmed = self.error_probe.trim_start();
                        let might_be_error = trimmed.is_empty()
                            || trimmed.starts_with("Error:")
                            || trimmed.starts_with("prompt is too long")
                            || "Error:".starts_with(trimmed)
                            || "prompt is too long".starts_with(trimmed);
                        if !might_be_error || self.error_probe.len() > 1024 {
                            self.flush_probe(out);
                        }
                    } else {
                        self.ensure_started(out);
                        out.push(Mapped::Event(Event::TextDelta { text: text.to_string() }));
                    }
                }
            }
            "usage_update" => {
                if let Some(size) = update["size"].as_u64().filter(|&s| s > 0)
                    && self.last_window_tokens != Some(size)
                {
                    self.last_window_tokens = Some(size);
                    out.push(Mapped::Event(Event::ContextWindow { tokens: size }));
                }
                if let Some(used) = update["used"].as_u64().filter(|&u| u > 0) {
                    self.last_used_tokens = Some(used);
                }
            }
            "tool_call" | "tool_call_update" => {
                self.flush_probe(out);
                self.ensure_started(out);
                let id = update["toolCallId"].as_str().unwrap_or_default().to_string();
                if id.is_empty() {
                    return;
                }
                let raw_name = update["name"]
                    .as_str()
                    .or_else(|| update["title"].as_str())
                    .or_else(|| update["kind"].as_str())
                    .unwrap_or_default();
                let raw_args = if !update["args"].is_null() {
                    &update["args"]
                } else if !update["rawInput"].is_null() {
                    &update["rawInput"]
                } else {
                    &Value::Null
                };
                let name = normalize_tool_name_with_servers(raw_name, &self.known_mcp_servers);
                let input = if raw_args.is_object() { raw_args.clone() } else { json!({}) };
                let status = update["status"].as_str().unwrap_or_default();

                if !raw_name.is_empty() && self.seen_calls.insert(id.clone()) {
                    let call = ToolCall { id: id.clone(), name, input };
                    out.push(Mapped::Event(Event::ModelToolCall { call: call.clone() }));
                    out.push(Mapped::Event(Event::ToolRequested { call, capabilities: vec![] }));
                }

                if matches!(status, "completed" | "failed" | "cancelled") && self.completed_calls.insert(id.clone()) {
                    let (mut output, mut is_error) = extract_tool_output(update, status);
                    if self.interrupted && (status == "cancelled" || is_error) {
                        output = harness_api::TOOL_STOPPED.to_string();
                        is_error = true;
                    }
                    out.push(Mapped::Event(Event::ToolResult { id, output, is_error }));
                }
            }
            _ => {}
        }
    }
}

fn extract_tool_output(update: &Value, status: &str) -> (String, bool) {
    let raw_out = &update["rawOutput"];
    let is_error = status == "failed"
        || raw_out["exit_code"].as_i64().is_some_and(|c| c != 0)
        || raw_out.get("error").is_some_and(|e| !e.is_null() && e.as_str() != Some(""));

    if let Some(err) = raw_out["error"].as_str().filter(|s| !s.is_empty()) {
        return (err.to_string(), true);
    }
    if let Some(out) = raw_out["output"].as_str().filter(|s| !s.is_empty()) {
        return (out.to_string(), is_error);
    }
    if let Some(out) = raw_out.as_str().filter(|s| !s.is_empty()) {
        return (out.to_string(), is_error);
    }
    if let Some(items) = update["content"].as_array() {
        let mut parts = Vec::new();
        for item in items {
            match item["type"].as_str().unwrap_or_default() {
                "content" => {
                    if let Some(t) = item["content"]["text"].as_str() {
                        parts.push(t.to_string());
                    }
                }
                "text" => {
                    if let Some(t) = item["text"].as_str() {
                        parts.push(t.to_string());
                    }
                }
                "diff" => {
                    if let Some(path) = item["path"].as_str() {
                        parts.push(format!("Updated {path}"));
                    }
                }
                _ => {}
            }
        }
        if !parts.is_empty() {
            return (parts.join("\n"), is_error);
        }
    }
    if is_error {
        ("tool execution failed".to_string(), true)
    } else {
        (String::new(), false)
    }
}

/// Runs `opencode acp` for a session.
pub struct OpenCode {
    binary: String,
    model: String,
    root: String,
    own_environment: bool,
    skip_permissions: bool,
    harness_plans: bool,
    is_slave: bool,
    environment: Option<Arc<BTreeMap<String, String>>>,
    mcp: Option<String>,
    discovered_mcp: Option<Vec<DiscoveredMcp>>,
    permission_gate: Option<PermissionGate>,
    told_state: std::cell::RefCell<HashMap<String, (bool, Option<String>)>>,
    live: std::cell::RefCell<Option<Live>>,
}

impl OpenCode {
    /// Settings: `binary` (default `"opencode"`), `environment` (`"isolated"` by default, or `"user"`),
    /// `permissions` (`"skip"` by default for user sessions; `"ask"` to prompt on tool calls; always
    /// `"ask"` on orchestra slaves), `harness_plans` (`true` when the harness holds plan mode).
    pub fn new(model: &str, root: &str, settings: &Value) -> Self {
        let is_slave = settings["slave"] == true;
        let skip_permissions = !is_slave
            && match settings.get("permissions") {
                Some(Value::String(s)) => !matches!(s.as_str(), "ask" | "prompt"),
                Some(Value::Bool(b)) => *b,
                _ => true,
            };
        OpenCode {
            binary: settings["binary"].as_str().unwrap_or("opencode").to_string(),
            model: model.to_string(),
            root: root.to_string(),
            own_environment: settings["environment"] == "user",
            skip_permissions,
            harness_plans: settings.get("harness_plans").and_then(Value::as_bool).unwrap_or(true),
            is_slave,
            environment: None,
            mcp: None,
            discovered_mcp: None,
            permission_gate: None,
            told_state: Default::default(),
            live: std::cell::RefCell::new(None),
        }
    }

    pub fn with_mcp(mut self, config: String) -> Self {
        self.mcp = Some(config);
        self
    }

    pub fn with_discovered_mcp(mut self, servers: Vec<DiscoveredMcp>) -> Self {
        self.discovered_mcp = Some(servers);
        self
    }

    pub fn with_environment(mut self, environment: Arc<BTreeMap<String, String>>) -> Self {
        self.environment = Some(environment);
        self
    }

    pub fn with_permission_gate(mut self, gate: Option<PermissionGate>) -> Self {
        self.permission_gate = gate;
        self
    }

    fn var(&self, name: &str) -> Option<String> {
        match &self.environment {
            Some(base) => base.get(name).cloned(),
            None => std::env::var(name).ok(),
        }
        .filter(|v| !v.is_empty())
    }

    fn program_plans(&self, request: &BackendRequest<'_>) -> bool {
        request.plan_mode && !self.harness_plans
    }

    /// Command-line flags for `opencode acp`.
    pub fn args(&self) -> Vec<String> {
        vec!["acp".to_string()]
    }

    /// Builds the ACP `mcpServers` array for `session/new`, `session/resume`, and `session/fork`.
    ///
    /// **Important (CON-236, `anomalyco/opencode` v2.5.1 `service.rs:341-354`):** OpenCode's
    /// `supported_mcp_servers` accepts stdio servers ONLY when `"type"` is omitted (`{ name, command,
    /// args, env }`) and rejects `"type": "stdio"`. Never emit `"type"` on stdio entries.
    pub fn acp_mcp_servers(&self) -> Vec<Value> {
        let mut list = Vec::new();
        let mut seen = HashSet::new();
        let mut push_map = |servers: &serde_json::Map<String, Value>, pass_harness_env: bool| {
            for (name, cfg) in servers {
                if !seen.insert(name.clone()) {
                    continue;
                }
                let Some(command) = cfg["command"].as_str() else { continue };
                let args: Vec<Value> = cfg["args"].as_array().cloned().unwrap_or_default();
                let mut env_map: BTreeMap<String, String> = cfg["env"]
                    .as_object()
                    .map(|m| m.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect())
                    .unwrap_or_default();
                if pass_harness_env {
                    for var in SERVER_VARS {
                        if let Some(val) = self.var(var) {
                            env_map.entry(var.to_string()).or_insert(val);
                        }
                    }
                }
                let env_arr: Vec<Value> = env_map.into_iter().map(|(k, v)| json!({"name": k, "value": v})).collect();
                list.push(json!({"name": name, "command": command, "args": args, "env": env_arr}));
            }
        };

        if let Some(harness_mcp) = self
            .mcp
            .as_deref()
            .and_then(|s| serde_json::from_str::<Value>(s).ok())
            .and_then(|v| v["mcpServers"].as_object().cloned())
        {
            push_map(&harness_mcp, true);
        }
        if self.own_environment
            && !self.is_slave
            && let Some(discovered) = &self.discovered_mcp
        {
            for srv in discovered {
                if srv.name == "harness" || srv.name == "mode" || !seen.insert(srv.name.clone()) {
                    continue;
                }
                let env_arr: Vec<Value> = srv.env.iter().map(|(k, v)| json!({"name": k, "value": v})).collect();
                list.push(json!({"name": srv.name, "command": srv.command, "args": srv.args, "env": env_arr}));
            }
        }
        list
    }

    fn compose_prompt(&self, session_id: &str, request: &BackendRequest<'_>, raw_prompt: &str) -> String {
        let state_key = (request.plan_mode, request.protocol.map(str::to_string));
        let prev = self.told_state.borrow().get(session_id).cloned();
        if prev.as_ref() == Some(&state_key) {
            return raw_prompt.to_string();
        }
        self.told_state.borrow_mut().insert(session_id.to_string(), state_key);

        let mode = if request.plan_mode {
            "on"
        } else {
            "off: what was said of plan mode before no longer holds"
        };
        let protocol = match request.protocol {
            Some(name) => format!(" The protocol {name} binds this conversation now."),
            None => String::new(),
        };
        match request.system.filter(|s| !s.is_empty()) {
            Some(system) if prev.is_none() && !request.plan_mode && request.protocol.is_none() => {
                format!("[from the harness] Instructions:\n{system}\n\n{raw_prompt}")
            }
            Some(system) => {
                format!("[from the harness] Plan mode is {mode}.{protocol} The harness's instructions as they stand now:\n{system}\n\n{raw_prompt}")
            }
            None if prev.is_some() || request.plan_mode || request.protocol.is_some() => {
                format!("[from the harness] Plan mode is {mode}.{protocol}\n\n{raw_prompt}")
            }
            None => raw_prompt.to_string(),
        }
    }

    fn spawn_live(&self, request: &BackendRequest<'_>) -> PluginResult<Live> {
        let mut command = harness_platform_native::scope::agent_command(&self.binary, "opencode");
        command.args(self.args()).current_dir(&self.root).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        if let Some(base) = &self.environment {
            command.env_clear();
            command.envs(base.iter());
            harness_platform_native::scope::keep_bus(&mut command, base);
        }
        // Per-profile XDG isolation when MULTITOOL_OPENCODE_DIR is set (CON-145, CON-236).
        // When unset, `opencode` uses the user's own XDG config/auth untouched (CON-57).
        if let Some(opencode_dir) = self.var(OPENCODE_DIR_VAR).filter(|p| Path::new(p).is_absolute()) {
            let base_dir = Path::new(&opencode_dir);
            for (var, sub) in [
                ("XDG_CONFIG_HOME", "config"),
                ("XDG_DATA_HOME", "data"),
                ("XDG_STATE_HOME", "state"),
                ("XDG_CACHE_HOME", "cache"),
            ] {
                let sub_path = base_dir.join(sub);
                let _ = std::fs::create_dir_all(&sub_path);
                command.env(var, sub_path);
            }
        }

        let mut child = command.spawn().map_err(|e| {
            let why = if e.kind() == std::io::ErrorKind::NotFound {
                format!("it is not installed or not on the PATH (install: {INSTALL_HINT})")
            } else {
                e.to_string()
            };
            PluginError::new(format!("could not start {}: {why}", self.binary))
        })?;
        harness_platform_native::children::register(child.id());
        let stdin = child.stdin.take().expect("piped above");
        let stdout = child.stdout.take().expect("piped above");
        let (tx, lines) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        let mut stderr = child.stderr.take().expect("piped above");
        let errors = std::thread::spawn(move || {
            let mut text = String::new();
            let _ = stderr.read_to_string(&mut text);
            text
        });

        let mut live = Live {
            child,
            stdin,
            lines,
            errors: Some(errors),
            next_rpc_id: 1,
            session: None,
            model: String::new(),
            program_plan: false,
            protocol: request.protocol.map(str::to_string),
            buffered: VecDeque::new(),
        };

        // 1. ACP initialize handshake
        live.rpc_call(
            "initialize",
            json!({
                "protocolVersion": 1,
                "clientCapabilities": {"fs": {"readTextFile": false, "writeTextFile": false}, "terminal": false},
                "clientInfo": {"name": "harness-multitool", "version": env!("CARGO_PKG_VERSION")},
            }),
            request.stopped,
        )?;

        // 2. Open, resume, or fork the session
        let mcp_servers = self.acp_mcp_servers();
        let mut params = json!({
            "cwd": self.root,
            "mcpServers": mcp_servers,
        });

        let (method, is_existing) = match (request.session, request.fork) {
            (Some(sid), true) => {
                params["sessionId"] = json!(sid);
                ("session/fork", true)
            }
            (Some(sid), false) => {
                params["sessionId"] = json!(sid);
                ("session/resume", true)
            }
            (None, _) => ("session/new", false),
        };

        let resp = match live.rpc_call(method, params.clone(), request.stopped) {
            Ok(r) => r,
            Err(_) if is_existing => {
                if request.fork {
                    let mut fresh = params;
                    if let Some(obj) = fresh.as_object_mut() {
                        obj.remove("sessionId");
                    }
                    live.rpc_call("session/new", fresh, request.stopped)?
                } else {
                    return Err(PluginError::new(format!(
                        "OpenCode could not resume conversation {}",
                        request.session.unwrap_or_default()
                    )));
                }
            }
            Err(e) => return Err(e),
        };

        let sid = resp["sessionId"]
            .as_str()
            .or(request.session)
            .ok_or_else(|| PluginError::new("opencode acp returned no sessionId"))?
            .to_string();
        live.session = Some(sid.clone());

        // 3. Select model via ACP `session/set_config_option` (`configId: "model"`)
        if !self.model.is_empty() {
            let _ = live.rpc_call(
                "session/set_config_option",
                json!({"sessionId": sid, "configId": "model", "value": self.model}),
                request.stopped,
            );
            live.model = self.model.clone();
        }
        let want_plan = self.program_plans(request);
        if want_plan {
            let _ = live.rpc_call("session/set_mode", json!({"sessionId": sid, "modeId": "plan"}), request.stopped);
        }
        live.program_plan = want_plan;
        Ok(live)
    }

    fn handle_permission_request(&self, msg: &Value, plan_mode: bool, stopped: &dyn Fn() -> bool) -> Value {
        let req_id = msg["id"].clone();
        let params = &msg["params"];
        let tc = &params["toolCall"];
        let raw_name = tc["name"]
            .as_str()
            .or_else(|| tc["title"].as_str())
            .or_else(|| tc["kind"].as_str())
            .unwrap_or_default();
        let raw_args = if !tc["args"].is_null() {
            &tc["args"]
        } else if !tc["rawInput"].is_null() {
            &tc["rawInput"]
        } else {
            &Value::Null
        };
        let options = params["options"].as_array().cloned().unwrap_or_default();

        let allow_id = pick_option(&options, true);
        let deny_id = pick_option(&options, false);
        let select = |opt: Option<String>| match opt {
            Some(option_id) => json!({"jsonrpc": "2.0", "id": req_id, "result": {"outcome": {"outcome": "selected", "optionId": option_id}}}),
            None => json!({"jsonrpc": "2.0", "id": req_id, "result": {"outcome": {"outcome": "cancelled"}}}),
        };

        let norm_name = normalize_tool_name(raw_name);
        if self.is_slave && norm_name == "mcp__harness__telegram_send" {
            return select(deny_id);
        }
        let lower_name = raw_name.to_ascii_lowercase();
        let read_only = matches!(
            lower_name.as_str(),
            "read" | "glob" | "grep" | "list" | "ls" | "webfetch" | "websearch" | "todoread" | "todowrite"
        );
        let harness_mcp = norm_name.starts_with("mcp__harness__") || norm_name.starts_with("mcp__mode__");
        if plan_mode && self.harness_plans && !read_only && !harness_mcp {
            return select(deny_id);
        }
        if harness_mcp || self.skip_permissions {
            return select(allow_id);
        }

        if let Some(gate) = &self.permission_gate {
            let norm_args = if raw_args.is_object() { raw_args.clone() } else { json!({}) };
            match gate(&norm_name, &norm_args, stopped) {
                Ok(()) => select(allow_id),
                Err(_) if stopped() => json!({"jsonrpc": "2.0", "id": req_id, "result": {"outcome": {"outcome": "cancelled"}}}),
                Err(_) => select(deny_id),
            }
        } else if read_only {
            select(allow_id)
        } else {
            select(deny_id)
        }
    }

    fn run_blocking(&self, request: &BackendRequest<'_>, sink: &mut dyn FnMut(Event) -> bool) -> PluginResult<BackendEnd> {
        if (request.stopped)() {
            return Ok(BackendEnd::Stopped);
        }

        let mut slot = self.live.borrow_mut();
        let reusable = slot.as_mut().is_some_and(|live| {
            matches!(live.child.try_wait(), Ok(None))
                && !request.fork
                && live.protocol.as_deref() == request.protocol
                && (request.session.is_none() || live.session.as_deref() == request.session)
        });

        if !reusable {
            let replaced = slot.is_some();
            *slot = Some(self.spawn_live(request)?);
            if replaced {
                let _ = sink(Event::BackgroundTasks { tasks: Vec::new() });
            }
        } else if let Some(live) = slot.as_mut() {
            let sid = live.session.clone().unwrap_or_default();
            if !self.model.is_empty() && live.model != self.model {
                let _ = live.rpc_call(
                    "session/set_config_option",
                    json!({"sessionId": sid, "configId": "model", "value": self.model}),
                    request.stopped,
                );
                live.model = self.model.clone();
            }
            let want_plan = self.program_plans(request);
            if live.program_plan != want_plan {
                let mode_id = if want_plan { "plan" } else { "build" };
                let _ = live.rpc_call("session/set_mode", json!({"sessionId": sid, "modeId": mode_id}), request.stopped);
                live.program_plan = want_plan;
            }
        }

        let live = slot.as_mut().expect("live set above");
        let session_id = live.session.clone().expect("session id set at spawn");
        if request.session != Some(session_id.as_str()) && !sink(Event::BackendSession { id: session_id.clone() }) {
            *slot = None;
            return Ok(BackendEnd::Stopped);
        }

        let mut mapper = Mapper::new(request.turn, &self.model)
            .with_mcp_servers(self.discovered_mcp.iter().flatten().map(|s| s.name.clone()).collect());
        let mut unechoed: VecDeque<String> = VecDeque::new();
        if !request.woken {
            unechoed.push_back(request.prompt.to_string());
        }

        while let Some(raw_prompt) = unechoed.pop_front() {
            let prompt_text = self.compose_prompt(&session_id, request, &raw_prompt);
            let prompt_rpc_id = live
                .send_rpc(
                    "session/prompt",
                    json!({
                        "sessionId": session_id,
                        "prompt": [{"type": "text", "text": prompt_text}],
                    }),
                )
                .map_err(|e| PluginError::new(format!("sending prompt to {}: {e}", self.binary)))?;

            let mut cancel_deadline: Option<Instant> = None;
            loop {
                if (request.stopped)() && cancel_deadline.is_none() {
                    let _ = live.send_notification("session/cancel", json!({"sessionId": session_id}));
                    mapper.interrupted = true;
                    cancel_deadline = Some(Instant::now() + INTERRUPT_WAIT);
                }
                if cancel_deadline.is_some_and(|by| Instant::now() >= by) {
                    *slot = None;
                    return Ok(stopped_end(&unechoed));
                }

                let next_line = match live.buffered.pop_front() {
                    Some(line) => Ok(line),
                    None => live.lines.recv_timeout(Duration::from_millis(50)),
                };
                match next_line {
                    Ok(line) => {
                        let Ok(msg) = serde_json::from_str::<Value>(&line) else { continue };
                        // Server -> client request (e.g. `session/request_permission`)
                        if msg.get("method").and_then(Value::as_str).is_some() && !msg["id"].is_null() {
                            if msg["method"] == "session/request_permission" {
                                let reply = self.handle_permission_request(&msg, request.plan_mode, request.stopped);
                                let _ = live.write_json(&reply);
                            } else {
                                let reply = json!({"jsonrpc": "2.0", "id": msg["id"], "error": {"code": -32601, "message": "method not supported"}});
                                let _ = live.write_json(&reply);
                            }
                            continue;
                        }

                        let mut turn_done = None;
                        for mapped in mapper.message(&msg, Some(prompt_rpc_id)) {
                            match mapped {
                                Mapped::Event(ev) => {
                                    if !sink(ev) {
                                        let _ = live.send_notification("session/cancel", json!({"sessionId": session_id}));
                                        *slot = None;
                                        return Ok(stopped_end(&unechoed));
                                    }
                                }
                                Mapped::End(res) => turn_done = Some(res),
                            }
                        }
                        if let Some(res) = turn_done {
                            if mapper.interrupted {
                                return Ok(stopped_end(&unechoed));
                            }
                            if let Err(err) = res {
                                if harness_api::is_prompt_too_long(&err) {
                                    *slot = None;
                                }
                                return Err(PluginError::new(err));
                            }
                            break;
                        }
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => {
                        let mut dead = slot.take().expect("set above");
                        let status = dead.child.wait().ok();
                        let stderr = dead.errors();
                        if mapper.interrupted {
                            return Ok(stopped_end(&unechoed));
                        }
                        let detail = last_error(&stderr).unwrap_or_else(|| {
                            stderr
                                .chars()
                                .rev()
                                .take(300)
                                .collect::<Vec<_>>()
                                .into_iter()
                                .rev()
                                .collect::<String>()
                                .trim()
                                .to_string()
                        });
                        return Err(PluginError::new(format!(
                            "{} ended unexpectedly ({}){}",
                            self.binary,
                            status.map_or_else(|| "no status".to_string(), |s| s.to_string()),
                            if detail.is_empty() { String::new() } else { format!(": {detail}") }
                        )));
                    }
                }
            }
            while let Some(queued) = (request.next_message)() {
                unechoed.push_back(queued);
            }
        }
        Ok(BackendEnd::Done)
    }
}

fn stopped_end(unechoed: &VecDeque<String>) -> BackendEnd {
    if unechoed.is_empty() {
        BackendEnd::Stopped
    } else {
        BackendEnd::StoppedBeforeMessages(unechoed.iter().cloned().collect())
    }
}

fn pick_option(options: &[Value], want_allow: bool) -> Option<String> {
    let needle = if want_allow { "allow" } else { "reject" };
    let fallback_needle = if want_allow { "once" } else { "deny" };
    options
        .iter()
        .find(|o| {
            let kind = o["kind"].as_str().unwrap_or_default().to_ascii_lowercase();
            let oid = o["optionId"].as_str().or_else(|| o["id"].as_str()).unwrap_or_default().to_ascii_lowercase();
            kind.contains(needle) || oid.contains(needle) || oid.contains(fallback_needle)
        })
        .or_else(|| if want_allow { options.first() } else { options.last() })
        .and_then(|o| o["optionId"].as_str().or_else(|| o["id"].as_str()).map(str::to_string))
}

fn last_error(stderr: &str) -> Option<String> {
    stderr
        .lines()
        .rev()
        .find(|l| l.starts_with("Error") || l.contains(" ERROR ") || l.contains("error:"))
        .map(|l| l.trim().to_string())
}

struct Live {
    child: Child,
    stdin: ChildStdin,
    lines: Receiver<String>,
    errors: Option<std::thread::JoinHandle<String>>,
    next_rpc_id: u64,
    session: Option<String>,
    model: String,
    program_plan: bool,
    protocol: Option<String>,
    buffered: VecDeque<String>,
}

impl Live {
    fn write_json(&mut self, value: &Value) -> std::io::Result<()> {
        writeln!(self.stdin, "{value}")?;
        self.stdin.flush()
    }

    fn send_notification(&mut self, method: &str, params: Value) -> std::io::Result<()> {
        self.write_json(&json!({"jsonrpc": "2.0", "method": method, "params": params}))
    }

    fn send_rpc(&mut self, method: &str, params: Value) -> std::io::Result<u64> {
        let id = self.next_rpc_id;
        self.next_rpc_id += 1;
        self.write_json(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))?;
        Ok(id)
    }

    fn rpc_call(&mut self, method: &str, params: Value, stopped: &dyn Fn() -> bool) -> PluginResult<Value> {
        let id = self.send_rpc(method, params).map_err(|e| PluginError::new(format!("opencode acp {method}: {e}")))?;
        let deadline = Instant::now() + Duration::from_secs(30);
        while Instant::now() < deadline {
            if stopped() {
                return Err(PluginError::new("stopped"));
            }
            match self.lines.recv_timeout(Duration::from_millis(50)) {
                Ok(line) => {
                    let Ok(msg) = serde_json::from_str::<Value>(&line) else { continue };
                    if msg["id"].as_u64() == Some(id) {
                        if !msg["error"].is_null() {
                            let err = msg["error"]["message"].as_str().unwrap_or("ACP error");
                            return Err(PluginError::new(format!("opencode acp {method}: {err}")));
                        }
                        return Ok(msg["result"].clone());
                    }
                    if msg.get("method").is_some() && !msg["id"].is_null() {
                        self.buffered.push_back(line);
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(PluginError::new(format!("opencode acp disconnected during {method}")));
                }
            }
        }
        Err(PluginError::new(format!("opencode acp timed out waiting for {method}")))
    }

    fn errors(&mut self) -> String {
        self.errors.take().and_then(|h| h.join().ok()).unwrap_or_default()
    }
}

impl Drop for OpenCode {
    fn drop(&mut self) {
        *self.live.borrow_mut() = None;
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        if let Some(sid) = self.session.take() {
            let _ = self.send_rpc("session/close", json!({"sessionId": sid}));
        }
        harness_platform_native::children::forget(self.child.id());
        #[cfg(unix)]
        {
            let asked = Command::new("kill")
                .args(["-TERM", &self.child.id().to_string()])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            if asked.is_ok_and(|s| s.success()) {
                let end = Instant::now() + ENDING;
                while Instant::now() < end {
                    if !matches!(self.child.try_wait(), Ok(None)) {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl AgentBackend for OpenCode {
    fn name(&self) -> &str {
        NAME
    }

    fn reset(&self) {
        *self.live.borrow_mut() = None;
    }

    fn own_process(&self) -> Option<u32> {
        self.live.borrow().as_ref().map(|l| l.child.id())
    }

    fn run<'a>(&'a self, request: BackendRequest<'a>, sink: &'a mut dyn FnMut(Event) -> bool) -> BoxFuture<'a, PluginResult<BackendEnd>> {
        Box::pin(async move { self.run_blocking(&request, sink) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_models_output_handles_free_and_paid_models() {
        let raw = "opencode/big-pickle\nopencode/mimo-v2.6-flash-free\nanthropic/claude-sonnet-4-6\n\x1b[32mopencode/deepseek-v4.1-flash-free\x1b[0m\ninvalid-line\n";
        let got = parse_models_output(raw);
        assert_eq!(
            got,
            vec![
                ("opencode/big-pickle".to_string(), "Big Pickle (Free)".to_string()),
                ("opencode/mimo-v2.6-flash-free".to_string(), "MiMo v2.6 Flash (Free)".to_string()),
                ("anthropic/claude-sonnet-4-6".to_string(), "anthropic/claude-sonnet-4-6".to_string()),
                ("opencode/deepseek-v4.1-flash-free".to_string(), "DeepSeek v4.1 Flash (Free)".to_string()),
            ]
        );
    }

    #[test]
    fn mcp_servers_omit_type_field_for_stdio_and_respect_isolation() {
        let env: Arc<BTreeMap<String, String>> = Arc::new(
            [
                ("XDG_DATA_HOME".to_string(), "/real/data".to_string()),
                (OPENCODE_DIR_VAR.to_string(), "/profiles/p1/opencode".to_string()),
            ]
            .into_iter()
            .collect(),
        );
        let harness_mcp = json!({
            "mcpServers": {
                "harness": {"command": "/bin/mt", "args": ["mcp"]},
                "mode": {"command": "/bin/mt", "args": ["mcp", "--namespace", "mode"]}
            }
        })
        .to_string();
        let discovered = vec![DiscoveredMcp {
            name: "custom".into(),
            command: "npx".into(),
            args: vec!["my-mcp".into()],
            env: [("TOKEN".into(), "1".into())].into_iter().collect(),
        }];

        // Isolated excludes discovered user servers; omits "type" on every stdio server.
        let iso = OpenCode::new(DEFAULT_MODEL, "/r", &json!({}))
            .with_environment(env.clone())
            .with_mcp(harness_mcp.clone())
            .with_discovered_mcp(discovered.clone());
        let iso_servers = iso.acp_mcp_servers();
        assert_eq!(iso_servers.len(), 2);
        for srv in &iso_servers {
            assert!(srv.get("type").is_none(), "stdio MCP server must NOT set type field for opencode acp: {srv}");
        }

        // User mode includes discovered servers; slaves still exclude them.
        let user = OpenCode::new(DEFAULT_MODEL, "/r", &json!({"environment": "user"}))
            .with_environment(env.clone())
            .with_mcp(harness_mcp.clone())
            .with_discovered_mcp(discovered.clone());
        let user_servers = user.acp_mcp_servers();
        assert_eq!(user_servers.len(), 3);
        for srv in &user_servers {
            assert!(srv.get("type").is_none(), "stdio MCP server must NOT set type field: {srv}");
        }

        let slave = OpenCode::new(DEFAULT_MODEL, "/r", &json!({"environment": "user", "slave": true}))
            .with_environment(env)
            .with_mcp(harness_mcp)
            .with_discovered_mcp(discovered);
        assert_eq!(slave.acp_mcp_servers().len(), 2);
    }

    #[test]
    fn acp_stream_maps_thoughts_tools_text_and_usage() {
        assert_eq!(normalize_tool_name_with_servers("rea_list_architectures", &["rea".to_string()]), "mcp__rea__list_architectures");
        assert_eq!(normalize_tool_name_with_servers("rea__list_architectures", &[]), "mcp__rea__list_architectures");
        let mut m = Mapper::new(1, DEFAULT_MODEL);
        let messages = [
            json!({"jsonrpc": "2.0", "method": "session/update", "params": {"update": {"sessionUpdate": "usage_update", "used": 0, "size": 200_000}}}),
            json!({"jsonrpc": "2.0", "method": "session/update", "params": {"update": {"sessionUpdate": "agent_thought_chunk", "content": {"type": "text", "text": "Thinking..."}}}}),
            json!({"jsonrpc": "2.0", "method": "session/update", "params": {"update": {"sessionUpdate": "tool_call", "toolCallId": "c1", "name": "harness_journal_add", "rawInput": {"body": "found"}, "status": "in_progress"}}}),
            json!({"jsonrpc": "2.0", "method": "session/update", "params": {"update": {"sessionUpdate": "tool_call_update", "toolCallId": "c1", "name": "harness_journal_add", "status": "completed", "content": [{"type": "content", "content": {"type": "text", "text": "{\"id\":1}"}}]}}}),
            json!({"jsonrpc": "2.0", "method": "session/update", "params": {"update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "Done."}}}}),
            json!({"jsonrpc": "2.0", "id": 5, "result": {"stopReason": "end_turn", "usage": {"inputTokens": 1200, "cachedReadTokens": 200, "cachedWriteTokens": 0, "outputTokens": 150, "thoughtTokens": 50}}}),
        ];
        let got: Vec<Mapped> = messages.iter().flat_map(|msg| m.message(msg, Some(5))).collect();
        let expected_call = ToolCall { id: "c1".into(), name: "mcp__harness__journal_add".into(), input: json!({"body": "found"}) };
        assert_eq!(
            got,
            vec![
                Mapped::Event(Event::ContextWindow { tokens: 200_000 }),
                Mapped::Event(Event::TurnStarted { turn: 1, provider: NAME.into(), model: DEFAULT_MODEL.into() }),
                Mapped::Event(Event::ThinkingDelta { text: "Thinking...".into() }),
                Mapped::Event(Event::ModelToolCall { call: expected_call.clone() }),
                Mapped::Event(Event::ToolRequested { call: expected_call, capabilities: vec![] }),
                Mapped::Event(Event::ToolResult { id: "c1".into(), output: "{\"id\":1}".into(), is_error: false }),
                Mapped::Event(Event::TextDelta { text: "Done.".into() }),
                Mapped::Event(Event::TurnFinished {
                    turn: 1,
                    stop: StopReason::EndTurn,
                    usage: Usage { input: 1200, output: 200, cache_read: 200, cache_write: 0 },
                    cost_micro_usd: None,
                }),
                Mapped::End(Ok(())),
            ]
        );
    }

    #[cfg(unix)]
    #[test]
    fn fake_opencode_acp_round_trip_mcp_model_permissions_and_cancel() {
        use std::os::unix::fs::PermissionsExt;
        use std::sync::atomic::{AtomicBool, Ordering};

        let dir = tempfile::tempdir().unwrap();
        let fake = dir.path().join("opencode");
        let isolated_xdg = dir.path().join("profile-opencode");
        let script = r#"#!/usr/bin/env python3
import json, os, sys

if len(sys.argv) > 1 and sys.argv[1] == "models":
    print("opencode/big-pickle")
    print("opencode/mimo-v2.6-flash-free")
    sys.exit(0)

assert len(sys.argv) > 1 and sys.argv[1] == "acp", f"expected acp arg, got {sys.argv}"
# Verify XDG isolation when MULTITOOL_OPENCODE_DIR was set
expected_dir = os.environ.get("MULTITOOL_OPENCODE_DIR")
if expected_dir:
    assert os.environ.get("XDG_CONFIG_HOME") == os.path.join(expected_dir, "config")
    assert os.environ.get("XDG_DATA_HOME") == os.path.join(expected_dir, "data")

def send(o):
    sys.stdout.write(json.dumps(o) + "\n")
    sys.stdout.flush()

sid = "oc-sess-7"
selected_model = None
for line in sys.stdin:
    m = json.loads(line)
    mid = m.get("id")
    method = m.get("method")
    if method == "initialize":
        send({"jsonrpc": "2.0", "id": mid, "result": {"protocolVersion": 1, "agentCapabilities": {}}})
    elif method in ("session/new", "session/resume", "session/fork"):
        servers = m["params"].get("mcpServers", [])
        assert len(servers) == 2, f"expected harness and mode MCP servers, got {servers}"
        for srv in servers:
            assert "type" not in srv, f"opencode rejects type on stdio MCP server: {srv}"
        sid = m["params"].get("sessionId") or sid
        send({"jsonrpc": "2.0", "id": mid, "result": {"sessionId": sid, "configOptions": [{"id": "model", "currentValue": "opencode/big-pickle"}]}})
    elif method == "session/set_config_option":
        assert m["params"]["configId"] == "model"
        selected_model = m["params"]["value"]
        send({"jsonrpc": "2.0", "id": mid, "result": {}})
    elif method in ("session/set_mode", "session/close"):
        send({"jsonrpc": "2.0", "id": mid, "result": {}})
    elif method == "session/prompt":
        txt = m["params"]["prompt"][0]["text"]
        if "SLOW" in txt:
            for cline in sys.stdin:
                cm = json.loads(cline)
                if cm.get("method") == "session/cancel":
                    send({"jsonrpc": "2.0", "id": mid, "result": {"stopReason": "cancelled", "usage": {}}})
                    break
            continue
        if "DENY" in txt:
            send({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": sid, "update": {"sessionUpdate": "tool_call", "toolCallId": "tc-deny", "name": "bash", "rawInput": {"command": "rm -rf /"}, "status": "pending"}}})
            send({"jsonrpc": "2.0", "id": "perm-deny", "method": "session/request_permission", "params": {"sessionId": sid, "toolCall": {"toolCallId": "tc-deny", "name": "bash", "rawInput": {"command": "rm -rf /"}}, "options": [{"optionId": "once", "kind": "allow_once"}, {"optionId": "reject", "kind": "reject_once"}]}})
            perm_reply = json.loads(sys.stdin.readline())
            chosen = perm_reply["result"]["outcome"].get("optionId")
            assert chosen == "reject", f"expected reject, got {chosen}"
            send({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": sid, "update": {"sessionUpdate": "tool_call_update", "toolCallId": "tc-deny", "name": "bash", "status": "failed", "rawOutput": {"error": "rejected"}}}})
            send({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": sid, "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "denied ok"}}}})
            send({"jsonrpc": "2.0", "id": mid, "result": {"stopReason": "end_turn", "usage": {"inputTokens": 5, "outputTokens": 2}}})
            continue
        send({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": sid, "update": {"sessionUpdate": "agent_thought_chunk", "content": {"type": "text", "text": "reasoning"}}}})
        send({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": sid, "update": {"sessionUpdate": "tool_call", "toolCallId": "tc1", "name": "bash", "rawInput": {"command": "echo hi"}, "status": "pending"}}})
        send({"jsonrpc": "2.0", "id": "perm-1", "method": "session/request_permission", "params": {"sessionId": sid, "toolCall": {"toolCallId": "tc1", "name": "bash", "rawInput": {"command": "echo hi"}}, "options": [{"optionId": "once", "kind": "allow_once"}, {"optionId": "reject", "kind": "reject_once"}]}})
        perm_reply = json.loads(sys.stdin.readline())
        chosen = perm_reply["result"]["outcome"].get("optionId")
        assert chosen == "once", f"expected once, got {chosen}"
        send({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": sid, "update": {"sessionUpdate": "tool_call_update", "toolCallId": "tc1", "name": "bash", "status": "completed", "rawOutput": {"output": "hi\n", "exit_code": 0}}}})
        send({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": sid, "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": f"model={selected_model} heard={txt}"}}}})
        send({"jsonrpc": "2.0", "id": mid, "result": {"stopReason": "end_turn", "usage": {"inputTokens": 12, "outputTokens": 6}}})
"#;
        std::fs::write(&fake, script).unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();

        // Check `list_models` against fake binary
        let listed = list_models(&fake.to_string_lossy(), None);
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].0, "opencode/big-pickle");

        let asked = Arc::new(AtomicBool::new(false));
        let asked_clone = asked.clone();
        let gate: PermissionGate = Arc::new(move |tool, input, _| {
            asked_clone.store(true, Ordering::SeqCst);
            if tool == "bash" && input["command"].as_str().is_some_and(|c| c.contains("rm -rf")) {
                Err("denied by user".into())
            } else {
                Ok(())
            }
        });

        let harness_mcp = json!({
            "mcpServers": {
                "harness": {"command": "/bin/mt", "args": ["mcp"]},
                "mode": {"command": "/bin/mt", "args": ["mcp", "--namespace", "mode"]}
            }
        })
        .to_string();
        let mut env_map = BTreeMap::new();
        for (k, v) in std::env::vars() {
            env_map.insert(k, v);
        }
        env_map.insert(OPENCODE_DIR_VAR.to_string(), isolated_xdg.to_string_lossy().into_owned());

        let oc = OpenCode::new(
            "opencode/mimo-v2.6-flash-free",
            &dir.path().to_string_lossy(),
            &json!({"binary": fake.to_string_lossy(), "permissions": "ask"}),
        )
        .with_environment(Arc::new(env_map))
        .with_mcp(harness_mcp)
        .with_permission_gate(Some(gate));

        let (never, none) = (|| false, || None);
        let mut events = Vec::new();
        let req = BackendRequest {
            prompt: "hello",
            session: None,
            system: Some("sys-inst"),
            plan_mode: false,
            protocol: None,
            fork: false,
            cost_total_micro_usd: 0,
            turn: 1,
            stopped: &never,
            next_message: &none,
            woken: false,
        };
        let end = pollster::block_on(oc.run(req, &mut |e| {
            events.push(e);
            true
        }))
        .unwrap();
        assert_eq!(end, BackendEnd::Done);
        assert!(asked.load(Ordering::SeqCst), "permission gate was consulted");
        assert!(events.contains(&Event::BackendSession { id: "oc-sess-7".into() }));
        assert!(events.iter().any(|e| matches!(e, Event::ThinkingDelta { text } if text == "reasoning")));
        assert!(
            events.iter().any(|e| matches!(e, Event::TextDelta { text } if text.contains("model=opencode/mimo-v2.6-flash-free") && text.contains("sys-inst") && text.contains("hello"))),
            "expected model selection + system instructions + prompt: {events:?}"
        );
        assert!(oc.own_process().is_some(), "live process kept across turns");

        // Second turn: permission reject path
        let mut events2 = Vec::new();
        let req2 = BackendRequest {
            prompt: "DENY",
            session: Some("oc-sess-7"),
            system: Some("sys-inst"),
            plan_mode: false,
            protocol: None,
            fork: false,
            cost_total_micro_usd: 0,
            turn: 2,
            stopped: &never,
            next_message: &none,
            woken: false,
        };
        let end2 = pollster::block_on(oc.run(req2, &mut |e| {
            events2.push(e);
            true
        }))
        .unwrap();
        assert_eq!(end2, BackendEnd::Done);
        assert!(events2.iter().any(|e| matches!(e, Event::ToolResult { id, is_error: true, .. } if id == "tc-deny")));

        // Third turn: cancel mid-flight via session/cancel
        let stop_at = Instant::now() + Duration::from_millis(200);
        let stop_fn = move || Instant::now() >= stop_at;
        let req3 = BackendRequest {
            prompt: "SLOW",
            session: Some("oc-sess-7"),
            system: Some("sys-inst"),
            plan_mode: false,
            protocol: None,
            fork: false,
            cost_total_micro_usd: 0,
            turn: 3,
            stopped: &stop_fn,
            next_message: &none,
            woken: false,
        };
        let began = Instant::now();
        let end3 = pollster::block_on(oc.run(req3, &mut |_| true)).unwrap();
        assert_eq!(end3, BackendEnd::Stopped);
        assert!(began.elapsed() < Duration::from_secs(3));
    }
}
