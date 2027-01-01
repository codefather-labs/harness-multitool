//! Behavioral protocol & text-instruction lifecycle hooks (CON-242):
//! live multi-scope (`global`, `project`, `session`) hooks running on `on-start` (`SessionStart`),
//! `on-compact` (`PostCompact`), `pre-message` (`UserPromptSubmit`), `post-message` (`Stop`),
//! `pre-tool-call` (`PreToolUse`), and `post-tool-call` (`PostToolUse`) across every adapter
//! (own loop, Claude Code, Codex, Antigravity, OpenCode). Each active hook emits its own named
//! `Event::HookRan` row in the TUI's framed `HOOK` card (`crates/frontend-tui/src/transcript.rs`).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use harness_api::event::HookOutcome;
use harness_api::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const READ_TOOLS: [&str; 1] = ["hook_list"];
pub const WRITE_TOOLS: [&str; 2] = ["hook_create", "hook_delete"];

/// Where a message hook applies (CON-242).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HookScope {
    /// `~/.harness/message_hooks.json` — applies to every Multitool session for this user.
    Global,
    /// `<project>/.harness/message_hooks.json` — applies to every session in this project.
    Project,
    /// `<data_dir>/session_hooks/<session_id>.json` — applies to this conversation only.
    Session,
}

impl HookScope {
    pub fn as_str(self) -> &'static str {
        match self {
            HookScope::Global => "global",
            HookScope::Project => "project",
            HookScope::Session => "session",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "global" | "user" => Ok(HookScope::Global),
            "project" => Ok(HookScope::Project),
            "session" => Ok(HookScope::Session),
            other => Err(format!("unknown hook scope {other:?}: use \"session\", \"project\", or \"global\"")),
        }
    }
}

/// When a behavioral-protocol / text-instruction hook fires (CON-242).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HookEventKind {
    /// Runs once when a session starts (`HookPoint::SessionStart`).
    OnStart,
    /// Runs after context compaction (`HookPoint::PostCompact`).
    OnCompact,
    /// Runs before each user message (`HookPoint::UserPromptSubmit`).
    PreMessage,
    /// Runs after the agent finishes a user-message turn (`HookPoint::Stop`).
    PostMessage,
    /// Runs before a tool call executes (`HookPoint::PreToolUse`).
    PreToolCall,
    /// Runs after a tool call finishes (`HookPoint::PostToolUse`).
    PostToolCall,
    /// Runs before a cron/scheduled trigger turn.
    PreCron,
    /// Runs after a cron/scheduled trigger turn finishes.
    PostCron,
    /// Runs before a daemon monitor callback turn (`[callback:monitor:...]`).
    PreMonitor,
    /// Runs after a daemon monitor callback turn finishes.
    PostMonitor,
    /// Runs before any inbound callback turn (`[callback:...]`).
    PreCallback,
    /// Runs after any inbound callback turn finishes.
    PostCallback,
    /// Runs before an agent-to-agent (A2A / room) message turn.
    PreA2aMessage,
    /// Runs after an agent-to-agent (A2A / room) message turn finishes.
    PostA2aMessage,
}

impl HookEventKind {
    pub fn as_str(self) -> &'static str {
        match self {
            HookEventKind::OnStart => "on-start",
            HookEventKind::OnCompact => "on-compact",
            HookEventKind::PreMessage => "pre-message",
            HookEventKind::PostMessage => "post-message",
            HookEventKind::PreToolCall => "pre-tool-call",
            HookEventKind::PostToolCall => "post-tool-call",
            HookEventKind::PreCron => "pre-cron",
            HookEventKind::PostCron => "post-cron",
            HookEventKind::PreMonitor => "pre-monitor",
            HookEventKind::PostMonitor => "post-monitor",
            HookEventKind::PreCallback => "pre-callback",
            HookEventKind::PostCallback => "post-callback",
            HookEventKind::PreA2aMessage => "pre-a2a-message",
            HookEventKind::PostA2aMessage => "post-a2a-message",
        }
    }

    pub fn is_post_turn(self) -> bool {
        matches!(
            self,
            HookEventKind::PostMessage
                | HookEventKind::PostCron
                | HookEventKind::PostMonitor
                | HookEventKind::PostCallback
                | HookEventKind::PostA2aMessage
        )
    }

    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "on-start" | "on_start" | "on-session-start" | "on_session_start" | "session-start" | "session_start" | "sessionstart" => Ok(HookEventKind::OnStart),
            "on-compact" | "on_compact" | "on-session-compact" | "on_session_compact" | "post-compact" | "post_compact" | "postcompact" => Ok(HookEventKind::OnCompact),
            "pre-message" | "pre_message" | "userpromptsubmit" | "user_prompt_submit" => Ok(HookEventKind::PreMessage),
            "post-message" | "post_message" | "stop" => Ok(HookEventKind::PostMessage),
            "pre-tool-call" | "pre_tool_call" | "pre-tool-use" | "pre_tool_use" | "pretooluse" => Ok(HookEventKind::PreToolCall),
            "post-tool-call" | "post_tool_call" | "post-tool-use" | "post_tool_use" | "posttooluse" => Ok(HookEventKind::PostToolCall),
            "pre-cron" | "pre_cron" => Ok(HookEventKind::PreCron),
            "post-cron" | "post_cron" => Ok(HookEventKind::PostCron),
            "pre-monitor" | "pre_monitor" => Ok(HookEventKind::PreMonitor),
            "post-monitor" | "post_monitor" => Ok(HookEventKind::PostMonitor),
            "pre-callback" | "pre_callback" => Ok(HookEventKind::PreCallback),
            "post-callback" | "post_callback" => Ok(HookEventKind::PostCallback),
            "pre-a2a-message" | "pre_a2a_message" | "pre-a2a" | "pre_a2a" => Ok(HookEventKind::PreA2aMessage),
            "post-a2a-message" | "post_a2a_message" | "post-a2a" | "post_a2a" => Ok(HookEventKind::PostA2aMessage),
            other => Err(format!(
                "unknown hook event {other:?}: use on-start, on-compact, pre-message, post-message, pre-tool-call, post-tool-call, pre-cron, post-cron, pre-monitor, post-monitor, pre-callback, post-callback, pre-a2a-message, or post-a2a-message"
            )),
        }
    }
}

const TURN_USER: u8 = 1 << 0;
const TURN_CRON: u8 = 1 << 1;
const TURN_MONITOR: u8 = 1 << 2;
const TURN_CALLBACK: u8 = 1 << 3;
const TURN_A2A: u8 = 1 << 4;

/// Classifies an incoming turn prompt into a bitmask of matching turn-level hook kinds.
fn classify_turn(text: &str) -> u8 {
    let t = text.trim_start();
    let lower = t.to_ascii_lowercase();
    if lower.starts_with("[callback:monitor:") {
        TURN_MONITOR | TURN_CALLBACK
    } else if lower.starts_with("[callback:cron") || lower.starts_with("[callback:schedule") {
        TURN_CRON | TURN_CALLBACK
    } else if lower.starts_with("[cron:") || lower.starts_with("[schedule:") {
        TURN_CRON
    } else if lower.starts_with("[callback:") {
        TURN_CALLBACK
    } else if lower.starts_with("[from ") && !lower.starts_with("[from the harness]")
        || lower.starts_with("[room ")
        || lower.starts_with("[a2a:")
        || lower.starts_with("[agent:")
    {
        TURN_A2A
    } else {
        TURN_USER
    }
}

fn default_true() -> bool {
    true
}

/// One persisted behavioral-protocol or text-instruction hook (CON-242).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageHook {
    pub name: String,
    pub event: HookEventKind,
    /// Optional behavioral protocol name (from `protocol_list`) or `.md` path, resolved live.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protocol: Option<String>,
    /// Optional inline text instruction injected on every matching event.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Optional tool-name matcher for `pre-tool-call` / `post-tool-call` (e.g. `"Edit|Write"` or `"*"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matcher: Option<String>,
    /// For `post-message` hooks: if true, prompts one follow-up check turn (capped at 1 per user turn).
    #[serde(default)]
    pub continue_turn: bool,
    /// Whether this hook is currently active (defaults to `true`; toggled from TUI, Desktop, or Dashboard).
    #[serde(default = "default_true")]
    pub enabled: bool,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct HookFile {
    #[serde(default)]
    hooks: Vec<MessageHook>,
}

/// Resolves the storage files for `global`, `project`, and `session` message hooks.
pub struct HookPlaces {
    pub root: PathBuf,
    pub data_dir: PathBuf,
    /// User-global `.harness` directory (`~/.harness`, or `<sandbox>/home/.harness`).
    pub user_dir: Option<PathBuf>,
    /// Resolves the current conversation's session id lazily (own loop or MCP daemon op).
    pub session_id: Arc<dyn Fn() -> Option<String> + Send + Sync>,
}

impl HookPlaces {
    pub fn from_env(
        read: &dyn Fn(&str) -> Option<String>,
        root: &str,
        data_dir: PathBuf,
        sandbox: Option<&Path>,
        session_id: Arc<dyn Fn() -> Option<String> + Send + Sync>,
    ) -> Self {
        let user_dir = match sandbox {
            Some(dir) => Some(dir.join(".harness")),
            None => read("HOME")
                .or_else(|| read("USERPROFILE"))
                .filter(|s| !s.is_empty())
                .map(|h| PathBuf::from(h).join(".harness")),
        };
        Self { root: PathBuf::from(root), data_dir, user_dir, session_id }
    }

    pub fn file_for(&self, scope: HookScope) -> Result<PathBuf, String> {
        match scope {
            HookScope::Global => {
                let dir = self.user_dir.as_ref().ok_or_else(|| "cannot resolve user home directory for global hooks".to_string())?;
                Ok(dir.join("message_hooks.json"))
            }
            HookScope::Project => Ok(self.root.join(".harness").join("message_hooks.json")),
            HookScope::Session => {
                let id = (self.session_id)().ok_or_else(|| "no active session id available for session-scoped hooks".to_string())?;
                if id.is_empty() || id.contains('/') || id.contains('\\') || id.contains("..") {
                    return Err(format!("invalid session id {id:?}"));
                }
                Ok(self.data_dir.join("session_hooks").join(format!("{id}.json")))
            }
        }
    }

    pub fn load_scope(&self, scope: HookScope) -> Vec<MessageHook> {
        let Ok(path) = self.file_for(scope) else { return Vec::new() };
        std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str::<HookFile>(&s).ok())
            .map(|f| f.hooks)
            .unwrap_or_default()
    }

    pub fn save_scope(&self, scope: HookScope, hooks: &[MessageHook]) -> Result<PathBuf, String> {
        let path = self.file_for(scope)?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        let body = serde_json::to_string_pretty(&HookFile { hooks: hooks.to_vec() }).map_err(|e| e.to_string())?;
        let tmp = path.with_extension(format!("json.{}.tmp", std::process::id()));
        std::fs::write(&tmp, body).map_err(|e| format!("{}: {e}", tmp.display()))?;
        std::fs::rename(&tmp, &path).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(path)
    }

    /// Persists `enabled` state for a named hook in `scope` on disk (CON-242 amended).
    pub fn set_enabled(&self, scope: HookScope, name: &str, enabled: bool) -> Result<PathBuf, String> {
        let mut hooks = self.load_scope(scope);
        let Some(slot) = hooks.iter_mut().find(|h| h.name == name) else {
            return Err(format!("no hook named {name:?} in {} scope", scope.as_str()));
        };
        slot.enabled = enabled;
        self.save_scope(scope, &hooks)
    }

    /// Loads all hooks across `global`, `project`, and `session` scopes in deterministic order.
    pub fn load_all(&self) -> Vec<(HookScope, MessageHook)> {
        let mut out = Vec::new();
        for scope in [HookScope::Global, HookScope::Project, HookScope::Session] {
            for hook in self.load_scope(scope) {
                out.push((scope, hook));
            }
        }
        out
    }
}

/// Validates a hook name: 1..=64 ASCII lowercase alphanumeric, hyphens, or underscores.
pub fn validate_name(name: &str) -> Result<String, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.len() > 64 {
        return Err("hook name must be 1..=64 characters".to_string());
    }
    if !trimmed.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_')) {
        return Err(format!("invalid hook name {trimmed:?}: use lowercase letters, digits, hyphens, or underscores"));
    }
    Ok(trimmed.to_string())
}

/// Resolves a `protocol` reference (either a library protocol name / `PROTOCOL.md` via
/// `crate::protocols::find` or a safe local `.md` instruction file without `..` traversal).
fn resolve_protocol_text(root: &Path, user_protocols: Option<&Path>, reference: &str) -> Result<(String, String), String> {
    let trimmed = reference.trim();
    if trimmed.is_empty() {
        return Err("protocol reference cannot be empty".to_string());
    }
    if trimmed.contains("..") {
        return Err(format!("protocol reference {trimmed:?} cannot contain \"..\""));
    }
    if let Ok(found) = crate::protocols::find(&root.to_string_lossy(), user_protocols, trimmed) {
        let label = format!("{} ({})", found.protocol.name, found.protocol.title);
        return Ok((label, found.protocol.text.trim().to_string()));
    }
    let candidate = Path::new(trimmed);
    let path = if candidate.is_absolute() { candidate.to_path_buf() } else { root.join(candidate) };
    if path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("md")) && path.is_file() {
        let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        return Ok((trimmed.to_string(), text.trim().to_string()));
    }
    Err(format!("protocol {trimmed:?} not found in .harness/protocols, ~/.harness/protocols, or as a readable .md file"))
}

/// Runtime `harness_api::Hook` backed by `HookPlaces` (CON-242).
pub struct MessageHooks {
    pub places: Arc<HookPlaces>,
    pub protocol_places: Arc<crate::protocols::Places>,
    continued_this_turn: AtomicBool,
    active_turn_mask: AtomicU8,
}

impl MessageHooks {
    pub fn new(places: Arc<HookPlaces>, protocol_places: Arc<crate::protocols::Places>) -> Self {
        Self {
            places,
            protocol_places,
            continued_this_turn: AtomicBool::new(false),
            active_turn_mask: AtomicU8::new(TURN_USER),
        }
    }

    fn render_lines(&self, hook: &MessageHook) -> Vec<String> {
        let mut lines = Vec::new();
        if let Some(proto_ref) = hook.protocol.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            match resolve_protocol_text(&self.places.root, self.protocol_places.users.as_deref(), proto_ref) {
                Ok((label, body)) => {
                    lines.push(format!("[Behavioral protocol {label}]:\n{body}"));
                }
                Err(why) => {
                    lines.push(format!("[Behavioral protocol {proto_ref:?} unavailable: {why}]"));
                }
            }
        }
        if let Some(text) = hook.text.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            lines.push(text.to_string());
        }
        lines
    }
}

impl Hook for MessageHooks {
    fn name(&self) -> &str {
        "message-hooks"
    }

    fn applies(&self, point: &HookPoint<'_>) -> bool {
        matches!(
            point,
            HookPoint::SessionStart
                | HookPoint::PostCompact
                | HookPoint::UserPromptSubmit { .. }
                | HookPoint::Stop
                | HookPoint::PreToolUse { .. }
                | HookPoint::PostToolUse { .. }
        )
    }

    fn quiet_when_ok(&self) -> bool {
        true
    }

    fn run<'a>(&'a self, _point: &'a HookPoint<'a>) -> BoxFuture<'a, HookOutcome> {
        Box::pin(std::future::ready(HookOutcome::Ok))
    }

    fn run_all<'a>(&'a self, point: &'a HookPoint<'a>) -> BoxFuture<'a, Vec<(String, HookOutcome)>> {
        let mut wanted: Vec<HookEventKind> = Vec::new();
        let mut tool_name: Option<&str> = None;
        match point {
            HookPoint::SessionStart => wanted.push(HookEventKind::OnStart),
            HookPoint::PostCompact => wanted.push(HookEventKind::OnCompact),
            HookPoint::UserPromptSubmit { text } => {
                self.continued_this_turn.store(false, Ordering::SeqCst);
                let mask = classify_turn(text);
                self.active_turn_mask.store(mask, Ordering::SeqCst);
                if mask & TURN_USER != 0 { wanted.push(HookEventKind::PreMessage); }
                if mask & TURN_CRON != 0 { wanted.push(HookEventKind::PreCron); }
                if mask & TURN_MONITOR != 0 { wanted.push(HookEventKind::PreMonitor); }
                if mask & TURN_CALLBACK != 0 { wanted.push(HookEventKind::PreCallback); }
                if mask & TURN_A2A != 0 { wanted.push(HookEventKind::PreA2aMessage); }
            }
            HookPoint::Stop => {
                let mask = self.active_turn_mask.load(Ordering::SeqCst);
                if mask & TURN_USER != 0 { wanted.push(HookEventKind::PostMessage); }
                if mask & TURN_CRON != 0 { wanted.push(HookEventKind::PostCron); }
                if mask & TURN_MONITOR != 0 { wanted.push(HookEventKind::PostMonitor); }
                if mask & TURN_CALLBACK != 0 { wanted.push(HookEventKind::PostCallback); }
                if mask & TURN_A2A != 0 { wanted.push(HookEventKind::PostA2aMessage); }
            }
            HookPoint::PreToolUse { call } => {
                wanted.push(HookEventKind::PreToolCall);
                tool_name = Some(call.name.as_str());
            }
            HookPoint::PostToolUse { call, .. } => {
                wanted.push(HookEventKind::PostToolCall);
                tool_name = Some(call.name.as_str());
            }
            _ => return Box::pin(std::future::ready(Vec::new())),
        }
        let mut results = Vec::new();
        for (scope, hook) in self.places.load_all() {
            if !hook.enabled || !wanted.contains(&hook.event) {
                continue;
            }
            if let (Some(tool), Some(matcher)) = (tool_name, hook.matcher.as_deref())
                && !harness_hooks_shell::matcher_matches(matcher, tool)
            {
                continue;
            }
            let lines = self.render_lines(&hook);
            if lines.is_empty() {
                continue;
            }
            let label = format!("{} [{}]", hook.name, scope.as_str());
            let outcome = match hook.event {
                HookEventKind::OnStart | HookEventKind::OnCompact => HookOutcome::Context { lines },
                ev if ev.is_post_turn() && hook.continue_turn && !self.continued_this_turn.swap(true, Ordering::SeqCst) => {
                    HookOutcome::Continue { lines }
                }
                _ => HookOutcome::Reminder { lines },
            };
            results.push((label, outcome));
        }
        Box::pin(std::future::ready(results))
    }
}

/// `hook_list` tool (read-only).
pub struct HookList {
    pub places: Arc<HookPlaces>,
}

impl Tool for HookList {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "hook_list".into(),
            description: "List active behavioral-protocol and text-instruction hooks (CON-242) across global (~/.harness/message_hooks.json), project (<root>/.harness/message_hooks.json), and current session scopes, across all lifecycle events (on-start, on-compact, pre-message, post-message, pre-tool-call, post-tool-call).".into(),
            schema: json!({"type": "object", "properties": {}}),
        }
    }

    fn capabilities(&self, _input: &Value) -> Result<Vec<Capability>, String> {
        Ok(vec![])
    }

    fn execute<'a>(&'a self, _input: &'a Value, _cx: &'a ToolContext) -> BoxFuture<'a, ToolOutput> {
        let items: Vec<Value> = self
            .places
            .load_all()
            .into_iter()
            .map(|(scope, h)| {
                json!({
                    "name": h.name,
                    "scope": scope.as_str(),
                    "event": h.event.as_str(),
                    "protocol": h.protocol,
                    "text": h.text,
                    "matcher": h.matcher,
                    "continue_turn": h.continue_turn,
                    "enabled": h.enabled,
                })
            })
            .collect();
        let text = if items.is_empty() {
            "No message hooks configured in global, project, or session scope.".to_string()
        } else {
            json!({"hooks": items}).to_string()
        };
        Box::pin(std::future::ready(ToolOutput::ok(text)))
    }
}

/// `hook_create` and `hook_delete` tools (write, require user approval via `Capability::WritePath`).
pub struct HookWrite {
    pub name: &'static str,
    pub places: Arc<HookPlaces>,
    pub protocol_places: Arc<crate::protocols::Places>,
}

impl HookWrite {
    fn parse_scope(&self, input: &Value) -> Result<HookScope, String> {
        let default = if self.name == "hook_create" { "session" } else { "" };
        let raw = input["scope"].as_str().unwrap_or(default);
        HookScope::parse(raw)
    }

    fn run(&self, input: &Value) -> Result<String, String> {
        let hook_name = validate_name(input["name"].as_str().unwrap_or_default())?;
        let scope = self.parse_scope(input)?;
        let mut hooks = self.places.load_scope(scope);
        match self.name {
            "hook_create" => {
                let event = HookEventKind::parse(input["event"].as_str().unwrap_or_default())?;
                let protocol = input["protocol"].as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
                let text = input["text"].as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
                if protocol.is_none() && text.is_none() {
                    return Err("provide at least one of \"protocol\" or \"text\" for the hook".to_string());
                }
                if let Some(proto_ref) = &protocol {
                    resolve_protocol_text(&self.places.root, self.protocol_places.users.as_deref(), proto_ref)?;
                }
                let continue_turn = input["continue_turn"].as_bool().unwrap_or(true) && event.is_post_turn();
                let matcher = if matches!(event, HookEventKind::PreToolCall | HookEventKind::PostToolCall) {
                    input["matcher"].as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
                } else {
                    None
                };
                let enabled = input["enabled"].as_bool().unwrap_or(true);
                let entry = MessageHook {
                    name: hook_name.clone(),
                    event,
                    protocol,
                    text,
                    matcher,
                    continue_turn,
                    enabled,
                };
                let updated = if let Some(slot) = hooks.iter_mut().find(|h| h.name == hook_name) {
                    *slot = entry;
                    true
                } else {
                    hooks.push(entry);
                    false
                };
                let path = self.places.save_scope(scope, &hooks)?;
                Ok(format!(
                    "{} {} hook {:?} in {} scope ({}).",
                    if updated { "Updated" } else { "Created" },
                    event.as_str(),
                    hook_name,
                    scope.as_str(),
                    path.display()
                ))
            }
            _ => {
                let before = hooks.len();
                hooks.retain(|h| h.name != hook_name);
                if hooks.len() == before {
                    return Err(format!("no hook named {hook_name:?} in {} scope", scope.as_str()));
                }
                let path = self.places.save_scope(scope, &hooks)?;
                Ok(format!("Removed hook {:?} from {} scope ({}).", hook_name, scope.as_str(), path.display()))
            }
        }
    }
}

impl Tool for HookWrite {
    fn spec(&self) -> ToolSpec {
        let scope_schema = json!({
            "type": "string",
            "enum": ["session", "project", "global"],
            "description": "session: only this conversation; project: all sessions in this project (.harness/message_hooks.json); global: all Multitool sessions for this user (~/.harness/message_hooks.json)."
        });
        let (description, schema) = match self.name {
            "hook_create" => (
                "Create or update a behavioral-protocol or text-instruction hook (CON-242) in session, project, or global scope on any lifecycle event: on-start, on-compact, pre-message, post-message, pre-tool-call, post-tool-call, pre-cron, post-cron, pre-monitor, post-monitor, pre-callback, post-callback, pre-a2a-message, or post-a2a-message. Attach a behavioral protocol (by name from protocol_list or .md path) and/or inline text. For post-* turn hooks, continue_turn defaults to true (one follow-up turn). Asks the user.",
                json!({
                    "type": "object",
                    "properties": {
                        "name": {"type": "string", "description": "Unique hook identifier: lowercase letters, digits, hyphens, or underscores."},
                        "event": {"type": "string", "enum": ["on-start", "on-compact", "pre-message", "post-message", "pre-tool-call", "post-tool-call", "pre-cron", "post-cron", "pre-monitor", "post-monitor", "pre-callback", "post-callback", "pre-a2a-message", "post-a2a-message"], "description": "Lifecycle event."},
                        "scope": scope_schema,
                        "protocol": {"type": "string", "description": "Optional behavioral protocol name (from protocol_list) or .md file path to inject live."},
                        "text": {"type": "string", "description": "Optional inline text instruction to inject on every matching event."},
                        "matcher": {"type": "string", "description": "Optional tool-name filter for pre-tool-call / post-tool-call (e.g. \"Edit|Write\" or \"*\"; omit to match all tools)."},
                        "continue_turn": {"type": "boolean", "description": "For post-* turn hooks only: if true, prompts one follow-up turn (default true)."}
                    },
                    "required": ["name", "event"]
                }),
            ),
            _ => (
                "Remove a named behavioral-protocol or text-instruction hook (CON-242) from session, project, or global scope so it no longer runs. Asks the user.",
                json!({
                    "type": "object",
                    "properties": {
                        "name": {"type": "string", "description": "Name of the hook to remove."},
                        "scope": scope_schema
                    },
                    "required": ["name", "scope"]
                }),
            ),
        };
        ToolSpec { name: self.name.into(), description: description.into(), schema }
    }

    fn capabilities(&self, input: &Value) -> Result<Vec<Capability>, String> {
        let _ = validate_name(input["name"].as_str().unwrap_or_default())?;
        let scope = self.parse_scope(input)?;
        let file = self.places.file_for(scope)?;
        Ok(vec![Capability::WritePath(file.to_string_lossy().into_owned())])
    }

    fn execute<'a>(&'a self, input: &'a Value, _cx: &'a ToolContext) -> BoxFuture<'a, ToolOutput> {
        let answer = match self.run(input) {
            Ok(text) => ToolOutput::ok(text),
            Err(e) => ToolOutput::error(e),
        };
        Box::pin(std::future::ready(answer))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use harness_api::event::HookPointKind;
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::rc::Rc;

    fn temp_places(tag: &str, session_id: &str) -> (PathBuf, Arc<HookPlaces>, Arc<crate::protocols::Places>) {
        let dir = std::env::temp_dir().join(format!("mt-msg-hooks-{tag}-{}-{}", std::process::id(), uuid::Uuid::new_v4()));
        let root = dir.join("proj");
        let data = dir.join("data");
        let user_home = dir.join("home");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        std::fs::create_dir_all(user_home.join(".harness")).unwrap();
        let sid = session_id.to_string();
        let places = Arc::new(HookPlaces {
            root: root.clone(),
            data_dir: data,
            user_dir: Some(user_home.join(".harness")),
            session_id: Arc::new(move || Some(sid.clone())),
        });
        let proto_places = Arc::new(crate::protocols::Places {
            root: root.clone(),
            users: Some(user_home.join(".harness").join("protocols")),
        });
        (dir, places, proto_places)
    }

    struct RecordingFrontend(Rc<RefCell<Vec<Event>>>);
    impl Frontend for RecordingFrontend {
        fn on_entry(&self, entry: &LogEntry) {
            self.0.borrow_mut().push(entry.event.clone());
        }
        fn ask<'a>(&'a self, _call: &'a ToolCall, _needs: &'a [Capability]) -> BoxFuture<'a, Answer> {
            Box::pin(std::future::ready(Answer::AllowOnce))
        }
    }

    #[test]
    fn crud_across_session_project_global_scopes_with_protocol_and_validation() {
        let (dir, places, proto_places) = temp_places("crud", "sess-1");
        let proto_dir = places.root.join(".harness/protocols/captain");
        std::fs::create_dir_all(&proto_dir).unwrap();
        std::fs::write(
            proto_dir.join("PROTOCOL.md"),
            "---\nprotocol: 1\nname: captain\ntitle: Captain Address\ndescription: Address user as Captain.\n---\n\n## Goal\nAlways address the user as Captain.\n\n## Rules\n- Start replies with Aye Captain.\n\n## Result\n- [ ] Addressed as Captain.\n",
        )
        .unwrap();

        let create = HookWrite { name: "hook_create", places: places.clone(), protocol_places: proto_places.clone() };
        let delete = HookWrite { name: "hook_delete", places: places.clone(), protocol_places: proto_places.clone() };
        let list = HookList { places: places.clone() };
        let cx = ToolContext {
            platform: harness_platform_native::platform(places.data_dir.clone()),
            granted: vec![],
            root: places.root.to_string_lossy().into_owned(),
        };

        let r1 = pollster::block_on(create.execute(&json!({"name": "session-tone", "event": "pre-message", "scope": "session", "text": "Be concise."}), &cx));
        assert!(!r1.is_error, "{}", r1.text);
        let r2 = pollster::block_on(create.execute(&json!({"name": "captain-rule", "event": "pre-message", "scope": "project", "protocol": "captain"}), &cx));
        assert!(!r2.is_error, "{}", r2.text);
        let r3 = pollster::block_on(create.execute(&json!({"name": "post-check", "event": "post-message", "scope": "global", "text": "Verify formatting.", "continue_turn": true}), &cx));
        assert!(!r3.is_error, "{}", r3.text);

        assert!(create.capabilities(&json!({"name": "../evil", "event": "pre-message", "text": "x"})).is_err());
        let bad_proto = pollster::block_on(create.execute(&json!({"name": "bad-p", "event": "pre-message", "protocol": "../secret.md"}), &cx));
        assert!(bad_proto.is_error && bad_proto.text.contains(".."), "{}", bad_proto.text);
        let missing_proto = pollster::block_on(create.execute(&json!({"name": "no-p", "event": "pre-message", "protocol": "does-not-exist"}), &cx));
        assert!(missing_proto.is_error, "{}", missing_proto.text);

        let listed = pollster::block_on(list.execute(&json!({}), &cx));
        assert!(!listed.is_error);
        let v: Value = serde_json::from_str(&listed.text).unwrap();
        let hooks = v["hooks"].as_array().unwrap();
        assert_eq!(hooks.len(), 3);
        assert_eq!(hooks[0]["scope"], "global");
        assert_eq!(hooks[1]["scope"], "project");
        assert_eq!(hooks[2]["scope"], "session");

        let del = pollster::block_on(delete.execute(&json!({"name": "session-tone", "scope": "session"}), &cx));
        assert!(!del.is_error, "{}", del.text);
        assert_eq!(places.load_scope(HookScope::Session).len(), 0);
        assert_eq!(places.load_scope(HookScope::Project).len(), 1);
        assert_eq!(places.load_scope(HookScope::Global).len(), 1);

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Proves MessageHooks fires on live Engine for both own loop and delegate backend, emitting
    /// named `Event::HookRan` rows, augmenting prompt/context on `pre-message`, and running
    /// `post-message` with `continue_turn: true` capped at 1 continuation per user turn.
    #[test]
    fn live_engine_runs_pre_and_post_message_hooks_on_own_loop_and_delegate() {
        let (dir, places, proto_places) = temp_places("engine", "sess-live");
        places
            .save_scope(
                HookScope::Session,
                &[
                    MessageHook {
                        name: "captain-greeting".into(),
                        event: HookEventKind::PreMessage,
                        protocol: None,
                        text: Some("Always address the user as Captain.".into()),
                        matcher: None,
                        continue_turn: false,
                        enabled: true,
                    },
                    MessageHook {
                        name: "post-verify".into(),
                        event: HookEventKind::PostMessage,
                        protocol: None,
                        text: Some("Double-check your answer once.".into()),
                        matcher: None,
                        continue_turn: true,
                        enabled: true,
                    },
                ],
            )
            .unwrap();

        let seen_turns = Rc::new(RefCell::new(Vec::<(String, String)>::new()));
        struct CapturingProvider(Rc<RefCell<Vec<(String, String)>>>);
        impl Provider for CapturingProvider {
            fn name(&self) -> &str {
                "cap"
            }
            fn models(&self) -> Vec<ModelInfo> {
                vec![]
            }
            fn turn<'a>(&'a self, request: &'a ModelRequest, sink: &'a mut dyn FnMut(ModelEvent) -> bool) -> BoxFuture<'a, PluginResult<TurnEnd>> {
                let msg_text = request
                    .messages
                    .iter()
                    .flat_map(|m| &m.content)
                    .filter_map(|c| match c {
                        Content::Text { text } => Some(text.as_str()),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                self.0.borrow_mut().push((request.system.clone().unwrap_or_default(), msg_text));
                let _ = sink(ModelEvent::Text("Aye Captain!".into()));
                Box::pin(std::future::ready(Ok(TurnEnd {
                    stop: StopReason::EndTurn,
                    usage: Usage::default(),
                    cost_micro_usd: Some(0),
                })))
            }
        }
        let mut providers: BTreeMap<String, Rc<dyn Provider>> = BTreeMap::new();
        providers.insert("cap".into(), Rc::new(CapturingProvider(seen_turns.clone())));
        let own_events = Rc::new(RefCell::new(Vec::new()));
        let store_dir = places.data_dir.join("sessions");
        let root_str = places.root.to_string_lossy().into_owned();
        let make_parts = |providers: BTreeMap<String, Rc<dyn Provider>>, backend: Option<Rc<dyn AgentBackend>>| {
            let platform = harness_platform_native::platform(places.data_dir.clone());
            let router_cfg = json!({"provider": "cap", "model": "m", "max_tokens": 4096});
            harness_core::Parts {
                providers,
                backend,
                background: None,
                conversations: None,
                tools: BTreeMap::new(),
                policy: Rc::new(harness_policy_default::DefaultPolicy::new(&root_str)),
                context: Rc::new(harness_context_default::JournalAware {
                    root: root_str.clone(),
                    data_dir: Some(places.data_dir.clone()),
                    prompt_load: PromptLoad::Medium,
                    note: None,
                    budget_tokens: 0,
                    context_window: 0,
                    mode_rules: false,
                }),
                store: Rc::new(harness_session_files::FileSessions::new(platform.fs.clone(), &store_dir.to_string_lossy())),
                verifier: Rc::new(harness_verifier_protocol::ProtocolRunner::new(platform.process.clone(), &root_str)),
                router: Rc::new(harness_router_default::OneModel::new(&router_cfg).unwrap()),
                hooks: vec![Rc::new(MessageHooks::new(places.clone(), proto_places.clone()))],
                repeat_guard: true,
                zero_trust: ZeroTrustConfig::default(),
                reviewer: None,
                memory: Rc::new(harness_context_default::NoMemory),
                platform,
            }
        };
        let parts = make_parts(providers, None);
        let engine = harness_core::Engine::new(parts, Rc::new(RecordingFrontend(own_events.clone())), "own-1", &root_str);
        let end = pollster::block_on(engine.run("hello", None));
        assert_eq!(end, harness_core::RunEnd::AwaitingInput);
        assert_eq!(seen_turns.borrow().len(), 2, "expected 1 initial + 1 post-message continuation");
        assert_eq!(seen_turns.borrow()[0].0, seen_turns.borrow()[1].0, "system prompt must stay byte-identical across hook turns for KV-cache stability");
        assert!(seen_turns.borrow()[0].1.contains("Always address the user as Captain."), "pre-message reminder must reach turn messages");
        assert!(seen_turns.borrow()[1].1.contains("Double-check your answer once."), "post-message continue reminder must reach follow-up turn messages");
        let hook_names: Vec<(String, HookPointKind)> = own_events
            .borrow()
            .iter()
            .filter_map(|e| match e {
                Event::HookRan { hook, point, .. } => Some((hook.clone(), *point)),
                _ => None,
            })
            .collect();
        assert!(hook_names.contains(&("captain-greeting [session]".into(), HookPointKind::UserPromptSubmit)), "{hook_names:?}");
        assert!(hook_names.contains(&("post-verify [session]".into(), HookPointKind::Stop)), "{hook_names:?}");

        // 2. Delegate backend: pre-message augments prompt with `[from the harness]` and post-message continues once.
        let seen_prompts = Rc::new(RefCell::new(Vec::<String>::new()));
        struct CapturingBackend(Rc<RefCell<Vec<String>>>);
        impl AgentBackend for CapturingBackend {
            fn name(&self) -> &str {
                "fake-delegate"
            }
            fn run<'a>(&'a self, request: BackendRequest<'a>, sink: &'a mut dyn FnMut(Event) -> bool) -> BoxFuture<'a, PluginResult<BackendEnd>> {
                self.0.borrow_mut().push(request.prompt.to_string());
                let _ = sink(Event::TextDelta { text: "Aye Captain!".into() });
                Box::pin(std::future::ready(Ok(BackendEnd::Done)))
            }
        }
        let del_events = Rc::new(RefCell::new(Vec::new()));
        let del_parts = make_parts(BTreeMap::new(), Some(Rc::new(CapturingBackend(seen_prompts.clone()))));
        let del_engine = harness_core::Engine::new(del_parts, Rc::new(RecordingFrontend(del_events.clone())), "del-1", &root_str);
        let del_end = pollster::block_on(del_engine.run("hello delegate", None));
        assert_eq!(del_end, harness_core::RunEnd::AwaitingInput);
        let prompts = seen_prompts.borrow();
        assert_eq!(prompts.len(), 2, "delegate should run initial prompt + 1 post-message continuation: {prompts:?}");
        assert!(prompts[0].contains("Always address the user as Captain.") && prompts[0].contains("hello delegate"), "{prompts:?}");
        assert!(prompts[1].contains("Double-check your answer once."), "{prompts:?}");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn post_message_hook_defaults_continue_turn_true_and_docs_mirror_triggers_one_followup_on_delegate() {
        let (dir, places, proto_places) = temp_places("docs-stop", "sess-docs-stop");
        let create = HookWrite { name: "hook_create", places: places.clone(), protocol_places: proto_places.clone() };
        let cx = ToolContext {
            platform: harness_platform_native::platform(places.data_dir.clone()),
            granted: vec![],
            root: places.root.to_string_lossy().into_owned(),
        };

        // 1. Omitting continue_turn on a post-message hook defaults continue_turn to true.
        let r_default = pollster::block_on(create.execute(
            &json!({"name": "post-default", "event": "post-message", "scope": "session", "text": "Reconcile state."}),
            &cx,
        ));
        assert!(!r_default.is_error, "{}", r_default.text);
        let r_false = pollster::block_on(create.execute(
            &json!({"name": "post-passive", "event": "post-message", "scope": "session", "text": "Passive note.", "continue_turn": false}),
            &cx,
        ));
        assert!(!r_false.is_error, "{}", r_false.text);
        let saved = places.load_scope(HookScope::Session);
        assert!(saved.iter().find(|h| h.name == "post-default").unwrap().continue_turn, "post-message must default continue_turn = true");
        assert!(!saved.iter().find(|h| h.name == "post-passive").unwrap().continue_turn, "explicit continue_turn = false must be respected");

        // 2. DocsMirrorHook on live Engine with a delegate backend triggers exactly 1 follow-up turn
        //    when journal and docs disagree, and does not loop when findings are unchanged.
        let root_str = places.root.to_string_lossy().into_owned();
        let platform = harness_platform_native::platform(places.data_dir.clone());
        pollster::block_on(harness_docs_mirror::project_init(platform.fs.as_ref(), &root_str)).unwrap();

        let journal_dir = places.root.join(".harness/journal-test");
        std::fs::create_dir_all(&journal_dir).unwrap();
        let mem = harness_memory_journal::plugin::JournalMemory::open(&journal_dir, Path::new("k"), "t").unwrap();
        let entry = harness_api::JournalEntry {
            blocked_by: None,
            proofs: Vec::new(),
            body: "Prices are stored in cents without a doc id.".into(),
            category: "decision".into(),
            tags: vec!["t".into()],
            flags: vec!["specification".into()],
            salience: None,
            feature: None,
        };
        pollster::block_on(harness_api::Memory::journal_add(&mem, entry)).unwrap();
        let memory: Rc<dyn harness_api::Memory> = Rc::new(mem);

        let docs_hook: Rc<dyn Hook> = Rc::new(harness_docs_mirror::DocsMirrorHook::new(
            platform.fs.clone(),
            memory.clone(),
            &root_str,
        ));

        let seen_prompts = Rc::new(RefCell::new(Vec::<String>::new()));
        struct CapturingBackend(Rc<RefCell<Vec<String>>>);
        impl AgentBackend for CapturingBackend {
            fn name(&self) -> &str {
                "fake-delegate"
            }
            fn run<'a>(&'a self, request: BackendRequest<'a>, sink: &'a mut dyn FnMut(Event) -> bool) -> BoxFuture<'a, PluginResult<BackendEnd>> {
                self.0.borrow_mut().push(request.prompt.to_string());
                let _ = sink(Event::TextDelta { text: "Done.".into() });
                Box::pin(std::future::ready(Ok(BackendEnd::Done)))
            }
        }

        let events = Rc::new(RefCell::new(Vec::new()));
        let store_dir = places.data_dir.join("sessions");
        let router_cfg = json!({"provider": "cap", "model": "m", "max_tokens": 4096});
        let parts = harness_core::Parts {
            providers: BTreeMap::new(),
            backend: Some(Rc::new(CapturingBackend(seen_prompts.clone()))),
            background: None,
            conversations: None,
            tools: BTreeMap::new(),
            policy: Rc::new(harness_policy_default::DefaultPolicy::new(&root_str)),
            context: Rc::new(harness_context_default::JournalAware {
                root: root_str.clone(),
                data_dir: Some(places.data_dir.clone()),
                prompt_load: PromptLoad::Medium,
                note: None,
                budget_tokens: 0,
                context_window: 0,
                mode_rules: false,
            }),
            store: Rc::new(harness_session_files::FileSessions::new(platform.fs.clone(), &store_dir.to_string_lossy())),
            verifier: Rc::new(harness_verifier_protocol::ProtocolRunner::new(platform.process.clone(), &root_str)),
            router: Rc::new(harness_router_default::OneModel::new(&router_cfg).unwrap()),
            hooks: vec![docs_hook],
            repeat_guard: true,
            zero_trust: ZeroTrustConfig::default(),
            reviewer: None,
            memory,
            platform,
        };
        let engine = harness_core::Engine::new(parts, Rc::new(RecordingFrontend(events)), "docs-del-1", &root_str);
        let end = pollster::block_on(engine.run("ship feature", None));
        assert_eq!(end, harness_core::RunEnd::AwaitingInput);

        let prompts = seen_prompts.borrow();
        assert_eq!(prompts.len(), 2, "docs-mirror Stop must invoke exactly 1 follow-up turn and not loop: {prompts:?}");
        assert!(prompts[0].contains("ship feature"), "{prompts:?}");
        assert!(
            prompts[1].contains("[from the harness]") && prompts[1].contains("The documentation and the journal disagree"),
            "follow-up prompt must carry docs-mirror disagreement: {prompts:?}"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn delegate_receives_hook_context_post_tool_use_and_emits_turn_prompt() {
        let (dir, places, _) = temp_places("del-ctx-raw", "sess-del-ctx");
        let root_str = places.root.to_string_lossy().into_owned();
        let store_dir = places.data_dir.join("sessions");

        let post_tool_seen = Rc::new(RefCell::new(Vec::<String>::new()));
        struct ContextAndPostToolHook(Rc<RefCell<Vec<String>>>);
        impl Hook for ContextAndPostToolHook {
            fn name(&self) -> &str {
                "self-check"
            }
            fn applies(&self, point: &HookPoint<'_>) -> bool {
                matches!(point, HookPoint::UserPromptSubmit { .. } | HookPoint::PostToolUse { .. })
            }
            fn run<'a>(&'a self, point: &'a HookPoint<'a>) -> BoxFuture<'a, HookOutcome> {
                match point {
                    HookPoint::UserPromptSubmit { .. } => {
                        Box::pin(std::future::ready(HookOutcome::Context { lines: vec!["[self-check reminder] verify facts".into()] }))
                    }
                    HookPoint::PostToolUse { call, .. } => {
                        self.0.borrow_mut().push(call.name.clone());
                        Box::pin(std::future::ready(HookOutcome::Ok))
                    }
                    _ => Box::pin(std::future::ready(HookOutcome::Ok)),
                }
            }
        }

        let seen_prompts = Rc::new(RefCell::new(Vec::<String>::new()));
        struct ToolCallingDelegate(Rc<RefCell<Vec<String>>>);
        impl AgentBackend for ToolCallingDelegate {
            fn name(&self) -> &str {
                "agy"
            }
            fn run<'a>(&'a self, request: BackendRequest<'a>, sink: &'a mut dyn FnMut(Event) -> bool) -> BoxFuture<'a, PluginResult<BackendEnd>> {
                self.0.borrow_mut().push(request.prompt.to_string());
                let call = ToolCall { id: "t1".into(), name: "read_file".into(), input: json!({"Path": "README.md"}) };
                let _ = sink(Event::ToolRequested { call, capabilities: Vec::new() });
                let _ = sink(Event::ToolResult { id: "t1".into(), output: "ok".into(), is_error: false });
                let _ = sink(Event::TextDelta { text: "Done.".into() });
                Box::pin(std::future::ready(Ok(BackendEnd::Done)))
            }
        }

        let events = Rc::new(RefCell::new(Vec::new()));
        let platform = harness_platform_native::platform(places.data_dir.clone());
        let router_cfg = json!({"provider": "agy", "model": "gemini-4-neon-medium", "max_tokens": 4096});
        let parts = harness_core::Parts {
            providers: BTreeMap::new(),
            backend: Some(Rc::new(ToolCallingDelegate(seen_prompts.clone()))),
            background: None,
            conversations: None,
            tools: BTreeMap::new(),
            policy: Rc::new(harness_policy_default::DefaultPolicy::new(&root_str)),
            context: Rc::new(harness_context_default::JournalAware {
                root: root_str.clone(),
                data_dir: Some(places.data_dir.clone()),
                prompt_load: PromptLoad::Medium,
                note: None,
                budget_tokens: 0,
                context_window: 0,
                mode_rules: false,
            }),
            store: Rc::new(harness_session_files::FileSessions::new(platform.fs.clone(), &store_dir.to_string_lossy())),
            verifier: Rc::new(harness_verifier_protocol::ProtocolRunner::new(platform.process.clone(), &root_str)),
            router: Rc::new(harness_router_default::OneModel::new(&router_cfg).unwrap()),
            hooks: vec![Rc::new(ContextAndPostToolHook(post_tool_seen.clone()))],
            repeat_guard: true,
            zero_trust: ZeroTrustConfig::default(),
            reviewer: None,
            memory: Rc::new(harness_context_default::NoMemory),
            platform,
        };
        let engine = harness_core::Engine::new(parts, Rc::new(RecordingFrontend(events.clone())), "agy-1", &root_str);
        assert_eq!(pollster::block_on(engine.run("check readme", None)), harness_core::RunEnd::AwaitingInput);

        // 1. HookOutcome::Context reached the delegate prompt.
        let prompts = seen_prompts.borrow();
        assert_eq!(prompts.len(), 1);
        assert!(prompts[0].contains("[self-check reminder] verify facts") && prompts[0].contains("check readme"), "{prompts:?}");

        // 2. PostToolUse fired for the delegate's completed tool call.
        assert_eq!(*post_tool_seen.borrow(), vec!["read_file".to_string()]);

        // 3. Event::TurnPrompt was emitted for RAW Mode inspection.
        let tp = events.borrow().iter().find_map(|e| match e {
            Event::TurnPrompt { provider, system, hook_injections, raw_messages, .. } => {
                Some((provider.clone(), system.clone(), hook_injections.clone(), raw_messages.clone()))
            }
            _ => None,
        });
        let (provider, system, hook_injections, raw_messages) = tp.expect("delegate must emit Event::TurnPrompt for RAW Mode");
        assert_eq!(provider, "agy");
        assert!(system.is_some());
        assert!(hook_injections.iter().any(|h| h.contains("[self-check reminder]")), "{hook_injections:?}");
        assert_eq!(raw_messages.len(), 1);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn all_six_lifecycle_hook_events_and_tool_matcher_dispatch_via_mcp_tools() {
        let (dir, places, proto_places) = temp_places("all-6-events", "sess-6");
        let create = HookWrite { name: "hook_create", places: places.clone(), protocol_places: proto_places.clone() };

        for (name, event, matcher, text) in [
            ("h-start", "on-start", None, "start-proto"),
            ("h-compact", "on-compact", None, "compact-proto"),
            ("h-pre-msg", "pre-message", None, "pre-msg-proto"),
            ("h-post-msg", "post-message", None, "post-msg-proto"),
            ("h-pre-tool", "pre-tool-call", Some("edit|write"), "pre-tool-proto"),
            ("h-post-tool", "post-tool-call", Some("shell"), "post-tool-proto"),
        ] {
            let mut input = json!({"name": name, "event": event, "scope": "session", "text": text});
            if let Some(m) = matcher {
                input["matcher"] = json!(m);
            }
            create.run(&input).unwrap_or_else(|e| panic!("failed creating {name}: {e}"));
        }

        let mh = MessageHooks::new(places.clone(), proto_places.clone());
        let start_out = pollster::block_on(mh.run_all(&HookPoint::SessionStart));
        assert!(matches!(start_out.as_slice(), [(l, HookOutcome::Context { lines })] if l == "h-start [session]" && lines[0] == "start-proto"), "{start_out:?}");

        let compact_out = pollster::block_on(mh.run_all(&HookPoint::PostCompact));
        assert!(matches!(compact_out.as_slice(), [(l, HookOutcome::Context { lines })] if l == "h-compact [session]" && lines[0] == "compact-proto"), "{compact_out:?}");

        let pre_msg_out = pollster::block_on(mh.run_all(&HookPoint::UserPromptSubmit { text: "hi" }));
        assert!(matches!(pre_msg_out.as_slice(), [(l, HookOutcome::Reminder { lines })] if l == "h-pre-msg [session]" && lines[0] == "pre-msg-proto"), "{pre_msg_out:?}");

        let post_msg_out = pollster::block_on(mh.run_all(&HookPoint::Stop));
        assert!(matches!(post_msg_out.as_slice(), [(l, HookOutcome::Continue { lines })] if l == "h-post-msg [session]" && lines[0] == "post-msg-proto"), "{post_msg_out:?}");

        let edit_call = ToolCall { id: "1".into(), name: "edit_file".into(), input: json!({}) };
        let read_call = ToolCall { id: "2".into(), name: "read_file".into(), input: json!({}) };
        let shell_call = ToolCall { id: "3".into(), name: "shell".into(), input: json!({}) };

        let pre_edit = pollster::block_on(mh.run_all(&HookPoint::PreToolUse { call: &edit_call }));
        assert!(matches!(pre_edit.as_slice(), [(l, HookOutcome::Reminder { lines })] if l == "h-pre-tool [session]" && lines[0] == "pre-tool-proto"), "{pre_edit:?}");
        let pre_read = pollster::block_on(mh.run_all(&HookPoint::PreToolUse { call: &read_call }));
        assert!(pre_read.is_empty(), "matcher edit|write must not match read_file: {pre_read:?}");

        let tool_out = ToolOutput::ok("ok");
        let post_shell = pollster::block_on(mh.run_all(&HookPoint::PostToolUse { call: &shell_call, output: &tool_out }));
        assert!(matches!(post_shell.as_slice(), [(l, HookOutcome::Reminder { lines })] if l == "h-post-tool [session]" && lines[0] == "post-tool-proto"), "{post_shell:?}");
        let post_read = pollster::block_on(mh.run_all(&HookPoint::PostToolUse { call: &read_call, output: &tool_out }));
        assert!(post_read.is_empty(), "matcher shell must not match read_file: {post_read:?}");

        // Disabling `h-start` persists to disk and stops it from firing until re-enabled.
        places.set_enabled(HookScope::Session, "h-start", false).unwrap();
        assert!(pollster::block_on(mh.run_all(&HookPoint::SessionStart)).is_empty(), "disabled hook must not fire");
        assert!(!places.load_scope(HookScope::Session).iter().find(|h| h.name == "h-start").unwrap().enabled);
        places.set_enabled(HookScope::Session, "h-start", true).unwrap();
        assert_eq!(pollster::block_on(mh.run_all(&HookPoint::SessionStart)).len(), 1, "re-enabled hook fires again");

        // Cron, monitor, callback, and A2A message hooks dispatch cleanly on matching inbound turns.
        for (name, event, text) in [
            ("h-pre-cron", "pre-cron", "pre-cron-rule"),
            ("h-post-cron", "post-cron", "post-cron-rule"),
            ("h-pre-mon", "pre-monitor", "pre-mon-rule"),
            ("h-post-mon", "post-monitor", "post-mon-rule"),
            ("h-pre-cb", "pre-callback", "pre-cb-rule"),
            ("h-post-cb", "post-callback", "post-cb-rule"),
            ("h-pre-a2a", "pre-a2a-message", "pre-a2a-rule"),
            ("h-post-a2a", "post-a2a-message", "post-a2a-rule"),
        ] {
            create.run(&json!({"name": name, "event": event, "scope": "session", "text": text})).unwrap();
        }
        let mon_pre = pollster::block_on(mh.run_all(&HookPoint::UserPromptSubmit { text: "[callback:monitor:ci]: done" }));
        assert!(mon_pre.iter().any(|(l, _)| l == "h-pre-mon [session]") && mon_pre.iter().any(|(l, _)| l == "h-pre-cb [session]"), "{mon_pre:?}");
        let mon_post = pollster::block_on(mh.run_all(&HookPoint::Stop));
        assert!(mon_post.iter().any(|(l, _)| l == "h-post-mon [session]") && mon_post.iter().any(|(l, _)| l == "h-post-cb [session]"), "{mon_post:?}");

        let cron_pre = pollster::block_on(mh.run_all(&HookPoint::UserPromptSubmit { text: "[cron:nightly]: check" }));
        assert!(cron_pre.iter().any(|(l, _)| l == "h-pre-cron [session]"), "{cron_pre:?}");
        let cron_post = pollster::block_on(mh.run_all(&HookPoint::Stop));
        assert!(cron_post.iter().any(|(l, _)| l == "h-post-cron [session]"), "{cron_post:?}");

        let a2a_pre = pollster::block_on(mh.run_all(&HookPoint::UserPromptSubmit { text: "[from worker-1]: done" }));
        assert!(a2a_pre.iter().any(|(l, _)| l == "h-pre-a2a [session]"), "{a2a_pre:?}");
        let a2a_post = pollster::block_on(mh.run_all(&HookPoint::Stop));
        assert!(a2a_post.iter().any(|(l, _)| l == "h-post-a2a [session]"), "{a2a_post:?}");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
