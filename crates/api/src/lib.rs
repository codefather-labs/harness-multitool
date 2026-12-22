//! The interfaces of harness-multitool: one module per interface (docs/spec/interfaces.md),
//! the events of the bus (IF-0.2) and the fold over the session log (INV-5).
//!
//! This crate touches no platform (INV-1): files, processes, network, clock, storage and the
//! terminal are interfaces too ([`platform`]). Futures are boxed and not `Send`, so the same
//! traits serve a native thread and the browser's single thread.

use std::future::Future;
use std::pin::Pin;

pub mod question;
pub mod plan_chain;
pub mod event;
pub mod interfaces;
pub mod model;
pub mod platform;
pub mod prompt_load;
pub mod sse;
pub mod state;
pub mod tool_names;

pub use event::{CLAUDE_SUBSCRIPTION_REFUSED, Event, HARNESS_LABEL, LogEntry, MISSING_SPEECH_BACKEND, TELEGRAM_LABEL, TELEGRAM_VOICE_LABEL};
pub use interfaces::*;
pub use model::*;
pub use prompt_load::PromptLoad;
pub use state::{BoundProtocol, SessionState, TaskState};

/// One pending message in the shared CON-83/CON-116 FIFO. Outside data never becomes
/// a user message, including when a session is handed to another window.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PendingMessage {
    User { text: String },
    Inbound { label: String, text: String },
}

impl From<String> for PendingMessage {
    fn from(text: String) -> Self { Self::User { text } }
}

impl PendingMessage {
    pub fn text(&self) -> &str {
        match self { Self::User { text } | Self::Inbound { text, .. } => text }
    }
    pub fn model_text(&self) -> String {
        match self {
            Self::User { text } => text.clone(),
            Self::Inbound { label, text } if label == HARNESS_LABEL => format!("[from the harness] {text}"),
            Self::Inbound { label, text } => event::inbound_for_model(label, text),
        }
    }
    pub fn event(&self) -> Event {
        match self {
            Self::User { text } => Event::UserMessage { text: text.clone() },
            Self::Inbound { label, text } => Event::Inbound { label: label.clone(), text: text.clone() },
        }
    }
}


/// A boxed future, the return type of every asynchronous interface method.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + 'a>>;

/// What a plugin reports when it fails. Never carries a secret (INV-6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginError(pub String);

impl PluginError {
    pub fn new(message: impl Into<String>) -> Self {
        PluginError(message.into())
    }
}

impl std::fmt::Display for PluginError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for PluginError {}

pub type PluginResult<T> = Result<T, PluginError>;

/// Prefix marking a backend error caused by exceeding the model's context window, so the engine
/// can compact earlier history and retry automatically.
pub const PROMPT_TOO_LONG_PREFIX: &str = "prompt_too_long:";

/// Canonical list of toggleable harness hooks (`(id, short description)`), shown in Settings →
/// Provider alongside `Prompt load` (CON-234 amended, journal#3115). All hooks are enabled by
/// default; disabling a hook adds its `id` to `[session].hooks_off`.
pub const HARNESS_HOOKS: &[(&str, &str)] = &[
    ("docs-mirror", "Checks journal/docs agreement on tool use & stop"),
    ("mode-guide", "Reminds to enter plan mode before non-trivial edits"),
    ("workflow-spec", "Injects agent-workflow.md on session start & compaction"),
    ("repeat-guard", "Warns (2x) and stops (3x) repeated identical tool failures"),
    ("message-hooks", "Runs pre-message & post-message behavioral hooks (CON-242)"),
    ("shell-hooks", "Runs custom shell & Claude Code settings.json hooks (CON-201)"),
];

/// Whether an error message indicates the request payload byte size exceeded a transport or API limit
/// (e.g. `FAILED_PRECONDITION (code 400): The message size (32390511 bytes) exceeds 31.457MB limit.`).
pub fn is_message_size_exceeded(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    lower.contains("the message size")
        || lower.contains("message size (")
        || lower.contains("payload size exceeds")
        || lower.contains("request size exceeds")
        || (lower.contains("bytes) exceeds") && lower.contains("limit"))
        || (lower.contains("failed_precondition") && lower.contains("exceeds") && lower.contains("limit"))
}

/// Whether an error message from a model provider or delegate CLI indicates context window or
/// request payload overflow.
pub fn is_prompt_too_long(message: &str) -> bool {
    if is_message_size_exceeded(message) {
        return true;
    }
    let lower = message.to_ascii_lowercase();
    lower.starts_with(PROMPT_TOO_LONG_PREFIX)
        || lower.contains("prompt is too long")
        || lower.contains("context_length_exceeded")
        || lower.contains("maximum context length")
        || (lower.contains("exceeds the maximum") && lower.contains("token"))
        || (lower.contains("too many tokens")
            && (lower.contains("prompt") || lower.contains("context") || lower.contains("input")))
}

/// What every plan's mind map is (CON-117), the one wording of it for prompts and refusals; rows
/// W-33 and W-34 of the workflow file say the same to whoever reads that.
#[macro_export]
macro_rules! plan_map {
    () => {
        "a mind map of your strategy: the decisions, the work and the proofs you will produce, with mindmap_add nodes whose refs hold a journal entry"
    };
}

/// What every plan's flowchart is (CON-117).
#[macro_export]
macro_rules! plan_chart {
    () => {
        "a flowchart of the logic branches of the planned behaviour, with flowchart_add"
    };
}
