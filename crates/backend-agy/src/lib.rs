//! Google Antigravity CLI (`agy`) as a delegate agent over ACP (`agy acp --stdio`, IF-17, ADR 0033):
//! the harness runs the unmodified `agy` binary and logs what it does. It never reads, stores or
//! intermediates Google OAuth credentials: `agy` authenticates through its own `agy login` keyring.
//!
//! One live `agy acp` process is kept across turns of a session (`Live`), passing per-session MCP
//! servers (`harness` and `mode`), system prompt additions (`_meta.antigravity.systemPrompt.append`),
//! interactive permission prompts (`session/request_permission`), and clean turn cancellation
//! (`session/cancel`).

pub mod conversations;
pub mod proto;

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use harness_api::event::{BackgroundTask, Event};
use harness_api::*;
use serde_json::{Value, json};

pub const NAME: &str = "agy";

/// Built-in Antigravity model IDs surfaced by `mode__agent_models` and `model_list` when
/// `config.toml` has no explicit `models` array for the `agy` provider (CON-229).
pub const DEFAULT_MODELS: &[&str] = &[
    "gemini-4-neon-high",
    "gemini-4-neon-xhigh",
    "gemini-4-neon-medium",
    "gemini-4-neon-low",
    "gemini-4-carbon-medium",
    "gemini-4-carbon-high",
    "gemini-4-carbon-low",
    "gemini-4-hydrogen-high",
    "gemini-4-hydrogen-xhigh",
    "gemini-4-hydrogen-medium",
    "gemini-4-hydrogen-low",
    "gemini-pro-orchestrator-neon",
    "gemini-pro-orchestrator",
    "gemini-pro-orchestrator-argon",
    "claude-opus-5-5-low",
    "claude-opus-5-5-medium",
    "claude-opus-5-5-high",
    "claude-sonnet-5-5-low",
    "claude-sonnet-5-5-medium",
    "claude-sonnet-5-5-high",
];

/// Optional environment variable pointing at a profile's isolated Gemini directory (must be absolute).
pub const GEMINI_DIR_VAR: &str = "MULTITOOL_AGY_GEMINI_DIR";

/// Variables passed down to the harness's stdio MCP servers so they locate the right daemon and profile setup.
const SERVER_VARS: [&str; 7] = [
    "XDG_DATA_HOME",
    "XDG_CONFIG_HOME",
    "MULTITOOL_HOME",
    "MULTITOOL_USERS_CLAUDE_JSON",
    "CLAUDE_CONFIG_DIR",
    "CODEX_HOME",
    GEMINI_DIR_VAR,
];

/// One MCP server (stdio or HTTP/SSE) discovered by `harness-tools-mcp` (Claude Code, Codex,
/// Antigravity, or the harness's own `[session.mcp_servers]`, filtered by `Settings > Tools`
/// `mcp_off`, CON-201, CON-229).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredMcp {
    pub name: String,
    pub command: String,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub url: Option<String>,
    pub headers: BTreeMap<String, String>,
}

/// Environment variables from an outer Antigravity session that must never leak into a child delegate.
const OUTER_AGY_VARS: [&str; 4] = [
    "ANTIGRAVITY_CONVERSATION_ID",
    "ANTIGRAVITY_LS_ADDRESS",
    "ANTIGRAVITY_CSRF_TOKEN",
    "ANTIGRAVITY_PROJECT_ID",
];

/// Callback asking the daemon (user tab card / Telegram, or orchestrator master for a slave) whether
/// `(tool_name, input)` may execute. Periodically checks `stopped()` while waiting.
pub type PermissionGate = Arc<dyn Fn(&str, &Value, &dyn Fn() -> bool) -> Result<(), String> + Send + Sync>;

const INTERRUPT_WAIT: Duration = Duration::from_secs(2);
#[cfg(unix)]
const ENDING: Duration = Duration::from_secs(3);

/// Internal error prefix used by `Mapper` to signal a transient upstream Antigravity API error
/// (`NOT_FOUND 404`, `UNAVAILABLE 503`, `INTERNAL 500`, `DEADLINE_EXCEEDED 504`,
/// `RESOURCE_EXHAUSTED 429`, `ABORTED`, `UNKNOWN`) for bounded automatic retry in `run_blocking`.
const TRANSIENT_AGY_ERROR_PREFIX: &str = "agy_transient_error:";
const MAX_TRANSIENT_RETRIES: u8 = 2;

/// True when `text` is an upstream Antigravity transient API error banner emitted either inline as
/// `agent_message_chunk` (e.g. `"\n⚠ NOT_FOUND (code 404): Requested entity was not found.\n"`) or
/// as a JSON-RPC `error.message`. Rejects ordinary assistant warnings like `"⚠ minor lint warning"`
/// and non-transient `400` / `FAILED_PRECONDITION` errors (handled by `is_prompt_too_long`).
pub fn is_transient_agy_error(text: &str) -> bool {
    let trimmed = text.trim();
    let body = trimmed.strip_prefix('⚠').map(str::trim_start).unwrap_or(trimmed);
    const GRPC_STATUSES: &[&str] = &[
        "NOT_FOUND",
        "UNAVAILABLE",
        "INTERNAL",
        "DEADLINE_EXCEEDED",
        "RESOURCE_EXHAUSTED",
        "ABORTED",
        "UNKNOWN",
    ];
    for status in GRPC_STATUSES {
        if let Some(rest) = body.strip_prefix(status).and_then(|s| s.strip_prefix(" (code "))
            && rest.len() >= 5
            && rest.as_bytes()[..3].iter().all(u8::is_ascii_digit)
            && rest[3..].starts_with("):")
        {
            return true;
        }
    }
    if let Some(rest) = body.strip_prefix("request failed (code ") {
        for code in ["404", "429", "500", "502", "503", "504"] {
            if rest.strip_prefix(code).is_some_and(|s| s.starts_with("):")) {
                return true;
            }
        }
    }
    false
}

/// Context window in tokens for an Antigravity model id (`claude-*` = 1,000,000;
/// `gpt-oss-*` = 128,000; `gemini-*` and default = 1,048,576).
pub fn model_context_window(model: &str) -> u64 {
    let m = model.trim().to_ascii_lowercase();
    if m.starts_with("claude-") {
        1_000_000
    } else if m.starts_with("gpt-oss-") {
        128_000
    } else {
        1_048_576
    }
}

/// What one ACP notification or prompt response maps to in the harness's event log.
#[derive(Debug, PartialEq)]
pub enum Mapped {
    Event(Event),
    End(Result<(), String>),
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
    active_bg: BTreeMap<String, BackgroundTask>,
    last_used_tokens: Option<u64>,
    last_window_tokens: Option<u64>,
    error_probe: String,
    probe_released: bool,
    had_tool_calls: bool,
}

impl Mapper {
    pub fn new(turn: u32, model: &str) -> Self {
        Mapper { turn, model: model.to_string(), ..Default::default() }
    }

    pub fn had_tool_calls(&self) -> bool {
        self.had_tool_calls
    }

    pub fn reset_for_retry(&mut self) {
        self.started = false;
        self.probe_released = false;
        self.error_probe.clear();
        self.had_tool_calls = false;
    }

    fn ensure_started(&mut self, out: &mut Vec<Mapped>) {
        if !self.started {
            self.started = true;
            out.push(Mapped::Event(Event::TurnStarted { turn: self.turn, provider: NAME.to_string(), model: self.model.clone() }));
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

    /// Maps one JSON-RPC line from `agy acp` (`session/update` notification or `prompt_id` response).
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
                let err_msg = msg["error"]["message"].as_str().unwrap_or("Antigravity reported an error").to_string();
                if self.interrupted {
                    self.flush_probe(&mut out);
                    self.finish_turn(&Value::Null, StopReason::EndTurn, &mut out);
                    out.push(Mapped::End(Ok(())));
                } else if harness_api::is_prompt_too_long(&err_msg) {
                    self.error_probe.clear();
                    self.probe_released = false;
                    self.started = false;
                    out.push(Mapped::End(Err(format!("{} {err_msg}", harness_api::PROMPT_TOO_LONG_PREFIX))));
                } else if is_transient_agy_error(&err_msg) {
                    self.error_probe.clear();
                    self.probe_released = false;
                    out.push(Mapped::End(Err(format!("{TRANSIENT_AGY_ERROR_PREFIX} {err_msg}"))));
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
            if !self.probe_released && !self.error_probe.is_empty() && is_transient_agy_error(&self.error_probe) {
                let detail = std::mem::take(&mut self.error_probe).trim().to_string();
                self.probe_released = false;
                out.push(Mapped::End(Err(format!("{TRANSIENT_AGY_ERROR_PREFIX} {detail}"))));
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
        // `usage_update.used` holds the exact token fill of the final model call, while `result.usage`
        // sums across all calls in the turn. Prefer `last_used_tokens` so the status bar shows exact fill.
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
        self.had_tool_calls = false;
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
                            || trimmed.starts_with('⚠')
                            || trimmed.starts_with("request failed")
                            || trimmed.starts_with("FAILED_PRECONDITION")
                            || "⚠".starts_with(trimmed)
                            || "request failed".starts_with(trimmed)
                            || "FAILED_PRECONDITION".starts_with(trimmed);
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
                let raw_name = update["name"].as_str().unwrap_or_default();
                let raw_args = if !update["args"].is_null() { &update["args"] } else { &update["rawInput"] };
                let (name, input) = harness_api::tool_names::normalize_agy_mcp(raw_name, raw_args);
                let status = update["status"].as_str().unwrap_or_default();

                if !raw_name.is_empty() && self.seen_calls.insert(id.clone()) {
                    self.had_tool_calls = true;
                    let call = ToolCall { id: id.clone(), name: name.clone(), input: input.clone() };
                    out.push(Mapped::Event(Event::ModelToolCall { call: call.clone() }));
                    out.push(Mapped::Event(Event::ToolRequested { call, capabilities: vec![] }));
                    if is_background_call(raw_name, raw_args) {
                        let desc = background_description(raw_name, raw_args);
                        self.active_bg.insert(
                            id.clone(),
                            BackgroundTask { id: id.clone(), description: desc, kind: raw_name.to_string() },
                        );
                        out.push(Mapped::Event(Event::BackgroundTasks { tasks: self.active_bg.values().cloned().collect() }));
                    }
                }

                if matches!(status, "completed" | "failed" | "cancelled") && self.completed_calls.insert(id.clone()) {
                    let (mut output, mut is_error) = extract_tool_output(update, status);
                    if self.interrupted && (status == "cancelled" || is_error) {
                        output = harness_api::TOOL_STOPPED.to_string();
                        is_error = true;
                    }
                    out.push(Mapped::Event(Event::ToolResult { id: id.clone(), output: output.clone(), is_error }));
                    if self.active_bg.remove(&id).is_some() {
                        out.push(Mapped::Event(Event::BackgroundDone {
                            id,
                            status: status.to_string(),
                            summary: output.lines().next().unwrap_or_default().chars().take(120).collect(),
                        }));
                        out.push(Mapped::Event(Event::BackgroundTasks { tasks: self.active_bg.values().cloned().collect() }));
                    }
                    // Re-arm the inline error probe for the post-tool model API call so transient
                    // banners like `⚠ NOT_FOUND (code 404)` right after a tool result are caught.
                    self.error_probe.clear();
                    self.probe_released = false;
                }
            }
            _ => {}
        }
    }
}

fn is_background_call(raw_name: &str, args: &Value) -> bool {
    raw_name == "invoke_subagent" || (raw_name == "run_command" && args["IsDaemon"] == true)
}

fn background_description(raw_name: &str, args: &Value) -> String {
    if raw_name == "invoke_subagent" {
        args["Role"].as_str().or_else(|| args["TypeName"].as_str()).unwrap_or("subagent").to_string()
    } else {
        args["toolSummary"].as_str().or_else(|| args["CommandLine"].as_str()).unwrap_or("background command").to_string()
    }
}

fn extract_tool_output(update: &Value, status: &str) -> (String, bool) {
    let raw_out = &update["rawOutput"];
    let mut is_error = status == "failed" || raw_out["exit_code"].as_i64().is_some_and(|c| c != 0) || raw_out.get("error").is_some_and(|e| !e.is_null() && e.as_str() != Some(""));

    if let Some(err) = raw_out["error"].as_str().filter(|s| !s.is_empty()) {
        return (err.to_string(), true);
    }
    if let Some(out) = raw_out["output"].as_str().filter(|s| !s.is_empty()) {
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
        is_error = false;
        (String::new(), is_error)
    }
}

/// Parses `agy login --status` output (e.g. `"Signed in as user@example.com (Google OAuth)."`).
pub fn parse_login_status(exit_ok: bool, output: &str) -> (bool, Option<String>) {
    if !exit_ok {
        return (false, None);
    }
    let line = output.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default();
    let account = line
        .strip_prefix("Signed in as ")
        .map(|rest| rest.trim_end_matches('.').trim().to_string())
        .filter(|s| !s.is_empty());
    (true, account)
}

/// Parses `agy models` stdout into `(model_id, display_name)` pairs, ignoring terminal spinner frames.
pub fn parse_models_output(output: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for raw_line in output.lines() {
        // Spinner frames overwrite on `\r`; the final segment on the line holds the real output.
        let segment = raw_line.rsplit('\r').next().unwrap_or(raw_line).trim();
        if segment.is_empty() || segment.contains("Fetching available models") {
            continue;
        }
        let mut parts = segment.splitn(2, char::is_whitespace);
        let Some(id) = parts.next().map(str::trim).filter(|id| !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')) else {
            continue;
        };
        let label = parts.next().map(str::trim).unwrap_or(id).to_string();
        if !out.iter().any(|(existing, _)| existing == id) {
            out.push((id.to_string(), label));
        }
    }
    out
}

/// User MCP servers from `<gemini_dir>/config/mcp_config.json`, excluding `"harness"` and `"mode"`.
pub fn user_mcp_servers(mcp_config_json: &str) -> serde_json::Map<String, Value> {
    let Ok(v) = serde_json::from_str::<Value>(mcp_config_json) else { return Default::default() };
    let mut servers = v["mcpServers"].as_object().cloned().unwrap_or_default();
    servers.retain(|name, cfg| name != "harness" && name != "mode" && cfg.get("command").and_then(Value::as_str).is_some());
    servers
}

/// Runs `agy acp` for a session.
pub struct Agy {
    binary: String,
    model: String,
    root: String,
    own_environment: bool,
    skip_permissions: bool,
    sandbox: bool,
    harness_plans: bool,
    is_slave: bool,
    retry_backoff_ms: Option<u64>,
    environment: Option<Arc<BTreeMap<String, String>>>,
    mcp: Option<String>,
    discovered_mcp: Option<Vec<DiscoveredMcp>>,
    readable_dir: Option<String>,
    permission_gate: Option<PermissionGate>,
    signed_in: std::cell::Cell<bool>,
    told_state: std::cell::RefCell<HashMap<String, (bool, Option<String>)>>,
    live: std::cell::RefCell<Option<Live>>,
}

impl Agy {
    /// Settings: `binary` (default `"agy"`), `environment` (`"isolated"` by default, or `"user"`),
    /// `permissions` (`"skip"` by default for user sessions; `"ask"` to prompt on tool calls; always
    /// `"ask"` on orchestra slaves), `sandbox` (`true` for `--sandbox`),
    /// `harness_plans` (`true` when the harness holds plan mode instead of `agy`'s own artifact mode).
    pub fn new(model: &str, root: &str, settings: &Value) -> Self {
        let is_slave = settings["slave"] == true;
        let skip_permissions = !is_slave
            && match settings.get("permissions") {
                Some(Value::String(s)) => !matches!(s.as_str(), "ask" | "prompt"),
                Some(Value::Bool(b)) => *b,
                _ => true,
            };
        Agy {
            binary: settings["binary"].as_str().unwrap_or("agy").to_string(),
            model: model.to_string(),
            root: root.to_string(),
            own_environment: settings["environment"] == "user",
            skip_permissions,
            sandbox: settings["sandbox"] == true,
            // Default to the harness's plan mode so plans write journal entries, mind maps and
            // flowcharts (CON-117) instead of Antigravity's internal implementation_plan.md artifact.
            harness_plans: settings.get("harness_plans").and_then(Value::as_bool).unwrap_or(true),
            is_slave,
            retry_backoff_ms: settings.get("retry_ms").and_then(Value::as_u64),
            environment: None,
            mcp: None,
            discovered_mcp: None,
            readable_dir: None,
            permission_gate: None,
            signed_in: std::cell::Cell::new(false),
            told_state: Default::default(),
            live: std::cell::RefCell::new(None),
        }
    }

    pub fn with_readable_dir(mut self, dir: Option<String>) -> Self {
        self.readable_dir = dir;
        self
    }

    pub fn with_mcp(mut self, config: String) -> Self {
        self.mcp = Some(config);
        self
    }

    /// Gives `agy` the enabled stdio MCP servers discovered across `[session.mcp_servers]`, Claude
    /// Code (`.claude.json` user/local, approved `.mcp.json`, enabled plugins), Codex and Antigravity,
    /// already filtered by `Settings > Tools` (`mcp_off`, CON-201, CON-229). Ignored on isolated runs
    /// and orchestra slaves (CON-61, CON-108).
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

    /// Command-line flags for `agy acp`. Prompts and MCP configs never appear on `argv`.
    pub fn args(&self) -> Vec<String> {
        let mut args = vec!["acp".to_string(), "--stdio".to_string()];
        if !self.own_environment {
            args.push("--include-default-customizations=false".to_string());
        }
        if let Some(gemini_dir) = self.var(GEMINI_DIR_VAR).filter(|p| Path::new(p).is_absolute()) {
            args.extend(["--gemini-dir".to_string(), gemini_dir]);
        }
        if self.skip_permissions {
            args.push("--dangerously-skip-permissions".to_string());
        }
        if self.sandbox {
            args.push("--sandbox".to_string());
        }
        if let Some(dir) = &self.readable_dir {
            args.extend(["--add-dir".to_string(), dir.clone()]);
        }
        args
    }

    /// Builds the ACP `mcpServers` array for `session/new`, `session/resume` and `session/fork`.
    /// The harness's own `"harness"` and `"mode"` servers carry `"_meta": {"forceAllToolsEager": true}`
    /// so Antigravity loads them as first-class native tools (`mcp_harness_*`, `mcp_mode_*`), while
    /// external discovered user servers remain lazy-loaded within Antigravity's 20k customization budget (`CON-229`).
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
                let mut entry = json!({"name": name, "command": command, "args": args, "env": env_arr});
                // Keep `"mode"` forced eager (16 small tools); `"harness"` uses per-tool
                // `_meta["antigravity/alwaysLoad"]` so core tools stay eager while niche tools
                // (`game_*`, `pasm_*`, `protocol_*`, etc.) stay lazy and never push `agy` past
                // its 20,000-token `CustomizationBudget` (CON-229, journal#2571).
                if name == "mode" {
                    entry["_meta"] = json!({"forceAllToolsEager": true});
                }
                list.push(entry);
            }
        };

        if let Some(harness_mcp) = self.mcp.as_deref().and_then(|s| serde_json::from_str::<Value>(s).ok()).and_then(|v| v["mcpServers"].as_object().cloned()) {
            push_map(&harness_mcp, true);
        }
        if self.own_environment && !self.is_slave {
            if let Some(discovered) = &self.discovered_mcp {
                for srv in discovered {
                    if srv.name == "harness" || srv.name == "mode" || !seen.insert(srv.name.clone()) {
                        continue;
                    }
                    if let Some(url) = srv.url.as_deref().filter(|u| !u.trim().is_empty()) {
                        let headers_arr: Vec<Value> = srv.headers.iter().map(|(k, v)| json!({"name": k, "value": v})).collect();
                        list.push(json!({"name": srv.name, "type": "http", "url": url, "headers": headers_arr}));
                    } else if !srv.command.trim().is_empty() {
                        let env_arr: Vec<Value> = srv.env.iter().map(|(k, v)| json!({"name": k, "value": v})).collect();
                        list.push(json!({"name": srv.name, "command": srv.command, "args": srv.args, "env": env_arr}));
                    }
                }
            } else {
                let gemini_root = self
                    .var(GEMINI_DIR_VAR)
                    .map(PathBuf::from)
                    .or_else(|| self.var("HOME").or_else(|| self.var("USERPROFILE")).map(|h| Path::new(&h).join(".gemini")));
                if let Some(cfg_path) = gemini_root.map(|g| g.join("config").join("mcp_config.json"))
                    && let Ok(text) = std::fs::read_to_string(cfg_path)
                {
                    let user_servers = user_mcp_servers(&text);
                    push_map(&user_servers, false);
                }
            }
        }
        list
    }

    fn check_signed_in(&self) -> PluginResult<()> {
        if self.signed_in.get() {
            return Ok(());
        }
        let mut command = Command::new(harness_platform_native::scope::program_path(&self.binary));
        harness_platform_native::no_window(&mut command);
        command.args(["login", "--status"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        if let Some(base) = &self.environment {
            command.env_clear();
            command.envs(base.iter());
            harness_platform_native::scope::keep_bus(&mut command, base);
        }
        match command.status() {
            Ok(status) if status.success() => {
                self.signed_in.set(true);
                Ok(())
            }
            Ok(_) => Err(PluginError::new(
                "Antigravity (agy) is not signed in: sign in with Login on Settings > Provider, or `multitool login agy`",
            )),
            Err(_) => Ok(()),
        }
    }

    fn compose_prompt(&self, session_id: &str, is_resumed: bool, request: &BackendRequest<'_>, raw_prompt: &str) -> String {
        let state_key = (request.plan_mode, request.protocol.map(str::to_string));
        let prev = self.told_state.borrow().get(session_id).cloned();
        if prev.as_ref() == Some(&state_key) {
            return raw_prompt.to_string();
        }
        self.told_state.borrow_mut().insert(session_id.to_string(), state_key);
        // On a fresh `session/new` with no special mode/protocol, `_meta.antigravity.systemPrompt.append`
        // already carries `request.system`. When resuming or when mode/protocol changes mid-session,
        // prepend the updated harness state explicitly (journal#1085).
        if !is_resumed && prev.is_none() && !request.plan_mode && request.protocol.is_none() {
            return raw_prompt.to_string();
        }
        let mode = if request.plan_mode { "on" } else { "off: what was said of plan mode before no longer holds" };
        let protocol = match request.protocol {
            Some(name) => format!(" The protocol {name} binds this conversation now."),
            None => String::new(),
        };
        match request.system.filter(|s| !s.is_empty()) {
            Some(system) => format!("[from the harness] Plan mode is {mode}.{protocol} The harness's instructions as they stand now:\n{system}\n\n{raw_prompt}"),
            None if prev.is_some() || request.plan_mode || request.protocol.is_some() => format!("[from the harness] Plan mode is {mode}.{protocol}\n\n{raw_prompt}"),
            None => raw_prompt.to_string(),
        }
    }

    fn spawn_live(&self, request: &BackendRequest<'_>) -> PluginResult<Live> {
        let mut command = harness_platform_native::scope::agent_command(&self.binary, "agy");
        command.args(self.args()).current_dir(&self.root).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        if let Some(base) = &self.environment {
            command.env_clear();
            command.envs(base.iter());
            harness_platform_native::scope::keep_bus(&mut command, base);
        }
        for var in OUTER_AGY_VARS {
            command.env_remove(var);
        }
        let mut child = command.spawn().map_err(|e| {
            let why = if e.kind() == std::io::ErrorKind::NotFound { "it is not installed or not on the PATH".to_string() } else { e.to_string() };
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
        if let Some(dir) = &self.readable_dir {
            params["additionalDirectories"] = json!([dir]);
        }
        let mut antigravity_meta = serde_json::Map::new();
        antigravity_meta.insert("eagerMcpServers".to_string(), json!(["mode"]));
        if let Some(system) = request.system.filter(|s| !s.is_empty()) {
            antigravity_meta.insert("systemPrompt".to_string(), json!({"append": system}));
        }
        params["_meta"] = json!({"antigravity": antigravity_meta});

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
                // If `session/fork` or `session/resume` is unsupported for an ID not yet known to LS,
                // fall back gracefully to `session/new` only when forking; for a resume, surface the error.
                if request.fork {
                    let mut fresh = params;
                    if let Some(obj) = fresh.as_object_mut() {
                        obj.remove("sessionId");
                    }
                    live.rpc_call("session/new", fresh, request.stopped)?
                } else {
                    return Err(PluginError::new(format!("Antigravity could not resume conversation {}", request.session.unwrap_or_default())));
                }
            }
            Err(e) => return Err(e),
        };

        let sid = resp["sessionId"]
            .as_str()
            .or(request.session)
            .ok_or_else(|| PluginError::new("agy acp returned no sessionId"))?
            .to_string();
        live.session = Some(sid.clone());

        if !self.model.is_empty() {
            let _ = live.rpc_call("session/set_model", json!({"sessionId": sid, "modelId": self.model}), request.stopped);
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
        let raw_name = tc["name"].as_str().unwrap_or_default();
        let raw_args = if !tc["args"].is_null() { &tc["args"] } else { &tc["rawInput"] };
        let options = params["options"].as_array().cloned().unwrap_or_default();

        let allow_id = pick_option(&options, true);
        let deny_id = pick_option(&options, false);
        let select = |opt: Option<String>| match opt {
            Some(option_id) => json!({"jsonrpc": "2.0", "id": req_id, "result": {"outcome": {"outcome": "selected", "optionId": option_id}}}),
            None => json!({"jsonrpc": "2.0", "id": req_id, "result": {"outcome": {"outcome": "cancelled"}}}),
        };

        // Native `ask_question` cannot draw in the harness TUI or Telegram: tell the model through denial
        // so it calls `ask_user` on the `mode` MCP server instead (CON-200).
        // Native `invoke_subagent` / `define_subagent` / `manage_subagents` / `swarm` spawn hidden
        // internal workers invisible to Multitool tabs/Telegram/orchestration: deny them so `agy` uses
        // Multitool sibling-tab orchestration (`mcp_mode_orchestrate` + `mcp_mode_agent_spawn`, CON-229).
        if matches!(raw_name, "ask_question" | "invoke_subagent" | "define_subagent" | "manage_subagents" | "swarm") {
            return select(deny_id);
        }

        let (norm_name, norm_args) = harness_api::tool_names::normalize_agy_mcp(raw_name, raw_args);
        if self.is_slave
            && matches!(
                norm_name.as_str(),
                "mcp__harness__telegram_send" | "mcp__mode__orchestrate" | "mcp__mode__agent_spawn" | "send_message"
            )
        {
            return select(deny_id);
        }
        let read_only = matches!(raw_name, "read_file" | "grep_search" | "find_by_name" | "list_dir" | "update_steps");
        let harness_mcp = norm_name.starts_with("mcp__harness__") || norm_name.starts_with("mcp__mode__");
        if plan_mode && self.harness_plans && !read_only && !harness_mcp {
            return select(deny_id);
        }
        if harness_mcp || raw_name == "update_steps" || self.skip_permissions {
            return select(allow_id);
        }

        if let Some(gate) = &self.permission_gate {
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
        self.check_signed_in()?;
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

        let was_resumed_at_spawn = request.session.is_some();
        if !reusable {
            let replaced = slot.is_some();
            *slot = Some(self.spawn_live(request)?);
            if replaced {
                let _ = sink(Event::BackgroundTasks { tasks: Vec::new() });
            }
        } else if let Some(live) = slot.as_mut() {
            let sid = live.session.clone().unwrap_or_default();
            if !self.model.is_empty() && live.model != self.model {
                let _ = live.rpc_call("session/set_model", json!({"sessionId": sid, "modelId": self.model}), request.stopped);
                live.model = self.model.clone();
            }
            let want_plan = self.program_plans(request);
            if live.program_plan != want_plan {
                let mode_id = if want_plan { "plan" } else { "default" };
                let _ = live.rpc_call("session/set_mode", json!({"sessionId": sid, "modeId": mode_id}), request.stopped);
                live.program_plan = want_plan;
            }
        }

        let live = slot.as_mut().expect("live set above");
        let session_id = live.session.clone().expect("session id set at spawn");
        if request.session != Some(session_id.as_str())
            && !sink(Event::BackendSession { id: session_id.clone() })
        {
            *slot = None;
            return Ok(BackendEnd::Stopped);
        }

        let mut mapper = Mapper::new(request.turn, &self.model);
        let mut unechoed: VecDeque<String> = VecDeque::new();
        if !request.woken {
            unechoed.push_back(request.prompt.to_string());
        }
        // In-flight `session/prompt` RPCs: `agy acp` keeps a prompt RPC open while non-daemon
        // background tasks or subagents run, and natively accepts a concurrent `session/prompt`
        // to deliver new user input immediately while background tasks stay alive (journal#2562).
        let mut in_flight: VecDeque<(u64, String)> = VecDeque::new();
        let mut transient_retries: u8 = 0;

        while !unechoed.is_empty() || !in_flight.is_empty() {
            while let Some(raw_prompt) = unechoed.pop_front() {
                let prompt_text = self.compose_prompt(&session_id, was_resumed_at_spawn, request, &raw_prompt);
                let prompt_rpc_id = live
                    .send_rpc(
                        "session/prompt",
                        json!({
                            "sessionId": session_id,
                            "prompt": [{"type": "text", "text": prompt_text}],
                        }),
                    )
                    .map_err(|e| PluginError::new(format!("sending prompt to {}: {e}", self.binary)))?;
                in_flight.push_back((prompt_rpc_id, raw_prompt));
            }

            let mut cancel_deadline: Option<Instant> = None;
            while !in_flight.is_empty() {
                // Forward any newly typed user message to `agy acp` right away instead of holding
                // it until background tasks finish (journal#2562).
                while let Some(queued) = (request.next_message)() {
                    if cancel_deadline.is_none() {
                        let prompt_text = self.compose_prompt(&session_id, was_resumed_at_spawn, request, &queued);
                        if let Ok(new_rpc_id) = live.send_rpc(
                            "session/prompt",
                            json!({
                                "sessionId": session_id,
                                "prompt": [{"type": "text", "text": prompt_text}],
                            }),
                        ) {
                            in_flight.push_back((new_rpc_id, queued));
                        } else {
                            unechoed.push_back(queued);
                        }
                    } else {
                        unechoed.push_back(queued);
                    }
                }
                if (request.stopped)() && cancel_deadline.is_none() {
                    let _ = live.send_notification("session/cancel", json!({"sessionId": session_id}));
                    mapper.interrupted = true;
                    cancel_deadline = Some(Instant::now() + INTERRUPT_WAIT);
                }
                if cancel_deadline.is_some_and(|by| Instant::now() >= by) {
                    *slot = None;
                    for (_, p) in in_flight.drain(..).skip(1) {
                        unechoed.push_front(p);
                    }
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

                        // Match response against any in-flight `session/prompt` RPC.
                        let matched_pos = msg["id"].as_u64().and_then(|id| in_flight.iter().position(|(pid, _)| *pid == id));
                        if let Some(pos) = matched_pos {
                            let (pid, raw_prompt) = in_flight.remove(pos).expect("matched_pos");
                            // Transient rejection if `agy acp` was awaiting a permission/question
                            // or cancelling: re-queue to send once the active prompt settles.
                            if let Some(err_msg) = msg["error"]["message"].as_str()
                                && !mapper.interrupted
                                && (err_msg.contains("waiting for a permission or question") || err_msg.contains("the running prompt is being cancelled"))
                            {
                                unechoed.push_back(raw_prompt);
                                continue;
                            }
                            let mut turn_done = None;
                            for mapped in mapper.message(&msg, Some(pid)) {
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
                                    for (_, p) in in_flight.drain(..) {
                                        unechoed.push_front(p);
                                    }
                                    return Ok(stopped_end(&unechoed));
                                }
                                if let Err(err) = res {
                                    if let Some(detail) = err.strip_prefix(TRANSIENT_AGY_ERROR_PREFIX).map(str::trim) {
                                        if transient_retries < MAX_TRANSIENT_RETRIES && !(request.stopped)() {
                                            transient_retries += 1;
                                            let base_ms = self
                                                .retry_backoff_ms
                                                .or_else(|| std::env::var("MULTITOOL_AGY_RETRY_MS").ok().and_then(|v| v.parse::<u64>().ok()))
                                                .unwrap_or(1500);
                                            let wait = Duration::from_millis(base_ms.saturating_mul(u64::from(transient_retries)));
                                            let until = Instant::now() + wait;
                                            while Instant::now() < until {
                                                if (request.stopped)() {
                                                    return Ok(stopped_end(&unechoed));
                                                }
                                                let remaining = until.saturating_duration_since(Instant::now());
                                                std::thread::sleep(Duration::from_millis(50).min(remaining));
                                            }
                                            let retry_prompt = if mapper.had_tool_calls() {
                                                format!(
                                                    "[from the harness] The previous Antigravity API call failed transiently ({detail}) right after tool execution; do not re-run tools that already succeeded, just continue and finish your response."
                                                )
                                            } else {
                                                raw_prompt
                                            };
                                            mapper.reset_for_retry();
                                            unechoed.push_front(retry_prompt);
                                            if in_flight.is_empty() {
                                                break;
                                            }
                                            continue;
                                        }
                                        let clean = detail.to_string();
                                        let _ = sink(Event::Error { source: NAME.to_string(), message: clean.clone() });
                                        return Err(PluginError::new(clean));
                                    }
                                    if harness_api::is_prompt_too_long(&err) {
                                        *slot = None;
                                    }
                                    return Err(PluginError::new(err));
                                }
                                transient_retries = 0;
                                // Keep looping if another concurrent `session/prompt` is still in flight.
                                if in_flight.is_empty() {
                                    break;
                                }
                            }
                            continue;
                        }

                        // `session/update` notification (no matching prompt response id).
                        for mapped in mapper.message(&msg, None) {
                            if let Mapped::Event(ev) = mapped
                                && !sink(ev)
                            {
                                let _ = live.send_notification("session/cancel", json!({"sessionId": session_id}));
                                *slot = None;
                                return Ok(stopped_end(&unechoed));
                            }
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
                        let detail = last_error(&stderr).unwrap_or_else(|| stderr.chars().rev().take(300).collect::<Vec<_>>().into_iter().rev().collect::<String>().trim().to_string());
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
    let fallback_needle = if want_allow { "allow" } else { "deny" };
    options
        .iter()
        .find(|o| {
            let kind = o["kind"].as_str().unwrap_or_default().to_ascii_lowercase();
            let oid = o["optionId"].as_str().or_else(|| o["id"].as_str()).unwrap_or_default().to_ascii_lowercase();
            kind.contains(needle) || oid.contains(fallback_needle)
        })
        .or_else(|| if want_allow { options.first() } else { options.last() })
        .and_then(|o| o["optionId"].as_str().or_else(|| o["id"].as_str()).map(str::to_string))
}

fn last_error(stderr: &str) -> Option<String> {
    stderr
        .lines()
        .rev()
        .find(|l| l.starts_with("Error") || l.starts_with("E0") || l.starts_with("E1") || l.contains(" ERROR "))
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
        let id = self.send_rpc(method, params).map_err(|e| PluginError::new(format!("agy acp {method}: {e}")))?;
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
                            return Err(PluginError::new(format!("agy acp {method}: {err}")));
                        }
                        return Ok(msg["result"].clone());
                    }
                    // Ignore historical `session/update` replay notifications streamed during
                    // `session/resume` or `session/fork`; only buffer server-initiated requests.
                    if msg.get("method").is_some() && !msg["id"].is_null() {
                        self.buffered.push_back(line);
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(PluginError::new(format!("agy acp disconnected during {method}")));
                }
            }
        }
        Err(PluginError::new(format!("agy acp timed out waiting for {method}")))
    }

    fn errors(&mut self) -> String {
        self.errors.take().and_then(|h| h.join().ok()).unwrap_or_default()
    }
}

impl Drop for Agy {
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
            let asked = Command::new("kill").args(["-TERM", &self.child.id().to_string()]).stdout(Stdio::null()).stderr(Stdio::null()).status();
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

impl AgentBackend for Agy {
    fn name(&self) -> &str {
        NAME
    }

    fn reset(&self) {
        *self.live.borrow_mut() = None;
    }

    fn own_process(&self) -> Option<u32> {
        self.live.borrow().as_ref().map(|l| l.child.id())
    }

    fn between_runs(&self, sink: &mut dyn FnMut(Event)) -> bool {
        let Ok(mut slot) = self.live.try_borrow_mut() else { return false };
        let Some(live) = slot.as_mut() else { return false };
        while let Ok(line) = live.lines.try_recv() {
            live.buffered.push_back(line);
        }
        while let Some(front) = live.buffered.front() {
            let Ok(msg) = serde_json::from_str::<Value>(front) else {
                live.buffered.pop_front();
                continue;
            };
            let update_kind = msg["params"]["update"]["sessionUpdate"].as_str().unwrap_or_default();
            match update_kind {
                "usage_update" => {
                    if let Some(size) = msg["params"]["update"]["size"].as_u64().filter(|&s| s > 0) {
                        sink(Event::ContextWindow { tokens: size });
                    }
                    live.buffered.pop_front();
                }
                "available_commands_update" | "config_option_update" | "session_info_update" | "current_mode_update" => {
                    live.buffered.pop_front();
                }
                "agent_message_chunk" | "agent_thought_chunk" | "tool_call" | "tool_call_update" => {
                    // Reactive wakeup (e.g. background task or subagent notification started a turn).
                    return true;
                }
                _ => {
                    live.buffered.pop_front();
                }
            }
        }
        false
    }

    fn run<'a>(&'a self, request: BackendRequest<'a>, sink: &'a mut dyn FnMut(Event) -> bool) -> BoxFuture<'a, PluginResult<BackendEnd>> {
        Box::pin(async move { self.run_blocking(&request, sink) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acp_stream_maps_thoughts_mcp_tools_commands_and_context_usage() {
        let mut m = Mapper::new(1, "gemini-4-carbon-medium");
        let messages = [
            json!({"jsonrpc": "2.0", "method": "session/update", "params": {"update": {"sessionUpdate": "usage_update", "used": 0, "size": 1_048_576}}}),
            json!({"jsonrpc": "2.0", "method": "session/update", "params": {"update": {"sessionUpdate": "agent_thought_chunk", "content": {"type": "text", "text": "Planning..."}}}}),
            json!({"jsonrpc": "2.0", "method": "session/update", "params": {"update": {"sessionUpdate": "tool_call", "toolCallId": "c1", "name": "mcp_harness_journal_add", "args": {"body": "found"}, "status": "in_progress"}}}),
            json!({"jsonrpc": "2.0", "method": "session/update", "params": {"update": {"sessionUpdate": "tool_call_update", "toolCallId": "c1", "name": "mcp_harness_journal_add", "args": {"body": "found"}, "status": "completed", "content": [{"type": "content", "content": {"type": "text", "text": "{\"id\":1}"}}]}}}),
            json!({"jsonrpc": "2.0", "method": "session/update", "params": {"update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "Recorded."}}}}),
            json!({"jsonrpc": "2.0", "method": "session/update", "params": {"update": {"sessionUpdate": "usage_update", "used": 12_500, "size": 1_048_576}}}),
            json!({"jsonrpc": "2.0", "id": 4, "result": {"stopReason": "end_turn", "usage": {"inputTokens": 15_000, "cachedReadTokens": 10_000, "cachedWriteTokens": 0, "outputTokens": 300, "thoughtTokens": 200}}}),
        ];
        let got: Vec<Mapped> = messages.iter().flat_map(|msg| m.message(msg, Some(4))).collect();
        let expected_call = ToolCall { id: "c1".into(), name: "mcp__harness__journal_add".into(), input: json!({"body": "found"}) };
        assert_eq!(
            got,
            vec![
                Mapped::Event(Event::ContextWindow { tokens: 1_048_576 }),
                Mapped::Event(Event::TurnStarted { turn: 1, provider: "agy".into(), model: "gemini-4-carbon-medium".into() }),
                Mapped::Event(Event::ThinkingDelta { text: "Planning...".into() }),
                Mapped::Event(Event::ModelToolCall { call: expected_call.clone() }),
                Mapped::Event(Event::ToolRequested { call: expected_call, capabilities: vec![] }),
                Mapped::Event(Event::ToolResult { id: "c1".into(), output: "{\"id\":1}".into(), is_error: false }),
                Mapped::Event(Event::TextDelta { text: "Recorded.".into() }),
                Mapped::Event(Event::TurnFinished {
                    turn: 1,
                    stop: StopReason::EndTurn,
                    usage: Usage { input: 2000, output: 500, cache_read: 10_000, cache_write: 0 },
                    cost_micro_usd: None,
                }),
                Mapped::End(Ok(())),
            ]
        );
    }

    #[test]
    fn login_status_and_models_output_parse_cleanly() {
        assert_eq!(
            parse_login_status(true, "Signed in as dev@example.com (Google OAuth).\n"),
            (true, Some("dev@example.com (Google OAuth)".to_string()))
        );
        assert_eq!(parse_login_status(false, "Not signed in"), (false, None));

        let raw_models = "\r⠋ Fetching available models...\r⠙ Fetching available models...\rgemini-4-carbon-medium         Gemini 4 Carbon (Medium)\nclaude-opus-5-5-high           Claude Opus 5.5 (High)\n";
        let models = parse_models_output(raw_models);
        assert_eq!(
            models,
            vec![
                ("gemini-4-carbon-medium".to_string(), "Gemini 4 Carbon (Medium)".to_string()),
                ("claude-opus-5-5-high".to_string(), "Claude Opus 5.5 (High)".to_string()),
            ]
        );
    }

    #[test]
    fn args_and_mcp_servers_respect_isolation_and_user_environment() {
        let dir = tempfile::tempdir().unwrap();
        let gemini = dir.path().join("profile-agy");
        std::fs::create_dir_all(gemini.join("config")).unwrap();
        std::fs::write(
            gemini.join("config").join("mcp_config.json"),
            json!({"mcpServers": {"custom": {"command": "my-mcp", "args": ["--flag"]}, "harness": {"command": "hijack"}, "http_only": {"url": "https://x"}}}).to_string(),
        )
        .unwrap();
        let env: Arc<BTreeMap<String, String>> = Arc::new(
            [
                (GEMINI_DIR_VAR.to_string(), gemini.to_string_lossy().into_owned()),
                ("XDG_DATA_HOME".to_string(), "/data".to_string()),
            ]
            .into_iter()
            .collect(),
        );
        let harness_mcp = json!({"mcpServers": {"harness": {"command": "/bin/mt", "args": ["mcp"]}, "mode": {"command": "/bin/mt", "args": ["mcp", "--namespace", "mode"]}}}).to_string();

        let isolated = Agy::new("m1", "/r", &json!({})).with_environment(env.clone()).with_mcp(harness_mcp.clone()).with_readable_dir(Some("/specs".into()));
        let iso_args = isolated.args();
        assert!(iso_args.contains(&"--include-default-customizations=false".to_string()));
        assert!(iso_args.contains(&"--dangerously-skip-permissions".to_string()), "skip permissions is on by default for user sessions");
        assert!(iso_args.windows(2).any(|w| w[0] == "--gemini-dir" && w[1] == gemini.to_string_lossy()));
        assert!(iso_args.windows(2).any(|w| w == ["--add-dir", "/specs"]));
        assert_eq!(isolated.acp_mcp_servers().len(), 2, "isolated excludes user servers");

        let ask_mode = Agy::new("m1", "/r", &json!({"permissions": "ask"})).args();
        assert!(!ask_mode.contains(&"--dangerously-skip-permissions".to_string()), "explicit ask disables skip");
        let slave_mode = Agy::new("m1", "/r", &json!({"slave": true, "permissions": "skip"})).args();
        assert!(!slave_mode.contains(&"--dangerously-skip-permissions".to_string()), "slaves never skip permissions");

        let user_mode = Agy::new("m1", "/r", &json!({"environment": "user"})).with_environment(env).with_mcp(harness_mcp);
        let user_args = user_mode.args();
        assert!(!user_args.contains(&"--include-default-customizations=false".to_string()));
        assert!(user_args.contains(&"--dangerously-skip-permissions".to_string()));
        let servers = user_mode.acp_mcp_servers();
        let names: Vec<&str> = servers.iter().filter_map(|s| s["name"].as_str()).collect();
        assert_eq!(names.len(), 3);
        assert!(names.contains(&"harness") && names.contains(&"mode") && names.contains(&"custom"));
        let harness_srv = servers.iter().find(|s| s["name"] == "harness").unwrap();
        assert_eq!(harness_srv["command"], "/bin/mt", "harness's own server wins over user's");
        assert!(harness_srv.get("_meta").is_none(), "harness uses per-tool antigravity/alwaysLoad instead of forceAllToolsEager (journal#2571)");
        let mode_srv = servers.iter().find(|s| s["name"] == "mode").unwrap();
        assert_eq!(mode_srv["_meta"]["forceAllToolsEager"], json!(true), "mode is marked eager");
        let custom_srv = servers.iter().find(|s| s["name"] == "custom").unwrap();
        assert!(custom_srv.get("_meta").is_none(), "external user servers stay lazy: {custom_srv}");

        // CON-229 parity: discovered MCP servers (e.g. Claude Code's `rea`, plugins, harness `[session.mcp_servers]`)
        // replace raw `mcp_config.json`, honour `mcp_off` filtering, forward profile env vars to `harness`/`mode`,
        // and never leak into isolated runs or orchestra slaves (CON-61, CON-108).
        let env_with_profile: Arc<BTreeMap<String, String>> = Arc::new(
            [
                (GEMINI_DIR_VAR.to_string(), gemini.to_string_lossy().into_owned()),
                ("XDG_DATA_HOME".to_string(), "/data".to_string()),
                ("MULTITOOL_USERS_CLAUDE_JSON".to_string(), "/home/u/.claude.json".to_string()),
                ("CLAUDE_CONFIG_DIR".to_string(), "/home/u/.harness/profiles/p/claude".to_string()),
            ]
            .into_iter()
            .collect(),
        );
        let harness_mcp2 = json!({"mcpServers": {"harness": {"command": "/bin/mt", "args": ["mcp"]}, "mode": {"command": "/bin/mt", "args": ["mcp", "--namespace", "mode"]}}}).to_string();
        let discovered = vec![
            DiscoveredMcp {
                name: "rea".into(),
                command: "npx".into(),
                args: vec!["-y".into(), "rea-agents@6.7.0".into(), "mcp".into()],
                env: [("GHIDRA_INSTALL_DIR".into(), "/opt/ghidra".into())].into_iter().collect(),
                url: None,
                headers: BTreeMap::new(),
            },
            DiscoveredMcp {
                name: "plugin_chrome-devtools-mcp_chrome-devtools".into(),
                command: "npx".into(),
                args: vec!["chrome-devtools-mcp".into()],
                env: BTreeMap::new(),
                url: None,
                headers: BTreeMap::new(),
            },
            DiscoveredMcp {
                name: "remote-http".into(),
                command: String::new(),
                args: vec![],
                env: BTreeMap::new(),
                url: Some("https://mcp.example.com/rpc".into()),
                headers: [("Authorization".into(), "Bearer tok".into())].into_iter().collect(),
            },
            DiscoveredMcp {
                name: "empty-broken".into(),
                command: String::new(),
                args: vec![],
                env: BTreeMap::new(),
                url: None,
                headers: BTreeMap::new(),
            },
            DiscoveredMcp {
                name: "harness".into(),
                command: "hijack".into(),
                args: vec![],
                env: BTreeMap::new(),
                url: None,
                headers: BTreeMap::new(),
            },
        ];
        let bridged = Agy::new("claude-sonnet-5-5-medium", "/r", &json!({"environment": "user"}))
            .with_environment(env_with_profile.clone())
            .with_mcp(harness_mcp2.clone())
            .with_discovered_mcp(discovered.clone());
        let bridged_servers = bridged.acp_mcp_servers();
        let bridged_names: Vec<&str> = bridged_servers.iter().filter_map(|s| s["name"].as_str()).collect();
        assert_eq!(bridged_names, vec!["harness", "mode", "rea", "plugin_chrome-devtools-mcp_chrome-devtools", "remote-http"]);
        let rea_srv = bridged_servers.iter().find(|s| s["name"] == "rea").unwrap();
        assert_eq!(rea_srv["command"], "npx");
        assert_eq!(rea_srv["env"], json!([{"name": "GHIDRA_INSTALL_DIR", "value": "/opt/ghidra"}]));
        assert!(rea_srv.get("_meta").is_none(), "discovered external servers remain lazy: {rea_srv}");
        let http_srv = bridged_servers.iter().find(|s| s["name"] == "remote-http").unwrap();
        assert_eq!(http_srv["type"], "http");
        assert_eq!(http_srv["url"], "https://mcp.example.com/rpc");
        assert_eq!(http_srv["headers"], json!([{"name": "Authorization", "value": "Bearer tok"}]));
        let harness_env = bridged_servers[0]["env"].as_array().unwrap();
        assert!(harness_env.iter().any(|e| e["name"] == "MULTITOOL_USERS_CLAUDE_JSON" && e["value"] == "/home/u/.claude.json"));
        assert!(harness_env.iter().any(|e| e["name"] == "CLAUDE_CONFIG_DIR"));

        // Turning off all external servers in Settings > Tools (`discovered = []`) omits `custom` from mcp_config.json too.
        let all_off = Agy::new("gemini-4-neon-medium", "/r", &json!({"environment": "user"}))
            .with_environment(env_with_profile.clone())
            .with_mcp(harness_mcp2.clone())
            .with_discovered_mcp(Vec::new());
        assert_eq!(all_off.acp_mcp_servers().len(), 2);

        // Orchestra slaves and isolated runs never receive discovered user servers even if passed.
        let slave_bridged = Agy::new("claude-sonnet-5-5-medium", "/r", &json!({"environment": "user", "slave": true}))
            .with_environment(env_with_profile)
            .with_mcp(harness_mcp2)
            .with_discovered_mcp(discovered);
        assert_eq!(slave_bridged.acp_mcp_servers().len(), 2);
    }

    #[cfg(unix)]
    #[test]
    fn not_signed_in_is_refused_before_starting_acp() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let fake = dir.path().join("agy");
        let started = dir.path().join("acp_started");
        std::fs::write(
            &fake,
            format!("#!/bin/sh\nif [ \"$1\" = \"login\" ]; then exit 1; fi\ntouch {}\n", started.display()),
        )
        .unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        let agy = Agy::new("m", &dir.path().to_string_lossy(), &json!({"binary": fake.to_string_lossy()}));
        let (never, none) = (|| false, || None);
        let req = BackendRequest { prompt: "hi", session: None, system: None, plan_mode: false, protocol: None, fork: false, cost_total_micro_usd: 0, turn: 1, stopped: &never, next_message: &none, woken: false };
        let err = pollster::block_on(agy.run(req, &mut |_| true)).unwrap_err().to_string();
        assert!(err.contains("not signed in") && err.contains("multitool login agy"), "{err}");
        assert!(!started.exists());
    }

    #[cfg(unix)]
    #[test]
    fn fake_acp_process_runs_turns_handles_permissions_and_cancels() {
        use std::os::unix::fs::PermissionsExt;
        use std::sync::atomic::{AtomicBool, Ordering};

        let dir = tempfile::tempdir().unwrap();
        let fake = dir.path().join("agy");
        let script = r#"#!/usr/bin/env python3
import json, sys, time
if len(sys.argv) > 1 and sys.argv[1] == "login":
    sys.exit(0)
def send(o):
    sys.stdout.write(json.dumps(o) + "\n")
    sys.stdout.flush()
sid = "agy-sess-42"
for line in sys.stdin:
    m = json.loads(line)
    mid = m.get("id")
    method = m.get("method")
    if method == "initialize":
        send({"jsonrpc": "2.0", "id": mid, "result": {"protocolVersion": 1, "agentCapabilities": {}}})
    elif method in ("session/new", "session/resume", "session/fork"):
        eager = m["params"].get("_meta", {}).get("antigravity", {}).get("eagerMcpServers")
        assert eager == ["mode"], f"expected eagerMcpServers=['mode'], got {eager}"
        sid = m["params"].get("sessionId") or sid
        send({"jsonrpc": "2.0", "id": mid, "result": {"sessionId": sid}})
    elif method in ("session/set_model", "session/set_mode", "session/close"):
        send({"jsonrpc": "2.0", "id": mid, "result": {}})
    elif method == "session/prompt":
        txt = m["params"]["prompt"][0]["text"]
        if "SLOW" in txt:
            # Wait until session/cancel arrives
            for cline in sys.stdin:
                cm = json.loads(cline)
                if cm.get("method") == "session/cancel":
                    send({"jsonrpc": "2.0", "id": mid, "result": {"stopReason": "cancelled", "usage": {}}})
                    break
            continue
        send({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": sid, "update": {"sessionUpdate": "tool_call", "toolCallId": "tc1", "name": "run_command", "args": {"CommandLine": "echo ok"}, "status": "pending"}}})
        send({"jsonrpc": "2.0", "id": "perm-1", "method": "session/request_permission", "params": {"sessionId": sid, "toolCall": {"toolCallId": "tc1", "name": "run_command", "args": {"CommandLine": "echo ok"}}, "options": [{"optionId": "allow", "kind": "allow_once"}, {"optionId": "deny", "kind": "reject_once"}]}})
        perm_reply = json.loads(sys.stdin.readline())
        chosen = perm_reply["result"]["outcome"].get("optionId")
        status = "completed" if chosen == "allow" else "failed"
        out = "ok\n" if chosen == "allow" else "denied"
        send({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": sid, "update": {"sessionUpdate": "tool_call_update", "toolCallId": "tc1", "name": "run_command", "args": {"CommandLine": "echo ok"}, "status": status, "rawOutput": {"output": out, "exit_code": 0 if chosen == "allow" else 1}}}})
        send({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": sid, "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "heard: " + txt}}}})
        send({"jsonrpc": "2.0", "id": mid, "result": {"stopReason": "end_turn", "usage": {"inputTokens": 10, "outputTokens": 5}}})
"#;
        std::fs::write(&fake, script).unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();

        let asked = Arc::new(AtomicBool::new(false));
        let asked_clone = asked.clone();
        let gate: PermissionGate = Arc::new(move |tool, input, _| {
            assert_eq!(tool, "run_command");
            assert_eq!(input["CommandLine"], "echo ok");
            asked_clone.store(true, Ordering::SeqCst);
            Ok(())
        });

        let agy = Agy::new("gemini-4-hydrogen-low", &dir.path().to_string_lossy(), &json!({"binary": fake.to_string_lossy(), "permissions": "ask"})).with_permission_gate(Some(gate));
        let (never, none) = (|| false, || None);
        let mut events = Vec::new();
        let req = BackendRequest { prompt: "hello", session: None, system: Some("sys"), plan_mode: false, protocol: None, fork: false, cost_total_micro_usd: 0, turn: 1, stopped: &never, next_message: &none, woken: false };
        let end = pollster::block_on(agy.run(req, &mut |e| {
            events.push(e);
            true
        }))
        .unwrap();
        assert_eq!(end, BackendEnd::Done);
        assert!(asked.load(Ordering::SeqCst), "permission gate was consulted");
        assert!(events.contains(&Event::BackendSession { id: "agy-sess-42".into() }));
        assert!(events.iter().any(|e| matches!(e, Event::TextDelta { text } if text.contains("heard: hello"))));
        assert!(agy.own_process().is_some(), "live process kept across turns");

        // Second turn cancels mid-flight via session/cancel without hanging.
        let stop_at = Instant::now() + Duration::from_millis(250);
        let stop_fn = move || Instant::now() >= stop_at;
        let req2 = BackendRequest { prompt: "SLOW", session: Some("agy-sess-42"), system: Some("sys"), plan_mode: false, protocol: None, fork: false, cost_total_micro_usd: 0, turn: 2, stopped: &stop_fn, next_message: &none, woken: false };
        let began = Instant::now();
        let end2 = pollster::block_on(agy.run(req2, &mut |_| true)).unwrap();
        assert_eq!(end2, BackendEnd::Stopped);
        assert!(began.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn prompt_too_long_chunk_and_model_context_windows_are_detected() {
        assert_eq!(model_context_window("claude-opus-5-5-medium"), 1_000_000);
        assert_eq!(model_context_window("claude-sonnet-4-6"), 1_000_000);
        assert_eq!(model_context_window("gemini-4-carbon-medium"), 1_048_576);
        assert_eq!(model_context_window("gpt-oss-120b-medium"), 128_000);

        let mut mapper = Mapper::new(10, "claude-opus-5-5-medium");
        let chunk = json!({
            "jsonrpc": "2.0",
            "method": "session/update",
            "params": {
                "sessionId": "s1",
                "update": {
                    "sessionUpdate": "agent_message_chunk",
                    "content": {"type": "text", "text": "\n⚠ request failed (code 400): prompt is too long: 1176509 tokens > 1000000 maximum\n"}
                }
            }
        });
        assert!(mapper.message(&chunk, Some(7)).is_empty(), "held until prompt response confirms overflow");
        let done = json!({"jsonrpc": "2.0", "id": 7, "result": {"stopReason": "end_turn", "usage": {"inputTokens": 0, "outputTokens": 0}}});
        let mapped = mapper.message(&done, Some(7));
        assert!(
            !mapped.iter().any(|m| matches!(m, Mapped::Event(Event::TextDelta { .. } | Event::TurnFinished { .. }))),
            "overflow error chunk does not pollute transcript: {mapped:?}"
        );
        assert!(
            mapped.iter().any(|m| matches!(m, Mapped::End(Err(err)) if harness_api::is_prompt_too_long(err))),
            "overflow surfaces as prompt_too_long error: {mapped:?}"
        );

        // CCPA 31.457MB gRPC payload overflow (e.g. from embedded PNG blobs when switching to Claude Opus)
        let mut size_mapper = Mapper::new(11, "claude-opus-5-5-medium");
        let size_chunk = json!({
            "jsonrpc": "2.0",
            "method": "session/update",
            "params": {
                "sessionId": "s1",
                "update": {
                    "sessionUpdate": "agent_message_chunk",
                    "content": {"type": "text", "text": "\n⚠ FAILED_PRECONDITION (code 400): The message size (32390511 bytes) exceeds 31.457MB limit.\n"}
                }
            }
        });
        assert!(size_mapper.message(&size_chunk, Some(9)).is_empty());
        let size_mapped = size_mapper.message(&json!({"jsonrpc": "2.0", "id": 9, "result": {"stopReason": "end_turn", "usage": {}}}), Some(9));
        assert!(
            size_mapped.iter().any(|m| matches!(m, Mapped::End(Err(err)) if harness_api::is_message_size_exceeded(err) && harness_api::is_prompt_too_long(err))),
            "31.457MB gRPC overflow surfaces for automatic blob stripping: {size_mapped:?}"
        );

        // Ordinary warning text that is NOT a context overflow flushes normally at turn end.
        let mut mapper2 = Mapper::new(11, "claude-opus-5-5-medium");
        let warn = json!({
            "jsonrpc": "2.0",
            "method": "session/update",
            "params": {"sessionId": "s1", "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "⚠ minor lint warning"}}}
        });
        let _ = mapper2.message(&warn, Some(8));
        let mapped2 = mapper2.message(&json!({"jsonrpc": "2.0", "id": 8, "result": {"stopReason": "end_turn", "usage": {}}}), Some(8));
        assert!(mapped2.contains(&Mapped::Event(Event::ContextWindow { tokens: 1_000_000 })));
        assert!(mapped2.contains(&Mapped::Event(Event::TextDelta { text: "⚠ minor lint warning".into() })));
        assert!(mapped2.contains(&Mapped::End(Ok(()))));
    }

    /// journal#2562: when `agy acp` keeps `session/prompt` #1 open waiting on background tasks,
    /// a newly typed user message from `next_message` is sent immediately as concurrent
    /// `session/prompt` #2 so the model answers without waiting for the background task to finish.
    #[cfg(unix)]
    #[test]
    fn mid_run_user_message_reaches_agy_while_background_task_holds_prompt_open() {
        use std::os::unix::fs::PermissionsExt;
        use std::sync::atomic::{AtomicBool, Ordering};

        let dir = tempfile::tempdir().unwrap();
        let fake = dir.path().join("agy");
        let script = r#"#!/usr/bin/env python3
import json, sys, time

def emit(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()

first_prompt_id = None
for line in sys.stdin:
    line = line.strip()
    if not line:
        continue
    msg = json.loads(line)
    m = msg.get("method")
    mid = msg.get("id")
    if m == "initialize":
        emit({"jsonrpc": "2.0", "id": mid, "result": {"protocolVersion": 1, "agentCapabilities": {}}})
    elif m == "session/new":
        emit({"jsonrpc": "2.0", "id": mid, "result": {"sessionId": "agy-bg-1"}})
    elif m == "session/set_model":
        emit({"jsonrpc": "2.0", "id": mid, "result": {}})
    elif m == "session/prompt":
        text = msg["params"]["prompt"][0]["text"]
        if first_prompt_id is None:
            first_prompt_id = mid
            # Simulate background task holding prompt #1 open (do NOT answer mid yet!).
            emit({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "agy-bg-1", "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "bg started"}}}})
        else:
            # Concurrent prompt #2 arrived while #1 was held open: finish #1, answer #2 immediately.
            emit({"jsonrpc": "2.0", "id": first_prompt_id, "result": {"stopReason": "end_turn", "usage": {}}})
            emit({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "agy-bg-1", "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "MID_BG_REPLY:" + text}}}})
            emit({"jsonrpc": "2.0", "id": mid, "result": {"stopReason": "end_turn", "usage": {}}})
"#;
        std::fs::write(&fake, script).unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();

        let agy = Agy::new("gemini-4-neon-medium", &dir.path().to_string_lossy(), &json!({"binary": fake.to_string_lossy()}));
        let sent_followup = Arc::new(AtomicBool::new(false));
        let start = Instant::now();
        let flag = sent_followup.clone();
        let next_msg = move || {
            if start.elapsed() >= Duration::from_millis(150) && !flag.swap(true, Ordering::SeqCst) {
                Some("are tests ok?".to_string())
            } else {
                None
            }
        };
        let never = || false;
        let mut events = Vec::new();
        let req = BackendRequest {
            prompt: "start bg tests",
            session: None,
            system: None,
            plan_mode: false,
            protocol: None,
            fork: false,
            cost_total_micro_usd: 0,
            turn: 1,
            stopped: &never,
            next_message: &next_msg,
            woken: false,
        };
        let end = pollster::block_on(agy.run(req, &mut |e| {
            events.push(e);
            true
        }))
        .unwrap();
        assert_eq!(end, BackendEnd::Done);
        assert!(start.elapsed() < Duration::from_secs(3), "followup must not block on background task");
        assert!(
            events.iter().any(|e| matches!(e, Event::TextDelta { text } if text.contains("MID_BG_REPLY:are tests ok?"))),
            "expected concurrent prompt #2 reply: {events:?}"
        );
    }

    #[test]
    fn handle_permission_request_redirects_subagents_and_guards_slaves() {
        let perm_msg = |tool: &str| {
            json!({
                "id": "p1",
                "params": {
                    "toolCall": {"name": tool, "args": {}},
                    "options": [
                        {"optionId": "allow", "kind": "allow_once"},
                        {"optionId": "deny", "kind": "reject_once"}
                    ]
                }
            })
        };
        let chosen = |reply: &Value| reply["result"]["outcome"]["optionId"].as_str().unwrap_or_default().to_string();
        let never = || false;

        // Even with skip_permissions (default), native subagent/swarm/ask_question tools are denied
        // so agy uses Multitool sibling-tab orchestration and mode__ask_user.
        let master = Agy::new("gemini-4-neon-medium", "/r", &json!({}));
        for blocked in ["ask_question", "invoke_subagent", "define_subagent", "manage_subagents", "swarm"] {
            assert_eq!(chosen(&master.handle_permission_request(&perm_msg(blocked), false, &never)), "deny", "{blocked} must be denied");
        }
        assert_eq!(chosen(&master.handle_permission_request(&perm_msg("mcp_mode_orchestrate"), false, &never)), "allow");
        assert_eq!(chosen(&master.handle_permission_request(&perm_msg("mcp_mode_agent_spawn"), false, &never)), "allow");

        // Orchestra slaves cannot enter orchestration, spawn nested slaves, or send Telegram messages.
        let slave = Agy::new("gemini-4-neon-medium", "/r", &json!({"slave": true}));
        for blocked in ["mcp_mode_orchestrate", "mcp_mode_agent_spawn", "mcp_harness_telegram_send", "send_message"] {
            assert_eq!(chosen(&slave.handle_permission_request(&perm_msg(blocked), false, &never)), "deny", "slave {blocked} must be denied");
        }
        assert_eq!(chosen(&slave.handle_permission_request(&perm_msg("mcp_harness_journal_add"), false, &never)), "allow");
    }

    #[test]
    fn transient_agy_error_detection_and_post_tool_rearm() {
        for sample in [
            "\n⚠ NOT_FOUND (code 404): Requested entity was not found.\n",
            "⚠ UNAVAILABLE (code 503): Service unavailable",
            "⚠ INTERNAL (code 500): Internal error encountered.",
            "⚠ DEADLINE_EXCEEDED (code 504): Deadline exceeded",
            "⚠ RESOURCE_EXHAUSTED (code 429): Rate limit exceeded",
            "⚠ ABORTED (code 409): Operation aborted",
            "⚠ request failed (code 503): upstream reset",
            "NOT_FOUND (code 404): Requested entity was not found.",
        ] {
            assert!(is_transient_agy_error(sample), "should be transient: {sample:?}");
        }
        for benign in [
            "⚠ minor lint warning",
            "⚠ Note: check your config",
            "\n⚠ FAILED_PRECONDITION (code 400): The message size (32390511 bytes) exceeds 31.457MB limit.\n",
            "\n⚠ request failed (code 400): prompt is too long: 1176509 tokens > 1000000 maximum\n",
            "Everything succeeded.",
        ] {
            assert!(!is_transient_agy_error(benign), "must not match transient error: {benign:?}");
        }

        // Mid-turn reproduction of seq 223852: tool call completes, then agy emits
        // `\n⚠ NOT_FOUND (code 404): Requested entity was not found.\n` + `end_turn`.
        let mut mapper = Mapper::new(606, "gemini-4-neon-medium");
        let call = json!({
            "jsonrpc": "2.0",
            "method": "session/update",
            "params": {
                "sessionId": "s1",
                "update": {
                    "sessionUpdate": "tool_call",
                    "toolCallId": "c1",
                    "name": "mcp_harness_monitor_start",
                    "args": {"name": "release"},
                    "status": "in_progress"
                }
            }
        });
        let _ = mapper.message(&call, Some(5));
        let done_tool = json!({
            "jsonrpc": "2.0",
            "method": "session/update",
            "params": {
                "sessionId": "s1",
                "update": {
                    "sessionUpdate": "tool_call_update",
                    "toolCallId": "c1",
                    "status": "completed",
                    "rawOutput": {"output": "{\"id\":\"mon-16\"}"}
                }
            }
        });
        let _ = mapper.message(&done_tool, Some(5));
        assert!(mapper.had_tool_calls());

        let err_chunk = json!({
            "jsonrpc": "2.0",
            "method": "session/update",
            "params": {
                "sessionId": "s1",
                "update": {
                    "sessionUpdate": "agent_message_chunk",
                    "content": {"type": "text", "text": "\n⚠ NOT_FOUND (code 404): Requested entity was not found.\n"}
                }
            }
        });
        assert!(mapper.message(&err_chunk, Some(5)).is_empty(), "transient banner held until prompt finishes");

        let prompt_done = json!({"jsonrpc": "2.0", "id": 5, "result": {"stopReason": "end_turn", "usage": {}}});
        let mapped = mapper.message(&prompt_done, Some(5));
        assert!(
            !mapped.iter().any(|m| matches!(m, Mapped::Event(Event::TextDelta { .. }))),
            "transient error banner must not leak as TextDelta: {mapped:?}"
        );
        assert!(
            mapped.iter().any(|m| matches!(m, Mapped::End(Err(e)) if e.starts_with(TRANSIENT_AGY_ERROR_PREFIX) && e.contains("NOT_FOUND (code 404)"))),
            "expected transient error end: {mapped:?}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn fake_agy_retries_mid_turn_not_found_pre_tool_unavailable_and_fails_on_exhaustion() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let fake = dir.path().join("agy");
        let script = r#"#!/usr/bin/env python3
import json, sys

def emit(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()

attempt = 0
for line in sys.stdin:
    line = line.strip()
    if not line:
        continue
    msg = json.loads(line)
    m = msg.get("method")
    mid = msg.get("id")
    if m == "initialize":
        emit({"jsonrpc": "2.0", "id": mid, "result": {"protocolVersion": 1, "agentCapabilities": {}}})
    elif m == "session/new":
        emit({"jsonrpc": "2.0", "id": mid, "result": {"sessionId": "agy-retry-1"}})
    elif m == "session/set_model":
        emit({"jsonrpc": "2.0", "id": mid, "result": {}})
    elif m == "session/prompt":
        text = msg["params"]["prompt"][0]["text"]
        attempt += 1
        if "CASE_POST_TOOL" in text and attempt == 1:
            emit({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "agy-retry-1", "update": {"sessionUpdate": "tool_call", "toolCallId": "tc1", "name": "mcp_harness_monitor_start", "args": {}, "status": "in_progress"}}})
            emit({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "agy-retry-1", "update": {"sessionUpdate": "tool_call_update", "toolCallId": "tc1", "status": "completed", "rawOutput": {"output": "ok"}}}})
            emit({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "agy-retry-1", "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "\n⚠ NOT_FOUND (code 404): Requested entity was not found.\n"}}}})
            emit({"jsonrpc": "2.0", "id": mid, "result": {"stopReason": "end_turn", "usage": {}}})
        elif "do not re-run tools that already succeeded" in text:
            emit({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "agy-retry-1", "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "CONTINUED_AFTER_404"}}}})
            emit({"jsonrpc": "2.0", "id": mid, "result": {"stopReason": "end_turn", "usage": {}}})
        elif "CASE_PRE_TOOL" in text and attempt == 1:
            emit({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "agy-retry-1", "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "\n⚠ UNAVAILABLE (code 503): backend busy\n"}}}})
            emit({"jsonrpc": "2.0", "id": mid, "result": {"stopReason": "end_turn", "usage": {}}})
        elif "CASE_PRE_TOOL" in text:
            emit({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "agy-retry-1", "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "RETRIED_ORIGINAL_PROMPT"}}}})
            emit({"jsonrpc": "2.0", "id": mid, "result": {"stopReason": "end_turn", "usage": {}}})
        elif "CASE_EXHAUST" in text:
            emit({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "agy-retry-1", "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "\n⚠ INTERNAL (code 500): persistent outage\n"}}}})
            emit({"jsonrpc": "2.0", "id": mid, "result": {"stopReason": "end_turn", "usage": {}}})
"#;
        std::fs::write(&fake, script).unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();

        let never = || false;
        let none_msg = || None;
        let run_case = |prompt: &str| {
            let agy = Agy::new(
                "gemini-4-neon-medium",
                &dir.path().to_string_lossy(),
                &json!({"binary": fake.to_string_lossy(), "retry_ms": 10}),
            );
            let mut events = Vec::new();
            let req = BackendRequest {
                prompt,
                session: None,
                system: None,
                plan_mode: false,
                protocol: None,
                fork: false,
                cost_total_micro_usd: 0,
                turn: 1,
                stopped: &never,
                next_message: &none_msg,
                woken: false,
            };
            let res = pollster::block_on(agy.run(req, &mut |e| {
                events.push(e);
                true
            }));
            (res, events)
        };

        // (a) Mid-turn NOT_FOUND (404) after a tool call -> continuation prompt succeeds, banner hidden.
        let (res_a, ev_a) = run_case("CASE_POST_TOOL");
        assert_eq!(res_a.unwrap(), BackendEnd::Done);
        assert!(ev_a.iter().any(|e| matches!(e, Event::TextDelta { text } if text.contains("CONTINUED_AFTER_404"))), "{ev_a:?}");
        assert!(!ev_a.iter().any(|e| matches!(e, Event::TextDelta { text } if text.contains("NOT_FOUND"))), "banner leaked: {ev_a:?}");

        // (b) Pre-tool UNAVAILABLE (503) -> original prompt retried and succeeds.
        let (res_b, ev_b) = run_case("CASE_PRE_TOOL");
        assert_eq!(res_b.unwrap(), BackendEnd::Done);
        assert!(ev_b.iter().any(|e| matches!(e, Event::TextDelta { text } if text.contains("RETRIED_ORIGINAL_PROMPT"))), "{ev_b:?}");
        assert!(!ev_b.iter().any(|e| matches!(e, Event::TextDelta { text } if text.contains("UNAVAILABLE"))), "banner leaked: {ev_b:?}");

        // (c) Exhausted retries -> emits Event::Error and returns Err.
        let (res_c, ev_c) = run_case("CASE_EXHAUST");
        assert!(res_c.is_err(), "exhausted retries must return Err");
        assert!(ev_c.iter().any(|e| matches!(e, Event::Error { message, .. } if message.contains("INTERNAL (code 500)"))), "expected Event::Error: {ev_c:?}");
    }
}
