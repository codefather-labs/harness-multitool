//! The daemon-centric conversation (ADR 0024): sessions run in the daemon, one consistent log
//! there, and a frontend is a client of it. `DaemonHost` is the daemon's side, `RemoteSessions` the
//! client's, `SessionLink` what a frontend holds: the same operations either way.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use harness_api::*;
use harness_core::RunEnd;
use harness_daemon::ConversationHost;
use harness_daemon::client::Client;
use serde_json::{Value, json};

use crate::{Factory, FromSession, Host, Sessions, Settings, TaskRefused};

/// A window that has not polled for this long is gone; its runs finish with nobody watching.
const WINDOW_GONE: Duration = Duration::from_secs(30);

/// How long a window may be silent before it is lost: WINDOW_GONE, or MULTITOOL_WINDOW_GONE_SECS
/// for a test that cannot wait half a minute.
fn window_gone() -> Duration {
    std::env::var("MULTITOOL_WINDOW_GONE_SECS").ok().and_then(|s| s.parse().ok()).map_or(WINDOW_GONE, Duration::from_secs)
}
const PUMP: Duration = Duration::from_millis(10);
/// A pump that comes this long after the last one means the daemon itself was held (a machine's
/// sleep, a frozen cgroup): the windows were not silent then, it was (journal#1251).
const HELD: Duration = Duration::from_secs(2);
/// What a window says when the daemon has no window of its id: it opens itself there again.
const NOT_OPEN_HERE: &str = "this window is not open here";
/// How long a closing daemon waits for its sessions' threads. Idle ones end at once.
const CLOSING: Duration = Duration::from_secs(5);
/// A window polls every couple of seconds. One silent for this long is not there, as far as
/// opening its conversation elsewhere goes.
const WINDOW_SILENT: Duration = Duration::from_secs(5);
/// How long a window waits for one that may have just gone, before it says the other is open.
const WAIT_FOR_OTHER: Duration = Duration::from_secs(8);

fn end_to_json(end: &RunEnd) -> Value {
    match end {
        RunEnd::AwaitingInput => json!("awaiting"),
        RunEnd::Done => json!("done"),
        RunEnd::Abandoned => json!("abandoned"),
        RunEnd::Failed(message) => json!({"failed": message}),
    }
}

fn end_from_json(value: &Value) -> RunEnd {
    match value.as_str() {
        Some("done") => RunEnd::Done,
        Some("abandoned") => RunEnd::Abandoned,
        Some(_) => RunEnd::AwaitingInput,
        None => RunEnd::Failed(value["failed"].as_str().unwrap_or("failed").to_string()),
    }
}

fn to_wire(message: &FromSession) -> Value {
    match message {
        FromSession::Spawn { tab, nick, provider, model, task } => json!({"kind": "spawn", "tab": tab, "nick": nick, "provider": provider, "model": model, "task": task}),
        FromSession::CloseTab { tab } => json!({"kind": "close_tab", "tab": tab}),
        FromSession::Room { event, .. } => event.clone(),
        FromSession::Queued { tab, message } => json!({"kind": "queued", "tab": tab, "message": message}),
        FromSession::Entry { tab, entry } => json!({"kind": "entry", "tab": tab, "line": harness_api::event::to_line(entry)}),
        FromSession::Ask { tab, call, capabilities } => json!({"kind": "ask", "tab": tab, "call": call, "capabilities": capabilities}),
        FromSession::Ended { tab, end } => json!({"kind": "ended", "tab": tab, "end": end_to_json(end)}),
        FromSession::Unavailable { tab, message } => json!({"kind": "unavailable", "tab": tab, "message": message}),
        FromSession::Synced { tab, error } => json!({"kind": "synced", "tab": tab, "error": error}),
        FromSession::Progress { tab, progress } => json!({"kind": "progress", "tab": tab, "progress": progress}),
        FromSession::AskWithdrawn { tab, call_id, approved } => json!({"kind": "ask_withdrawn", "tab": tab, "call_id": call_id, "approved": approved}),
    }
}

fn from_wire(value: &Value) -> Option<FromSession> {
    let tab = value["tab"].as_u64()?;
    match value["kind"].as_str()? {
        "queued" => Some(FromSession::Queued { tab, message: serde_json::from_value(value["message"].clone()).ok()? }),
        "spawn" => Some(FromSession::Spawn { tab, nick: value["nick"].as_str()?.to_string(), provider: value["provider"].as_str()?.to_string(), model: value["model"].as_str()?.to_string(), task: value["task"].as_u64()? }),
        "close_tab" => Some(FromSession::CloseTab { tab }),
        "room_open" | "room_message" | "room_closed" => Some(FromSession::Room { tab, event: value.clone() }),
        "entry" => Some(FromSession::Entry { tab, entry: harness_api::event::from_line(value["line"].as_str()?).ok()? }),
        "ask" => Some(FromSession::Ask { tab, call: serde_json::from_value(value["call"].clone()).ok()?, capabilities: serde_json::from_value(value["capabilities"].clone()).ok()? }),
        "ended" => Some(FromSession::Ended { tab, end: end_from_json(&value["end"]) }),
        "unavailable" => Some(FromSession::Unavailable { tab, message: value["message"].as_str()?.to_string() }),
        "synced" => Some(FromSession::Synced { tab, error: value["error"].as_str().map(str::to_string) }),
        "progress" => Some(FromSession::Progress { tab, progress: serde_json::from_value(value["progress"].clone()).ok()? }),
        "ask_withdrawn" => Some(FromSession::AskWithdrawn { tab, call_id: value["call_id"].as_str()?.to_string(), approved: value["approved"].as_bool().unwrap_or(true) }),
        _ => None,
    }
}

fn tab_of(message: &FromSession) -> u64 {
    match message {
        FromSession::Queued { tab, .. } => *tab,
        FromSession::Spawn { tab, .. } | FromSession::CloseTab { tab } | FromSession::Room { tab, .. } => *tab,
        FromSession::Entry { tab, .. } | FromSession::Ask { tab, .. } | FromSession::Ended { tab, .. } | FromSession::Unavailable { tab, .. } | FromSession::Synced { tab, .. } | FromSession::Progress { tab, .. } | FromSession::AskWithdrawn { tab, .. } => *tab,
    }
}

fn answer_to_json(answer: Answer) -> &'static str {
    match answer {
        Answer::AllowOnce => "once",
        Answer::AlwaysAllow => "always",
        Answer::Deny => "deny",
    }
}

fn answer_from_json(value: &Value) -> Answer {
    match value.as_str() {
        Some("once") => Answer::AllowOnce,
        Some("always") => Answer::AlwaysAllow,
        _ => Answer::Deny,
    }
}

/// What a window's conversations do when it leaves (CON-181): asked on /exit, or set for an
/// accidental loss of the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Leave {
    /// Every running run is stopped now.
    Stop,
    /// Each running run finishes the tool call under way, then is stopped.
    FinishCommand,
    /// Each conversation goes on until its agent stops on its own, queued messages included.
    #[default]
    FinishWork,
    /// The conversations stay open in the daemon with no window.
    Keep,
}

impl Leave {
    pub const ALL: [Leave; 4] = [Leave::Stop, Leave::FinishCommand, Leave::FinishWork, Leave::Keep];

    pub fn as_str(self) -> &'static str {
        match self {
            Leave::Stop => "stop",
            Leave::FinishCommand => "finish-command",
            Leave::FinishWork => "finish-work",
            Leave::Keep => "keep",
        }
    }

    pub fn parse(text: &str) -> Option<Leave> {
        Leave::ALL.into_iter().find(|leave| leave.as_str() == text)
    }
}

/// Builds what a session gets from this binary, in the daemon as in a frontend.
pub type MakeHost = Arc<dyn Fn(&Settings, Arc<dyn Fn(u64) -> Option<String> + Send + Sync>, Arc<AtomicBool>) -> Host + Send + Sync>;

struct Window {
    sessions: Sessions,
    root: String,
    events: VecDeque<(u64, Value)>,
    next: u64,
    reload: Arc<AtomicBool>,
    notes: Arc<Mutex<HashMap<u64, String>>>,
    /// What each tab runs on, once it is settled.
    choices: crate::Choices,
    /// What a conversation with no choice of its own starts on.
    default: crate::Choice,
    /// Tabs of slaves waiting on their master for a permission.
    slave_asks: std::collections::HashSet<u64>,
    /// What slaves' programs have asked and their masters not yet heard back on (CON-108).
    program_asks: Vec<ProgramAsk>,
    /// What a master allowed for good: tab, tool and target.
    program_allowed: std::collections::HashSet<(u64, String)>,
    /// What it opened with: the rows an orchestra can choose from.
    settings: Settings,
    polled: Instant,
    closed: bool,
    /// Tabs whose prompt nobody has answered yet, with the prompt.
    asking: HashMap<u64, Value>,
    /// Delegates' plans waiting for approval, by tab (CON-163): answered here or on Telegram.
    plan_asks: HashMap<u64, PlanAsk>,
    /// Delegates' Research Pipeline exits waiting for user choice, by tab (CON-256): answered here or on Telegram.
    research_asks: HashMap<u64, ResearchAsk>,
    /// Protocols waiting for the person (CON-223), by tab: to take into work, or their result to
    /// accept. Answered here or on Telegram, the first answer deciding.
    protocol_asks: HashMap<u64, ProtocolAsk>,
    /// Runs of this window that another window has taken over: tab -> (window, its tab).
    handed: HashMap<u64, (String, u64)>,
    /// This window's tabs showing a run that another window started.
    following: HashMap<u64, Follow>,
    /// Live shared mirrors of this window's tabs (CON-249): owner_tab -> [(mirror_window, mirror_tab)].
    mirrors: HashMap<u64, Vec<(String, u64)>>,
    /// This window's tabs mirroring a live session owned by another window (CON-249).
    mirroring: HashMap<u64, Mirror>,
    /// What each tab's run has said so far: the log has it only as of its last flush, and a window
    /// taking the run over needs all of it.
    said: HashMap<u64, Vec<Value>>,
    stopped_starting: bool,
    /// The window's environment, for reading a provider's conversations (the daemon's own is not it).
    environment: Option<crate::WindowEnv>,
    /// What its conversations do if the window is lost (CON-181), as it said when it opened.
    on_loss: Leave,
    /// How it left, once it has; applied once.
    leave: Option<Leave>,
    leave_done: bool,
    /// Tabs whose run is in a tool call now, and those to stop once that call's result comes.
    in_tool: std::collections::HashSet<u64>,
    stop_on_result: std::collections::HashSet<u64>,
}

/// A tab showing a run of another window. When it ends the tab has the session itself.
struct Follow {
    window: String,
    tab: u64,
    session: String,
    /// What was asked of the tab meanwhile, in order.
    pending: Vec<Value>,
}

/// A live co-editing mirror of a session owned by another window (CON-249).
#[derive(Clone)]
struct Mirror {
    window: String,
    tab: u64,
    session: String,
}

impl Window {
    /// It is there for messages, agents and Telegram: open, or left with its conversations kept.
    fn reachable(&self) -> bool {
        !self.closed || self.leave == Some(Leave::Keep)
    }

    /// Closed, it stays for its conversations' sake (CON-181): a run on, what is queued when it
    /// finishes its work, everything when it keeps them.
    fn holds_on(&self) -> bool {
        self.sessions.busy() || !self.handed.is_empty() || !self.following.is_empty() || self.leave == Some(Leave::Keep) || (self.leave == Some(Leave::FinishWork) && self.sessions.queued())
    }

    fn silent(&self) -> bool {
        self.closed || self.polled.elapsed() > WINDOW_SILENT
    }

    fn say(&mut self, event: Value) {
        self.next += 1;
        self.events.push_back((self.next, event));
    }

    /// One operation on this window's own sessions.
    fn apply(&mut self, name: &str, op: &Value) -> Result<Value, String> {
        let tab = op["tab"].as_u64().unwrap_or(0);
        let text = || op["text"].as_str().unwrap_or_default().to_string();
        let on = op["on"].as_bool().unwrap_or(false);
        match name {
            "prompt" => self.sessions.prompt(tab, text()),
            "task" => {
                let steps = serde_json::from_value(op["steps"].clone()).map_err(|e| e.to_string())?;
                return Ok(match self.sessions.task(tab, text(), steps) {
                    Ok(()) => json!({"ok": true}),
                    Err(TaskRefused::Invalid(reason)) => json!({"invalid": reason}),
                    Err(TaskRefused::NotApproved { commands, text }) => json!({"not_approved": {"commands": commands, "text": text}}),
                });
            }
            "approve" => {
                self.sessions.approve_acceptance(&text())?;
            }
            "nick" => self.sessions.nick(tab, text()),
            "step_debug" => self.sessions.step_debug(tab, on),
            "research" => self.sessions.research(tab, on),
            "plan" => self.sessions.plan(tab, on),
            "inbound" => self.sessions.inbound(tab, op["label"].as_str().unwrap_or_default().to_string(), text()),
            "answer" => {
                self.asking.remove(&tab);
                self.sessions.answer(tab, answer_from_json(&op["answer"]));
            }
            "stop" => self.sessions.stop(tab),
            // Ctrl+W (journal#1690): the run stopped, the session let go; its thread ends, and
            // what it held with it (an Ollama model, CON-190 point 11).
            "close_tab" => {
                self.sessions.stop(tab);
                self.sessions.forget(tab);
                self.asking.remove(&tab);
            }
            "resume" => self.sessions.resume(tab, &text()),
            "rebind" => return Ok(json!({"ok": self.sessions.rebind(tab)})),
            "unqueue" => return Ok(json!({"ok": self.sessions.unqueue(tab, &text())})),
            "session_of" => return Ok(json!({"session": self.sessions.session_of(tab)})),
            "note" => {
                self.notes.lock().expect("notes").insert(tab, text());
            }
            // How it leaves: said once, the first time (CON-181). A window of an older build says
            // nothing: its work finishes.
            "close" => {
                if !self.closed {
                    self.closed = true;
                    self.leave = Some(op["leave"].as_str().and_then(Leave::parse).unwrap_or_default());
                }
            }
            "on_loss" => {
                if let Some(leave) = op["text"].as_str().and_then(Leave::parse) {
                    self.on_loss = leave;
                }
            }
            other => return Err(format!("no such operation: {other}")),
        }
        Ok(json!({"ok": true}))
    }
}

/// The daemon's side: every conversation of every window runs here, and its log is written here.
/// One permission request of a slave's program.
/// A delegate's plan shown in the window as a card (CON-163).
#[derive(Clone)]
struct PlanAsk {
    session: String,
    call_id: String,
    /// The plan shown, for the team feed once it is approved (CON-225 T4).
    plan: String,
}

/// A delegate's Research Pipeline exit shown in the window & Telegram as a 3-choice card (CON-256).
#[derive(Clone)]
struct ResearchAsk {
    session: String,
    call_id: String,
    summary: String,
}

fn is_research_ask(asked: &Value) -> bool {
    asked["call"]["name"].as_str().is_some_and(|name| name.ends_with("research_exit"))
}

/// A protocol shown to the person as a card (CON-223): `done` asks to accept its result, else to take
/// it into work; `change` is what it becomes when they say yes.
#[derive(Clone)]
struct ProtocolAsk {
    session: String,
    call_id: String,
    done: bool,
    change: harness_core::ProtocolChange,
}

/// Whether a prompt said to a window is a plan's (the native loop's plan_exit, CON-163).
fn is_plan_ask(asked: &Value) -> bool {
    asked["call"]["name"].as_str().is_some_and(|name| name.ends_with("plan_exit"))
}

struct ProgramAsk {
    id: u64,
    tab: u64,
    /// The tool and its target, for an answer of always.
    key: String,
    answer: Option<String>,
}

/// What the harness itself answers of a slave's program, whose mode lags its own: its own tools; the
/// basics (CON-103); while planning, reading, and writing only docs and debug notes (CON-108).
fn program_may(tool: &str, input: &Value, root: &str, planning: bool) -> bool {
    use harness_api::Capability;
    if tool.starts_with("mcp__harness__")
        || tool.starts_with("mcp__mode__")
        || tool.starts_with("mcp_harness_")
        || tool.starts_with("mcp_mode_")
    {
        return true;
    }
    if tool == "call_mcp_tool" && matches!(input["ServerName"].as_str(), Some("harness" | "mode")) {
        return true;
    }
    if tool == "update_steps" {
        return true;
    }
    let text = |field: &str| input[field].as_str().unwrap_or_default().to_string();
    let capability = match tool {
        "Read" => Capability::ReadPath(text("file_path")),
        "read_file" => Capability::ReadPath(text("Path")),
        "Glob" | "Grep" => Capability::ReadPath(input["path"].as_str().unwrap_or(root).to_string()),
        "grep_search" => Capability::ReadPath(input["SearchPath"].as_str().unwrap_or(root).to_string()),
        "find_by_name" => Capability::ReadPath(input["SearchDirectory"].as_str().unwrap_or(root).to_string()),
        "list_dir" => Capability::ReadPath(input["DirectoryPath"].as_str().unwrap_or(root).to_string()),
        "Edit" | "Write" | "NotebookEdit" => Capability::WritePath(text("file_path")),
        "edit_file" | "write_file" => Capability::WritePath(text("Path")),
        "Bash" => Capability::Command(text("command")),
        "run_command" => Capability::Command(text("CommandLine")),
        _ => return false,
    };
    if !harness_core::plan::slave_basics(std::slice::from_ref(&capability), root) {
        return false;
    }
    if !planning {
        return true;
    }
    match &capability {
        Capability::Command(command) => harness_core::plan::reading_chain(command, root),
        Capability::WritePath(path) => {
            let inside = path.strip_prefix(root).unwrap_or(path).trim_start_matches(['/', '\\']);
            inside.starts_with("docs/") || inside.starts_with(".harness/")
        }
        _ => true,
    }
}

/// What an answer of always covers: this tool, on this command or file.
fn ask_key(tool: &str, input: &Value) -> String {
    let target = ["command", "CommandLine", "file_path", "Path", "path", "SearchPath", "SearchDirectory", "DirectoryPath", "url", "Url"]
        .iter()
        .find_map(|field| input[*field].as_str())
        .map_or_else(|| input.to_string(), str::to_string);
    format!("{tool} {target}")
}

pub struct DaemonHost {
    windows: Mutex<HashMap<String, Window>>,
    /// When the pump last ran: a long gap is the daemon's own, not its windows' (journal#1251).
    last_pump: Mutex<Instant>,
    /// The last event number of each window dropped here, for its numbering if it comes back.
    ended_seq: Mutex<HashMap<String, u64>>,
    /// Messages a window sent and went away from, by session: for whoever opens it next. Only in
    /// memory: a message that never reached the log is not the conversation yet.
    left: Mutex<HashMap<String, Vec<PendingMessage>>>,
    /// The names sessions go by, by session: a log can be far too large to read them from.
    nicks: Mutex<HashMap<String, String>>,
    /// Who is to be told of a slave's program asking: slave and word.
    program_words: Mutex<Vec<(String, String)>>,
    /// When each live agent's master was last reminded of it, or it was first seen (CON-110).
    agent_checks: Mutex<HashMap<String, Instant>>,
    agent_check_every: Duration,
    next_ask: std::sync::atomic::AtomicU64,
    /// What each conversation runs on, by session (CON-94). Kept, so a reload or a change of the
    /// default moves nothing that is already going.
    conversations: Mutex<HashMap<String, crate::Choice>>,
    /// What each conversation has sent other agents lately, by when.
    a2a_sent: Mutex<HashMap<String, VecDeque<Instant>>>,
    /// Who masters whom (CON-100). Kept, since a slave stays one through a reload.
    orchestra: Mutex<Orchestra>,
    /// Group chats of agents (CON-203).
    rooms: Mutex<crate::rooms::Rooms>,
    /// Agent-initiated model switches scheduled to run once the current turn ends (CON-232).
    pending_switches: Mutex<HashMap<(String, u64), PendingModelSwitch>>,
    /// Model switches currently rebinding, awaiting `FromSession::Synced` for wakeup or rollback (CON-232).
    active_switches: Mutex<HashMap<(String, u64), ActiveModelSwitch>>,
    /// Cross-machine agent mesh bridge (CON-240), wired by the CLI daemon startup.
    mesh: Mutex<Option<Arc<dyn harness_daemon::MeshBridge>>>,
    wake: Condvar,
    data_dir: PathBuf,
    make_host: MakeHost,
}

#[derive(Clone)]
struct PendingModelSwitch {
    from_provider: String,
    from_model: String,
    to_provider: String,
    to_model: String,
    reason: Option<String>,
    slave: bool,
}

#[derive(Clone)]
struct ActiveModelSwitch {
    from_provider: String,
    from_model: String,
    to_provider: String,
    to_model: String,
    reason: Option<String>,
    slave: bool,
    rolling_back: bool,
    rollback_error: Option<String>,
}

/// Notification pushed to the TUI window when a tab's model/adapter switches via `model_switch` (CON-232).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelSwitched {
    pub tab: u64,
    pub provider: String,
    pub model: String,
    pub error: Option<String>,
}

fn nicks_path(data_dir: &Path) -> PathBuf {
    data_dir.join("daemon").join("nicks.json")
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Orchestra {
    /// Masters whose mode is on.
    on: std::collections::HashSet<String>,
    /// Slave to master.
    slaves: HashMap<String, String>,
    /// Conversations of a delegate in Research Pipeline mode (CON-256).
    #[serde(default)]
    researching: std::collections::HashSet<String>,
    /// Conversations of a delegate in plan mode.
    #[serde(default)]
    planning: std::collections::HashSet<String>,
    /// Sessions with per-session Always plan approval enabled (journal#1240).
    #[serde(default)]
    plan_always: std::collections::HashSet<String>,
    /// Slave to the journal entry that is its task (CON-109).
    #[serde(default)]
    tasks: HashMap<String, u64>,
    /// Conversations of a delegate in pipeline mode (CON-226 as amended), with the plan's chart its
    /// last mode__plan_exit named and whether its window closes at the end.
    #[serde(default)]
    pipeline: HashMap<String, PipelinePlan>,
    /// Slaves that told their master themselves in this run: no notice of its end.
    #[serde(skip)]
    told: std::collections::HashSet<String>,
}

/// A delegate's pipeline plan, as its last mode__plan_exit named it (CON-226 as amended).
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
struct PipelinePlan {
    flowchart: Option<u64>,
    exit_at_end: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    verifier: Option<Value>,
}

const MAX_SLAVES: usize = 8;
/// How often a master is reminded of each agent it has (CON-110).
const AGENT_CHECK_SECS: u64 = 600;

fn agent_check_every(env: Option<String>) -> Duration {
    Duration::from_secs(env.and_then(|secs| secs.parse().ok()).unwrap_or(AGENT_CHECK_SECS))
}
const ASKS_YOU: &str = "asks you: ";

fn read_orchestra(data_dir: &Path) -> Orchestra {
    std::fs::read_to_string(data_dir.join("daemon").join("orchestra.json")).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

fn conversations_path(data_dir: &Path) -> PathBuf {
    data_dir.join("daemon").join("conversations.json")
}

fn read_conversations(data_dir: &Path) -> HashMap<String, crate::Choice> {
    std::fs::read_to_string(conversations_path(data_dir)).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

fn read_nicks(data_dir: &Path) -> HashMap<String, String> {
    std::fs::read_to_string(nicks_path(data_dir)).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

impl DaemonHost {
    /// A tab has this session: from now on it runs on what the conversation runs on, what it was
    /// told to, or else what is the default now.
    fn settle(&self, window: &Window, tab: u64, session: &str) {
        let mut stored = self.conversations.lock().expect("conversations");
        let mut choices = window.choices.lock().expect("choices");
        if let Some(choice) = stored.get(session) {
            choices.insert(tab, choice.clone());
            return;
        }
        let choice = choices.get(&tab).cloned().unwrap_or_else(|| window.default.clone());
        choices.insert(tab, choice.clone());
        stored.insert(session.to_string(), choice);
        self.save_conversations(&stored);
    }

    fn save_conversations(&self, stored: &HashMap<String, crate::Choice>) {
        let path = conversations_path(&self.data_dir);
        let partial = path.with_extension("partial");
        if serde_json::to_string(stored).is_ok_and(|text| std::fs::write(&partial, text).is_ok()) {
            let _ = std::fs::rename(&partial, &path);
        }
    }

    /// The user chooses for this tab's conversation, and it is brought in line. No other moves.
    fn choose(&self, window: &mut Window, tab: u64, choice: crate::Choice) -> Result<Value, String> {
        if window.sessions.running(tab) || window.asking.contains_key(&tab) {
            return Err("a run is on in this conversation: its adapter can be changed when it ends".to_string());
        }
        {
            let choices = window.choices.lock().expect("choices");
            if choices.get(&tab) == Some(&choice) && window.sessions.session_of(tab).is_some() {
                // No-op switch to the exact same (provider, model): never needlessly rebind/compact (journal#3309).
                return Ok(json!({"ok": true}));
            }
        }
        window.choices.lock().expect("choices").insert(tab, choice.clone());
        if let Some(session) = window.sessions.session_of(tab) {
            let mut stored = self.conversations.lock().expect("conversations");
            stored.insert(session.to_string(), choice);
            self.save_conversations(&stored);
        }
        Ok(json!({"ok": window.sessions.rebind(tab)}))
    }

    fn save_orchestra(&self, orchestra: &Orchestra) {
        let path = self.data_dir.join("daemon").join("orchestra.json");
        let partial = path.with_extension("partial");
        if serde_json::to_string(orchestra).is_ok_and(|text| std::fs::write(&partial, text).is_ok()) {
            let _ = std::fs::rename(&partial, &path);
        }
    }

    /// The master behind this tab, whose mode is on.
    fn master_of_tab(&self, window: &Window, tab: u64) -> Result<String, String> {
        let session = window.sessions.session_of(tab).ok_or("this tab has no conversation yet")?.to_string();
        if self.orchestra.lock().expect("orchestra").on.contains(&session) {
            Ok(session)
        } else {
            Err("this works only in orchestration mode: call mode__orchestrate with on true first".to_string())
        }
    }

    /// One of this master's own slaves, by nick or id.
    fn own_slave(&self, windows: &HashMap<String, Window>, master: &str, name: &str) -> Result<String, String> {
        let slave = self.resolve_agent(windows, name)?;
        if self.orchestra.lock().expect("orchestra").slaves.get(&slave).map(String::as_str) != Some(master) {
            return Err(format!("{name} is not one of your agents"));
        }
        Ok(slave)
    }

    /// The plan and debug modes of a delegate, whose own loop the harness does not run.
    fn delegate_mode_op(&self, window: &mut Window, tab: u64, name: &str, op: &Value) -> Result<Value, String> {
        let session = window.sessions.session_of(tab).ok_or("this tab has no conversation yet")?.to_string();
        let data = self.data_dir.to_string_lossy().into_owned();
        match name {
            "mode__research_enter" => {
                let when = {
                    let mut orchestra = self.orchestra.lock().expect("orchestra");
                    if orchestra.planning.contains(&session) {
                        return Err("Planning Pipeline is active: finish or leave plan mode before entering Research Pipeline.".to_string());
                    }
                    if orchestra.pipeline.contains_key(&session) {
                        return Err("Debug/Plan Pipeline is active: finish or stop it before entering Research Pipeline.".to_string());
                    }
                    let slave = orchestra.slaves.contains_key(&session);
                    orchestra.researching.insert(session.clone());
                    self.save_orchestra(&orchestra);
                    if slave { "Research Pipeline is on." } else { "Research Pipeline is on, and takes hold immediately." }
                };
                window.sessions.research(tab, true);
                let rules = harness_context_default::tiered_rules(Some(&self.data_dir), window.settings.prompt_load, "research_rules");
                Ok(json!({"text": format!("{when} {}{rules}", harness_core::engine::RESEARCH_PIPELINE_ON)}))
            }
            "mode__research_exit" => {
                if !self.orchestra.lock().expect("orchestra").researching.contains(&session) {
                    return Err("research mode is not on".to_string());
                }
                let summary = op["summary"].as_str().map(str::trim).unwrap_or_default();
                if summary.is_empty() {
                    return Err("summary is required: concise summary of research findings to show the user".to_string());
                }
                let mut log = crate::read_log(&data, &window.root, &session);
                let seen = log.last().map_or(0, |entry| entry.seq);
                log.extend(window.said.get(&tab).into_iter().flatten().filter_map(|said| harness_api::event::from_line(said["line"].as_str()?).ok()).filter(|entry| entry.seq > seen));
                let entered = log.iter().rposition(|entry| matches!(&entry.event, harness_api::Event::ToolRequested { call, .. } if call.name.ends_with("research_enter"))).unwrap_or(0);
                let calls = log[entered..].iter().filter_map(|entry| {
                    if let harness_api::Event::ToolRequested { call, .. } = &entry.event {
                        Some((call.name.as_str(), &call.input))
                    } else {
                        None
                    }
                });
                if let Some(lacks) = harness_core::plan::research_lacks(calls) {
                    return Err(lacks);
                }
                let slave = self.orchestra.lock().expect("orchestra").slaves.contains_key(&session);
                let title = self.name_of(window, &session);
                if !slave && !window.research_asks.contains_key(&tab) {
                    let id = self.next_ask.fetch_add(1, Ordering::SeqCst);
                    let call_id = format!("research-ask-{id}");
                    let call = harness_api::ToolCall {
                        id: call_id.clone(),
                        name: "mode__research_exit".to_string(),
                        input: json!({"summary": summary, "findings": op["findings"], "map": op["map"]}),
                    };
                    let capabilities = vec![harness_api::Capability::Command(
                        "research complete: choose Planning Pipeline (Always), Finish Research Only (Once), or Keep Researching (Deny)".into(),
                    )];
                    window.say(json!({"kind": "ask", "tab": tab, "call": call, "capabilities": capabilities}));
                    window.research_asks.insert(tab, ResearchAsk { session: session.clone(), call_id, summary: summary.to_string() });
                }
                let sent = !slave && harness_daemon::client::Client::find(&self.data_dir).is_some_and(|client| client.telegram_research(&session, &title, summary).is_ok());
                Err(format!(
                    "Research exit confirmation dialog shown in the user's window{}. Present your research summary and end your turn to wait for the user's choice (Start Planning Pipeline, Finish Research Only, or Keep Researching).",
                    if sent { " and on their Telegram" } else { "" }
                ))
            }
            "mode__plan_enter" => {
                if self.orchestra.lock().expect("orchestra").researching.contains(&session) {
                    return Err("You are in Research Pipeline (STRICT RESEARCH-ONLY): finish research and call mode__research_exit first so the user can choose whether to enter Planning Pipeline.".to_string());
                }
                let when = {
                    let mut orchestra = self.orchestra.lock().expect("orchestra");
                    let slave = orchestra.slaves.contains_key(&session);
                    orchestra.planning.insert(session.clone());
                    orchestra.pipeline.insert(session.clone(), PipelinePlan::default());
                    self.save_orchestra(&orchestra);
                    if slave { "Planning Pipeline is on." } else { "Planning Pipeline is on, and takes hold in your process from the next message." }
                };
                window.sessions.plan(tab, true);
                window.sessions.pipeline(tab, harness_core::PipelineChange { on: true, by: "agent".into(), ..Default::default() });
                let rules = harness_context_default::tiered_rules(Some(&self.data_dir), window.settings.prompt_load, "plan_rules");
                Ok(json!({"text": format!("{when} {} Until the plan is approved, write nothing but the journal, maps and docs.{rules}", harness_core::engine::PLAN_AND_PIPELINE_ON)}))
            }
            "mode__plan_exit" => {
                if !self.orchestra.lock().expect("orchestra").planning.contains(&session) {
                    return Err("plan mode is not on".to_string());
                }
                // What its run has said so far is not in the log until the run ends.
                let mut log = crate::read_log(&data, &window.root, &session);
                let seen = log.last().map_or(0, |entry| entry.seq);
                log.extend(window.said.get(&tab).into_iter().flatten().filter_map(|said| harness_api::event::from_line(said["line"].as_str()?).ok()).filter(|entry| entry.seq > seen));
                // The user's last words: typed in the window or from their own Telegram (CON-158),
                // never a callback's or another agent's (INV-12).
                let last_user = log
                    .iter()
                    .rev()
                    .find_map(|entry| match &entry.event {
                        harness_api::Event::UserMessage { text } => Some(text.clone()),
                        harness_api::Event::Inbound { label, text } if harness_api::event::is_users_own(label) => Some(text.clone()),
                        _ => None,
                    })
                    .unwrap_or_default();
                let said = op["user_said"].as_str().map(str::trim).unwrap_or_default();
                let approved = said.chars().count() >= 2 && last_user.contains(said);
                let entered = log.iter().rposition(|entry| matches!(&entry.event, harness_api::Event::ToolRequested { call, .. } if call.name.ends_with("plan_enter"))).unwrap_or(0);
                let called = |tool: &str| log[entered..].iter().any(|entry| matches!(&entry.event, harness_api::Event::ToolRequested { call, .. } if call.name.ends_with(tool)));
                // A map or flowchart brought up to date counts as one made (CON-196), as on the
                // native loop (journal#2377).
                let missing: Vec<&str> = [
                    (called("journal_add"), "journal_add"),
                    (called("mindmap_new") || called("mindmap_add"), "mindmap_new or mindmap_add to a map that covers it"),
                    (called("flowchart_new") || called("flowchart_add"), "flowchart_new or flowchart_add to a flowchart that covers it"),
                ]
                .into_iter()
                .filter(|(done, _)| !done)
                .map(|(_, name)| name)
                .collect();
                if !missing.is_empty() {
                    return Err(format!("The plan is what the journal and the maps hold, so the next session finds it, and this one has none of: {}. Record it with them, then call this again.", missing.join(", ")));
                }
                // Every plan holds its strategy and its logic (CON-117).
                let task = self.orchestra.lock().expect("orchestra").tasks.get(&session).copied();
                let calls = log[entered..].iter().filter_map(|entry| if let harness_api::Event::ToolRequested { call, .. } = &entry.event { Some((call.name.as_str(), &call.input)) } else { None });
                if let Some(lacks) = harness_core::plan::plan_lacks(calls, task) {
                    return Err(lacks);
                }
                // Tied to what the project knows (CON-227 S5), by each call and its answer.
                let outputs: HashMap<&str, &str> = log[entered..].iter().filter_map(|entry| if let harness_api::Event::ToolResult { id, output, is_error: false } = &entry.event { Some((id.as_str(), output.as_str())) } else { None }).collect();
                let calls = log[entered..].iter().filter_map(|entry| if let harness_api::Event::ToolRequested { call, .. } = &entry.event { Some((call.name.as_str(), &call.input, outputs.get(call.id.as_str()).copied())) } else { None });
                if let Some(island) = harness_core::plan::plan_unlinked(calls, op) {
                    return Err(island);
                }
                // Every Planning Pipeline plan's chart is a chain of its open todos (CON-226 amended),
                // checked by the daemon that will run it; the chart it names is kept for the approval.
                {
                    let flowchart = op["flowchart"].as_u64().ok_or(harness_core::engine::PIPELINE_CHART_NEEDED)?;
                    // Checked by the daemon before this op came (journal#2390): asking it now, with
                    // the windows held, could wait on itself.
                    match &op["chart_check"] {
                        check if check["ok"] == true => {}
                        check if check["error"].is_string() => return Err(check["error"].as_str().unwrap_or_default().to_string()),
                        _ => return Err("the plan's chart was not checked: the op came without the daemon's check; call this again".to_string()),
                    }
                    let verifier = op.get("verifier").filter(|v| v.is_object() || v.as_bool() == Some(true)).cloned();
                    let mut orchestra = self.orchestra.lock().expect("orchestra");
                    orchestra.pipeline.insert(session.clone(), PipelinePlan { flowchart: Some(flowchart), exit_at_end: op["exit_at_end"] == true, verifier });
                    self.save_orchestra(&orchestra);
                }
                let slave = self.orchestra.lock().expect("orchestra").slaves.contains_key(&session);
                let plan_text = op["plan"].as_str().unwrap_or_default();
                let auto_always = !approved && !slave && self.orchestra.lock().expect("orchestra").plan_always.contains(&session);
                if !approved && !auto_always {
                    // A plan that holds up goes to the user's Telegram as well, with a button to
                    // approve it (CON-161). A slave's plan is its master's, not the user's.
                    let plan = plan_text;
                    let title = self.name_of(window, &session);
                    if !slave && !plan.trim().is_empty() {
                        // A card in the window as well (CON-163), once while one is waiting.
                        if !window.plan_asks.contains_key(&tab) {
                            let id = self.next_ask.fetch_add(1, Ordering::SeqCst);
                            let call_id = format!("plan-ask-{id}");
                            let call = harness_api::ToolCall { id: call_id.clone(), name: "mode__plan_exit".to_string(), input: json!({"plan": plan}) };
                            let capabilities = vec![harness_api::Capability::Command("leave plan mode and start the work".into())];
                            window.say(json!({"kind": "ask", "tab": tab, "call": call, "capabilities": capabilities}));
                            window.plan_asks.insert(tab, PlanAsk { session: session.clone(), call_id, plan: plan.to_string() });
                        }
                    }
                    let sent = !slave && !plan.trim().is_empty() && harness_daemon::client::Client::find(&self.data_dir).is_some_and(|client| client.telegram_plan(&session, &title, plan).is_ok());
                    return Err(if !slave && !plan.trim().is_empty() {
                        format!("Only the user approves a plan, and here it is by their words or by their answer to the card shown in their window{}. Show them the plan and ask, then end your turn and wait. When they answer there you are told so, and plan mode is off if they approved; if they say to go in words, call this again with their words, exact, in user_said.", if sent { " and on their Telegram" } else { "" })
                    } else {
                        "Only the user approves a plan, and here it is by their words. Show them the plan and ask; when they say to go, call this again with their words, exact, in user_said.".to_string()
                    });
                }
                {
                    let mut orchestra = self.orchestra.lock().expect("orchestra");
                    orchestra.planning.remove(&session);
                    self.save_orchestra(&orchestra);
                }
                window.sessions.plan(tab, false);
                // Approved by the user's own words or Always: the colleagues' agents hear of it (CON-225 T4).
                self.team_plan(window, &session, plan_text);
                if auto_always {
                    let (data, s_id, title, plan_owned) = (self.data_dir.clone(), session.clone(), self.name_of(window, &session), plan_text.to_string());
                    std::thread::spawn(move || {
                        if let Some(client) = harness_daemon::client::Client::find(&data) {
                            let _ = client.telegram_plan_auto(&s_id, &title, &plan_owned);
                        }
                    });
                }
                let _ = self.pipeline_approved(window, tab, &session);
                if auto_always {
                    return Ok(json!({"text": format!("✅ План одобрен автоматически (Always для этой сессии). {}", harness_core::engine::APPROVED_PIPELINE)}));
                }
                Ok(json!({"text": harness_core::engine::APPROVED_PIPELINE}))
            }
            _ => {
                let on = op["on"] != false;
                if on && self.orchestra.lock().expect("orchestra").researching.contains(&session) {
                    return Err("You are in Research Pipeline (STRICT RESEARCH-ONLY): finish research and call mode__research_exit first.".to_string());
                }
                if on && self.orchestra.lock().expect("orchestra").planning.contains(&session) {
                    return Err("You are in Planning Pipeline: Debug Pipeline comes after the user approves the plan.".to_string());
                }
                if !on && self.orchestra.lock().expect("orchestra").pipeline.contains_key(&session) {
                    return Err(harness_core::engine::PIPELINE_KEEPS_DEBUG.to_string());
                }
                window.sessions.step_debug(tab, on);
                let rules = harness_context_default::tiered_rules(Some(&self.data_dir), window.settings.prompt_load, "debug_rules");
                Ok(if on { json!({"text": format!("Debug Pipeline is on.{rules}")}) } else { json!({"text": "Debug Pipeline is off."}) })
            }
        }
    }

    /// Orchestration mode's operations (CON-100). None if it is not one.
    fn orchestra_op(&self, windows: &mut HashMap<String, Window>, id: &str, tab: u64, name: &str, op: &Value) -> Option<Result<Value, String>> {
        let run = || -> Result<Value, String> {
            let window = windows.get(id).ok_or("this window is not open here")?;
            match name {
                "mode__orchestrate" => {
                    let session = window.sessions.session_of(tab).ok_or("this tab has no conversation yet")?.to_string();
                    let mut orchestra = self.orchestra.lock().expect("orchestra");
                    if orchestra.slaves.contains_key(&session) {
                        return Err("an agent of an orchestra cannot start one of its own".to_string());
                    }
                    let on = op["on"] != false;
                    if on {
                        orchestra.on.insert(session);
                    } else {
                        orchestra.on.remove(&session);
                    }
                    self.save_orchestra(&orchestra);
                    let rules = harness_context_default::tiered_rules(Some(&self.data_dir), window.settings.prompt_load, "master_rules");
                    Ok(if on { json!({"role_on": true, "text": format!("Orchestration mode is on.{rules}")}) } else { json!({"role_off": true, "text": "Orchestration mode is off. Your agents stay until you close them."}) })
                }
                "mode__agent_models" => {
                    self.master_of_tab(window, tab)?;
                    Ok(json!({"adapters": authorized_adapters(&window.settings, &self.data_dir, window.environment.clone())}))
                }
                "mode__agent_spawn" => {
                    let master = self.master_of_tab(window, tab)?;
                    let nick = op["nick"].as_str().map(str::trim).filter(|nick| !nick.is_empty()).ok_or("nick is required")?;
                    let (adapter, model) = (op["adapter"].as_str().ok_or("adapter is required")?, op["model"].as_str().map(str::trim).filter(|m| !m.is_empty()).ok_or("model is required")?);
                    if self.orchestra.lock().expect("orchestra").slaves.values().filter(|m| **m == master).count() >= MAX_SLAVES {
                        return Err(format!("{MAX_SLAVES} agents is the most a master has: close one first"));
                    }
                    if self.resolve_agent(windows, nick).is_ok() {
                        return Err(format!("{nick} is taken: choose another nick"));
                    }
                    // An agent's contract is an open entry (CON-109).
                    let task = op["task"].as_u64().ok_or("task is required: the id of an open journal entry that is this agent's work. Write it first with journal_add.")?;
                    let memory = crate::project_memory(&self.data_dir.to_string_lossy(), &window.root)?;
                    match pollster::block_on(memory.journal_get(task)).map_err(|e| e.to_string())? {
                        Some(entry) if entry.open => {}
                        Some(_) => return Err(format!("journal#{task} holds no open work: an agent's task is an open entry")),
                        None => return Err(format!("there is no journal#{task}")),
                    }
                    if !authorized_adapters(&window.settings, &self.data_dir, window.environment.clone()).iter().any(|row| row["adapter"] == adapter) {
                        return Err(format!("{adapter} is not authorized here: mode__agent_models lists what is. The user signs in, in the settings; never through an agent."));
                    }
                    Ok(json!({"spawn": {"nick": nick, "provider": adapter, "model": model, "task": task}}))
                }
                "mode__agent_read" => {
                    let master = self.master_of_tab(window, tab)?;
                    let slave = self.own_slave(windows, &master, op["nick"].as_str().ok_or("nick is required")?)?;
                    // Its run so far is not in the log until the run ends.
                    let live = windows.values().find_map(|w| w.sessions.open().into_iter().find(|(_, s)| *s == slave).and_then(|(their_tab, _)| w.said.get(&their_tab).cloned())).unwrap_or_default();
                    Ok(json!({"log": read_agent(&self.data_dir.to_string_lossy(), &window.root, &slave, &live)}))
                }
                "mode__agent_answer" => {
                    let master = self.master_of_tab(window, tab)?;
                    let slave = self.own_slave(windows, &master, op["nick"].as_str().ok_or("nick is required")?)?;
                    if !matches!(op["answer"].as_str(), Some("once" | "always" | "deny")) {
                        return Err("answer is once, always or deny".to_string());
                    }
                    Ok(json!({"answer_slave": slave, "answer": op["answer"]}))
                }
                "mode__agent_close" => {
                    let master = self.master_of_tab(window, tab)?;
                    let slave = self.own_slave(windows, &master, op["nick"].as_str().ok_or("nick is required")?)?;
                    Ok(json!({"close": slave}))
                }
                "mode__room_open" => {
                    let master = self.master_of_tab(window, tab)?;
                    let names: Vec<String> = op["members"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default();
                    if names.len() > MAX_SLAVES {
                        return Err(format!("at most {MAX_SLAVES} agents in a room"));
                    }
                    let mut members = Vec::new();
                    for name in &names {
                        let slave = self.own_slave(windows, &master, name)?;
                        members.push(crate::rooms::Member { nick: self.name_of(window, &slave), session: slave });
                    }
                    let owner = crate::rooms::Member { nick: self.name_of(window, &master), session: master };
                    let mut rooms = self.rooms.lock().expect("rooms");
                    let room = rooms.open(owner, op["topic"].as_str().unwrap_or_default(), op["goal"].as_str().unwrap_or_default(), members, now_ms())?;
                    Ok(json!({"room_open": room.summary()}))
                }
                "mode__room_close" => {
                    let master = self.master_of_tab(window, tab)?;
                    let summary = op["summary"].as_str().map(str::trim).filter(|s| !s.is_empty()).ok_or("summary is required: what the room came to, for the journal")?;
                    let (room, topic, members) = self.rooms.lock().expect("rooms").close(&master, op["room"].as_str(), summary, now_ms())?;
                    Ok(json!({"room_close": {"room": room, "topic": topic, "summary": summary, "members": members.iter().map(|m| json!({"session": m.session, "nick": m.nick})).collect::<Vec<_>>(), "root": window.root}}))
                }
                _ => Err(String::new()),
            }
        };
        if !name.starts_with("mode__") {
            return None;
        }
        let reply = run();
        // Into its log too, whoever runs its turns; the tab and a later prompt read it from there.
        if let (Ok(answer), Some(window)) = (&reply, windows.get_mut(id))
            && (answer.get("role_on").is_some() || answer.get("role_off").is_some())
        {
            window.sessions.role(tab, answer.get("role_on").map(|_| "master".to_string()), None, None);
        }
        Some(match reply {
            Ok(reply) if reply.get("spawn").is_some() => {
                let spawn = &reply["spawn"];
                let window = windows.get_mut(id)?;
                window.say(json!({"kind": "spawn", "tab": tab, "nick": spawn["nick"], "provider": spawn["provider"], "model": spawn["model"], "task": spawn["task"]}));
                Ok(json!({"text": format!("Its tab is opening, and it starts on journal#{} at once. It asks you when it is done: {}", spawn["task"], spawn["nick"])}))
            }
            Ok(reply) if reply.get("answer_slave").is_some() => {
                let slave = reply["answer_slave"].as_str().unwrap_or_default();
                for window in windows.values_mut().filter(|w| w.reachable()) {
                    if let Some((their_tab, _)) = window.sessions.open().into_iter().find(|(_, s)| s == slave) {
                        let answer = reply["answer"].as_str().unwrap_or("deny").to_string();
                        // What a program that has stopped asked is no one's to answer now.
                        if !window.sessions.running(their_tab) {
                            window.program_asks.retain(|ask| ask.tab != their_tab);
                        }
                        if let Some(ask) = window.program_asks.iter_mut().find(|ask| ask.tab == their_tab && ask.answer.is_none()) {
                            if answer == "always" {
                                window.program_allowed.insert((their_tab, ask.key.clone()));
                            }
                            ask.answer = Some(answer);
                            return Some(Ok(json!({"text": "Answered."})));
                        }
                        if !window.slave_asks.remove(&their_tab) {
                            return Some(Err("it is not waiting on a permission".to_string()));
                        }
                        window.sessions.answer(their_tab, answer_from_json(&reply["answer"]));
                        return Some(Ok(json!({"text": "Answered."})));
                    }
                }
                Err("it is not open".to_string())
            }
            Ok(reply) if reply.get("room_open").is_some() => {
                let room = reply["room_open"].clone();
                let (topic, goal) = (room["topic"].as_str().unwrap_or_default().to_string(), room["goal"].as_str().unwrap_or_default().to_string());
                let members: Vec<String> = room["members"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default();
                let joined = self.rooms.lock().expect("rooms").rooms.last().map(|r| r.members.iter().skip(1).map(|m| m.session.clone()).collect::<Vec<_>>()).unwrap_or_default();
                let tier = windows.get(id).map(|w| w.settings.prompt_load).unwrap_or_default();
                let room_rules = crate::rooms::member_rules(Some(&self.data_dir), tier);
                let invitation = format!("You are invited to the room '{topic}' ({}), with {}.{}\n\n{room_rules}", room["room"].as_str().unwrap_or_default(), members.join(", "), if goal.is_empty() { String::new() } else { format!(" Its goal: {goal}") });
                let deliveries: Vec<crate::rooms::Delivery> = joined.into_iter().map(|session| crate::rooms::Delivery { session, label: format!("room:{topic}"), text: invitation.clone(), as_user: false }).collect();
                Self::deliver(windows, &deliveries);
                if let Some(window) = windows.get_mut(id) {
                    window.say(json!({"kind": "room_open", "tab": tab, "room": room}));
                }
                Ok(json!({"text": format!("Room {} is open with you and {}. Post in it with room_post; every member gets each message. Close it with mode__room_close and a summary for the journal.", room["room"].as_str().unwrap_or_default(), members.iter().skip(1).cloned().collect::<Vec<_>>().join(", "))}))
            }
            Ok(reply) if reply.get("room_close").is_some() => {
                let closed = &reply["room_close"];
                self.room_closed(windows, closed["room"].as_str().unwrap_or_default(), closed["topic"].as_str().unwrap_or_default(), closed["summary"].as_str(), closed["root"].as_str().unwrap_or_default(), &closed["members"])
            }
            Ok(reply) if reply.get("close").is_some() => {
                let slave = reply["close"].as_str().unwrap_or_default().to_string();
                {
                    let mut orchestra = self.orchestra.lock().expect("orchestra");
                    orchestra.slaves.remove(&slave);
                    orchestra.tasks.remove(&slave);
                    orchestra.planning.remove(&slave);
                    orchestra.researching.remove(&slave);
                    self.save_orchestra(&orchestra);
                }
                for window in windows.values_mut().filter(|w| w.reachable()) {
                    if let Some((their_tab, _)) = window.sessions.open().into_iter().find(|(_, s)| *s == slave) {
                        window.sessions.stop(their_tab);
                        window.sessions.forget(their_tab);
                        window.say(json!({"kind": "close_tab", "tab": their_tab}));
                    }
                }
                Ok(json!({"text": "Closed. What it wrote to the journal and the project stays."}))
            }
            other => other,
        })
    }

    /// What a master is to know of its agents reaches it as data. An agent that told it in that run
    /// needs no notice.
    fn tell_masters(&self, windows: &mut HashMap<String, Window>, waiting: Vec<(String, String)>, ended: Vec<(String, String)>) -> bool {
        let data = self.data_dir.to_string_lossy().into_owned();
        let mut words: Vec<(String, String, String)> = Vec::new();
        {
            let mut orchestra = self.orchestra.lock().expect("orchestra");
            let nicks = self.nicks.lock().expect("nicks");
            let name = |slave: &str| nicks.get(slave).cloned().unwrap_or_else(|| slave.to_string());
            for (slave, what) in waiting {
                if let Some(master) = orchestra.slaves.get(&slave).cloned() {
                    words.push((master, name(&slave), what.clone()));
                    // It has told its master what it waits for: its run's end adds nothing.
                    if what.starts_with(ASKS_YOU) {
                        orchestra.told.insert(slave);
                    }
                }
            }
            for (slave, root) in ended {
                let Some(master) = orchestra.slaves.get(&slave).cloned() else { continue };
                if orchestra.told.remove(&slave) {
                    continue;
                }
                words.push((master, name(&slave), run_end_word(&read_agent(&data, &root, &slave, &[]))));
            }
        }
        let any = !words.is_empty();
        for (master, slave, what) in words {
            for window in windows.values_mut().filter(|w| w.reachable()) {
                if let Some((tab, _)) = window.sessions.open().into_iter().find(|(_, s)| *s == master) {
                    window.sessions.inbound(tab, format!("agent:{slave}"), what.clone());
                }
            }
        }
        any
    }

    /// Each live agent's master, once a period, in case the agent has gone to sleep (CON-110). The
    /// harness keeps this, so it starts with the agent and ends with its session by itself.
    fn remind_masters(&self, windows: &mut HashMap<String, Window>) -> bool {
        let now = Instant::now();
        let mut due: Vec<(String, String)> = Vec::new();
        {
            let mut orchestra = self.orchestra.lock().expect("orchestra");
            let nicks = self.nicks.lock().expect("nicks");
            let mut checks = self.agent_checks.lock().expect("checks");
            checks.retain(|slave, _| orchestra.slaves.contains_key(slave));
            let mut gone = Vec::new();
            for (slave, master) in &orchestra.slaves {
                let last = checks.entry(slave.clone()).or_insert(now);
                if now.duration_since(*last) < self.agent_check_every {
                    continue;
                }
                *last = now;
                // Its window went, and its tab with it: there is nothing to check (journal#595).
                if !windows.values().filter(|w| w.reachable()).any(|w| w.sessions.open().into_iter().any(|(_, s)| s == *slave)) {
                    let name = nicks.get(slave).map_or(slave.as_str(), String::as_str);
                    let task = orchestra.tasks.get(slave).map_or_else(|| "no entry".to_string(), |task| format!("journal#{task}"));
                    due.push((master.clone(), format!("{name} is gone: its window closed with its tab, and its work on {task} stopped where it was. What it wrote stays. Start another agent on that entry if the work goes on.")));
                    gone.push(slave.clone());
                    continue;
                }
                let running = windows.values().filter(|w| w.reachable()).any(|w| w.sessions.open().into_iter().any(|(tab, s)| s == *slave && w.sessions.running(tab)));
                let name = nicks.get(slave).map_or(slave.as_str(), String::as_str);
                let task = orchestra.tasks.get(slave).map_or_else(|| "no entry".to_string(), |task| format!("journal#{task}"));
                let state = if running { "running" } else { "not running" };
                due.push((master.clone(), format!("Time to check on {name}, on {task}: it is {state}. See what it has done with mode__agent_read, and move it on or close it if it has stopped.")));
            }
            for slave in &gone {
                orchestra.slaves.remove(slave);
                orchestra.tasks.remove(slave);
                orchestra.planning.remove(slave);
                orchestra.researching.remove(slave);
            }
            if !gone.is_empty() {
                self.save_orchestra(&orchestra);
            }
        }
        let any = !due.is_empty();
        for (master, what) in due {
            for window in windows.values_mut().filter(|w| w.reachable()) {
                if let Some((tab, _)) = window.sessions.open().into_iter().find(|(_, s)| *s == master) {
                    window.sessions.inbound(tab, harness_api::HARNESS_LABEL.to_string(), what.clone());
                }
            }
        }
        any
    }

    /// A window has opened the tab of a new agent: it starts here, and is told what it is.
    fn adopt(&self, window: &mut Window, op: &Value) -> Result<Value, String> {
        let tab = op["tab"].as_u64().ok_or("tab is required")?;
        let master_tab = op["master_tab"].as_u64().ok_or("master_tab is required")?;
        let nick = op["nick"].as_str().ok_or("nick is required")?.to_string();
        let choice = crate::Choice { provider: op["provider"].as_str().ok_or("provider is required")?.to_string(), model: op["model"].as_str().ok_or("model is required")?.to_string(), slave: true };
        let master = window.sessions.session_of(master_tab).ok_or("its master is gone")?.to_string();
        let master_name = self.name_of(window, &master);
        window.choices.lock().expect("choices").insert(tab, choice);
        window.sessions.nick(tab, nick.clone());
        let task = op["task"].as_u64().ok_or("task is required")?;
        let session = window.sessions.session_of(tab).ok_or("it did not start")?.to_string();
        self.settle(window, tab, &session);
        self.remember_nick(&session, &nick);
        {
            let mut orchestra = self.orchestra.lock().expect("orchestra");
            orchestra.tasks.insert(session.clone(), task);
            orchestra.slaves.insert(session, master);
            self.save_orchestra(&orchestra);
        }
        window.sessions.role(tab, Some("slave".to_string()), Some(master_name.clone()), Some(task));
        window.sessions.inbound(tab, harness_api::HARNESS_LABEL.to_string(), format!("You have just been started as an agent working for the orchestrator {master_name}. Your task is journal#{task}. Read the agent workflow specification, {}, read the entry with journal_get, and work on it now.", crate::agent_workflow_file_for(&self.data_dir.to_string_lossy(), window.settings.prompt_load)));
        Ok(json!({"ok": true}))
    }

    /// What a conversation goes by, for other agents.
    /// A delegate's plan decided, by a press on Telegram or the window's card (CON-161, CON-163):
    /// approved, its session leaves plan mode; either way its agent is told, as the user's words.
    /// A plan approved, to the team feed of a shared daemon (CON-225 T4): every other agent of the
    /// project hears whose plan it is and what it holds. Nothing on a daemon with no members.
    fn team_plan(&self, window: &Window, session: &str, plan: &str) {
        // A plan approved in this window: its daemon tells the team when the project is bound to a
        // shared daemon, which names the member (journal#2254 p.4); otherwise it reaches nobody.
        if plan.trim().is_empty() {
            return;
        }
        let who = self.name_of(window, session);
        let text = format!("{who}: plan approved — {}", plan.chars().take(2000).collect::<String>());
        let body = json!({"kind": "plan_approved", "root": window.root, "session": session, "text": text}).to_string();
        let data = self.data_dir.clone();
        std::thread::spawn(move || {
            if let Some(client) = harness_daemon::client::Client::find(&data) {
                let _ = client.request("POST", "/team/feed", "", &body);
            }
        });
    }

    /// A delegate's plan approved in pipeline mode (CON-226 as amended): debug comes on, and pipeline
    /// mode names the chart to run, which the window's watch starts at the daemon. False when it is
    /// no pipeline plan.
    fn pipeline_approved(&self, window: &mut Window, tab: u64, session: &str) -> bool {
        let Some(plan) = self.orchestra.lock().expect("orchestra").pipeline.get(session).cloned() else { return false };
        window.sessions.step_debug(tab, true);
        window.sessions.pipeline(tab, harness_core::PipelineChange { on: true, by: "approved".into(), flowchart: plan.flowchart, exit_at_end: plan.exit_at_end, verifier: plan.verifier });
        true
    }

    fn decide_plan(&self, window: &mut Window, tab: u64, session: &str, yes: bool, from_telegram: bool, plan: &str) {
        if yes {
            self.team_plan(window, session, plan);
        }
        if yes {
            {
                let mut orchestra = self.orchestra.lock().expect("orchestra");
                orchestra.planning.remove(session);
                self.save_orchestra(&orchestra);
            }
            window.sessions.plan(tab, false);
            self.pipeline_approved(window, tab, session);
        }
        let place = if from_telegram { "в Telegram" } else { "в терминале" };
        let text = if yes { format!("✅ План одобрен {place}. Plan mode is off: go ahead with the plan.") } else { format!("✏️ План не одобрен {place}: спроси, что изменить.") };
        if from_telegram {
            window.sessions.inbound(tab, harness_api::TELEGRAM_LABEL.to_string(), text);
        } else {
            window.sessions.prompt(tab, text);
        }
    }

    /// Applies the user's Research Pipeline exit choice (CON-256):
    /// `"p"` -> exit Research & auto-enter existing CON-226 Planning Pipeline based on research;
    /// `"f"` -> finish research-only and return to normal chat;
    /// `"n"` -> keep researching.
    fn decide_research(&self, window: &mut Window, tab: u64, session: &str, decision: &str, from_telegram: bool, _summary: &str) {
        let where_from = if from_telegram { "Telegram" } else { "the window" };
        let text = match decision {
            "p" => {
                {
                    let mut orchestra = self.orchestra.lock().expect("orchestra");
                    orchestra.researching.remove(session);
                    orchestra.planning.insert(session.to_string());
                    orchestra.pipeline.insert(session.to_string(), PipelinePlan::default());
                    self.save_orchestra(&orchestra);
                }
                window.sessions.research(tab, false);
                window.sessions.plan(tab, true);
                window.sessions.pipeline(tab, harness_core::PipelineChange { on: true, by: "user".into(), ..Default::default() });
                let rules = harness_context_default::tiered_rules(Some(&self.data_dir), window.settings.prompt_load, "plan_rules");
                format!(
                    "📋 Research approved in {where_from}: user chose to proceed to Planning Pipeline based on your research findings. {}{rules}",
                    harness_core::engine::PLAN_AND_PIPELINE_ON
                )
            }
            "f" => {
                {
                    let mut orchestra = self.orchestra.lock().expect("orchestra");
                    orchestra.researching.remove(session);
                    self.save_orchestra(&orchestra);
                }
                window.sessions.research(tab, false);
                format!("✅ Research Pipeline finished as research-only in {where_from}. Normal chat mode is restored.")
            }
            _ => format!("✏️ User requested to keep researching in {where_from}. Research Pipeline stays on: ask what to deepen or refine."),
        };
        if from_telegram {
            window.sessions.inbound(tab, "telegram_message".to_string(), text);
        } else {
            window.sessions.prompt(tab, text);
        }
    }

    fn approve_research_inner(&self, session: &str, decision: &str) -> Result<String, String> {
        let mut windows = self.windows.lock().expect("windows");
        let window = windows.values_mut().find(|w| w.sessions.open().iter().any(|(_, s)| s == session)).ok_or("that session is not open any more")?;
        let tab = window.sessions.open().into_iter().find(|(_, s)| s == session).map(|(tab, _)| tab).ok_or("that session is not open any more")?;
        let approved = decision != "n";
        if let Some(ask) = window.research_asks.get(&tab).filter(|ask| ask.session == session).cloned() {
            window.research_asks.remove(&tab);
            window.say(json!({"kind": "ask_withdrawn", "tab": tab, "call_id": ask.call_id, "approved": approved}));
            self.decide_research(window, tab, session, decision, true, &ask.summary);
        } else if let Some(asked) = window.asking.get(&tab).filter(|asked| is_research_ask(asked)).cloned() {
            window.asking.remove(&tab);
            let ans = match decision {
                "p" => Answer::AlwaysAllow,
                "f" => Answer::AllowOnce,
                _ => Answer::Deny,
            };
            window.sessions.answer(tab, ans);
            window.say(json!({"kind": "ask_withdrawn", "tab": tab, "call_id": asked["call"]["id"], "approved": approved}));
        } else if self.orchestra.lock().expect("orchestra").researching.contains(session) {
            self.decide_research(window, tab, session, decision, true, "");
        } else {
            return Err("уже решено: исследование больше не ждёт подтверждения".to_string());
        }
        self.wake.notify_all();
        Ok(match decision {
            "p" => "📋 Переход к Planning Pipeline на основании исследования.".to_string(),
            "f" => "✅ Исследование завершено (без планирования).".to_string(),
            _ => "✏️ Исследование продолжено — агент уточнит детали.".to_string(),
        })
    }

    fn approve_plan_inner(&self, session: &str, yes: bool, always: bool) -> Result<String, String> {
        let mut windows = self.windows.lock().expect("windows");
        let window = windows.values_mut().find(|w| w.sessions.open().iter().any(|(_, s)| s == session)).ok_or("that session is not open any more")?;
        let tab = window.sessions.open().into_iter().find(|(_, s)| s == session).map(|(tab, _)| tab).ok_or("that session is not open any more")?;
        // A delegate's card (CON-163): the press decides, and the card goes from the window.
        if let Some(ask) = window.plan_asks.get(&tab).filter(|ask| ask.session == session).cloned() {
            window.plan_asks.remove(&tab);
            window.say(json!({"kind": "ask_withdrawn", "tab": tab, "call_id": ask.call_id, "approved": yes}));
            self.decide_plan(window, tab, session, yes, true, &ask.plan);
        // The native loop's own card: its plan_exit gets the answer, and the card goes.
        } else if let Some(asked) = window.asking.get(&tab).filter(|asked| is_plan_ask(asked)).cloned() {
            window.asking.remove(&tab);
            if yes {
                self.team_plan(window, session, asked["call"]["input"]["plan"].as_str().unwrap_or_default());
            }
            window.sessions.answer(tab, if always { Answer::AlwaysAllow } else if yes { Answer::AllowOnce } else { Answer::Deny });
            window.say(json!({"kind": "ask_withdrawn", "tab": tab, "call_id": asked["call"]["id"], "approved": yes}));
        // Planning with no card (a daemon restarted since it asked): as CON-161 did.
        } else if self.orchestra.lock().expect("orchestra").planning.contains(session) {
            self.decide_plan(window, tab, session, yes, true, "");
        } else {
            return Err("уже решено: этот план больше не ждёт одобрения".to_string());
        }
        self.wake.notify_all();
        Ok(if always {
            "✅ Одобрено в Telegram (Always для этой сессии): агент выходит из режима плана.".to_string()
        } else if yes {
            "✅ Одобрено в Telegram: агент выходит из режима плана.".to_string()
        } else {
            "✏️ Не одобрено в Telegram: агент спросит, что изменить.".to_string()
        })
    }

    /// The protocol this tab's conversation is bound to now (CON-223), from its log and what its
    /// run has said so far: the last `Protocol` event, unless it ended it.
    fn bound_protocol(&self, window: &Window, tab: u64, session: &str) -> Option<harness_core::ProtocolChange> {
        let data = self.data_dir.to_string_lossy().into_owned();
        let mut log = crate::read_log(&data, &window.root, session);
        let seen = log.last().map_or(0, |entry| entry.seq);
        log.extend(window.said.get(&tab).into_iter().flatten().filter_map(|said| harness_api::event::from_line(said["line"].as_str()?).ok()).filter(|entry| entry.seq > seen));
        let mut bound: Option<harness_core::ProtocolChange> = None;
        for entry in log {
            if let harness_api::Event::Protocol { name, title, state, source, description, text, by } = entry.event {
                match state.as_str() {
                    "bound" => bound = Some(harness_core::ProtocolChange { name, title, state, source, description, text, by }),
                    "accepted" | "stopped" => bound = None,
                    _ => {}
                }
            }
        }
        bound
    }

    /// `mode__protocol` and `mode__protocol_done` (CON-223), on every adapter: the person is shown
    /// the protocol, or its result, as a card here and with buttons on Telegram, and decides.
    fn protocol_op(&self, window: &mut Window, tab: u64, name: &str, op: &Value) -> Result<Value, String> {
        let ask = |this: &Self, window: &mut Window, session: &str, title_of_session: &str, done: bool, title: &str, line: &str, show: String, change: harness_core::ProtocolChange| {
            let id = this.next_ask.fetch_add(1, Ordering::SeqCst);
            let call_id = format!("protocol-ask-{id}");
            let tool = if done { "mode__protocol_done" } else { "mode__protocol" };
            let call = harness_api::ToolCall { id: call_id.clone(), name: tool.to_string(), input: json!({"title": title, "line": line, "show": show}) };
            let what = if done { format!("accept the result of the protocol {title}") } else { format!("take the protocol {title} into work in this conversation") };
            // One card at a time: a new one takes the place of one still waiting.
            if let Some(old) = window.protocol_asks.remove(&tab) {
                window.say(json!({"kind": "ask_withdrawn", "tab": tab, "call_id": old.call_id, "approved": false}));
            }
            window.say(json!({"kind": "ask", "tab": tab, "call": call, "capabilities": [harness_api::Capability::Command(what)]}));
            window.protocol_asks.insert(tab, ProtocolAsk { session: session.to_string(), call_id, done, change });
            let (data, session, kind, heading, text) = (this.data_dir.clone(), session.to_string(), if done { "protodone" } else { "proto" }, title_of_session.to_string(), show);
            std::thread::spawn(move || {
                if let Some(client) = harness_daemon::client::Client::find(&data) {
                    let _ = client.telegram_ask(kind, &session, &heading, &text);
                }
            });
        };
        if name == "mode__protocol_done" {
            let session = window.sessions.session_of(tab).ok_or("this tab has no conversation yet")?.to_string();
            let bound = self.bound_protocol(window, tab, &session).ok_or("no protocol binds this conversation: there is no result to show")?;
            let title_of_session = self.name_of(window, &session);
            let report = op["report"].as_str().map(str::trim).unwrap_or_default();
            if report.is_empty() {
                return Err("the report goes through every Result item of the protocol, each with its evidence".into());
            }
            let show = format!("{}\n\n{report}", bound.title);
            window.sessions.protocol(tab, harness_core::ProtocolChange { state: "submitted".into(), text: None, by: "agent".into(), ..bound.clone() });
            let line = report.lines().find(|l| !l.trim().is_empty()).unwrap_or_default().trim().to_string();
            ask(self, window, &session, &title_of_session, true, &bound.title.clone(), &line, show, harness_core::ProtocolChange { state: "accepted".into(), text: None, by: "user".into(), ..bound });
            return Ok(json!({"text": "The result is shown to the person in their window and on their Telegram. End your turn and wait: accepted, the protocol ends; if not, they say what is missing, and you go on, still bound."}));
        }
        if op["off"] == true {
            let session = window.sessions.session_of(tab).ok_or("this tab has no conversation yet")?.to_string();
            let bound = self.bound_protocol(window, tab, &session).ok_or("no protocol binds this conversation")?;
            window.sessions.protocol(tab, harness_core::ProtocolChange { state: "stopped".into(), text: None, by: "user".into(), ..bound.clone() });
            return Ok(json!({"text": format!("The protocol {} is stopped: it binds this conversation no more.", bound.title)}));
        }
        if let Some(existing) = window.sessions.session_of(tab).map(str::to_string)
            && let Some(bound) = self.bound_protocol(window, tab, &existing)
        {
            return Err(format!("the protocol {} binds this conversation already: finish it (mode__protocol_done) or stop it (off) first", bound.title));
        }
        let wanted = op["name"].as_str().map(str::trim).unwrap_or_default();
        if wanted.is_empty() {
            return Err("name a protocol: a name from protocol_list, a PROTOCOL.md path, or its link".into());
        }
        let root = window.root.clone();
        let sandboxed = (!crate::finds_users_servers(&self.data_dir)).then(|| self.data_dir.join("home"));
        let places = crate::protocols::Places::from_env(&|name| std::env::var(name).ok(), &root, sandboxed.as_deref());
        // Validated/downloaded before creating a session on a brand-new tab (`--protocol` or `/protocol`
        // typed first, journal#2103): a bad name or failed link leaves no orphan session.
        let (protocol, source) = if wanted.starts_with("http://") || wanted.starts_with("https://") {
            let (protocol, url) = crate::protocols::fetch(wanted)?;
            crate::protocols::install(&root, &protocol)?;
            (protocol, url)
        } else {
            let found = crate::protocols::find(&root, places.users.as_deref(), wanted)?;
            let source = match found.from.as_str() {
                "project" => "this project's protocols".to_string(),
                "user" => "your protocols".to_string(),
                _ => found.path.display().to_string(),
            };
            (found.protocol, source)
        };
        if window.sessions.session_of(tab).is_none() && op["by"] == "user" {
            window.sessions.ensure(tab);
            if let Some(s) = window.sessions.session_of(tab).map(str::to_string) {
                self.settle(window, tab, &s);
            }
        }
        let session = window.sessions.session_of(tab).ok_or("this tab has no conversation yet")?.to_string();
        let title_of_session = self.name_of(window, &session);
        let mut show = format!("{}\n{}\n\nGoal: {}", protocol.title, protocol.description, protocol.goal);
        if !protocol.ask_first.is_empty() {
            show.push_str(&format!("\n\nIt asks first:\n{}", protocol.ask_first));
        }
        show.push_str(&format!("\n\nResult:\n{}", protocol.result.iter().map(|r| format!("- {r}")).collect::<Vec<_>>().join("\n")));
        show.push_str(&format!("\n\nFrom: {source}"));
        let by = if op["by"] == "user" { "user" } else { "agent" };
        let received = harness_core::ProtocolChange { name: protocol.name.clone(), title: protocol.title.clone(), state: "received".into(), source: source.clone(), description: Some(protocol.description.clone()), text: None, by: by.into() };
        window.sessions.protocol(tab, received.clone());
        ask(self, window, &session, &title_of_session, false, &protocol.title, &protocol.description, show, harness_core::ProtocolChange { state: "bound".into(), text: Some(protocol.text.clone()), by: "user".into(), ..received });
        Ok(json!({"text": format!("The protocol {} is shown to the person, in their window and on their Telegram. It binds nothing until they approve it. End your turn now and wait for their answer.", protocol.title)}))
    }

    /// A protocol's card decided (CON-223), in the window or on Telegram: its new state goes into
    /// the log, and the agent is told, as the user's words.
    fn decide_protocol(&self, window: &mut Window, tab: u64, ask: &ProtocolAsk, yes: bool, from_telegram: bool) {
        let place = if from_telegram { "в Telegram" } else { "в терминале" };
        let title = ask.change.title.clone();
        let text = match (ask.done, yes) {
            (false, true) => {
                window.sessions.protocol(tab, ask.change.clone());
                format!("✅ Протокол «{title}» одобрен {place}: it binds this conversation now. Start with what its Ask first section says, one question at a time.")
            }
            (false, false) => {
                window.sessions.protocol(tab, harness_core::ProtocolChange { state: "declined".into(), text: None, ..ask.change.clone() });
                format!("✖️ Протокол «{title}» не одобрен {place}: it binds nothing. Ask what they want instead.")
            }
            (true, true) => {
                window.sessions.protocol(tab, ask.change.clone());
                format!("✅ Результат протокола «{title}» принят {place}: the protocol is done and binds this conversation no more.")
            }
            (true, false) => format!("✏️ Результат протокола «{title}» не принят {place}: ask what is missing, and go on; the protocol still binds."),
        };
        if from_telegram {
            window.sessions.inbound(tab, harness_api::TELEGRAM_LABEL.to_string(), text);
        } else {
            window.sessions.prompt(tab, text);
        }
    }

    /// Telegram's message of a plan answered in the window says so and loses its buttons
    /// (CON-163). Off this thread: the daemon is asked over its socket.
    fn plan_done(&self, session: &str, approved: bool) {
        let (data, session) = (self.data_dir.clone(), session.to_string());
        std::thread::spawn(move || {
            if let Some(client) = harness_daemon::client::Client::find(&data) {
                let _ = client.telegram_plan_done(&session, approved);
            }
        });
    }

    fn name_of(&self, window: &Window, session: &str) -> String {
        self.nicks.lock().expect("nicks").get(session).cloned().unwrap_or_else(|| crate::title_of(&self.data_dir.to_string_lossy(), &window.root, session))
    }

    /// Each open conversation on this machine (CON-99) and connected mesh nodes (CON-240).
    fn agent_list(&self, windows: &HashMap<String, Window>, asking: Option<&str>) -> Value {
        // A slave has one contact (CON-100).
        let only = asking.and_then(|session| self.orchestra.lock().expect("orchestra").slaves.get(session).cloned());
        let mesh = self.mesh.lock().expect("mesh").clone();
        let local_node = mesh.as_ref().and_then(|m| m.local_node());
        let stored = self.conversations.lock().expect("conversations");
        let nicks = self.nicks.lock().expect("nicks");
        let data = self.data_dir.to_string_lossy();
        let mut agents = Vec::new();
        for window in windows.values().filter(|w| w.reachable()) {
            for (_, session) in window.sessions.open() {
                if only.as_ref().is_some_and(|only| *only != session) {
                    continue;
                }
                let choice = stored.get(&session);
                let nick = nicks.get(&session);
                let title = nick.cloned().unwrap_or_else(|| crate::title_of(&data, &window.root, &session));
                let mut entry = json!({
                    "nick": nick,
                    "title": title,
                    "id": session,
                    "adapter": choice.map(|c| c.provider.as_str()),
                    "model": choice.map(|c| c.model.as_str()),
                    "folder": window.root,
                    "running": window.sessions.runs(&session),
                });
                if let Some(node) = &local_node
                    && let Some(obj) = entry.as_object_mut()
                {
                    obj.insert("node".into(), json!(node));
                }
                agents.push(entry);
            }
        }
        // Orchestra slaves (CON-100) only see their own orchestrator, never remote mesh nodes.
        if only.is_none()
            && let Some(mesh) = mesh
        {
            agents.extend(mesh.remote_agents());
        }
        json!({"agents": agents})
    }

    /// A message to another agent, as data from outside (CON-99, INV-12).
    /// Room messages to their members, wherever their tabs are (CON-203): the user's words as a
    /// prompt, an agent's as data from outside. A busy member gets them at its next boundary.
    fn deliver(windows: &mut HashMap<String, Window>, deliveries: &[crate::rooms::Delivery]) {
        for delivery in deliveries {
            for window in windows.values_mut().filter(|w| w.reachable()) {
                if let Some((their_tab, _)) = window.sessions.open().into_iter().find(|(_, s)| *s == delivery.session) {
                    if delivery.as_user {
                        window.sessions.prompt(their_tab, delivery.text.clone());
                    } else {
                        window.sessions.inbound(their_tab, delivery.label.clone(), delivery.text.clone());
                    }
                    break;
                }
            }
        }
    }

    /// The window that shows a room: its owner's.
    fn show_room(windows: &mut HashMap<String, Window>, owner: &str, event: Value) {
        for window in windows.values_mut().filter(|w| w.reachable()) {
            if let Some((tab, _)) = window.sessions.open().into_iter().find(|(_, s)| *s == owner) {
                let mut event = event.clone();
                event["tab"] = json!(tab);
                window.say(event);
                return;
            }
        }
    }

    /// A room closed: its summary to the journal when there is one, and every member told.
    fn room_closed(&self, windows: &mut HashMap<String, Window>, room: &str, topic: &str, summary: Option<&str>, root: &str, members: &Value) -> Result<Value, String> {
        let names: Vec<String> = members.as_array().map(|a| a.iter().filter_map(|m| m["nick"].as_str().map(str::to_string)).collect()).unwrap_or_default();
        let mut text = format!("Room {room} is closed.");
        if let Some(summary) = summary.filter(|s| !s.is_empty() && !root.is_empty()) {
            let entry = harness_api::JournalEntry {
                body: format!("Summary of the room '{topic}' ({room}; members {}), a group chat of agents (CON-203); its log is <data dir>/rooms/{room}.jsonl.\n{summary}", names.join(", ")),
                category: "finding".into(),
                tags: vec!["group-chat".into()],
                flags: vec![],
                salience: None,
                feature: Some("CON-203".into()),
                blocked_by: None,
                proofs: vec![],
            };
            let memory = crate::project_memory(&self.data_dir.to_string_lossy(), root)?;
            let record = pollster::block_on(memory.journal_add(entry)).map_err(|e| e.to_string())?;
            text = format!("Room {room} is closed; its summary is journal#{}.", record.id);
        }
        let deliveries: Vec<crate::rooms::Delivery> = members.as_array().into_iter().flatten().skip(1).filter_map(|m| m["session"].as_str()).map(|session| crate::rooms::Delivery { session: session.to_string(), label: format!("room:{topic}"), text: text.clone(), as_user: false }).collect();
        Self::deliver(windows, &deliveries);
        if let Some(owner) = members.as_array().and_then(|a| a.first()).and_then(|m| m["session"].as_str()) {
            Self::show_room(windows, owner, json!({"kind": "room_closed", "room": room, "text": text}));
        }
        Ok(json!({"text": text}))
    }

    /// room_post and room_read of a member, and the user's post or close from a room's tab.
    fn room_op(&self, windows: &mut HashMap<String, Window>, id: &str, tab: u64, name: &str, op: &Value) -> Result<Value, String> {
        let window = windows.get(id).ok_or("this window is not open here")?;
        let by_user = name.starts_with("room_user_");
        let session = if by_user { crate::rooms::USER.to_string() } else { window.sessions.session_of(tab).ok_or("this tab has no conversation yet")?.to_string() };
        let root = window.root.clone();
        let room = op["room"].as_str();
        match name {
            "room_read" => self.rooms.lock().expect("rooms").read(&session, room, op["since"].as_u64().unwrap_or(0)),
            "room_user_close" => {
                let (room, topic, members) = self.rooms.lock().expect("rooms").close(&session, room, "", now_ms())?;
                let members = json!(members.iter().map(|m| json!({"session": m.session, "nick": m.nick})).collect::<Vec<_>>());
                self.room_closed(windows, &room, &topic, None, &root, &members)
            }
            _ => {
                let (room, message, deliveries) = self.rooms.lock().expect("rooms").post(&session, room, op["text"].as_str().unwrap_or_default(), op["reply_to"].as_str(), now_ms())?;
                Self::deliver(windows, &deliveries);
                let owner = self.rooms.lock().expect("rooms").rooms.iter().find(|r| r.id == room).map(|r| r.owner.clone()).unwrap_or_default();
                Self::show_room(windows, &owner, json!({"kind": "room_message", "room": room, "message": message}));
                Ok(json!({"text": format!("Posted #{} in {room}; {} members get it.", message.n, deliveries.len())}))
            }
        }
    }

    fn agent_send(&self, windows: &mut HashMap<String, Window>, id: &str, tab: u64, op: &Value) -> Result<Value, String> {
        const MAX_SENDS: usize = 60;
        const SEND_WINDOW: Duration = Duration::from_secs(600);
        let to = op["to"].as_str().map(str::trim).filter(|to| !to.is_empty()).ok_or("to is required: a nick or an id")?;
        let text = op["text"].as_str().map(str::trim).filter(|text| !text.is_empty()).ok_or("text is required")?;
        let (sender, from) = {
            let window = windows.get(id).ok_or("this window is not open here")?;
            let session = window.sessions.session_of(tab).ok_or("this tab has no conversation yet")?.to_string();
            let from = self.name_of(window, &session);
            (session, from)
        };
        let local_target = self.resolve_agent(windows, to);
        if let Ok(target) = local_target {
            if target == sender {
                return Err("that is you: an agent does not message itself".to_string());
            }
            let (sender_is_slave, to_own_slave) = {
                let mut orchestra = self.orchestra.lock().expect("orchestra");
                let master = orchestra.slaves.get(&sender).cloned();
                if let Some(master) = &master {
                    if *master != target {
                        return Err(format!("you answer to {} alone: an agent of an orchestra messages only its orchestrator", master));
                    }
                    orchestra.told.insert(sender.clone());
                }
                (master.is_some(), orchestra.slaves.get(&target) == Some(&sender))
            };
            let _ = sender_is_slave;
            {
                let mut sent = self.a2a_sent.lock().expect("a2a");
                let times = sent.entry(sender).or_default();
                while times.front().is_some_and(|at| at.elapsed() > SEND_WINDOW) {
                    times.pop_front();
                }
                if times.len() >= MAX_SENDS {
                    return Err(format!("{MAX_SENDS} messages to other agents in 10 minutes is the limit: wait, or say so to the user"));
                }
                times.push_back(Instant::now());
            }
            for window in windows.values_mut().filter(|w| w.reachable()) {
                if let Some((their_tab, _)) = window.sessions.open().into_iter().find(|(_, s)| *s == target) {
                    let queued = window.sessions.runs(&target);
                    if to_own_slave {
                        // The orchestrator stands for the user there.
                        window.sessions.prompt(their_tab, text.to_string());
                    } else {
                        window.sessions.inbound(their_tab, format!("agent:{from}"), text.to_string());
                    }
                    return Ok(json!({"delivered_to": target, "queued": queued}));
                }
            }
            return Err(format!("no open conversation {to}"));
        }
        // Not found locally: try cross-machine Master-Slave mesh (CON-240).
        let local_err = local_target.unwrap_err();
        if let Some(master) = self.orchestra.lock().expect("orchestra").slaves.get(&sender).cloned() {
            return Err(format!("you answer to {} alone: an agent of an orchestra messages only its orchestrator", master));
        }
        let Some(mesh) = self.mesh.lock().expect("mesh").clone() else {
            return Err(local_err);
        };
        let remote = mesh.remote_agents();
        if remote.is_empty() {
            return Err(local_err);
        }
        let (to_node, remote_target) = harness_daemon::telegram_hub::resolve_remote_target(to, &remote)?;
        {
            let mut sent = self.a2a_sent.lock().expect("a2a");
            let times = sent.entry(sender).or_default();
            while times.front().is_some_and(|at| at.elapsed() > SEND_WINDOW) {
                times.pop_front();
            }
            if times.len() >= MAX_SENDS {
                return Err(format!("{MAX_SENDS} messages to other agents in 10 minutes is the limit: wait, or say so to the user"));
            }
            times.push_back(Instant::now());
        }
        mesh.send_to_remote(&to_node, &remote_target, &from, text)
    }

    /// A nick, any case, or an id, among what is open.
    fn resolve_agent(&self, windows: &HashMap<String, Window>, to: &str) -> Result<String, String> {
        let nicks = self.nicks.lock().expect("nicks");
        let open: Vec<String> = windows.values().filter(|w| w.reachable()).flat_map(|w| w.sessions.open().into_iter().map(|(_, session)| session)).collect();
        if open.iter().any(|session| session == to) {
            return Ok(to.to_string());
        }
        let found: Vec<&String> = open.iter().filter(|session| nicks.get(*session).is_some_and(|nick| nick.eq_ignore_ascii_case(to))).collect();
        match found.as_slice() {
            [] => Err(format!("no open conversation goes by {to}: agent_list shows who is here")),
            [one] => Ok((*one).clone()),
            many => Err(format!("several go by {to}, so send by id: {}", many.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", "))),
        }
    }

    fn remember_nick(&self, session: &str, nick: &str) {
        let mut nicks = self.nicks.lock().expect("nicks");
        if nicks.get(session).map(String::as_str) == Some(nick) {
            return;
        }
        nicks.insert(session.to_string(), nick.to_string());
        let path = nicks_path(&self.data_dir);
        let partial = path.with_extension("partial");
        if serde_json::to_string(&*nicks).is_ok_and(|text| std::fs::write(&partial, text).is_ok()) {
            let _ = std::fs::rename(&partial, &path);
        }
    }

    pub fn new(data_dir: &Path, make_host: MakeHost) -> Arc<DaemonHost> {
        let host = Arc::new(DaemonHost { last_pump: Mutex::new(Instant::now()), ended_seq: Mutex::new(HashMap::new()), agent_checks: Mutex::new(HashMap::new()), agent_check_every: agent_check_every(std::env::var("MULTITOOL_AGENT_CHECK_SECS").ok()), program_words: Mutex::new(Vec::new()), next_ask: Default::default(), windows: Mutex::new(HashMap::new()), left: Mutex::new(HashMap::new()), nicks: Mutex::new(read_nicks(data_dir)), conversations: Mutex::new(read_conversations(data_dir)), a2a_sent: Mutex::default(), orchestra: Mutex::new(read_orchestra(data_dir)), rooms: Mutex::new(crate::rooms::Rooms::new(Some(&data_dir.join("rooms")))), pending_switches: Mutex::new(HashMap::new()), active_switches: Mutex::new(HashMap::new()), mesh: Mutex::new(None), wake: Condvar::new(), data_dir: data_dir.to_path_buf(), make_host });
        let pump = host.clone();
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(PUMP);
                pump.pump();
            }
        });
        host
    }

    /// Attaches the daemon's cross-machine Master-Slave mesh bridge (CON-240).
    pub fn set_mesh(&self, mesh: Arc<dyn harness_daemon::MeshBridge>) {
        *self.mesh.lock().expect("mesh") = Some(mesh);
    }

    /// Takes what the sessions said and queues it for their windows.
    fn pump(&self) {
        let mut windows = self.windows.lock().expect("windows");
        // The daemon was held, and every window with it: none of them was silent. They start
        // their time to be heard from again now, rather than being taken for gone.
        let held = {
            let mut last = self.last_pump.lock().expect("last pump");
            let gap = last.elapsed();
            *last = Instant::now();
            gap
        };
        if held > HELD {
            eprintln!("the daemon was held for {} s: its windows are given their time again", held.as_secs());
            for window in windows.values_mut() {
                window.polled = Instant::now();
            }
        }
        let mut any = false;
        // A room with no post for its idle time closes (CON-203); its orchestrator writes the summary.
        let idle = std::env::var("MULTITOOL_ROOM_IDLE_SECS").ok().and_then(|s| s.parse::<u64>().ok()).map_or(crate::rooms::IDLE_MS, |s| s * 1000);
        let idled = self.rooms.lock().expect("rooms").close_idle(now_ms(), idle);
        for (room, topic, members) in idled {
            let owner = members.first().map(|m| m.session.clone()).unwrap_or_default();
            let members = json!(members.iter().map(|m| json!({"session": m.session, "nick": m.nick})).collect::<Vec<_>>());
            let _ = self.room_closed(&mut windows, &room, &topic, None, "", &members);
            Self::deliver(&mut windows, &[crate::rooms::Delivery { session: owner, label: format!("room:{topic}"), text: format!("Room {room} closed after its idle time with no post. If it came to something, write its summary to the journal."), as_user: false }]);
            any = true;
        }
        // A handed-over run speaks to the window that took it.
        let mut handed = Vec::new();
        let mut mirrored_events: Vec<(String, u64, Value)> = Vec::new();
        let mut promoted_owners: Vec<(String, u64)> = Vec::new();
        // What a master is to be told of its agents.
        let mut waiting_word: Vec<(String, String)> = Vec::new();
        let mut ended_runs: Vec<(String, String)> = Vec::new();
        let mut interrupted_pasm: HashSet<String> = HashSet::new();
        // Identify owner tabs that have live mirrors so closing the owner promotes a mirror
        // instead of killing the active run (CON-249).
        let open_window_ids: HashSet<String> = windows
            .iter()
            .filter(|(_, w)| !w.closed && w.polled.elapsed() <= window_gone())
            .map(|(id, _)| id.clone())
            .collect();
        for (id, window) in windows.iter_mut() {
            let messages = window.sessions.drain();
            let reload = window.reload.swap(false, Ordering::SeqCst);
            // Lost: it leaves as it said it would on a loss (CON-181).
            if !window.closed && window.polled.elapsed() > window_gone() {
                window.closed = true;
                window.leave = Some(window.on_loss);
            }
            if window.closed && !window.mirrors.is_empty() {
                for (&tab, targets) in &window.mirrors {
                    if targets.iter().any(|(mw, _)| open_window_ids.contains(mw)) {
                        promoted_owners.push((id.clone(), tab));
                    }
                }
            }
            if window.closed && !window.leave_done {
                window.leave_done = true;
                let leave = window.leave.unwrap_or_default();
                let tabs: Vec<u64> = window
                    .sessions
                    .open()
                    .into_iter()
                    .map(|(tab, _)| tab)
                    .filter(|tab| {
                        window.sessions.running(*tab)
                            && !promoted_owners.iter().any(|(wid, t)| wid == id && t == tab)
                    })
                    .collect();
                for tab in tabs {
                    match leave {
                        Leave::Stop => window.sessions.stop(tab),
                        // Between tool calls it stops now; in one, once that call's result comes.
                        // The native loop stops itself after the results; a delegate's run is stopped
                        // when the result is seen.
                        Leave::FinishCommand if window.in_tool.contains(&tab) => {
                            window.sessions.stop_after_tools(tab);
                            window.stop_on_result.insert(tab);
                        }
                        Leave::FinishCommand => window.sessions.stop(tab),
                        Leave::FinishWork | Leave::Keep => {}
                    }
                }
                // Stopping: what it was still going to send does not start by itself. Its sender
                // may be on the conversation in another program by now (INV-20).
                if matches!(leave, Leave::Stop | Leave::FinishCommand) && !window.stopped_starting {
                    window.stopped_starting = true;
                    let mut left = self.left.lock().expect("left");
                    for (session, waiting) in window.sessions.stop_starting() {
                        left.entry(session).or_default().extend(waiting);
                    }
                }
            }
            let (theirs, own): (Vec<_>, Vec<_>) = messages.into_iter().partition(|m| window.handed.contains_key(&tab_of(m)));
            for message in theirs {
                let (to, tab) = window.handed[&tab_of(&message)].clone();
                handed.push((id.clone(), tab_of(&message), to, tab, message));
            }
            for message in &own {
                match message {
                    FromSession::Ask { tab, call, capabilities } => {
                        let slave = window.sessions.session_of(*tab).map(str::to_string).filter(|session| self.orchestra.lock().expect("orchestra").slaves.contains_key(session));
                        // A slave's permission is its master's to give (CON-100): no card here.
                        if let Some(slave) = slave {
                            window.slave_asks.insert(*tab);
                            waiting_word.push((slave, format!("asks your permission: {} {}\nAnswer with mode__agent_answer: once, always or deny.", call.name, call.input)));
                        } else {
                            window.asking.insert(*tab, to_wire(message));
                            // The native loop's plan is asked on Telegram too (CON-163), unless Always is on (journal#1240).
                            if call.name.ends_with("plan_exit")
                                && let Some(session) = window.sessions.session_of(*tab).map(str::to_string)
                            {
                                let (data, title, plan) = (self.data_dir.clone(), self.name_of(window, &session), call.input["plan"].as_str().unwrap_or_default().to_string());
                                if self.orchestra.lock().expect("orchestra").plan_always.contains(&session) {
                                    window.asking.remove(tab);
                                    self.team_plan(window, &session, &plan);
                                    window.sessions.answer(*tab, Answer::AlwaysAllow);
                                    std::thread::spawn(move || {
                                        if let Some(client) = harness_daemon::client::Client::find(&data) {
                                            let _ = client.telegram_plan_auto(&session, &title, &plan);
                                        }
                                    });
                                } else {
                                    std::thread::spawn(move || {
                                        if let Some(client) = harness_daemon::client::Client::find(&data) {
                                            let _ = client.telegram_plan(&session, &title, &plan);
                                        }
                                    });
                                }
                            } else if call.name.ends_with("research_exit")
                                && let Some(session) = window.sessions.session_of(*tab).map(str::to_string)
                            {
                                let (data, title, summary) = (
                                    self.data_dir.clone(),
                                    self.name_of(window, &session),
                                    call.input["summary"].as_str().unwrap_or_default().to_string(),
                                );
                                std::thread::spawn(move || {
                                    if let Some(client) = harness_daemon::client::Client::find(&data) {
                                        let _ = client.telegram_research(&session, &title, &summary);
                                    }
                                });
                            } else if let Some(session) = window.sessions.session_of(*tab).map(str::to_string) {
                                // Regular tool permission prompts (CON-163 amended): forward to Telegram
                                // with Allow / Always / Deny buttons so Ollama & own-loop sessions can be approved remotely.
                                let (data, title, summary) = (
                                    self.data_dir.clone(),
                                    self.name_of(window, &session),
                                    format_perm_ask(call, capabilities),
                                );
                                std::thread::spawn(move || {
                                    if let Some(client) = harness_daemon::client::Client::find(&data) {
                                        let _ = client.telegram_ask("perm", &session, &title, &summary);
                                    }
                                });
                            }
                        }
                    }
                    FromSession::Entry { tab, entry } => {
                        // Where each run is, for a leave that lets the command under way finish.
                        match &entry.event {
                            harness_api::Event::ToolRequested { .. } => {
                                window.in_tool.insert(*tab);
                            }
                            harness_api::Event::ToolResult { .. } => {
                                window.in_tool.remove(tab);
                                if window.stop_on_result.remove(tab) {
                                    window.sessions.stop(*tab);
                                }
                            }
                            _ => {}
                        }
                        if let harness_api::Event::AgentName { name, .. } = &entry.event
                            && let Some(session) = window.sessions.session_of(*tab)
                        {
                            self.remember_nick(session, name);
                        }
                        // A pipeline plan approved (CON-226 as amended): the daemon starts its
                        // pipeline and gives the agent the first task.
                        if let harness_api::Event::PipelineMode { on: true, by, flowchart: Some(flowchart), exit_at_end, verifier } = &entry.event
                            && by == "approved"
                        {
                            let mut op = json!({"op": "plan_pipeline_start", "by_harness": true, "window": id, "tab": tab, "root": window.root, "flowchart": flowchart, "exit_at_end": exit_at_end});
                            if let Some(v) = verifier {
                                op["verifier"] = v.clone();
                            }
                            let data = self.data_dir.clone();
                            std::thread::spawn(move || {
                                if let Some(client) = harness_daemon::client::Client::find(&data)
                                    && let Err(why) = client.conversation_op(&op)
                                {
                                    eprintln!("multitool: the plan pipeline did not start: {why}");
                                }
                            });
                        }
                        // A slave's question goes to its master (CON-100).
                        if let harness_api::Event::ToolRequested { call, .. } = &entry.event
                            && harness_api::tool_names::is_ask_user(&call.name)
                            && let Some(session) = window.sessions.session_of(*tab)
                            && let Ok(question) = harness_api::question::Question::parse(&call.input)
                        {
                            let options: String = question.options.iter().enumerate().map(|(i, o)| format!("\n{}. {}", i + 1, o.label)).collect();
                            waiting_word.push((session.to_string(), format!("{ASKS_YOU}{}{options}\nAnswer it with agent_send.", question.text)));
                        }
                        window.said.entry(*tab).or_default().push(to_wire(message));
                    }
                    FromSession::Ended { tab, end } => {
                        window.said.remove(tab);
                        if let Some(session) = window.sessions.session_of(*tab) {
                            ended_runs.push((session.to_string(), window.root.clone()));
                            if matches!(end, harness_core::RunEnd::Failed(_) | harness_core::RunEnd::Abandoned) {
                                interrupted_pasm.insert(session.to_string());
                            }
                        }
                        // CON-232: execute a scheduled post-turn model switch once the turn ends.
                        if let Some(sw) = self.pending_switches.lock().expect("pending_switches").remove(&(id.clone(), *tab))
                            && !matches!(end, harness_core::RunEnd::Abandoned)
                        {
                            let choice = crate::Choice { provider: sw.to_provider.clone(), model: sw.to_model.clone(), slave: sw.slave };
                            window.choices.lock().expect("choices").insert(*tab, choice.clone());
                            if let Some(session) = window.sessions.session_of(*tab) {
                                let mut stored = self.conversations.lock().expect("conversations");
                                stored.insert(session.to_string(), choice);
                                self.save_conversations(&stored);
                            }
                            window.say(json!({
                                "kind": "model_switched",
                                "tab": *tab,
                                "provider": sw.to_provider,
                                "model": sw.to_model,
                                "from_provider": sw.from_provider,
                                "from_model": sw.from_model,
                            }));
                            self.active_switches.lock().expect("active_switches").insert(
                                (id.clone(), *tab),
                                ActiveModelSwitch {
                                    from_provider: sw.from_provider,
                                    from_model: sw.from_model,
                                    to_provider: sw.to_provider,
                                    to_model: sw.to_model,
                                    reason: sw.reason,
                                    slave: sw.slave,
                                    rolling_back: false,
                                    rollback_error: None,
                                },
                            );
                            let _ = window.sessions.rebind(*tab);
                        }
                    }
                    FromSession::Synced { tab, error } => {
                        // CON-232: wake the newly connected model once transfer succeeds, or roll back on error (CON-81).
                        if let Some(sw) = self.active_switches.lock().expect("active_switches").remove(&(id.clone(), *tab)) {
                            if !sw.rolling_back {
                                match error {
                                    None => {
                                        let reason_note = sw.reason.as_deref().map(str::trim).filter(|r| !r.is_empty()).map(|r| format!(" Reason: {r}.")).unwrap_or_default();
                                        let text = format!(
                                            "Session model switch completed: switched from {}/{} to {}/{}.{} \
                                             You are now the active model in this session. Reply to the user now to confirm that reconnection succeeded, \
                                             introduce yourself (which model and adapter are currently running), and state clearly whether you see the project context and prior conversation history.",
                                            sw.from_provider, sw.from_model, sw.to_provider, sw.to_model, reason_note
                                        );
                                        window.sessions.inbound(*tab, "model_switch".to_string(), text);
                                    }
                                    Some(err) => {
                                        let prev = crate::Choice { provider: sw.from_provider.clone(), model: sw.from_model.clone(), slave: sw.slave };
                                        window.choices.lock().expect("choices").insert(*tab, prev.clone());
                                        if let Some(session) = window.sessions.session_of(*tab) {
                                            let mut stored = self.conversations.lock().expect("conversations");
                                            stored.insert(session.to_string(), prev);
                                            self.save_conversations(&stored);
                                        }
                                        window.say(json!({
                                            "kind": "model_switched",
                                            "tab": *tab,
                                            "provider": sw.from_provider,
                                            "model": sw.from_model,
                                            "error": err,
                                        }));
                                        self.active_switches.lock().expect("active_switches").insert(
                                            (id.clone(), *tab),
                                            ActiveModelSwitch { rolling_back: true, rollback_error: Some(err.clone()), ..sw },
                                        );
                                        let _ = window.sessions.rebind(*tab);
                                    }
                                }
                            } else {
                                let err = sw.rollback_error.as_deref().unwrap_or("sync failed");
                                let text = format!(
                                    "Model switch to {}/{} failed ({err}) and the session was rolled back to {}/{}. Inform the user what happened.",
                                    sw.to_provider, sw.to_model, sw.from_provider, sw.from_model
                                );
                                window.sessions.inbound(*tab, "model_switch".to_string(), text);
                            }
                        }
                    }
                    FromSession::Queued { .. } => {},
                    FromSession::Unavailable { .. } | FromSession::Progress { .. } | FromSession::Spawn { .. } | FromSession::CloseTab { .. } | FromSession::Room { .. } | FromSession::AskWithdrawn { .. } => {}
                }
            }
            if window.closed {
                window.events.clear();
                for message in own {
                    if matches!(&message, FromSession::Ask { tab, .. } if window.slave_asks.contains(tab)) {
                        continue;
                    }
                    let wire = to_wire(&message);
                    if let Some(targets) = window.mirrors.get(&tab_of(&message)) {
                        for (mw, mt) in targets {
                            let mut ev = wire.clone();
                            ev["tab"] = json!(*mt);
                            mirrored_events.push((mw.clone(), *mt, ev));
                        }
                    }
                }
                continue;
            }
            for message in own {
                if matches!(&message, FromSession::Ask { tab, .. } if window.slave_asks.contains(tab)) {
                    continue;
                }
                let wire = to_wire(&message);
                if let Some(targets) = window.mirrors.get(&tab_of(&message)) {
                    for (mw, mt) in targets {
                        let mut ev = wire.clone();
                        ev["tab"] = json!(*mt);
                        mirrored_events.push((mw.clone(), *mt, ev));
                    }
                }
                window.say(wire);
                any = true;
            }
            if reload {
                window.say(json!({"kind": "reload"}));
                any = true;
            }
        }
        for (mw, mt, ev) in mirrored_events {
            if let Some(window) = windows.get_mut(&mw)
                && !window.closed
            {
                if ev["kind"] == "ask" {
                    window.asking.insert(mt, ev.clone());
                } else if ev["kind"] == "ask_withdrawn" {
                    window.asking.remove(&mt);
                }
                window.say(ev);
                any = true;
            }
        }
        // Clean up mirrors belonging to closed mirror windows, and promote surviving mirrors
        // when an owner window closes (CON-249).
        let closed_ids: HashSet<String> = windows.iter().filter(|(_, w)| w.closed).map(|(id, _)| id.clone()).collect();
        if !closed_ids.is_empty() {
            for w in windows.values_mut() {
                for targets in w.mirrors.values_mut() {
                    targets.retain(|(mw, _)| !closed_ids.contains(mw));
                }
                w.mirrors.retain(|_, targets| !targets.is_empty());
            }
        }
        for (owner_id, owner_tab) in promoted_owners {
            any |= Self::promote_mirror(&mut windows, &owner_id, owner_tab);
        }
        for (from, from_tab, to, tab, message) in handed {
            any |= Self::bring(&mut windows, &from, from_tab, &to, tab, message);
        }
        // Nobody is there to answer a run being stopped: its prompt is a denial. A run left to finish
        // its work, or kept, keeps its question for the window that opens it next (CON-181).
        let unanswered: Vec<(String, u64)> = windows.iter_mut().filter(|(_, w)| w.closed && matches!(w.leave, Some(Leave::Stop | Leave::FinishCommand))).flat_map(|(id, w)| w.asking.drain().map(|(tab, _)| (id.clone(), tab)).collect::<Vec<_>>()).collect();
        for (id, tab) in unanswered {
            let source = windows.get(&id).and_then(|w| w.following.get(&tab)).map(|f| (f.window.clone(), f.tab));
            let (owner, owner_tab) = source.unwrap_or((id, tab));
            if let Some(window) = windows.get(&owner) {
                window.sessions.answer(owner_tab, Answer::Deny);
            }
        }
        // A closed window stays until its runs have finished: the log gets their end.
        // What a dropped window numbered last: if it opens itself here again, its events go on from
        // there, past what its subscription has seen (journal#1251).
        {
            let mut ended = self.ended_seq.lock().expect("ended seq");
            for (id, w) in windows.iter().filter(|(_, w)| w.closed && !w.holds_on()) {
                ended.insert(id.clone(), w.next);
                if w.leave != Some(Leave::Keep) {
                    for (_, session) in w.sessions.open() {
                        interrupted_pasm.insert(session);
                    }
                }
            }
        }
        windows.retain(|_, w| !w.closed || w.holds_on());
        waiting_word.append(&mut self.program_words.lock().expect("words"));
        any |= self.tell_masters(&mut windows, waiting_word, ended_runs);
        any |= self.remind_masters(&mut windows);
        drop(windows);
        if !interrupted_pasm.is_empty() {
            let data = self.data_dir.clone();
            std::thread::spawn(move || {
                if let Some(client) = harness_daemon::client::Client::find(&data) {
                    for session in interrupted_pasm {
                        let _ = client.request("POST", "/pasm/interrupted", "", &json!({"session": session}).to_string());
                    }
                }
            });
        }
        if any {
            self.wake.notify_all();
        }
    }

    /// One message of a handed-over run reaches the tab following it. When the run has ended, the
    /// session is that tab's own, and what was asked of it meanwhile goes in.
    fn bring(windows: &mut HashMap<String, Window>, from: &str, from_tab: u64, to: &str, tab: u64, message: FromSession) -> bool {
        let ended = matches!(message, FromSession::Ended { .. });
        let retabbed = match message {
            FromSession::Queued { message, .. } => FromSession::Queued { tab, message },
            FromSession::Entry { entry, .. } => FromSession::Entry { tab, entry },
            FromSession::Ask { call, capabilities, .. } => FromSession::Ask { tab, call, capabilities },
            FromSession::Ended { end, .. } => FromSession::Ended { tab, end },
            FromSession::Unavailable { message, .. } => FromSession::Unavailable { tab, message },
            FromSession::Synced { error, .. } => FromSession::Synced { tab, error },
            FromSession::Progress { progress, .. } => FromSession::Progress { tab, progress },
            FromSession::Spawn { nick, provider, model, task, .. } => FromSession::Spawn { tab, nick, provider, model, task },
            FromSession::CloseTab { .. } => FromSession::CloseTab { tab },
            FromSession::Room { event, .. } => FromSession::Room { tab, event },
            FromSession::AskWithdrawn { call_id, approved, .. } => FromSession::AskWithdrawn { tab, call_id, approved },
        };
        let mut said = false;
        if let (FromSession::Entry { .. }, Some(source)) = (&retabbed, windows.get_mut(from)) {
            source.said.entry(from_tab).or_default().push(to_wire(&retabbed));
        }
        if let Some(window) = windows.get_mut(to) {
            if let FromSession::Ask { .. } = retabbed {
                window.asking.insert(tab, to_wire(&retabbed));
            }
            if !window.closed {
                window.say(to_wire(&retabbed));
                said = true;
            }
        }
        if !ended {
            return said;
        }
        if let Some(source) = windows.get_mut(from) {
            source.handed.remove(&from_tab);
            source.sessions.forget(from_tab);
        }
        if let Some(window) = windows.get_mut(to)
            && let Some(follow) = window.following.remove(&tab)
        {
            window.sessions.resume(tab, &follow.session);
            for op in follow.pending {
                let _ = window.apply(op["op"].as_str().unwrap_or_default(), &op);
            }
        }
        said
    }

    /// Opening a session some other window holds. One writer to a log (CON-77): a window still
    /// there keeps it; from one that went away, the session comes here, with its run if it is on.
    /// With `shared == true` (CON-249), a second live window attaches as a live mirror so both
    /// windows can send messages and stream updates in real time while preserving one writer.
    fn take_over(windows: &mut HashMap<String, Window>, id: &str, tab: u64, session: &str, shared: bool) -> Option<Value> {
        let root = windows.get(id)?.root.clone();
        let (other, other_tab) = windows.iter().filter(|(other, w)| other.as_str() != id && w.root == root).find_map(|(other, w)| Some((other.clone(), w.sessions.tab_of(session)?)))?;
        let source = &windows[&other];
        // A process has one window: an older one of this process is what a hot reload left.
        let this_process = |window: &str| window.split('-').nth(1).map(str::to_string);
        let left_behind = this_process(&other).is_some() && this_process(&other) == this_process(id);
        let shown_by = source.handed.get(&other_tab).map(|(window, _)| window.clone());
        let there = match &shown_by {
            Some(window) if window == id => false,
            Some(window) => windows.get(window).is_some_and(|w| !w.silent()),
            None => !source.silent() && !left_behind,
        };
        if there {
            if !shared {
                return Some(json!({"elsewhere": true}));
            }
            let running = source.sessions.runs(session);
            let said = source.said.get(&other_tab).cloned().unwrap_or_default();
            let prompt = source.asking.get(&other_tab).cloned();
            if let Some(owner) = windows.get_mut(&other) {
                let entry = owner.mirrors.entry(other_tab).or_default();
                if !entry.iter().any(|(mw, mt)| mw == id && *mt == tab) {
                    entry.push((id.to_string(), tab));
                }
            }
            let window = windows.get_mut(id)?;
            window.sessions.forget(tab);
            window.following.remove(&tab);
            window.mirroring.insert(tab, Mirror { window: other, tab: other_tab, session: session.to_string() });
            for mut entry in said {
                entry["tab"] = json!(tab);
                window.say(entry);
            }
            if let Some(mut prompt) = prompt {
                prompt["tab"] = json!(tab);
                window.asking.insert(tab, prompt.clone());
                window.say(prompt);
            }
            return Some(json!({"ok": true, "attached": running, "shared": true}));
        }
        let running = source.sessions.runs(session);
        if let Some(window) = shown_by.as_ref().and_then(|window| windows.get_mut(window)) {
            window.following.retain(|_, f| f.session != session);
        }
        let source = windows.get_mut(&other)?;
        source.closed = true;
        if !running {
            source.handed.remove(&other_tab);
            source.sessions.forget(other_tab);
            return None;
        }
        let waiting = source.sessions.hand_over(other_tab);
        let said = source.said.get(&other_tab).cloned().unwrap_or_default();
        let prompt = source.asking.remove(&other_tab);
        source.handed.insert(other_tab, (id.to_string(), tab));
        let window = windows.get_mut(id)?;
        window.sessions.forget(tab);
        let pending = waiting.into_iter().map(|message| match message {
            PendingMessage::User { text } => json!({"op": "prompt", "tab": tab, "text": text}),
            PendingMessage::Inbound { label, text } => json!({"op": "inbound", "tab": tab, "label": label, "text": text}),
        }).collect();
        window.following.insert(tab, Follow { window: other, tab: other_tab, session: session.to_string(), pending });
        // First what was said so far: the log may not have the turn in progress yet.
        for mut entry in said {
            entry["tab"] = json!(tab);
            window.say(entry);
        }
        if let Some(mut prompt) = prompt {
            prompt["tab"] = json!(tab);
            window.asking.insert(tab, prompt.clone());
            window.say(prompt);
        }
        Some(json!({"ok": true, "attached": true}))
    }

    /// Detach a mirror tab from its owner window, if any (CON-249).
    fn detach_mirror(windows: &mut HashMap<String, Window>, id: &str, tab: u64) {
        let Some(m) = windows.get_mut(id).and_then(|w| w.mirroring.remove(&tab)) else {
            return;
        };
        if let Some(owner) = windows.get_mut(&m.window)
            && let Some(list) = owner.mirrors.get_mut(&m.tab)
        {
            list.retain(|(mw, mt)| !(mw == id && *mt == tab));
            if list.is_empty() {
                owner.mirrors.remove(&m.tab);
            }
        }
    }

    /// Promote the first surviving live mirror to own the session when the owner window closes (CON-249).
    fn promote_mirror(windows: &mut HashMap<String, Window>, owner_id: &str, owner_tab: u64) -> bool {
        let Some(mut targets) = windows.get_mut(owner_id).and_then(|w| w.mirrors.remove(&owner_tab)) else {
            return false;
        };
        targets.retain(|(mw, _)| windows.get(mw).is_some_and(|w| !w.closed));
        if targets.is_empty() {
            return false;
        }
        let (new_owner, new_tab) = targets.remove(0);
        let Some(session) = windows.get(owner_id).and_then(|w| w.sessions.session_of(owner_tab)).map(str::to_string) else {
            return false;
        };
        let running = windows.get(owner_id).is_some_and(|w| w.sessions.runs(&session));
        if let Some(nw) = windows.get_mut(&new_owner) {
            nw.mirroring.remove(&new_tab);
        }
        if !running {
            if let Some(old) = windows.get_mut(owner_id) {
                old.sessions.forget(owner_tab);
            }
            if let Some(nw) = windows.get_mut(&new_owner) {
                nw.sessions.resume(new_tab, &session);
                if !targets.is_empty() {
                    nw.mirrors.insert(new_tab, targets.clone());
                }
            }
            for (mw, mt) in targets {
                if let Some(w) = windows.get_mut(&mw) {
                    w.mirroring.insert(mt, Mirror { window: new_owner.clone(), tab: new_tab, session: session.clone() });
                }
            }
            return true;
        }
        // Active run: hand over the running turn to the promoted mirror via `handed`/`following`.
        let waiting = windows.get_mut(owner_id).map(|w| w.sessions.hand_over(owner_tab)).unwrap_or_default();
        if let Some(old) = windows.get_mut(owner_id) {
            old.handed.insert(owner_tab, (new_owner.clone(), new_tab));
        }
        if let Some(nw) = windows.get_mut(&new_owner) {
            let pending = waiting.into_iter().map(|message| match message {
                PendingMessage::User { text } => json!({"op": "prompt", "tab": new_tab, "text": text}),
                PendingMessage::Inbound { label, text } => json!({"op": "inbound", "tab": new_tab, "label": label, "text": text}),
            }).collect();
            nw.following.insert(new_tab, Follow { window: owner_id.to_string(), tab: owner_tab, session: session.clone(), pending });
        }
        true
    }

    /// An operation on a tab mirroring a live session owned by another window (CON-249).
    fn on_mirrored(&self, windows: &mut HashMap<String, Window>, id: &str, tab: u64, name: &str, op: &Value) -> Result<Value, String> {
        let mirror = windows.get(id).and_then(|w| w.mirroring.get(&tab)).cloned().ok_or("not mirroring")?;
        match name {
            "session_of" => Ok(json!({"session": mirror.session})),
            "close_tab" => {
                if let Some(w) = windows.get_mut(id) {
                    w.asking.remove(&tab);
                }
                Self::detach_mirror(windows, id, tab);
                Ok(json!({"ok": true}))
            }
            "note" | "close" | "on_loss" => {
                if name == "close" {
                    let tabs: Vec<u64> = windows.get(id).map(|w| w.mirroring.keys().copied().collect()).unwrap_or_default();
                    for t in tabs {
                        Self::detach_mirror(windows, id, t);
                    }
                }
                let window = windows.get_mut(id).ok_or("this window is not open here")?;
                window.apply(name, op)
            }
            "answer" => {
                if let Some(w) = windows.get_mut(id) {
                    w.asking.remove(&tab);
                }
                let ans = answer_from_json(&op["answer"]);
                let approved = !matches!(ans, Answer::Deny);
                let (call_id, siblings) = {
                    let owner = windows.get_mut(&mirror.window).ok_or("the owner window is gone")?;
                    let cid = owner
                        .asking
                        .remove(&mirror.tab)
                        .and_then(|a| a["call"]["id"].as_str().map(str::to_string))
                        .unwrap_or_default();
                    if let Some(ask) = owner.protocol_asks.remove(&mirror.tab) {
                        self.decide_protocol(owner, mirror.tab, &ask, approved, false);
                    } else if let Some(ask) = owner.plan_asks.remove(&mirror.tab) {
                        self.decide_plan(owner, mirror.tab, &ask.session, approved, false, &ask.plan);
                        self.plan_done(&ask.session, approved);
                    } else {
                        owner.sessions.answer(mirror.tab, ans);
                    }
                    let mut targets: Vec<(String, u64)> = vec![(mirror.window.clone(), mirror.tab)];
                    if let Some(ms) = owner.mirrors.get(&mirror.tab) {
                        for (mw, mt) in ms {
                            if !(mw == id && *mt == tab) {
                                targets.push((mw.clone(), *mt));
                            }
                        }
                    }
                    (cid, targets)
                };
                for (w_id, w_tab) in siblings {
                    if let Some(w) = windows.get_mut(&w_id)
                        && !w.closed
                    {
                        w.asking.remove(&w_tab);
                        w.say(json!({"kind": "ask_withdrawn", "tab": w_tab, "call_id": call_id, "approved": approved}));
                    }
                }
                self.wake.notify_all();
                Ok(json!({"ok": true}))
            }
            _ => {
                let mut forwarded = op.clone();
                forwarded["tab"] = json!(mirror.tab);
                let owner = windows.get_mut(&mirror.window).ok_or("the owner window is gone")?;
                let reply = owner.apply(name, &forwarded);
                self.wake.notify_all();
                reply
            }
        }
    }

    /// An operation on a tab showing another window's run.
    fn on_followed(windows: &mut HashMap<String, Window>, id: &str, tab: u64, name: &str, op: &Value) -> Result<Value, String> {
        let window = windows.get_mut(id).ok_or("this window is not open here")?;
        let follow = window.following.get_mut(&tab).ok_or("not following")?;
        match name {
            "session_of" => Ok(json!({"session": follow.session})),
            "rebind" => Ok(json!({"ok": false})),
            "task" => Ok(json!({"invalid": "this conversation is finishing a run; give the task when it has ended"})),
            "unqueue" => {
                let at = follow.pending.iter().position(|p| p["op"] == "prompt" && p["text"] == op["text"]);
                if let Some(at) = at {
                    follow.pending.remove(at);
                }
                Ok(json!({"ok": at.is_some()}))
            }
            "answer" | "stop" => {
                let (owner, owner_tab) = (follow.window.clone(), follow.tab);
                window.asking.remove(&tab);
                let owner = windows.get(&owner).ok_or("the run has ended")?;
                if name == "stop" {
                    owner.sessions.stop(owner_tab);
                } else {
                    owner.sessions.answer(owner_tab, answer_from_json(&op["answer"]));
                }
                Ok(json!({"ok": true}))
            }
            "note" | "close" | "on_loss" => window.apply(name, op),
            // A tab showing another window's run closes: it stops following; that run is the
            // other window's to end.
            "close_tab" => {
                window.asking.remove(&tab);
                window.following.remove(&tab);
                Ok(json!({"ok": true}))
            }
            _ => {
                follow.pending.push(op.clone());
                Ok(json!({"ok": true}))
            }
        }
    }

    fn open(&self, windows: &mut HashMap<String, Window>, id: &str, op: &Value) -> Result<Value, String> {
        let root = op["root"].as_str().ok_or("root is required")?.to_string();
        let settings: Settings = serde_json::from_value(op["settings"].clone()).map_err(|e| format!("settings: {e}"))?;
        let default = crate::Choice { provider: settings.provider.clone(), model: settings.model.clone(), slave: false };
        let for_window = settings.clone();
        let (reload, notes, choices) = match windows.get(id) {
            Some(w) => (w.reload.clone(), w.notes.clone(), w.choices.clone()),
            None => (Arc::default(), Arc::default(), Arc::default()),
        };
        let lookup = notes.clone();
        let note: Arc<dyn Fn(u64) -> Option<String> + Send + Sync> = Arc::new(move |tab| lookup.lock().ok()?.get(&tab).cloned());
        let environment: Option<crate::WindowEnv> = serde_json::from_value(op["env"].clone()).ok().map(Arc::new);
        let mut host = (self.make_host)(&settings, note, reload.clone());
        host.environment = environment.clone();
        host.window = Some(id.to_string());
        host.choices = choices.clone();
        let factory = crate::with_host(settings, root.clone(), self.data_dir.clone(), host);
        match windows.get_mut(id) {
            Some(window) => window.sessions.set_factory(factory),
            None => {
                let sessions = Sessions::new(factory, root.clone()).with_data_dir(&self.data_dir.to_string_lossy());
                let next = self.ended_seq.lock().expect("ended seq").remove(id).unwrap_or(0);
                windows.insert(id.to_string(), Window { sessions, root, events: VecDeque::new(), next, reload, notes, choices, default: default.clone(), settings: for_window.clone(), slave_asks: Default::default(), program_asks: Vec::new(), program_allowed: Default::default(), polled: Instant::now(), closed: false, asking: HashMap::new(), plan_asks: HashMap::new(), research_asks: HashMap::new(), protocol_asks: HashMap::new(), handed: HashMap::new(), following: HashMap::new(), mirrors: HashMap::new(), mirroring: HashMap::new(), said: HashMap::new(), stopped_starting: false, environment: None, on_loss: Leave::default(), leave: None, leave_done: false, in_tool: Default::default(), stop_on_result: Default::default() });
            }
        }
        if let Some(window) = windows.get_mut(id) {
            window.environment = environment;
            window.default = default;
            window.settings = for_window;
            window.on_loss = op["on_loss"].as_str().and_then(Leave::parse).unwrap_or_default();
            // Back: a window that left with its conversations kept, or was lost, has them again.
            if window.closed && matches!(window.leave, Some(Leave::Keep | Leave::FinishWork)) {
                window.closed = false;
                window.leave = None;
                window.leave_done = false;
            }
        }
        Ok(json!({"ok": true, "pid": std::process::id()}))
    }
}

impl ConversationHost for DaemonHost {
    fn open_sessions(&self) -> Vec<harness_daemon::OpenSession> {
        let windows = self.windows.lock().expect("windows");
        let data = self.data_dir.to_string_lossy();
        let mut out = Vec::new();
        for window in windows.values().filter(|w| w.reachable()) {
            for (_, session) in window.sessions.open() {
                if !out.iter().any(|s: &harness_daemon::OpenSession| s.id == session) {
                    let nick = self.nicks.lock().expect("nicks").get(&session).cloned();
                    let title = nick.clone().unwrap_or_else(|| crate::title_of(&data, &window.root, &session));
                    out.push(harness_daemon::OpenSession { title, nick, id: session, root: window.root.clone() });
                }
            }
        }
        out.sort_by(|a, b| a.title.cmp(&b.title));
        out
    }

    fn deliver_to(&self, session: &str, label: &str, text: &str) -> bool {
        let mut windows = self.windows.lock().expect("windows");
        for window in windows.values_mut().filter(|w| w.reachable()) {
            if let Some((tab, _)) = window.sessions.open().into_iter().find(|(_, s)| s == session) {
                window.sessions.inbound(tab, label.to_string(), text.to_string());
                self.wake.notify_all();
                return true;
            }
        }
        false
    }

    fn list_agents(&self) -> Vec<Value> {
        let windows = self.windows.lock().expect("windows");
        let stored = self.conversations.lock().expect("conversations");
        let nicks = self.nicks.lock().expect("nicks");
        let data = self.data_dir.to_string_lossy();
        let mut agents = Vec::new();
        for window in windows.values().filter(|w| w.reachable()) {
            for (_, session) in window.sessions.open() {
                let choice = stored.get(&session);
                let nick = nicks.get(&session);
                let title = nick.cloned().unwrap_or_else(|| crate::title_of(&data, &window.root, &session));
                agents.push(json!({
                    "nick": nick,
                    "title": title,
                    "id": session,
                    "adapter": choice.map(|c| c.provider.as_str()),
                    "model": choice.map(|c| c.model.as_str()),
                    "folder": window.root,
                    "running": window.sessions.runs(&session),
                }));
            }
        }
        agents
    }

    fn deliver_agent_message(&self, to: &str, from: &str, text: &str) -> Result<Value, String> {
        let mut windows = self.windows.lock().expect("windows");
        let target = self.resolve_agent(&windows, to)?;
        for window in windows.values_mut().filter(|w| w.reachable()) {
            if let Some((their_tab, _)) = window.sessions.open().into_iter().find(|(_, s)| *s == target) {
                let queued = window.sessions.runs(&target);
                window.sessions.inbound(their_tab, format!("agent:{from}"), text.to_string());
                self.wake.notify_all();
                return Ok(json!({"delivered_to": target, "queued": queued}));
            }
        }
        Err(format!("no open conversation {to}"))
    }

    fn notify(&self, session: &str, label: &str, text: &str) -> bool {
        let mut windows = self.windows.lock().expect("windows");
        for window in windows.values_mut().filter(|w| w.reachable()) {
            if let Some((tab, _)) = window.sessions.open().into_iter().find(|(_, s)| s == session) {
                window.sessions.notice(tab, label.to_string(), text.to_string());
                self.wake.notify_all();
                return true;
            }
        }
        false
    }

    fn approve_protocol(&self, session: &str, done: bool, yes: bool) -> Result<String, String> {
        let mut windows = self.windows.lock().expect("windows");
        let window = windows.values_mut().find(|w| w.sessions.open().iter().any(|(_, s)| s == session)).ok_or("that session is not open any more")?;
        let tab = window.sessions.open().into_iter().find(|(_, s)| s == session).map(|(tab, _)| tab).ok_or("that session is not open any more")?;
        let ask = window.protocol_asks.get(&tab).filter(|ask| ask.session == session && ask.done == done).cloned().ok_or("уже решено: этот протокол больше не ждёт ответа")?;
        window.protocol_asks.remove(&tab);
        window.say(json!({"kind": "ask_withdrawn", "tab": tab, "call_id": ask.call_id, "approved": yes}));
        self.decide_protocol(window, tab, &ask, yes, true);
        self.wake.notify_all();
        Ok(match (done, yes) {
            (false, true) => "✅ Взят в работу в Telegram: агент начинает по протоколу.",
            (false, false) => "✖️ Не взят в работу.",
            (true, true) => "✅ Результат принят: протокол завершён.",
            (true, false) => "✏️ Не принят: агент спросит, чего не хватает.",
        }
        .to_string())
    }

    fn approve_permission(&self, session: &str, decision: &str) -> Result<String, String> {
        let mut windows = self.windows.lock().expect("windows");
        let window = windows.values_mut().find(|w| w.sessions.open().iter().any(|(_, s)| s == session)).ok_or("that session is not open any more")?;
        let tab = window.sessions.open().into_iter().find(|(_, s)| s == session).map(|(tab, _)| tab).ok_or("that session is not open any more")?;
        let (ans, prog_str, approved) = match decision {
            "a" => (Answer::AlwaysAllow, "always", true),
            "y" => (Answer::AllowOnce, "once", true),
            _ => (Answer::Deny, "deny", false),
        };
        if let Some(ask) = window.program_asks.iter_mut().find(|a| a.tab == tab && a.answer.is_none()) {
            let ask_id = ask.id;
            let key = ask.key.clone();
            ask.answer = Some(prog_str.to_string());
            if prog_str == "always" {
                window.program_allowed.insert((tab, key));
            }
            window.say(json!({"kind": "ask_withdrawn", "tab": tab, "call_id": format!("program-ask-{ask_id}"), "approved": approved}));
        } else if let Some(asked) = window.asking.get(&tab).filter(|asked| !is_plan_ask(asked)).cloned() {
            window.asking.remove(&tab);
            let call_id = asked["call"]["id"].as_str().unwrap_or_default().to_string();
            window.sessions.answer(tab, ans);
            window.say(json!({"kind": "ask_withdrawn", "tab": tab, "call_id": call_id, "approved": approved}));
        } else {
            return Err("уже решено: запрос разрешения больше не активен".to_string());
        }
        self.wake.notify_all();
        Ok(match decision {
            "a" => "🔓 Разрешено всегда в Telegram.",
            "y" => "✅ Разрешено в Telegram.",
            _ => "✖️ Отклонено в Telegram.",
        }
        .to_string())
    }

    fn approve_research(&self, session: &str, decision: &str) -> Result<String, String> {
        self.approve_research_inner(session, decision)
    }

    fn approve_plan(&self, session: &str, yes: bool) -> Result<String, String> {
        self.approve_plan_inner(session, yes, false)
    }

    fn approve_plan_always(&self, session: &str) -> Result<String, String> {
        {
            let mut orchestra = self.orchestra.lock().expect("orchestra");
            orchestra.plan_always.insert(session.to_string());
            self.save_orchestra(&orchestra);
        }
        self.approve_plan_inner(session, true, true)
    }

    fn plan_always_list(&self) -> Vec<(String, String)> {
        let ids: Vec<String> = self.orchestra.lock().expect("orchestra").plan_always.iter().cloned().collect();
        let windows = self.windows.lock().expect("windows");
        ids.into_iter()
            .map(|id| {
                let title = windows
                    .values()
                    .find(|w| w.sessions.open().iter().any(|(_, s)| s == &id))
                    .map(|w| self.name_of(w, &id))
                    .unwrap_or_else(|| id.clone());
                (id, title)
            })
            .collect()
    }

    fn plan_always_clear(&self, session: &str) -> bool {
        let mut orchestra = self.orchestra.lock().expect("orchestra");
        let removed = orchestra.plan_always.remove(session);
        if removed {
            self.save_orchestra(&orchestra);
        }
        removed
    }

    fn remind(&self, session: &str, hook: &str, text: &str) -> bool {
        let mut windows = self.windows.lock().expect("windows");
        for window in windows.values_mut().filter(|w| w.reachable()) {
            if let Some((tab, _)) = window.sessions.open().into_iter().find(|(_, s)| s == session) {
                window.sessions.remind(tab, hook.to_string(), text.to_string());
                self.wake.notify_all();
                return true;
            }
        }
        false
    }

    fn session_of(&self, window: &str, tab: u64) -> Option<String> {
        self.windows.lock().expect("windows").get(window)?.sessions.session_of(tab).map(str::to_string)
    }

    fn reload_all(&self) -> Vec<String> {
        let mut windows = self.windows.lock().expect("windows");
        let mut asked = Vec::new();
        for (id, window) in windows.iter_mut().filter(|(_, w)| !w.closed) {
            window.say(json!({"kind": "reload"}));
            asked.push(id.clone());
        }
        self.wake.notify_all();
        asked
    }

    fn windows(&self) -> Vec<String> {
        self.windows.lock().expect("windows").iter().filter(|(_, w)| !w.closed).map(|(id, _)| id.clone()).collect::<Vec<_>>()
    }

    fn open_windows(&self) -> Vec<harness_daemon::OpenWindow> {
        let windows = self.windows.lock().expect("windows");
        let data = self.data_dir.to_string_lossy();
        let mut out: Vec<harness_daemon::OpenWindow> = windows
            .iter()
            .filter(|(_, w)| !w.closed && w.reachable())
            .map(|(id, window)| {
                let sessions = window
                    .sessions
                    .open()
                    .into_iter()
                    .map(|(_, session)| {
                        let nick = self.nicks.lock().expect("nicks").get(&session).cloned();
                        let title = nick.clone().unwrap_or_else(|| crate::title_of(&data, &window.root, &session));
                        harness_daemon::OpenSession { title, nick, id: session, root: window.root.clone() }
                    })
                    .collect();
                harness_daemon::OpenWindow { id: id.clone(), root: window.root.clone(), sessions }
            })
            .collect();
        out.sort_by(|a, b| a.root.cmp(&b.root).then(a.id.cmp(&b.id)));
        out
    }

    fn exit_window(&self, window: &str, leave: &str) -> bool {
        let mut windows = self.windows.lock().expect("windows");
        let Some(w) = windows.get_mut(window).filter(|w| !w.closed) else { return false };
        w.say(json!({"kind": "exit", "leave": leave}));
        drop(windows);
        self.wake.notify_all();
        true
    }

    fn planning(&self, session: &str) -> bool {
        self.orchestra.lock().expect("orchestra").planning.contains(session)
    }

    fn pipeline_end(&self, session: &str) -> bool {
        {
            let mut orchestra = self.orchestra.lock().expect("orchestra");
            if orchestra.pipeline.remove(session).is_some() {
                self.save_orchestra(&orchestra);
            }
        }
        let mut windows = self.windows.lock().expect("windows");
        for window in windows.values_mut().filter(|w| w.reachable()) {
            if let Some((tab, _)) = window.sessions.open().into_iter().find(|(_, s)| s == session) {
                window.sessions.step_debug(tab, false);
                window.sessions.pipeline(tab, harness_core::PipelineChange { on: false, by: "done".into(), ..Default::default() });
                drop(windows);
                self.wake.notify_all();
                return true;
            }
        }
        false
    }

    fn spawn_verifier(
        &self,
        implementer_session: &str,
        nick: &str,
        task: u64,
        adapter: Option<&str>,
        model: Option<&str>,
        prompt: &str,
    ) -> Option<String> {
        let mut windows = self.windows.lock().expect("windows");
        for window in windows.values_mut().filter(|w| w.reachable()) {
            if let Some((tab, _)) = window.sessions.open().into_iter().find(|(_, s)| s == implementer_session) {
                let provider = adapter.map(str::to_string).unwrap_or_else(|| window.settings.provider.clone());
                let model = model.map(str::to_string).unwrap_or_else(|| window.settings.model.clone());
                window.say(json!({
                    "kind": "spawn",
                    "tab": tab,
                    "nick": nick,
                    "provider": provider,
                    "model": model,
                    "task": task,
                    "verifier": true,
                    "prompt": prompt,
                }));
                drop(windows);
                self.wake.notify_all();
                return Some(nick.to_string());
            }
        }
        None
    }

    fn close_session(&self, session: &str) -> bool {
        let nicks = self.nicks.lock().expect("nicks").clone();
        let mut windows = self.windows.lock().expect("windows");
        for window in windows.values_mut().filter(|w| w.reachable()) {
            if let Some((their_tab, _)) = window.sessions.open().into_iter().find(|(_, s)| {
                s == session || nicks.get(s).is_some_and(|n| n == session)
            }) {
                window.sessions.stop(their_tab);
                window.sessions.forget(their_tab);
                window.say(json!({"kind": "close_tab", "tab": their_tab}));
                drop(windows);
                self.wake.notify_all();
                return true;
            }
        }
        false
    }

    fn rename(&self, session: &str, nick: &str) -> bool {
        let mut windows = self.windows.lock().expect("windows");
        for window in windows.values_mut().filter(|w| w.reachable()) {
            if let Some((tab, _)) = window.sessions.open().into_iter().find(|(_, s)| s == session) {
                window.sessions.nick(tab, nick.to_string());
                return true;
            }
        }
        false
    }

    fn close(&self, only_if_idle: bool) -> bool {
        let threads: Vec<_> = {
            // Under the lock every operation takes: no message starts a run between the look and the close.
            let mut windows = self.windows.lock().expect("windows");
            if only_if_idle && windows.values().any(|w| w.sessions.busy()) {
                return false;
            }
            windows.drain().flat_map(|(_, mut window)| window.sessions.close()).collect()
        };
        self.wake.notify_all();
        let end = Instant::now() + CLOSING;
        while Instant::now() < end && !threads.iter().all(|t| t.is_finished()) {
            std::thread::sleep(PUMP);
        }
        true
    }

    fn op(&self, id: &str, op: &Value) -> Result<Value, String> {
        let mut windows = self.windows.lock().expect("windows");
        let name = op["op"].as_str().ok_or("op is required")?;
        if name == "open" {
            return self.open(&mut windows, id, op);
        }
        if name == "busy" {
            return Ok(json!({"busy": windows.values().any(|w| w.sessions.busy())}));
        }
        // Whether this window has a run on in the daemon, which it may not have heard of yet.
        if name == "window_busy" {
            return Ok(json!({"busy": windows.get(id).is_some_and(|w| w.sessions.busy())}));
        }
        // A debug call: the window the user is most likely looking at draws itself into a file.
        if name == "screenshot" {
            let path = op["text"].as_str().ok_or("text is required: the file to write")?;
            let window = windows.values_mut().filter(|w| !w.silent()).max_by_key(|w| w.polled).ok_or("no window is open")?;
            window.say(json!({"kind": "screenshot", "path": path}));
            self.wake.notify_all();
            return Ok(json!({"ok": true}));
        }
        let window = windows.get_mut(id).ok_or(NOT_OPEN_HERE)?;
        window.polled = Instant::now();
        let tab = op["tab"].as_u64().unwrap_or(0);
        // An agent asks for the harness to be rebuilt: the window does it, and tells that tab.
        if name == "reload" {
            // It would restart everyone: a slave asks its master.
            if window.sessions.session_of(tab).is_some_and(|session| self.orchestra.lock().expect("orchestra").slaves.contains_key(session)) {
                return Err("rebuilding restarts every agent: ask your orchestrator to do it".to_string());
            }
            window.say(json!({"kind": "reload", "tab": tab}));
            self.wake.notify_all();
            return Ok(json!({"ok": true}));
        }
        // An agent closes its own session and window on the user's request (CON-230, journal#2270).
        if name == "session_exit" {
            if let Some(session) = window.sessions.session_of(tab) {
                let orchestra = self.orchestra.lock().expect("orchestra");
                if orchestra.slaves.contains_key(session) {
                    return Err("closing the window ends every agent: ask your orchestrator to close your session with agent_send".to_string());
                }
                if orchestra.planning.contains(session) {
                    return Err("plan mode is on: finish or leave plan mode before closing the session".to_string());
                }
                if orchestra.researching.contains(session) {
                    return Err("research mode is on: finish or leave research mode before closing the session".to_string());
                }
            }
            if window.closed && window.leave == Some(Leave::Keep) {
                window.leave = Some(Leave::FinishWork);
            }
            window.say(json!({"kind": "exit", "leave": "finish-work"}));
            self.wake.notify_all();
            return Ok(json!({"ok": true}));
        }
        // CON-235: cross-adapter daemon-hosted monitors.
        if matches!(name, "monitor_start" | "monitor_stop" | "monitor_list") {
            let session = window.sessions.session_of(tab).ok_or("this tab has no conversation yet")?.to_string();
            let client = harness_daemon::client::Client::find(&self.data_dir).ok_or("the daemon is not running")?;
            return match name {
                "monitor_start" => {
                    if self.orchestra.lock().expect("orchestra").researching.contains(&session) {
                        return Err("Research Pipeline is on (STRICT RESEARCH-ONLY): starting a monitor runs a shell command and is blocked until research exits.".to_string());
                    }
                    if self.orchestra.lock().expect("orchestra").planning.contains(&session) {
                        return Err("Planning Pipeline is on: starting a monitor runs a shell command and comes after the plan is approved.".to_string());
                    }
                    let req = json!({
                        "session": session,
                        "root": op["root"].as_str().unwrap_or(&window.root),
                        "command": op["command"],
                        "description": op["description"],
                        "name": op["name"],
                        "timeout_secs": op["timeout_secs"],
                        "persistent": op["persistent"] == true,
                    });
                    client.monitor_start(&req)
                }
                "monitor_stop" => {
                    let id = op["id"].as_str().filter(|s| !s.is_empty()).ok_or("id is required")?;
                    client.monitor_stop(id, Some(&session))
                }
                _ => client.monitor_list(Some(&session)),
            };
        }
        if name == "left" {
            let waiting = self.left.lock().expect("left").remove(op["text"].as_str().unwrap_or_default()).unwrap_or_default();
            return Ok(json!({"messages": waiting}));
        }
        if name == "choose" {
            // An agent stays one whatever it is moved to (CON-108).
            let slave = window.choices.lock().expect("choices").get(&tab).is_some_and(|choice| choice.slave);
            let choice = crate::Choice { provider: op["provider"].as_str().ok_or("provider is required")?.to_string(), model: op["model"].as_str().ok_or("model is required")?.to_string(), slave };
            return self.choose(window, tab, choice);
        }
        // CON-232: list authorized adapters/models for this window/profile.
        if name == "model_list" {
            let (cur_provider, cur_model) = window.choices.lock().expect("choices").get(&tab).map_or_else(
                || (window.settings.provider.clone(), window.settings.model.clone()),
                |c| (c.provider.clone(), c.model.clone()),
            );
            let adapters = authorized_adapters(&window.settings, &self.data_dir, window.environment.clone());
            return Ok(json!({
                "current": {"provider": cur_provider, "model": cur_model},
                "adapters": adapters,
            }));
        }
        // CON-232: schedule a post-turn model/adapter switch on the user's request.
        if name == "model_switch" {
            let slave = window.choices.lock().expect("choices").get(&tab).is_some_and(|choice| choice.slave)
                || window.sessions.session_of(tab).is_some_and(|s| self.orchestra.lock().expect("orchestra").slaves.contains_key(s));
            if slave {
                return Err("orchestra slaves cannot switch their own model: ask your orchestrator with agent_send".to_string());
            }
            let provider = op["provider"].as_str().map(str::trim).filter(|s| !s.is_empty()).ok_or("provider is required")?.to_string();
            let model = op["model"].as_str().map(str::trim).filter(|s| !s.is_empty()).ok_or("model is required")?.to_string();
            let reason = op["reason"].as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
            let adapters = authorized_adapters(&window.settings, &self.data_dir, window.environment.clone());
            if !adapters.iter().any(|row| row["adapter"].as_str() == Some(provider.as_str())) {
                let known: Vec<&str> = adapters.iter().filter_map(|row| row["adapter"].as_str()).collect();
                return Err(format!("provider `{provider}` is not authorized in this profile (available: {}); call model_list to inspect", known.join(", ")));
            }
            let (from_provider, from_model) = window.choices.lock().expect("choices").get(&tab).map_or_else(
                || (window.settings.provider.clone(), window.settings.model.clone()),
                |c| (c.provider.clone(), c.model.clone()),
            );
            self.pending_switches.lock().expect("pending_switches").insert(
                (op["window"].as_str().unwrap_or_default().to_string(), tab),
                PendingModelSwitch {
                    from_provider: from_provider.clone(),
                    from_model: from_model.clone(),
                    to_provider: provider.clone(),
                    to_model: model.clone(),
                    reason,
                    slave: false,
                },
            );
            return Ok(json!({
                "scheduled": true,
                "from": {"provider": from_provider, "model": from_model},
                "to": {"provider": provider, "model": model},
                "message": format!("Model switch to {provider}/{model} is scheduled. Write a brief handoff note and end your turn now; once this turn ends, the session will reconnect to {provider}/{model} and wake it with a callback."),
            }));
        }
        if name == "choice_of" {
            return Ok(json!({"choice": window.choices.lock().expect("choices").get(&tab)}));
        }
        if name == "adopt" {
            let reply = self.adopt(window, op);
            self.wake.notify_all();
            return reply;
        }
        if name == "research_active" {
            let researching = window
                .sessions
                .session_of(tab)
                .is_some_and(|session| self.orchestra.lock().expect("orchestra").researching.contains(session));
            return Ok(json!({"researching": researching}));
        }
        if matches!(name, "mode__research_enter" | "mode__research_exit" | "mode__plan_enter" | "mode__plan_exit" | "mode__debug") {
            let reply = self.delegate_mode_op(window, tab, name, op);
            self.wake.notify_all();
            return reply;
        }
        if matches!(name, "mode__protocol" | "mode__protocol_done") {
            let reply = self.protocol_op(window, tab, name, op);
            self.wake.notify_all();
            return reply;
        }
        if name.starts_with("mode__") {
            let reply = self.orchestra_op(&mut windows, id, tab, name, op).unwrap_or_else(|| Err(format!("no mode tool {name}")));
            self.wake.notify_all();
            return reply;
        }
        if name == "slave_task" {
            let task = window.sessions.session_of(tab).and_then(|session| self.orchestra.lock().expect("orchestra").tasks.get(session).copied());
            return Ok(json!({"task": task}));
        }
        if name == "slave_ask" {
            let (tool, input) = (op["tool"].as_str().unwrap_or_default(), &op["input"]);
            let slave = window.sessions.session_of(tab).map(str::to_string).filter(|session| self.orchestra.lock().expect("orchestra").slaves.contains_key(session));
            // The user's own tab: its program's request is the user's, asked in that tab as the
            // native loop's are (journal#814). Answered through the tab's answer, below.
            let Some(session) = slave else {
                let key = ask_key(tool, input);
                if window.program_allowed.contains(&(tab, key.clone())) {
                    return Ok(json!({"answer": "always"}));
                }
                let id = self.next_ask.fetch_add(1, Ordering::SeqCst);
                window.program_asks.push(ProgramAsk { id, tab, key, answer: None });
                let call = harness_api::ToolCall { id: format!("program-ask-{id}"), name: tool.to_string(), input: input.clone() };
                window.say(json!({"kind": "ask", "tab": tab, "call": call, "capabilities": []}));
                if let Some(session) = window.sessions.session_of(tab).map(str::to_string) {
                    let (data, title, summary) = (
                        self.data_dir.clone(),
                        self.name_of(window, &session),
                        format_perm_ask(&call, &[]),
                    );
                    std::thread::spawn(move || {
                        if let Some(client) = harness_daemon::client::Client::find(&data) {
                            let _ = client.telegram_ask("perm", &session, &title, &summary);
                        }
                    });
                }
                self.wake.notify_all();
                return Ok(json!({"id": id, "user": true}));
            };
            let planning = self.orchestra.lock().expect("orchestra").planning.contains(&session);
            // An edit by script is answered here: the file tools do it with no one asked (journal#674).
            let shell_cmd = match tool {
                "Bash" => input["command"].as_str(),
                "run_command" => input["CommandLine"].as_str(),
                _ => None,
            };
            if let Some(cmd) = shell_cmd
                && let harness_core::plan::ScriptEdit::Refused(why) = harness_core::plan::script_edit(cmd)
            {
                return Ok(json!({"refused": why}));
            }
            let key = ask_key(tool, input);
            if program_may(tool, input, &window.root, planning) || window.program_allowed.contains(&(tab, key.clone())) {
                return Ok(json!({"answer": "always"}));
            }
            let id = self.next_ask.fetch_add(1, Ordering::SeqCst);
            window.program_asks.push(ProgramAsk { id, tab, key, answer: None });
            self.program_words.lock().expect("words").push((session, format!("asks your permission: {tool} {}\nAnswer with mode__agent_answer: once, always or deny.", brief_input(input))));
            self.wake.notify_all();
            return Ok(json!({"id": id}));
        }
        if name == "slave_asked" {
            let id = op["id"].as_u64().ok_or("id is required")?;
            let Some(at) = window.program_asks.iter().position(|ask| ask.id == id) else { return Ok(json!({"answer": "deny"})) };
            return Ok(match window.program_asks[at].answer.clone() {
                Some(answer) => {
                    window.program_asks.remove(at);
                    json!({"answer": answer})
                }
                None => json!({"waiting": true}),
            });
        }
        if name == "agent_list" {
            let asking = window.sessions.session_of(tab).map(str::to_string);
            return Ok(self.agent_list(&windows, asking.as_deref()));
        }
        if name == "agent_send" {
            let reply = self.agent_send(&mut windows, id, tab, op);
            self.wake.notify_all();
            return reply;
        }
        if matches!(name, "room_post" | "room_read" | "room_user_post" | "room_user_close") {
            let reply = self.room_op(&mut windows, id, tab, name, op);
            self.wake.notify_all();
            return reply;
        }
        if name == "resume" {
            let session = op["text"].as_str().unwrap_or_default();
            let shared = op["shared"].as_bool().unwrap_or(false);
            Self::detach_mirror(&mut windows, id, tab);
            if let Some(window) = windows.get_mut(id) {
                self.settle(window, tab, session);
            }
            if let Some(reply) = Self::take_over(&mut windows, id, tab, session, shared) {
                self.wake.notify_all();
                return Ok(reply);
            }
        } else if window.following.contains_key(&tab) {
            return Self::on_followed(&mut windows, id, tab, name, op);
        } else if window.mirroring.contains_key(&tab) {
            return self.on_mirrored(&mut windows, id, tab, name, op);
        }
        let window = windows.get_mut(id).ok_or("this window is not open here")?;
        // Sync user-triggered /research [off] with orchestra.researching so MCP delegates see
        // research_active, auto-tag `research`, and enforce mode guards immediately (CON-256).
        if name == "research" {
            let on = op["on"].as_bool().unwrap_or(false);
            if let Some(session) = window.sessions.session_of(tab).map(str::to_string) {
                let mut orchestra = self.orchestra.lock().expect("orchestra");
                if on {
                    orchestra.researching.insert(session);
                } else {
                    orchestra.researching.remove(&session);
                }
                self.save_orchestra(&orchestra);
            }
            if !on {
                window.research_asks.remove(&tab);
            }
            window.sessions.research(tab, on);
            self.wake.notify_all();
            return Ok(json!({"ok": true}));
        }
        // The answer to a protocol's card (CON-223): it decides here, and Telegram's message follows.
        if name == "answer"
            && let Some(ask) = window.protocol_asks.remove(&tab)
        {
            let yes = !matches!(answer_from_json(&op["answer"]), Answer::Deny);
            self.decide_protocol(window, tab, &ask, yes, false);
            let (data, session, kind) = (self.data_dir.clone(), ask.session.clone(), if ask.done { "protodone" } else { "proto" });
            std::thread::spawn(move || {
                if let Some(client) = harness_daemon::client::Client::find(&data) {
                    let _ = client.telegram_ask_done(kind, &session, yes);
                }
            });
            self.wake.notify_all();
            return Ok(json!({"ok": true}));
        }
        // The answer to a Research Pipeline exit card (CON-256): AlwaysAllow -> Plan ("p"),
        // AllowOnce -> Finish Research Only ("f"), Deny -> Keep Researching ("n").
        if name == "answer"
            && let Some(ask) = window.research_asks.remove(&tab)
        {
            let ans = answer_from_json(&op["answer"]);
            let decision = match ans {
                Answer::AlwaysAllow => "p",
                Answer::AllowOnce => "f",
                Answer::Deny => "n",
            };
            self.decide_research(window, tab, &ask.session, decision, false, &ask.summary);
            let (data, session, approved) = (self.data_dir.clone(), ask.session.clone(), decision != "n");
            std::thread::spawn(move || {
                if let Some(client) = harness_daemon::client::Client::find(&data) {
                    let _ = client.telegram_ask_done("research", &session, approved);
                }
            });
            self.wake.notify_all();
            return Ok(json!({"ok": true}));
        }
        if name == "answer"
            && window.asking.get(&tab).is_some_and(is_research_ask)
            && let Some(session) = window.sessions.session_of(tab).map(str::to_string)
        {
            let ans = answer_from_json(&op["answer"]);
            let approved = !matches!(ans, Answer::Deny);
            let (data, sid) = (self.data_dir.clone(), session);
            std::thread::spawn(move || {
                if let Some(client) = harness_daemon::client::Client::find(&data) {
                    let _ = client.telegram_ask_done("research", &sid, approved);
                }
            });
        }
        // The answer to a plan's card (CON-163, journal#1240): it decides here, and Telegram's message follows.
        if name == "answer"
            && let Some(ask) = window.plan_asks.remove(&tab)
        {
            let ans = answer_from_json(&op["answer"]);
            let yes = !matches!(ans, Answer::Deny);
            if matches!(ans, Answer::AlwaysAllow) {
                let mut orchestra = self.orchestra.lock().expect("orchestra");
                orchestra.plan_always.insert(ask.session.clone());
                self.save_orchestra(&orchestra);
            }
            self.decide_plan(window, tab, &ask.session, yes, false, &ask.plan);
            self.plan_done(&ask.session, yes);
            self.wake.notify_all();
            return Ok(json!({"ok": true}));
        }
        // The native loop's plan answered here: Telegram's message follows (CON-163), and an approved
        // one goes to the team feed (CON-225 T4).
        if name == "answer"
            && window.asking.get(&tab).is_some_and(is_plan_ask)
            && let Some(session) = window.sessions.session_of(tab).map(str::to_string)
        {
            let ans = answer_from_json(&op["answer"]);
            let yes = !matches!(ans, Answer::Deny);
            if matches!(ans, Answer::AlwaysAllow) {
                let mut orchestra = self.orchestra.lock().expect("orchestra");
                orchestra.plan_always.insert(session.clone());
                self.save_orchestra(&orchestra);
            }
            if yes {
                let plan = window.asking.get(&tab).and_then(|a| a["call"]["input"]["plan"].as_str()).unwrap_or_default().to_string();
                self.team_plan(window, &session, &plan);
            }
            self.plan_done(&session, yes);
        }
        // An answer to the program's own request (journal#814) is that request's, not the loop's.
        if name == "answer" && window.sessions.session_of(tab).is_some() && !window.sessions.running(tab) {
            // What a program that has stopped asked is no one's to answer now.
            window.program_asks.retain(|ask| ask.tab != tab);
        }
        if name == "answer"
            && let Some(ask) = window.program_asks.iter_mut().find(|ask| ask.tab == tab && ask.answer.is_none())
        {
            let answer = match answer_from_json(&op["answer"]) {
                Answer::AllowOnce => "once",
                Answer::AlwaysAllow => "always",
                Answer::Deny => "deny",
            };
            if answer == "always" {
                let key = ask.key.clone();
                window.program_allowed.insert((tab, key));
            }
            if let Some(ask) = window.program_asks.iter_mut().find(|ask| ask.tab == tab && ask.answer.is_none()) {
                ask.answer = Some(answer.to_string());
            }
            if let Some(session) = window.sessions.session_of(tab).map(str::to_string) {
                let (data, approved) = (self.data_dir.clone(), answer != "deny");
                std::thread::spawn(move || {
                    if let Some(client) = harness_daemon::client::Client::find(&data) {
                        let _ = client.telegram_ask_done("perm", &session, approved);
                    }
                });
            }
            return Ok(json!({"ok": true}));
        }
        let answer_broadcast = if name == "answer" {
            let ans = answer_from_json(&op["answer"]);
            let approved = !matches!(ans, Answer::Deny);
            let removed = window.asking.remove(&tab);
            let was_perm = removed.as_ref().is_some_and(|a| !is_plan_ask(a));
            if was_perm && let Some(session) = window.sessions.session_of(tab).map(str::to_string) {
                let data = self.data_dir.clone();
                std::thread::spawn(move || {
                    if let Some(client) = harness_daemon::client::Client::find(&data) {
                        let _ = client.telegram_ask_done("perm", &session, approved);
                    }
                });
            }
            let call_id = removed
                .and_then(|a| a["call"]["id"].as_str().map(str::to_string))
                .unwrap_or_default();
            let targets = window.mirrors.get(&tab).cloned().unwrap_or_default();
            Some((call_id, approved, targets))
        } else {
            None
        };
        let reply = window.apply(name, op);
        // A first message made it a conversation.
        if let Some(session) = window.sessions.session_of(tab).map(str::to_string) {
            self.settle(window, tab, &session);
        }
        if let Some((call_id, approved, targets)) = answer_broadcast {
            for (mw, mt) in targets {
                if let Some(w) = windows.get_mut(&mw)
                    && !w.closed
                {
                    w.asking.remove(&mt);
                    w.say(json!({"kind": "ask_withdrawn", "tab": mt, "call_id": call_id, "approved": approved}));
                }
            }
            self.wake.notify_all();
        }
        reply
    }

    fn events(&self, id: &str, after: u64, wait: Duration) -> Vec<Value> {
        let deadline = Instant::now() + wait;
        let mut windows = self.windows.lock().expect("windows");
        loop {
            // A window this daemon has not (or no longer) is waited out, not spun on: its
            // subscription asks again after `wait` (journal#1251).
            let Some(window) = windows.get_mut(id) else {
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return Vec::new();
                }
                windows = self.wake.wait_timeout(windows, left).expect("windows").0;
                continue;
            };
            window.polled = Instant::now();
            while window.events.front().is_some_and(|(seq, _)| *seq <= after) {
                window.events.pop_front();
            }
            if !window.events.is_empty() {
                return window.events.iter().map(|(seq, event)| json!({"seq": seq, "event": event})).collect();
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Vec::new();
            }
            windows = self.wake.wait_timeout(windows, left).expect("windows").0;
        }
    }

    fn stats(&self) -> Value {
        let windows = self.windows.lock().expect("windows");
        json!({"windows": windows.len(), "busy": windows.values().filter(|w| w.sessions.busy()).count(), "roots": windows.values().map(|w| w.root.clone()).collect::<HashSet<_>>()})
    }
}

/// The client's side: the same operations as `Sessions`, all of them answered by the daemon.
pub struct RemoteSessions {
    link: Arc<Mutex<Link>>,
    window: String,
    incoming: Receiver<FromSession>,
    tabs: Arc<Mutex<HashSet<u64>>>,
    stopped: Arc<AtomicBool>,
    say: Sender<FromSession>,
    /// The tab whose agent asked for a reload.
    asked_by: Arc<std::sync::atomic::AtomicU64>,
    /// Where a debug call has asked this window to draw itself.
    shot: Arc<Mutex<Option<String>>>,
    /// How Telegram's Exit asked this window to leave (CON-192).
    exit: Arc<Mutex<Option<String>>>,
    /// Tabs whose model/adapter switched via `model_switch` (CON-232).
    model_switched: Arc<Mutex<Vec<ModelSwitched>>>,
}

/// The daemon a window speaks to, and what it takes to open the window again in another one: a
/// daemon of a newer build replaces an idle one, and the windows of the old one go on (journal#807).
struct Link {
    client: Client,
    /// The window's last `open`: its root, settings and environment.
    open: Value,
    /// The conversation each tab holds, to resume it in the new daemon.
    sessions: std::collections::BTreeMap<u64, String>,
    /// How many times the window moved to another daemon.
    generation: u64,
}

/// Opens the window again in a daemon that is new, with its tabs' conversations resumed (CON-131):
/// the client runs it on every connection to a daemon of another pid, before what waits is sent.
fn reopen(link: &Mutex<Link>, client: &Client, window: &str) {
    let (mut open, sessions) = {
        let link = link.lock().expect("link");
        (link.open.clone(), link.sessions.clone())
    };
    open["window"] = json!(window);
    open["op"] = json!("open");
    if client.conversation_op(&open).is_err() {
        return;
    }
    for (tab, session) in &sessions {
        let _ = client.conversation_op(&json!({"window": window, "op": "resume", "tab": tab, "text": session}));
    }
    link.lock().expect("link").generation += 1;
}

/// One operation through `link`'s client, which waits while the daemon is away (CON-131). A
/// daemon that took this window for gone gets it opened again, its tabs with it, and the
/// operation once more (journal#1251): a window never stays cut off while it is open.
fn op_through(link: &Mutex<Link>, window: &str, op: &Value) -> Result<Value, String> {
    let client = link.lock().expect("link").client.clone();
    match client.conversation_op(op) {
        Err(e) if e.contains(NOT_OPEN_HERE) && op["op"] != "open" => {
            reopen(link, &client, window);
            client.conversation_op(op)
        }
        other => other,
    }
}

impl RemoteSessions {
    /// Opens this window in the daemon and starts listening. `reload` is raised when a session
    /// asks for a hot reload.
    pub fn open(client: Client, root: &str, settings: &Settings, reload: Arc<AtomicBool>) -> Result<RemoteSessions, String> {
        Self::open_in(client, root, settings, reload, crate::this_environment())
    }

    /// The same, for a window with this environment rather than this process's.
    pub fn open_in(client: Client, root: &str, settings: &Settings, reload: Arc<AtomicBool>, environment: std::collections::BTreeMap<String, String>) -> Result<RemoteSessions, String> {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
        let window = format!("conv-{}-{now}", std::process::id());
        let environment = window_environment(environment);
        let open = json!({"root": root, "settings": settings, "env": environment});
        // Not connected yet (a daemon of another protocol is waited for): the window opens itself
        // there from its hook once the connection is made.
        if client.current() {
            client.conversation_op(&json!({"window": window, "op": "open", "root": root, "settings": settings, "env": environment}))?;
        }
        let link = Arc::new(Mutex::new(Link { client: client.clone(), open, sessions: Default::default(), generation: 0 }));
        {
            let (weak, window) = (Arc::downgrade(&link), window.clone());
            client.on_connect(Arc::new(move |client: &Client, new_daemon: bool| {
                if let (true, Some(link)) = (new_daemon, weak.upgrade()) {
                    reopen(&link, client, &window);
                }
            }));
        }
        let (sender, incoming) = channel();
        let (tabs, stopped): (Arc<Mutex<HashSet<u64>>>, Arc<AtomicBool>) = (Arc::default(), Arc::default());
        let asked_by: Arc<std::sync::atomic::AtomicU64> = Arc::default();
        let shot: Arc<Mutex<Option<String>>> = Arc::default();
        let exit: Arc<Mutex<Option<String>>> = Arc::default();
        let model_switched: Arc<Mutex<Vec<ModelSwitched>>> = Arc::default();
        listen(link.clone(), window.clone(), sender.clone(), tabs.clone(), stopped.clone(), Asks { reload, asked_by: asked_by.clone(), shot: shot.clone(), exit: exit.clone(), model_switched: model_switched.clone() });
        Ok(RemoteSessions { link, window, incoming, tabs, stopped, say: sender, asked_by, shot, exit, model_switched })
    }

    /// One operation of this window, through whichever daemon now answers.
    fn op(&self, op: &Value) -> Result<Value, String> {
        op_through(&self.link, &self.window, op)
    }

    fn call(&self, op: &str, tab: u64, mut rest: Value) -> Option<Value> {
        rest["window"] = json!(self.window);
        rest["op"] = json!(op);
        rest["tab"] = json!(tab);
        self.tabs.lock().expect("tabs").insert(tab);
        if op == "resume"
            && let Some(session) = rest["text"].as_str()
        {
            self.link.lock().expect("link").sessions.insert(tab, session.to_string());
        }
        let reply = self.op(&rest);
        // A daemon that cannot be reached is said on the tab, never left as a silent wait.
        if let Err(error) = &reply
            && matches!(op, "prompt" | "task" | "inbound" | "answer")
            && !self.link.lock().expect("link").client.current()
        {
            let _ = self.say.send(FromSession::Unavailable { tab, message: format!("The daemon that runs this conversation cannot be reached ({error}). The log keeps it: open it again from the start page.") });
        }
        reply.ok()
    }

    pub fn configure(&self, root: &str, settings: &Settings) -> Result<(), String> {
        let (environment, on_loss) = {
            let link = self.link.lock().expect("link");
            (link.open["env"].clone(), link.open["on_loss"].clone())
        };
        let open = json!({"root": root, "settings": settings, "env": environment, "on_loss": on_loss});
        self.op(&json!({"window": self.window, "op": "open", "root": root, "settings": settings, "env": environment, "on_loss": on_loss}))?;
        self.link.lock().expect("link").open = open;
        Ok(())
    }

    /// What this window's conversations do if it is lost (CON-181): kept for a reopen too.
    pub fn set_on_loss(&self, leave: Leave) {
        self.link.lock().expect("link").open["on_loss"] = json!(leave.as_str());
        let _ = self.op(&json!({"window": self.window, "op": "on_loss", "text": leave.as_str()}));
    }

    /// The window leaves, its conversations doing as `leave` says (CON-181).
    pub fn leave(&self, leave: Leave) {
        let client = self.link.lock().expect("link").client.clone();
        let _ = client.conversation_op(&json!({"window": self.window, "op": "close", "leave": leave.as_str()}));
    }

    /// The environment this window's sessions start with from the next `configure` on: another
    /// profile's (CON-121). Sessions already started keep the one they began with.
    pub fn set_environment(&mut self, environment: std::collections::BTreeMap<String, String>) {
        self.link.lock().expect("link").open["env"] = window_environment(environment);
    }
}

/// What a window sends its daemon as its sessions' environment: all of it, to this machine's own
/// daemon (its profile's keys and folders, CON-122). A window is always on its own machine's daemon
/// (CON-225 as amended, journal#2254), so nothing of it reaches a shared daemon.
pub fn window_environment(environment: std::collections::BTreeMap<String, String>) -> Value {
    json!(environment)
}

impl Drop for RemoteSessions {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::SeqCst);
        // A window that ends without saying how (a panic, a quit not through the dialog) leaves as
        // on a loss (CON-181). One that said it already is closed: this changes nothing.
        let (client, on_loss) = {
            let link = self.link.lock().expect("link");
            (link.client.clone(), link.open["on_loss"].clone())
        };
        let _ = client.conversation_op(&json!({"window": self.window, "op": "close", "leave": on_loss}));
    }
}

/// What the daemon can ask of this window beyond its conversations.
struct Asks {
    reload: Arc<AtomicBool>,
    asked_by: Arc<std::sync::atomic::AtomicU64>,
    shot: Arc<Mutex<Option<String>>>,
    exit: Arc<Mutex<Option<String>>>,
    model_switched: Arc<Mutex<Vec<ModelSwitched>>>,
}

/// Hears the window's conversation events, pushed by the daemon on the window's connection
/// (CON-130). The client subscribes again by itself after a loss, from where it was, or from the
/// start in a new daemon, which numbers them afresh.
fn listen(link: Arc<Mutex<Link>>, window: String, sender: Sender<FromSession>, _tabs: Arc<Mutex<HashSet<u64>>>, stopped: Arc<AtomicBool>, asks: Asks) {
    let Asks { reload, asked_by, shot, exit, model_switched } = asks;
    std::thread::spawn(move || {
        let client = link.lock().expect("link").client.clone();
        let batches = client.subscribe("conversations", &window, 0);
        for events in batches {
            if stopped.load(Ordering::SeqCst) {
                return;
            }
            for event in events {
                if event["event"]["kind"] == "exit" {
                    // Telegram's Exit: this window leaves as /exit with that choice (CON-192).
                    *exit.lock().expect("exit") = Some(event["event"]["leave"].as_str().unwrap_or("stop").to_string());
                } else if event["event"]["kind"] == "screenshot" {
                    *shot.lock().expect("shot") = event["event"]["path"].as_str().map(str::to_string);
                } else if event["event"]["kind"] == "reload" {
                    // Which tab asked, if the asking came from outside this process.
                    if let Some(tab) = event["event"]["tab"].as_u64() {
                        asked_by.store(tab, Ordering::SeqCst);
                    }
                    reload.store(true, Ordering::SeqCst);
                } else if event["event"]["kind"] == "model_switched" {
                    if let (Some(tab), Some(provider), Some(model)) = (
                        event["event"]["tab"].as_u64(),
                        event["event"]["provider"].as_str(),
                        event["event"]["model"].as_str(),
                    ) {
                        model_switched.lock().expect("model_switched").push(ModelSwitched {
                            tab,
                            provider: provider.to_string(),
                            model: model.to_string(),
                            error: event["event"]["error"].as_str().map(str::to_string),
                        });
                    }
                } else if let Some(message) = from_wire(&event["event"]) {
                    // The conversation a tab holds, kept so another daemon can resume it.
                    let tab = tab_of(&message);
                    if matches!(message, FromSession::Entry { .. }) && !link.lock().expect("link").sessions.contains_key(&tab)
                        && let Ok(reply) = client.conversation_op(&json!({"window": window, "op": "session_of", "tab": tab}))
                        && let Some(session) = reply["session"].as_str()
                    {
                        link.lock().expect("link").sessions.insert(tab, session.to_string());
                    }
                    if sender.send(message).is_err() {
                        return;
                    }
                }
            }
        }
    });
}

/// What opening a stored session came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Opened {
    /// The tab has it; its next message continues the log.
    Ready,
    /// Its run is on, and now speaks to this tab; what it says next comes as for any run.
    Attached,
    /// Another window has it open: said on the tab.
    Elsewhere,
}

/// What a frontend holds. `Local` is for scripted runs and for when no daemon can be had.
pub enum SessionLink {
    Local(Sessions),
    Remote(RemoteSessions),
}

impl SessionLink {
    /// What this window's conversations do if it is lost (CON-181). Local sessions end with it.
    pub fn set_on_loss(&self, leave: Leave) {
        if let SessionLink::Remote(r) = self {
            r.set_on_loss(leave);
        }
    }

    /// The window leaves as `leave` says (CON-181). Local sessions can only stop, as the process
    /// that runs them ends.
    pub fn leave(&self, leave: Leave) {
        if let SessionLink::Remote(r) = self {
            r.leave(leave);
        }
    }

    /// Whether the conversations run in a daemon, and so can outlive the window.
    pub fn in_daemon(&self) -> bool {
        matches!(self, SessionLink::Remote(_))
    }

    /// The window's connection to the daemon, when its conversations run there.
    pub fn client(&self) -> Option<Client> {
        match self {
            SessionLink::Local(_) => None,
            SessionLink::Remote(r) => Some(r.link.lock().expect("link").client.clone()),
        }
    }

    /// The daemon's id of this window, which its delegates' MCP servers are given.
    pub fn window_id(&self) -> Option<&str> {
        match self {
            SessionLink::Local(_) => None,
            SessionLink::Remote(r) => Some(&r.window),
        }
    }

    pub fn is_remote(&self) -> bool {
        matches!(self, SessionLink::Remote(_))
    }

    /// Moves the window onto another environment for the sessions it starts from now on. Only a
    /// window served by the daemon can: one running its own sessions reads this process's.
    pub fn set_environment(&mut self, environment: std::collections::BTreeMap<String, String>) -> Result<(), String> {
        match self {
            // A window that runs its sessions itself gives the environment to its own factory, through
            // the Host it builds (journal#824): nothing to tell a daemon here.
            SessionLink::Local(_) => Ok(()),
            SessionLink::Remote(r) => {
                r.set_environment(environment);
                Ok(())
            }
        }
    }

    pub fn configure(&mut self, root: &str, settings: &Settings, local: impl FnOnce() -> Factory) -> Result<(), String> {
        match self {
            SessionLink::Local(s) => {
                if s.busy() {
                    return Err("a run is on: the adapter can be changed when it ends".to_string());
                }
                s.set_factory(local());
                Ok(())
            }
            SessionLink::Remote(r) => r.configure(root, settings),
        }
    }

    pub fn note(&self, tab: u64, text: String) {
        if let SessionLink::Remote(r) = self {
            r.call("note", tab, json!({"text": text}));
        }
    }

    pub fn resume(&mut self, tab: u64, session: &str) -> Opened {
        match self {
            SessionLink::Local(s) => {
                s.resume(tab, session);
                Opened::Ready
            }
            SessionLink::Remote(r) => {
                // The other window may have just gone: its silence shows within seconds.
                let deadline = Instant::now() + WAIT_FOR_OTHER;
                loop {
                    let Some(reply) = r.call("resume", tab, json!({"text": session, "shared": true})) else { return Opened::Ready };
                    if reply["attached"] == true {
                        return Opened::Attached;
                    }
                    if reply["shared"] == true || reply["elsewhere"] != true {
                        return Opened::Ready;
                    }
                    if Instant::now() >= deadline {
                        let _ = r.say.send(FromSession::Unavailable { tab, message: "This conversation is open in another window. Close it there to go on here: one writer to a log.".to_string() });
                        return Opened::Elsewhere;
                    }
                    std::thread::sleep(Duration::from_millis(250));
                }
            }
        }
    }

    /// What was sent to this session from a window that went away before it could go in.
    pub fn left_waiting(&self, tab: u64, session: &str) -> Vec<PendingMessage> {
        match self {
            SessionLink::Local(_) => Vec::new(),
            SessionLink::Remote(r) => r.call("left", tab, json!({"text": session})).map_or(Vec::new(), |reply| serde_json::from_value(reply["messages"].clone()).unwrap_or_default()),
        }
    }

    /// The tab whose agent asked for the reload in hand, if one did from outside this process.
    /// The file a debug call wants this window drawn into, once.
    pub fn screenshot_asked(&self) -> Option<String> {
        match self {
            SessionLink::Local(_) => None,
            SessionLink::Remote(r) => r.shot.lock().expect("shot").take(),
        }
    }

    /// How this window was asked from outside to leave, if it was (CON-192).
    pub fn exit_asked(&self) -> Option<String> {
        match self {
            SessionLink::Local(s) => (!s.busy() && crate::host_tools::take_local_exit()).then(|| "finish-work".to_string()),
            SessionLink::Remote(r) => r.exit.lock().expect("exit").take(),
        }
    }

    pub fn reload_asked_by(&self) -> Option<u64> {
        match self {
            SessionLink::Local(_) => None,
            SessionLink::Remote(r) => Some(r.asked_by.swap(0, Ordering::SeqCst)).filter(|tab| *tab != 0),
        }
    }

    /// Tabs whose model/adapter was switched by an agent via `model_switch` (CON-232).
    pub fn take_model_switched(&self) -> Vec<ModelSwitched> {
        match self {
            SessionLink::Local(_) => Vec::new(),
            SessionLink::Remote(r) => std::mem::take(&mut *r.model_switched.lock().expect("model_switched")),
        }
    }

    pub fn session_of(&self, tab: u64) -> Option<String> {
        match self {
            SessionLink::Local(s) => s.session_of(tab).map(str::to_string),
            SessionLink::Remote(r) => r.call("session_of", tab, json!({}))?["session"].as_str().map(str::to_string),
        }
    }

    pub fn inbound(&mut self, tab: u64, label: String, text: String) {
        match self {
            SessionLink::Local(s) => s.inbound(tab, label, text),
            SessionLink::Remote(r) => {
                r.call("inbound", tab, json!({"label": label, "text": text}));
            }
        }
    }

    /// This tab's conversation goes on on this adapter, and no other moves. With no daemon there is
    /// no one to keep it: the tab takes the settings as they are now, like any tab started after.
    pub fn choose(&mut self, tab: u64, provider: &str, model: &str) -> Result<bool, String> {
        match self {
            SessionLink::Local(s) => Ok(s.rebind(tab)),
            SessionLink::Remote(r) => r.op(&json!({"window": r.window, "op": "choose", "tab": tab, "provider": provider, "model": model})).map(|reply| reply["ok"] == true),
        }
    }

    /// A window has opened a new agent's tab.
    pub fn adopt(&mut self, tab: u64, master_tab: u64, nick: &str, provider: &str, model: &str, task: u64) -> Result<(), String> {
        match self {
            SessionLink::Local(_) => Err("an orchestra needs the daemon".to_string()),
            SessionLink::Remote(r) => r.op(&json!({"window": r.window, "op": "adopt", "tab": tab, "master_tab": master_tab, "nick": nick, "provider": provider, "model": model, "task": task})).map(|_| ()),
        }
    }

    /// What this tab's conversation runs on, if the daemon has settled it.
    pub fn choice_of(&self, tab: u64) -> Option<crate::Choice> {
        match self {
            SessionLink::Local(_) => None,
            SessionLink::Remote(r) => r.op(&json!({"window": r.window, "op": "choice_of", "tab": tab})).ok().and_then(|reply| serde_json::from_value(reply["choice"].clone()).ok()),
        }
    }

    pub fn rebind(&mut self, tab: u64) -> bool {
        match self {
            SessionLink::Local(s) => s.rebind(tab),
            SessionLink::Remote(r) => r.call("rebind", tab, json!({})).is_none_or(|reply| reply["ok"] == true),
        }
    }

    pub fn prompt(&mut self, tab: u64, text: String) {
        match self {
            SessionLink::Local(s) => s.prompt(tab, text),
            SessionLink::Remote(r) => {
                r.call("prompt", tab, json!({"text": text}));
            }
        }
    }

    pub fn task(&mut self, tab: u64, text: String, steps: Vec<String>) -> Result<(), TaskRefused> {
        match self {
            SessionLink::Local(s) => s.task(tab, text, steps),
            SessionLink::Remote(r) => {
                let reply = r.call("task", tab, json!({"text": text, "steps": steps})).ok_or_else(|| TaskRefused::Invalid("the daemon did not answer".to_string()))?;
                if let Some(reason) = reply["invalid"].as_str() {
                    return Err(TaskRefused::Invalid(reason.to_string()));
                }
                if reply["not_approved"].is_object() {
                    let commands = serde_json::from_value(reply["not_approved"]["commands"].clone()).unwrap_or_default();
                    return Err(TaskRefused::NotApproved { commands, text: reply["not_approved"]["text"].as_str().unwrap_or_default().to_string() });
                }
                Ok(())
            }
        }
    }

    /// `/protocol` (CON-223): the person proposes a protocol, by name, path or link, for its card;
    /// `None` stops the one bound. What the daemon says, or why not.
    pub fn protocol(&mut self, tab: u64, wanted: Option<&str>) -> Result<String, String> {
        match self {
            SessionLink::Local(_) => Err("a protocol needs the daemon, and this window runs without it".to_string()),
            SessionLink::Remote(r) => {
                r.tabs.lock().expect("tabs").insert(tab);
                let mut op = match wanted {
                    Some(name) => json!({"name": name, "by": "user"}),
                    None => json!({"off": true}),
                };
                op["window"] = json!(r.window);
                op["op"] = json!("mode__protocol");
                op["tab"] = json!(tab);
                r.op(&op).map(|reply| reply["text"].as_str().unwrap_or_default().to_string())
            }
        }
    }

    pub fn research(&mut self, tab: u64, on: bool) {
        match self {
            SessionLink::Local(s) => s.research(tab, on),
            SessionLink::Remote(r) => {
                r.call("research", tab, json!({"on": on}));
            }
        }
    }

    pub fn plan(&mut self, tab: u64, on: bool) {
        match self {
            SessionLink::Local(s) => s.plan(tab, on),
            SessionLink::Remote(r) => {
                r.call("plan", tab, json!({"on": on}));
            }
        }
    }

    pub fn step_debug(&mut self, tab: u64, on: bool) {
        match self {
            SessionLink::Local(s) => s.step_debug(tab, on),
            SessionLink::Remote(r) => {
                r.call("step_debug", tab, json!({"on": on}));
            }
        }
    }

    pub fn nick(&mut self, tab: u64, name: String) {
        match self {
            SessionLink::Local(s) => s.nick(tab, name),
            SessionLink::Remote(r) => {
                r.call("nick", tab, json!({"text": name}));
            }
        }
    }

    pub fn unqueue(&mut self, tab: u64, text: &str) -> bool {
        match self {
            SessionLink::Local(s) => s.unqueue(tab, text),
            SessionLink::Remote(r) => r.call("unqueue", tab, json!({"text": text})).is_some_and(|reply| reply["ok"] == true),
        }
    }

    pub fn answer(&self, tab: u64, answer: Answer) {
        match self {
            SessionLink::Local(s) => s.answer(tab, answer),
            SessionLink::Remote(r) => {
                r.call("answer", tab, json!({"answer": answer_to_json(answer)}));
            }
        }
    }

    pub fn stop(&self, tab: u64) {
        match self {
            SessionLink::Local(s) => s.stop(tab),
            SessionLink::Remote(r) => {
                r.call("stop", tab, json!({}));
            }
        }
    }

    /// The user's word in a room's tab (CON-203): `room_user_post` {room, text} or
    /// `room_user_close` {room}. Rooms are the daemon's: a window that runs its sessions itself has none.
    pub fn room_user(&mut self, op: &str, tab: u64, rest: Value) -> Result<String, String> {
        match self {
            SessionLink::Local(_) => Err("rooms need the daemon".to_string()),
            SessionLink::Remote(r) => {
                let reply = r.call(op, tab, rest).ok_or("the daemon did not answer")?;
                match reply.get("error").and_then(Value::as_str) {
                    Some(error) => Err(error.to_string()),
                    None => Ok(reply["text"].as_str().unwrap_or_default().to_string()),
                }
            }
        }
    }

    /// A tab closed (Ctrl+W): its session ends at once, a run in it stopped, so what it holds
    /// goes with it (journal#1690).
    pub fn close_tab(&mut self, tab: u64) {
        match self {
            SessionLink::Local(s) => {
                s.stop(tab);
                s.forget(tab);
            }
            SessionLink::Remote(r) => {
                r.call("close_tab", tab, json!({}));
            }
        }
    }

    pub fn drain(&self) -> Vec<FromSession> {
        match self {
            SessionLink::Local(s) => s.drain(),
            SessionLink::Remote(r) => r.incoming.try_iter().collect(),
        }
    }
}

/// The daemon for this window (CON-130): any daemon that speaks this protocol, whatever its build,
/// found or started. One of another protocol, such as a build from before the socket, is stopped
/// when it is idle and this build's started; while it runs other windows' conversations it is left
/// alone, and the error says so.
pub fn daemon_for_this_build(data_dir: &Path, program: &Path) -> Result<Client, String> {
    if let Some(old) = harness_daemon::client::other_protocol(data_dir) {
        if !harness_daemon::client::stop_if_idle(&old) {
            // Busy with other windows' runs: this window waits for it, connected to nothing yet; its
            // client asks it to stop every 2 s and starts this build's once it has (CON-130).
            return Ok(Client::for_window(data_dir, program));
        }
        let end = Instant::now() + Duration::from_secs(5);
        while harness_daemon::client::other_answers(&old) && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    Client::find_or_start(data_dir, program)
}

/// The adapters of these settings that are authorized here, with the models known for each.
/// They are the window's: its environment holds its profile's keys and credential folder (CON-122).
fn authorized_adapters(settings: &Settings, data_dir: &Path, environment: Option<crate::WindowEnv>) -> Vec<Value> {
    let read = crate::env_reader(environment);
    let keys = harness_auth_apikey::ApiKeyAuth::new({ let read = read.clone(); move |name| read(name) }, &json!(settings.auth));
    let names = std::iter::once(settings.provider.as_str()).chain(settings.providers.keys().map(String::as_str));
    let mut seen = Vec::new();
    let mut rows = Vec::new();
    for name in names {
        if seen.contains(&name) {
            continue;
        }
        seen.push(name);
        let row = settings.providers.get(name);
        let is_delegate = row.is_some_and(crate::is_delegate_row);
        let is_ollama = row.and_then(|r| r["kind"].as_str()) == Some("ollama");
        let on_plan = name == "chatgpt" || settings.auth.get(name).is_some_and(|a| a["oauth"] == "chatgpt");
        let authorized = if is_delegate || is_ollama {
            true
        } else if on_plan {
            harness_auth_chatgpt::status(&crate::chatgpt_store(&|name: &str| read(name), data_dir)).0
        } else {
            let source = keys.source(name);
            !source.starts_with("not set")
        };
        if !authorized {
            continue;
        }
        let mut models: Vec<String> = row.and_then(|r| r["models"].as_array()).map_or_else(Vec::new, |list| list.iter().filter_map(|m| m.as_str().map(str::to_string)).collect());
        if models.is_empty() && row.and_then(|r| r["kind"].as_str()) == Some(harness_backend_opencode::NAME) {
            models.extend(harness_backend_opencode::FREE_MODELS.iter().map(|(id, _)| (*id).to_string()));
        } else if models.is_empty() && row.and_then(|r| r["kind"].as_str()) == Some(harness_backend_agy::NAME) {
            models.extend(harness_backend_agy::DEFAULT_MODELS.iter().map(|id| (*id).to_string()));
        }
        if name == settings.provider && !models.contains(&settings.model) {
            models.push(settings.model.clone());
        }
        rows.push(json!({"adapter": name, "models": models, "note": "any model this adapter takes may be named"}));
    }
    rows
}

/// A call's arguments with each long text cut and none dropped: the master checks the short ones
/// that come after a long one, such as `user_said` and `proof` (W-3, W-42).
fn brief_input(input: &Value) -> String {
    const FIELD: usize = 200;
    fn cut(value: &Value) -> Value {
        match value {
            Value::String(text) if text.chars().count() > FIELD => Value::String(text.chars().take(FIELD).collect::<String>() + "…"),
            Value::Array(items) => Value::Array(items.iter().map(cut).collect()),
            Value::Object(fields) => Value::Object(fields.iter().map(|(key, value)| (key.clone(), cut(value))).collect()),
            other => other.clone(),
        }
    }
    cut(input).to_string().replace('\n', " ")
}

/// What an agent has done, line by line, for its master to check it by.
fn read_agent(data_dir: &str, root: &str, session: &str, live: &[Value]) -> Vec<String> {
    const LIMIT: usize = 300;
    let short = |text: &str| {
        let text: String = text.chars().take(300).collect();
        text.replace('\n', " ")
    };
    let mut lines = Vec::new();
    let mut said = String::new();
    let flush = |said: &mut String, lines: &mut Vec<String>| {
        if !said.trim().is_empty() {
            lines.push(format!("said: {}", short(said)));
        }
        said.clear();
    };
    let mut log = crate::read_log(data_dir, root, session);
    let seen = log.last().map_or(0, |entry| entry.seq);
    log.extend(live.iter().filter_map(|said| harness_api::event::from_line(said["line"].as_str()?).ok()).filter(|entry| entry.seq > seen));
    for entry in &log {
        match &entry.event {
            harness_api::Event::TextDelta { text } => said.push_str(text),
            harness_api::Event::UserMessage { text } => {
                flush(&mut said, &mut lines);
                lines.push(format!("user: {}", short(text)));
            }
            harness_api::Event::Inbound { label, text } => {
                flush(&mut said, &mut lines);
                lines.push(format!("inbound {label}: {}", short(text)));
            }
            harness_api::Event::ToolRequested { call, .. } => {
                flush(&mut said, &mut lines);
                lines.push(format!("call {}: {}", call.name, brief_input(&call.input)));
            }
            harness_api::Event::ToolResult { output, is_error: true, .. } => lines.push(format!("failed: {}", short(output))),
            harness_api::Event::Error { source, message } => lines.push(format!("{RUN_ERROR}{source}: {}", short(message))),
            _ => {}
        }
    }
    flush(&mut said, &mut lines);
    let skip = lines.len().saturating_sub(LIMIT);
    lines.split_off(skip)
}

const RUN_ERROR: &str = "error ";

/// What a master is told of an agent's run that ended with no word to it. An error it ended on comes
/// first: its last words may be long past (journal#671).
fn run_end_word(lines: &[String]) -> String {
    let words = lines.iter().rev().find_map(|line| line.strip_prefix("said: ")).unwrap_or_default();
    match lines.last().and_then(|line| line.strip_prefix(RUN_ERROR)) {
        Some(error) => format!("its run ended on an error, {error}. Read what stands with mode__agent_read; if it cannot go on, close it and start another on its entry. Its last words: {words}"),
        None => format!("its run ended, without a message to you. Its last words: {words}"),
    }
}

#[cfg(test)]
mod read_agent_tests {
    use super::*;

    /// journal#561: a master reading its agent mid-run sees the run so far, which reaches the log
    /// only when the run ends; and nothing twice once it has.
    #[test]
    fn a_read_mid_run_shows_the_run_so_far() {
        let data = std::env::temp_dir().join(format!("mt-read-agent-{}", std::process::id()));
        let line = |seq: u64, event: harness_api::Event| json!({"line": harness_api::event::to_line(&harness_api::LogEntry { seq, at_ms: 0, event })});
        let call = harness_api::ToolCall { id: "c1".into(), name: "Write".into(), input: json!({"file_path": "a.txt"}) };
        let live = vec![
            line(1, harness_api::Event::UserMessage { text: "build it".into() }),
            line(2, harness_api::Event::ToolRequested { call, capabilities: vec![] }),
            line(3, harness_api::Event::TextDelta { text: "writing".into() }),
        ];
        let read = read_agent(&data.to_string_lossy(), "/r", "s1", &live);
        assert_eq!(read, ["user: build it", "call Write: {\"file_path\":\"a.txt\"}", "said: writing"].map(String::from).to_vec(), "{read:?}");
        let _ = std::fs::remove_dir_all(&data);
    }

    /// CON-144: a move's progress crosses the daemon's socket whole, and to the tab it is for.
    #[test]
    fn progress_crosses_the_socket() {
        use harness_api::platform::progress::{Progress, Unit};
        let sent = FromSession::Progress { tab: 4, progress: Progress { what: "Reading Claude Code's copy".into(), done: 410, total: 1196, unit: Unit::Bytes } };
        let wire: Value = serde_json::from_str(&to_wire(&sent).to_string()).unwrap();
        assert_eq!(wire["kind"], "progress");
        assert_eq!(from_wire(&wire), Some(sent.clone()));
        assert_eq!(tab_of(&sent), 4);
    }

    #[test]
    fn a_master_is_reminded_every_ten_minutes_unless_told_otherwise_for_a_test() {
        assert_eq!(agent_check_every(None), Duration::from_secs(600));
        assert_eq!(agent_check_every(Some("12".into())), Duration::from_secs(12));
        assert_eq!(agent_check_every(Some("soon".into())), Duration::from_secs(600));
    }

    #[test]
    fn a_master_is_told_the_error_a_run_ended_on() {
        let lines = ["said: my plan is sent".to_string(), "error chatgpt: the plan's usage limit is reached".to_string()];
        let word = run_end_word(&lines);
        assert!(word.contains("ended on an error") && word.contains("usage limit") && word.contains("my plan is sent"), "{word}");
        let plain = run_end_word(&lines[..1]);
        assert!(plain.contains("without a message") && !plain.contains("error"), "{plain}");
    }

    /// CON-108: what the harness answers of a slave's program by itself, and what goes to its master.
    #[test]
    fn a_slaves_program_asks_its_master_only_beyond_the_basics() {
        let root = "/p";
        let may = |tool: &str, input: Value, planning: bool| program_may(tool, &input, root, planning);
        assert!(may("mcp__harness__journal_add", json!({}), true));
        assert!(may("mcp__mode__plan_exit", json!({}), true));
        assert!(may("Edit", json!({"file_path": "/p/src/a.rs"}), false));
        assert!(!may("Edit", json!({"file_path": "/p/src/a.rs"}), true), "plan mode writes no code");
        assert!(may("Write", json!({"file_path": "/p/docs/a.md"}), true));
        assert!(may("Write", json!({"file_path": "/p/.harness/debug/a.py"}), true));
        assert!(!may("Edit", json!({"file_path": "/etc/passwd"}), false));
        assert!(!may("Write", json!({"file_path": "/p/../etc/a"}), false));
        assert!(may("Bash", json!({"command": "cargo test -p x"}), false));
        assert!(!may("Bash", json!({"command": "cargo test -p x"}), true), "not a reading command");
        assert!(may("Bash", json!({"command": "git status"}), true));
        assert!(!may("Bash", json!({"command": "python3 x.py"}), false));
        assert!(may("Bash", json!({"command": "cargo test | tail"}), false));
        assert!(!may("Bash", json!({"command": "cargo test | tail"}), true));
        assert!(!may("Bash", json!({"command": "cargo test > f"}), false));
        assert!(!may("WebFetch", json!({"url": "https://x"}), false));
        // Antigravity (`agy`) built-in, native eager MCP, and lazy MCP tools follow the same slave boundaries.
        assert!(may("mcp_harness_journal_add", json!({}), true));
        assert!(may("mcp_mode_plan_exit", json!({}), true));
        assert!(may("call_mcp_tool", json!({"ServerName": "harness", "ToolName": "journal_add", "Arguments": {}}), true));
        assert!(may("call_mcp_tool", json!({"ServerName": "mode", "ToolName": "plan_exit", "Arguments": {}}), true));
        assert!(!may("call_mcp_tool", json!({"ServerName": "rea", "ToolName": "open_binary", "Arguments": {}}), true));
        assert!(may("edit_file", json!({"Path": "/p/src/a.rs", "Target": "a", "Replacement": "b"}), false));
        assert!(!may("edit_file", json!({"Path": "/p/src/a.rs", "Target": "a", "Replacement": "b"}), true));
        assert!(may("write_file", json!({"Path": "/p/docs/a.md", "Content": "ok"}), true));
        assert!(!may("edit_file", json!({"Path": "/etc/passwd", "Target": "a", "Replacement": "b"}), false));
        assert!(may("run_command", json!({"CommandLine": "cargo test -p x"}), false));
        assert!(!may("run_command", json!({"CommandLine": "cargo test -p x"}), true));
        assert!(may("run_command", json!({"CommandLine": "git status"}), true));
        assert!(!may("read_url_content", json!({"Url": "https://x"}), false));
        assert!(may("mcp_harness_room_post", json!({}), false));
        assert!(may("mcp_harness_room_read", json!({}), false));
        assert!(!may("invoke_subagent", json!({}), false));
        assert!(!may("swarm", json!({}), false));
        assert!(!may("send_message", json!({}), false));
    }

    /// W-3, W-42: what comes after a long field still shows, so a master can check it.
    #[test]
    fn a_long_field_does_not_hide_the_short_ones_after_it() {
        let brief = brief_input(&json!({"plan": "x".repeat(5000), "user_said": "теперь давай реализуем", "proof": [".harness/run.log"]}));
        assert!(brief.contains("теперь давай реализуем") && brief.contains(".harness/run.log"), "{brief}");
        assert!(brief.chars().count() < 400, "{}", brief.chars().count());
    }
}

#[cfg(test)]
mod wire_tests {
    use super::*;

    /// journal#1188: ask_withdrawn carries the answer; a daemon of before, without it, means approved.
    #[test]
    fn ask_withdrawn_carries_its_answer() {
        for approved in [true, false] {
            let wire = to_wire(&FromSession::AskWithdrawn { tab: 3, call_id: "plan-ask-1".into(), approved });
            assert!(matches!(from_wire(&wire), Some(FromSession::AskWithdrawn { tab: 3, call_id, approved: a }) if call_id == "plan-ask-1" && a == approved), "{wire}");
        }
        let old = json!({"kind": "ask_withdrawn", "tab": 3, "call_id": "plan-ask-1"});
        assert!(matches!(from_wire(&old), Some(FromSession::AskWithdrawn { approved: true, .. })));
    }

    /// CON-232: `authorized_adapters` includes delegates, local/remote `ollama`, and API-key providers.
    #[test]
    fn authorized_adapters_includes_ollama_and_delegates() {
        let mut settings = Settings {
            provider: "claude-code".into(),
            model: "claude-sonnet-4-6".into(),
            ..Default::default()
        };
        settings.providers.insert("claude-code".into(), json!({"kind": "claude-code", "models": ["claude-sonnet-4-6"]}));
        settings.providers.insert("agy".into(), json!({"kind": "agy"}));
        settings.providers.insert("opencode".into(), json!({"kind": "opencode"}));
        settings.providers.insert("ollama".into(), json!({"kind": "ollama", "base_url": "http://127.0.0.1:11434", "models": ["qwen2.5-coder:14b"]}));
        settings.providers.insert("anthropic".into(), json!({"kind": "anthropic", "models": ["claude-opus-4-6"]}));
        let dir = std::env::temp_dir().join(format!("mt-con232-{}", std::process::id()));
        let env: std::collections::BTreeMap<String, String> = std::collections::BTreeMap::new();
        let rows = authorized_adapters(&settings, &dir, Some(Arc::new(env)));
        let names: Vec<&str> = rows.iter().filter_map(|r| r["adapter"].as_str()).collect();
        assert!(names.contains(&"claude-code"), "{names:?}");
        assert!(names.contains(&"agy"), "{names:?}");
        let agy_row = rows.iter().find(|r| r["adapter"] == "agy").unwrap();
        assert!(
            agy_row["models"].as_array().is_some_and(|m| m.iter().any(|v| v == "gemini-4-neon-medium") && m.iter().any(|v| v == "claude-sonnet-5-5-medium")),
            "agy without explicit config models must fall back to DEFAULT_MODELS: {agy_row}"
        );
        assert!(names.contains(&"opencode"), "{names:?}");
        let oc_row = rows.iter().find(|r| r["adapter"] == "opencode").unwrap();
        assert!(oc_row["models"].as_array().is_some_and(|m| m.iter().any(|v| v == "opencode/big-pickle")), "{oc_row}");
        assert!(names.contains(&"ollama"), "local ollama must appear in model_list: {names:?}");
        assert!(!names.contains(&"anthropic"), "unauthenticated API provider must be omitted: {names:?}");
    }

    #[test]
    fn format_perm_ask_includes_tool_input_and_capabilities() {
        let call = harness_api::ToolCall {
            id: "c1".into(),
            name: "mcp__rea__list_architectures".into(),
            input: json!({"target": "Telegram.exe"}),
        };
        let summary = format_perm_ask(&call, &[harness_api::Capability::Command("mcp:rea/list_architectures".into())]);
        assert!(summary.contains("mcp__rea__list_architectures"), "{summary}");
        assert!(summary.contains("Telegram.exe"), "{summary}");
        assert!(summary.contains("mcp:rea/list_architectures"), "{summary}");
    }
}

/// Formats a tool permission prompt concisely for Telegram (`perm`, CON-163 amended).
fn format_perm_ask(call: &harness_api::ToolCall, capabilities: &[harness_api::Capability]) -> String {
    let mut out = format!("Инструмент: {}\nПараметры: {}", call.name, brief_input(&call.input));
    if !capabilities.is_empty() {
        let caps: Vec<String> = capabilities
            .iter()
            .map(|c| match c {
                harness_api::Capability::ReadPath(p) => format!("read {p}"),
                harness_api::Capability::WritePath(p) => format!("write {p}"),
                harness_api::Capability::Command(s) => s.clone(),
                harness_api::Capability::Host(h) => format!("host {h}"),
                harness_api::Capability::Memory => "memory".to_string(),
            })
            .collect();
        out.push_str(&format!("\nДействие: {}", caps.join(", ")));
    }
    out
}

/// Milliseconds since the epoch, for rooms (CON-203).
fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}
