//! The view model the terminal frontend draws. The live CLI keeps one `AppState` and updates it
//! from core events and input; the snapshot tool builds one from a fixture. Both draw it with
//! `view::draw`, so a fixture screen is exactly what the CLI shows in that state.

/// Everything on screen.
#[derive(Debug, Clone)]
pub struct AppState {
    pub header: HeaderInfo,
    pub mode: Mode,
    /// The logo's eyes; the live CLI closes them for the launch blink (images::eyes_at).
    pub eyes: crate::images::Eyes,
    /// Whether the terminal draws pictures. Without them the header carries no logo: at one
    /// row the text cells cannot draw the tool well (operator, 2026-11-01).
    pub pictures: bool,
}

#[derive(Debug, Clone)]
pub struct HeaderInfo {
    pub product: String,
    pub version: String,
    /// What follows the product name: the version on a fresh session, `session/<id>` later.
    pub location: String,
    pub cwd: String,
    pub branch: Option<String>,
    pub online: bool,
}

/// The terminal's own title for this window (CON-170): the active tab's agent by its nick, else
/// the tab's title, with the project's folder; `multitool` before a session is open. While the
/// window is busy a moon phase stands before it, by `now_ms` (CON-174).
pub fn terminal_title(state: &AppState, folder: &str, now_ms: u64) -> String {
    let plain = plain_title(state, folder);
    if window_busy(state) { format!("{} {plain}", MOON[((now_ms / MOON_STEP_MS) % MOON.len() as u64) as usize]) } else { plain }
}

/// The phases a busy window's title steps through, one every [`MOON_STEP_MS`] (CON-174).
pub const MOON: [&str; 8] = ["🌑", "🌒", "🌓", "🌔", "🌕", "🌖", "🌗", "🌘"];
pub const MOON_STEP_MS: u64 = 150;

/// Some tab of the window has its agent generating or a background task running (CON-174).
pub fn window_busy(state: &AppState) -> bool {
    matches!(&state.mode, Mode::Session(w) if w.tabs.iter().any(|t| t.view.generating || !t.view.background.is_empty()))
}

fn plain_title(state: &AppState, folder: &str) -> String {
    let name = match &state.mode {
        Mode::Session(w) => w.tabs.get(w.active).map(|t| t.view.agent_name.clone().unwrap_or_else(|| t.title.clone())).filter(|n| !n.trim().is_empty()),
        _ => None,
    };
    match name {
        Some(name) if !folder.is_empty() => format!("{name} · {folder}"),
        Some(name) => name,
        None if !folder.is_empty() => format!("multitool · {folder}"),
        None => "multitool".to_string(),
    }
}

#[derive(Debug, Clone)]
#[allow(clippy::large_enum_variant)] // one value per app, moved only between screens
pub enum Mode {
    /// Shown first on launch (journal: tui-splash).
    Splash(SplashView),
    /// After the splash: recent sessions and quick actions (journal: tui-flow).
    Startup(StartupView),
    /// Running sessions: one window, many sessions as tabs (journal#137).
    Session(Workspace),
}

/// The sessions open in one window. The active tab's session fills the screen; the others
/// keep running behind their tabs.
#[derive(Debug, Clone, Default)]
pub struct Workspace {
    /// What a new tab runs on until told otherwise: the default adapter and model (CON-104).
    pub new_tab_runs_on: Option<(String, String)>,
    pub tabs: Vec<Tab>,
    pub active: usize,
    /// A notification over the top right of the transcript (an inbound message that arrived
    /// while the agent was busy).
    pub toast: Option<Toast>,
    /// While the window has no connection to the daemon: a toast of its own with a pulsing bar
    /// and the attempts so far (CON-131), above the other toast.
    pub reconnecting: Option<Reconnecting>,
    /// Conversations the daemon is moving or bringing in line, each with its own toast and
    /// progress bar (CON-136, CON-144). Only those tabs are held.
    pub moving: Vec<Moving>,
    /// Dumps and loads of the Chats tab under way, each with its toast and bar (CON-172). They
    /// hold no tab; `tab` is the job's number.
    pub archiving: Vec<Moving>,
    /// A modal window over the session: it takes the keys until it closes.
    pub overlay: Option<Overlay>,
    /// A map being dragged with the mouse.
    pub drag: Option<Drag>,
    /// Where the left button was last pressed, while it is held: a drag from there selects text
    /// (CON-188).
    pub press: Option<(u16, u16)>,
    /// The text selected with the mouse, in screen cells (CON-188).
    pub selection: Option<crate::selection::Selection>,
    /// Journal entries the transcript can unfold (the project's journal, as far as the session
    /// has fetched it).
    pub journal: Vec<JournalEvent>,
    /// The tabs are real sessions: a plain message goes to the agent, not into the transcript.
    pub live: bool,
    /// What the user did that the running sessions must hear about; the app drains it.
    pub outbox: Vec<Outgoing>,
    /// What the settings' Callbacks tab shows when opened, as the app knows it.
    pub callbacks: Option<CallbacksPage>,
    pub telegram: Option<TelegramPage>,
    pub voice: Option<VoicePage>,
    pub memory: Option<MemoryPage>,
    /// Settings > Tools, as the app finds the servers (CON-201).
    pub tools: Option<ToolsPage>,
    /// The Journal page, the window's project's tracker (ADR 0028).
    pub journal_issues: Option<JournalPage>,
    /// The Games page (ADR 0029).
    pub games: Option<GamesPage>,
    pub pipelines: Option<PipelinesPage>,
    /// Settings > Team, on a daemon with members for an admin's or a local window (CON-225); none
    /// hides the section.
    pub team: Option<TeamPage>,
    /// Settings > Behaviour (CON-181), as the running harness reads it.
    pub behaviour: Option<BehaviourPage>,
    /// What an exit does without asking, when 'On exit' is set (CON-181).
    pub on_exit: Option<String>,
    /// The conversations run in a daemon and can outlive the window.
    pub in_daemon: bool,
    /// The Chats page (CON-171).
    pub chats: Option<ChatsPage>,
    /// The harness's skills here, for /skills (ADR 0030): name, description, project or user.
    pub skills: Option<Vec<(String, String, String)>>,
    /// The protocols here, as protocol_list sees them: name, title, from (CON-223).
    pub protocols: Option<Vec<(String, String, String)>>,
    /// The Protocols settings page (CON-242 amended): boolean hook/protocol list + Add/Edit/Delete.
    pub protocols_page: Option<ProtocolsPage>,
    /// The Policy settings page (CON-252): Zero Trust toggle, approver, on_danger, reviewer model.
    pub policy: Option<PolicyPage>,
    /// The profiles, as the running harness reads them (CON-125).
    pub profiles: Option<ProfilesPage>,
    /// The sign-in state as the running harness knows it.
    pub auth: Option<AuthPage>,
}

/// A user's action for a running session, by the tab's id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outgoing {
    Prompt { tab: u64, text: String },
    /// A message that is a task: done only when its checks pass (INV-4).
    Task { tab: u64, text: String, steps: Vec<String> },
    /// List or stop daemon-hosted monitors for this session (`/monitors [stop <id>]`, CON-235).
    Monitors { tab: u64, stop: Option<String> },
    /// Fetch this speech model.
    DownloadVoiceModel { model: String },
    /// The Speech to text page saved.
    SaveVoice { engine: Option<String>, model: String, device: Option<VoiceDevice> },
    /// The input devices' dropdown opened: what is there now.
    ListVoiceDevices,
    /// The page's test: the microphone on.
    StartVoiceTest { model: String, device: Option<String> },
    /// The microphone off: what it heard goes to the engine.
    StopVoiceTest,
    /// The Telegram page saved: a new token if one was typed, and who may speak.
    SaveTelegram { token: Option<String>, users: Vec<i64> },
    /// The Memory page saved: the most nodes a map may hold, 0 for none (CON-114).
    SaveMapLimit { limit: u64 },
    /// The project's tracker settings, from the Journal page (ADR 0028).
    SaveJournalIssues {
        tracker: String,
        gh_dir: String,
        place: String,
        site_url: String,
        email: String,
        token: String,
        enabled: bool,
        public_ok: bool,
    },
    /// The project's storage adapter settings, from Settings > Journal (CON-231).
    SaveJournalAdapter { adapter: String, url: String, database: String, user: String, password: String },
    /// Pins a compiled journal storage adapter's SHA-256 in `<data_dir>/daemon/journal_adapters.json` (CON-231).
    ApproveJournalAdapter { name: String },
    /// Transfers all journal entries, mind maps and flowcharts onto `adapter`, then switches `.harness/journal.toml` (CON-231).
    MigrateJournalAdapter { adapter: String, url: String, database: String, user: String, password: String },
    /// gh's own sign-in, in the project's gh folder, in the terminal.
    JournalConnect,
    /// Ask gh who it is and what the repository is, off the window's thread.
    JournalCheck,
    /// Games between agents on or off, and which games (ADR 0029).
    SaveGames { enabled: bool, texas_holdem: bool },
    /// Settings > Team's edits (CON-225 as amended, journal#2216 p.4).
    TeamAddMember { name: String, admin: bool },
    TeamRemoveMember { name: String },
    TeamProject { remote: String },
    TeamFeed { kind: String, how: String },
    /// Settings > Team asks again.
    TeamRefresh,
    /// Settings > Pipelines (CON-216): how many days closed PASM runs are kept.
    SavePipelineRetention { days: u64 },
    /// A conversation of this project packed into a .zip in its folder (CON-171).
    ChatDump { session: String },
    /// Open or link a conversation from Settings > Chats into a tab.
    ChatOpen { session: String },
    /// Open the session resume picker (`/resume`), or resume `<query>` directly.
    OpenResume { query: Option<String> },
    /// Open the editor on a conversation of this project (CON-189).
    ChatEditOpen { session: String, name: String },
    /// Save a copy of `session` without the `deleted` events, named '<name> (edited)' (CON-189).
    ChatEditSave { session: String, name: String, last_seq: u64, deleted: Vec<u64>, cards: usize },
    /// A conversation brought in from a .zip, into this project (CON-171).
    ChatLoad { path: String },
    /// The system's file picker, for a .zip to load (CON-173).
    ChatPick,
    /// The window leaves, its conversations doing as `mode` says; `remember` makes it 'On exit'
    /// (CON-181).
    Leave { mode: String, remember: bool },
    /// Settings > Behaviour saved (CON-181).
    SaveBehaviour { on_exit: Option<String>, on_loss: String },
    /// The active tab's project callbacks, as the daemon has them (CON-183).
    ProjectCallbacks { tab: u64 },
    /// Subscribe the active tab's conversation to a project callback, or take it off (CON-183).
    /// With `approve`, its handler is approved as it is now first, pinned by its SHA-256
    /// (journal#1382).
    SubscribeCallback { tab: u64, name: String, on: bool, approve: bool },
    /// The Memory page saved: the most linked entries a journal answer holds, 0 for no paging (CON-118).
    SaveSearchPage { limit: u64 },
    /// An MCP server turned on or off for this profile (CON-201).
    SaveMcpServer { name: String, on: bool },
    /// Scan all delegate configs and sync discovered stdio MCP servers into `[session.mcp_servers]` (CON-237).
    SyncMcpServers,
    /// Install or reinstall the Multitool Chrome extension & Native Messaging host (journal#2657).
    InstallChromeBridge,
    /// The Profiles tab (CON-125): a new clean profile, one deleted, this window moved onto one, and
    /// Claude Code signed in or out of one, which hands the terminal to `claude auth`.
    ProfileAdd { name: String },
    ProfileDelete { name: String },
    ProfileUse { name: String },
    ProfileClaude { name: String, login: bool },
    /// Codex's own `codex login` or `codex logout` in this profile's Codex folder (journal#913).
    ProfileCodex { name: String, login: bool },
    /// Antigravity's own `agy login` or `agy logout` (ADR 0033).
    ProfileAgy { name: String, login: bool },
    /// Another Claude account for a profile: its own sign-in out, then in again (journal#802).
    ProfileClaudeSwitch { name: String },
    /// The Login button of gpt-subscription, and what follows it.
    Login,
    LoginCancel,
    Logout,
    /// A key typed in the Auth tab, for this provider row.
    SaveKey { provider: String, key: harness_api::Secret },
    /// A provider row's server address, typed in the settings (CON-190 point 12: Ollama's).
    ProviderAddress { provider: String, url: String },
    /// `/init`: create the docs tree and `.harness/`.
    Init { tab: u64 },
    /// `/stepdebug`: step-debug mode on or off.
    StepDebug { tab: u64, on: bool },
    /// Up on an empty composer: a queued message taken back.
    Unqueue { tab: u64, text: String },
    /// `/nick`: name the agent.
    Nick { tab: u64, name: String },
    /// `/research`: Research Pipeline mode on or off (CON-256).
    Research { tab: u64, on: bool },
    /// `/plan`: plan mode on or off.
    Plan { tab: u64, on: bool },
    /// `/protocol <name|file|link>`: a protocol proposed for its card; `/protocol off` (None) stops
    /// the one bound (CON-223).
    Protocol { tab: u64, name: Option<String> },
    /// `/task trust`: approve the project's checks as last shown.
    ApproveChecks { tab: u64 },
    /// The answer to a permission prompt: 0 allow once, 1 always allow, 2 deny.
    Answer { tab: u64, choice: usize },
    Stop { tab: u64 },
    /// Ctrl+W: the tab's session ends at once, a run in it stopped, so what it holds (an Ollama
    /// model) is let go (journal#1690).
    CloseTab { tab: u64 },
    /// Open the project's dashboard in the browser (CON-206).
    OpenDashboard { tab: u64 },
    /// The user's message in a room's tab, to every member (CON-203).
    RoomPost { tab: u64, text: String },
    /// `/room close` in a room's tab.
    RoomClose { tab: u64 },
    /// The Callbacks tab saved: each standard type's implementation, and what is switched off.
    SaveCallbacks { handlers: Vec<(String, String)>, disabled: Vec<String> },
    /// Rebuild and swap the binary (ADR 0015).
    Reload,
    /// Make the daemon read the project's callback files again.
    ReloadCallbacks,
    /// Settings saved: the provider's option name and the model, for new sessions.
    SaveSettings { provider: String, model: String, context: Option<u64>, delegate: (bool, bool), prompt_load: harness_api::PromptLoad, hooks_off: Vec<String> },
    /// Settings > Protocols: toggle a protocol/hook on or off (attaching if unattached, CON-242 amended).
    ProtocolHookToggle { name: String, scope: String, event: String, enabled: bool, attached: bool, protocol: Option<String>, text: String },
    /// Settings > Protocols: create or edit a protocol/hook (CON-242 amended).
    ProtocolHookSave { original_name: Option<String>, original_scope: Option<String>, name: String, event: String, scope: String, matcher: String, text: String },
    /// Settings > Protocols: detach/delete a hook from its scope (CON-242 amended).
    ProtocolHookDelete { name: String, scope: String },
    /// Settings > Policy / `/zerotrust` saved (CON-252).
    SavePolicy { zero_trust_mode: String, zero_trust_on_danger: String, reviewer_provider: String, reviewer_model: String, plan_first: String },
    /// `/qr` or `/ngrok` mobile pairing & public tunnel command (CON-254).
    MobileQr { tab: u64, action: Option<String>, arg: Option<String> },
}

/// A press on a map, until the release: where it started, what it started on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Drag {
    pub item: usize,
    pub sub: Option<usize>,
    pub at: (u16, u16),
    pub pan: (u16, u16),
    pub limit: (u16, u16),
    /// The part pressed (a ref, a node, an arrow): a release without moving unfolds it.
    pub part: Option<MapElement>,
    pub moved: bool,
}

#[derive(Debug, Clone)]
// One overlay at a time, held by value: its size costs nothing that matters here.
#[allow(clippy::large_enum_variant)]
pub enum Overlay {
    Permission(PermissionView),
    Settings(SettingsView),
    /// How to leave: asked on /exit and the Ctrl+C quit (CON-181).
    Leave(LeaveView),
    /// A conversation being edited, from Settings > Chats (CON-189).
    ChatEdit(crate::chat_edit::ChatEditView),
}

/// The ways a window leaves its conversations (CON-181), as the daemon names them, each with what
/// the dialog says of it.
pub const LEAVES: [(&str, &str, &str); 4] = [
    ("stop", "Stop the agent", "every run stops now"),
    ("finish-command", "Let its current command finish", "the tool call under way ends, then the run stops"),
    ("finish-work", "Let it finish its work", "it goes on until it stops by itself, then ends"),
    ("keep", "Keep it running", "it stays in the daemon: Telegram and callbacks reach it"),
];

/// The exit dialog (CON-181).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LeaveView {
    /// The choice in focus, an index into [`LEAVES`].
    pub cursor: usize,
    /// 'Remember my choice and do not ask again'.
    pub remember: bool,
    /// No daemon runs the conversations: only stopping is possible.
    pub local: bool,
}

/// Settings > Behaviour (CON-181): what an exit does, and what an accidental loss does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BehaviourPage {
    /// 0 'On exit', 1 'On an accidental loss'.
    pub cursor: usize,
    /// None: ask every time; else one of [`LEAVES`]' names.
    pub on_exit: Option<String>,
    pub on_loss: String,
    pub status: String,
}

impl Default for BehaviourPage {
    fn default() -> Self {
        BehaviourPage { cursor: 0, on_exit: None, on_loss: "finish-work".to_string(), status: String::new() }
    }
}

/// A tool call waiting for the user's approval (permission-*; IF-5 Policy asked).
#[derive(Debug, Clone)]
pub struct PermissionView {
    pub tool: String,
    /// What the agent wants, in a sentence.
    pub summary: String,
    pub command: String,
    pub workdir: String,
    pub scope: String,
    pub policy: String,
    /// The button in focus: 0 allow once, 1 always allow, 2 deny.
    pub choice: usize,
    /// The tab of the running session that asks; `None` for the debug sample.
    pub tab: Option<u64>,
    /// The call it asks about: what an ask answered elsewhere is withdrawn by (CON-163).
    pub call_id: String,
    /// Just opened: only Deny answers yet. A prompt can open at any moment, started by a callback
    /// or a channel, and keys meant for the composer must not approve it.
    pub locked: bool,
}

/// The settings window (settings-overlay-*): sections on the left, the section's page on the
/// right.
#[derive(Debug, Clone)]
pub struct SettingsView {
    pub sections: Vec<String>,
    pub section: usize,
    pub focus: SettingsPane,
    pub providers: Vec<ProviderOption>,
    /// The provider chosen.
    pub provider: usize,
    /// The row under the cursor in the page: providers first, then the fields.
    pub cursor: usize,
    pub model: String,
    pub timeout_s: u32,
    pub fallback: bool,
    pub callbacks: CallbacksPage,
    pub telegram: TelegramPage,
    pub voice: VoicePage,
    pub memory: MemoryPage,
    pub tools: ToolsPage,
    pub policy: PolicyPage,
    pub journal: JournalPage,
    pub games: GamesPage,
    pub pipelines: PipelinesPage,
    pub team: TeamPage,
    pub behaviour: BehaviourPage,
    pub protocols: ProtocolsPage,
    pub chats: ChatsPage,
    pub profiles: ProfilesPage,
    pub auth: AuthPage,
    /// The model name is being typed.
    pub editing_model: bool,
    /// The model dropdown is open, on this row.
    pub model_menu: Option<usize>,
    /// The provider row and model as last saved, to tell if closing would lose a choice.
    pub saved: (usize, String),
    /// A run is on: the adapter and model cannot be changed until it ends (CON-79).
    pub run_on: bool,
    /// The context window chosen for this provider; none is the model's own.
    pub context: Option<u64>,
    /// The context window dropdown is open, on this row.
    pub context_menu: Option<usize>,
    /// The choice as last saved.
    pub saved_context: Option<u64>,
    /// Claude Code runs in the user's own environment: their hooks, skills, servers and browser.
    pub delegate_own: bool,
    /// Claude Code asks no permissions. Only ever the user's own choice (CON-70).
    pub delegate_skip: bool,
    /// Those two as last saved.
    pub saved_delegate: (bool, bool),
    /// Harness prompt load tier (`strong` / `medium` / `weak`, CON-234).
    pub prompt_load: harness_api::PromptLoad,
    /// The prompt load dropdown is open, on this row.
    pub prompt_load_menu: Option<usize>,
    /// Prompt load as last saved.
    pub saved_prompt_load: harness_api::PromptLoad,
    /// Harness hooks disabled in Settings → Provider (CON-234 amended).
    pub hooks_off: Vec<String>,
    /// Disabled hooks as last saved.
    pub saved_hooks_off: Vec<String>,
}

/// The provider row of a ChatGPT plan.
pub const PLAN_PROVIDER: &str = "gpt-subscription";

/// The provider row of the Claude Code delegate, in a build that has it.
pub const DELEGATE_PROVIDER: &str = "claude-code";
/// Codex CLI as a delegate (journal#913).
pub const CODEX_PROVIDER: &str = "codex";
/// Google Antigravity CLI (`agy`) as a delegate (ADR 0033).
pub const AGY_PROVIDER: &str = "agy";
/// OpenCode CLI (`opencode acp`) as a delegate (CON-236).
pub const OPENCODE_PROVIDER: &str = "opencode";

/// A model on offer: its id, and what it costs and holds, as a line.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModelChoice {
    pub id: String,
    pub detail: String,
    /// Its context window, where the server says.
    pub context: Option<u64>,
}

/// The chosen provider's sign-in, on the Provider page of the settings.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct AuthPage {
    /// What the chosen provider's key comes from: (provider row, where).
    pub keys: Vec<(String, String)>,
    /// `Signed in as ...` or `Not signed in`, for gpt-subscription.
    pub plan_status: String,
    pub signed_in: bool,
    /// This build has the Claude Code delegate (ADR 0020).
    pub delegate: bool,
    /// A browser sign-in is under way.
    pub pending: bool,
    /// The latest outcome, or the address to open.
    pub message: Vec<String>,
    /// The models this plan can use.
    pub models: Vec<ModelChoice>,
    /// What other providers offer: (provider row, models).
    pub provider_models: Vec<(String, Vec<ModelChoice>)>,
    /// A key being typed.
    pub entry: Option<String>,
    /// The context windows chosen so far: (provider id, tokens).
    pub contexts: Vec<(String, u64)>,
    /// Saved harness prompt load tier (CON-234).
    pub prompt_load: harness_api::PromptLoad,
    /// Saved disabled harness hooks (CON-234 amended).
    pub hooks_off: Vec<String>,
    /// How Claude Code's row is set: (own environment, no permissions).
    pub delegate_row: (bool, bool),
    /// The profile this window runs on, whose sign-ins these are (CON-121).
    pub profile: String,
    /// Its Claude Code directory signed in; none when Claude Code could not be asked (CON-123).
    pub claude_signed: Option<bool>,
    /// Where its Claude Code runs when that is not its own, such as default before its sign-in.
    pub claude_note: Option<String>,
    /// The Claude account it is signed in as: `email (plan)` (journal#808).
    pub claude_account: Option<String>,
    /// Its Codex folder signed in; none when Codex is not on this machine (journal#913).
    pub codex_signed: Option<bool>,
    /// Antigravity (`agy`) signed in; none when `agy` is not on this machine (ADR 0033).
    pub agy_signed: Option<bool>,
    /// The Google account `agy` is signed in as: `email (Google OAuth)`.
    pub agy_account: Option<String>,
    /// How `agy`'s row is set: `(own environment, no permission prompts)`.
    pub agy_row: (bool, bool),
    /// Whether `opencode` CLI is installed on PATH (`None` when not probed, `Some(false)` shows disabled row with install hint, CON-236).
    pub opencode_installed: Option<bool>,
    /// How `opencode`'s row is set: `(own environment, no permission prompts)`.
    pub opencode_row: (bool, bool),
    /// The Ollama row's server, as its configuration has it (CON-190 point 12).
    pub ollama_url: String,
    /// An Ollama server address being typed.
    pub address: Option<String>,
    /// Whether own-loop providers (Ollama, Local, Anthropic, OpenAI, ChatGPT) skip permission prompts (CON-190).
    pub own_loop_skip: bool,
}

/// Prints no key.
impl std::fmt::Debug for AuthPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AuthPage").field("plan_status", &self.plan_status).field("pending", &self.pending).field("typing_a_key", &self.entry.is_some()).finish()
    }
}

/// The Callbacks tab of the settings (settings-callbacks-*, ADR 0015).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CallbacksPage {
    pub standard: Vec<StandardRow>,
    pub custom: Vec<CustomRow>,
    pub conditions: Vec<ConditionRow>,
    /// The daemon's state, as the page's last line says it.
    pub daemon: String,
    pub cursor: usize,
    /// The standard row whose implementations are unfolded.
    pub open: Option<usize>,
    /// The project's own callbacks, as they stand for the active tab's conversation (CON-183).
    pub project: Vec<ProjectCallbackRow>,
    /// What the last approve or subscribe said, or why the list could not be read.
    pub project_status: String,
    /// The conversation's callback URL, where its callbacks are POSTed.
    pub project_url: String,
}

impl CallbacksPage {
    pub fn rows(&self) -> usize {
        self.standard.len() + self.custom.len() + self.conditions.len() + self.project.len()
    }

    /// The project callback under the cursor.
    pub fn project_at(&self, cursor: usize) -> Option<&ProjectCallbackRow> {
        cursor.checked_sub(self.standard.len() + self.custom.len() + self.conditions.len()).and_then(|i| self.project.get(i))
    }
}

/// A callback of `.harness/callbacks/<name>/` (CON-183): its handler approved or not, and this
/// conversation subscribed to it or not.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectCallbackRow {
    pub name: String,
    pub description: String,
    pub types: Vec<String>,
    /// `unapproved`, `approved` or `changed` (since it was approved).
    pub standing: String,
    /// `yes`, `no`, or `stale`: subscribed when its folder said otherwise.
    pub subscribed: String,
    /// What keeps it from running: a script, no build, a bad config.toml.
    pub problem: Option<String>,
    /// The handler's path.
    pub handler: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StandardRow {
    pub name: String,
    pub description: String,
    pub implementations: Vec<String>,
    pub chosen: usize,
    pub concept: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CustomRow {
    pub name: String,
    pub implementation: String,
    pub on: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConditionRow {
    pub name: String,
    pub listens_to: String,
    pub rule: String,
    pub policy: String,
    pub on: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsPane {
    #[default]
    Sections,
    Page,
}

#[derive(Debug, Clone)]
pub struct ProviderOption {
    pub name: String,
    pub description: String,
    /// A plugin built into the user's local build rather than shipped with the project.
    pub local_build: bool,
    /// Shown but not selectable, with this reason.
    pub disabled: Option<String>,
}

impl Workspace {
    pub fn one(view: SessionView, title: &str) -> Workspace {
        Workspace { new_tab_runs_on: None, tabs: vec![Tab::new(title, TabIcon::Prompt, TabMark::None, view)], active: 0, toast: None, reconnecting: None, moving: Vec::new(), archiving: Vec::new(), overlay: None, drag: None, press: None, selection: None, journal: Vec::new(), live: false, outbox: Vec::new(), auth: None, callbacks: None, telegram: None, voice: None, memory: None, tools: None, journal_issues: None, games: None, pipelines: None, team: None, behaviour: None, on_exit: None, in_daemon: false, chats: None, skills: None, protocols: None, protocols_page: None, policy: None, profiles: None }
    }

    pub fn view(&self) -> &SessionView {
        &self.tabs[self.active].view
    }

    pub fn view_mut(&mut self) -> &mut SessionView {
        &mut self.tabs[self.active].view
    }
}

#[derive(Debug, Clone)]
pub struct Tab {
    /// Stable while the tab lives, unlike its position.
    pub id: u64,
    pub title: String,
    pub icon: TabIcon,
    pub mark: TabMark,
    pub view: SessionView,
}

impl Tab {
    pub fn new(title: &str, icon: TabIcon, mark: TabMark, view: SessionView) -> Tab {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        Tab { id: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed), title: title.into(), icon, mark, view }
    }
}

/// The glyph before a tab's title (session-tabs-*: `>_` a coding session, `↔` a peer agent,
/// a document session, a locked one waiting for permission).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabIcon {
    Prompt,
    Agent,
    Doc,
    Lock,
}

/// What a background tab wants the user to notice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabMark {
    None,
    /// The session is generating.
    Busy,
    /// Messages arrived since the tab was last shown.
    Unread(u32),
    /// The session waits for the user (a permission prompt).
    Attention,
}

/// The reconnecting toast's state (CON-131): what it says, and the clock its bar pulses by.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reconnecting {
    pub attempt: u64,
    /// Why there is no connection, when it is known: no daemon, or a busy one of another protocol.
    pub reason: String,
    /// Milliseconds now, set by the window on every frame, so the bar moves.
    pub now_ms: u64,
}

/// A conversation being moved or brought in line, as its toast shows it (CON-144).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Moving {
    pub tab: u64,
    /// The tab's name, as its tab shows it.
    pub name: String,
    /// What is being done: "Reading Claude Code's copy".
    pub what: String,
    /// Where it is going, for the refusal of a send: "Codex", or empty.
    pub to: String,
    pub done: u64,
    /// 0 while it is not known: the bar pulses.
    pub total: u64,
    /// The count is bytes (shown as MB), else messages.
    pub bytes: bool,
    /// Milliseconds now, set by the window on every frame, so a bar with no total pulses.
    pub now_ms: u64,
}

#[derive(Debug, Clone)]
pub struct Toast {
    pub kind: InboundKind,
    pub from: String,
    pub text: String,
}

/// The product line shown big on the splash and startup screens.
#[derive(Debug, Clone, Default)]
pub struct Brand {
    pub name: String,
    pub version: String,
    pub slogan: String,
}

#[derive(Debug, Clone, Default)]
pub struct SplashView {
    pub brand: Brand,
    pub heading: String,
    /// The text under the heading.
    pub lines: Vec<String>,
    /// What the harness offers, one bullet each; a tag marks what is still an idea or a
    /// concept, so the screen does not sell a design as a shipped feature (P-8).
    pub points: Vec<SplashPoint>,
    pub button: String,
    pub hint: String,
}

#[derive(Debug, Clone, Default)]
pub struct SplashPoint {
    pub text: String,
    pub tag: Option<String>,
}

impl SplashPoint {
    pub fn new(text: &str, tag: Option<&str>) -> Self {
        SplashPoint { text: text.into(), tag: tag.map(Into::into) }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StartupPanel {
    Sessions,
    #[default]
    Actions,
}

#[derive(Debug, Clone, Default)]
pub struct StartupView {
    pub brand: Brand,
    pub sessions: Vec<RecentSession>,
    pub actions: Vec<QuickAction>,
    pub focus: StartupPanel,
    pub selected_session: usize,
    pub selected_action: usize,
    /// Label/value pairs on the status line, e.g. ("THEME", "dark").
    pub status: StatusLine,
    /// The state on the right of the status line, e.g. "ready".
    pub ready: String,
    pub tips: Vec<Vec<TipPart>>,
    pub tip: usize,
}

#[derive(Debug, Clone)]
pub struct RecentSession {
    pub title: String,
    pub path: String,
    pub branch: String,
    pub age: String,
    pub model: String,
}

/// What a quick action does when chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionKind {
    NewSession,
    Resume,
    Settings,
    Tour,
    Help,
}

#[derive(Debug, Clone)]
pub struct QuickAction {
    pub key: char,
    pub icon: crate::images::Icon,
    pub title: String,
    pub description: String,
    pub kind: ActionKind,
}

/// A piece of a tip: plain text or an inline command chip.
#[derive(Debug, Clone)]
pub struct TipPart {
    pub text: String,
    pub code: bool,
}

/// What the agent is doing during a run, for the line above the status line.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Activity {
    pub state: String,
    pub started_ms: u64,
    pub now_ms: u64,
}

#[derive(Debug, Clone, Default)]
pub struct SessionView {
    pub transcript: Vec<Item>,
    pub status: StatusLine,
    pub composer: Composer,
    /// Items hidden below the bottom of the transcript (0: the newest item is in view).
    pub scroll: usize,
    /// Minutes since midnight for the next message's time stamp (debug feed and fixtures).
    pub clock: u32,
    /// The agent is producing a reply (`generating…` on the last assistant turn).
    pub generating: bool,
    /// The name above the agent's messages; ASSISTANT until it has one.
    pub agent_name: Option<String>,
    /// Research Pipeline mode is on (CON-256).
    pub research_on: bool,
    /// Plan mode is on.
    pub plan_on: bool,
    /// Debug mode is on.
    pub debug_on: bool,
    /// Pipeline mode (CON-226 as amended): beside plan, then beside debug.
    pub pipeline_on: bool,
    /// The title of the protocol the conversation is bound to (CON-223).
    pub protocol: Option<String>,
    /// Its place in an orchestra: `master` or `slave` (CON-100).
    pub orchestra: Option<String>,
    /// What the agent asked and the user has not answered, with the option under the cursor.
    pub question: Option<(harness_api::question::Question, usize)>,
    /// Messages sent during the run that the agent has not seen yet.
    pub queued: Vec<harness_api::PendingMessage>,
    /// What the agent has running in the background.
    pub background: Vec<BackgroundView>,
    /// The clock of the last tick while any is on.
    pub background_now_ms: u64,
    /// What the run is doing now; `None` between runs.
    pub activity: Option<Activity>,
    /// `/task` armed the next message as a task, with these commands.
    pub task: Option<Vec<String>>,
}

/// A task running in the background, as the panel above the composer lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackgroundView {
    pub id: String,
    pub description: String,
    pub started_ms: u64,
}

/// One instance of a flowchart among several: one card, updated in place.
#[derive(Debug, Clone)]
pub struct FlowInstanceView {
    pub map: u32,
    pub instance: String,
    pub event: FlowchartEvent,
    pub expanded: bool,
    /// While an update's pulse runs: when it ends, in the log's clock.
    pub pulse_until_ms: Option<u64>,
    /// How strong the pulse is now, 0 to 8.
    pub pulse: u8,
}

/// The reasoning of one model turn.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ThinkingView {
    pub lines: Vec<String>,
    /// Still being written: framed, with a timer and a cursor.
    pub live: bool,
    pub secs: u64,
    /// Finished and unfolded; a finished one is folded to a line by default.
    pub expanded: bool,
}

/// One entry of the transcript.
#[derive(Debug, Clone)]
pub enum Item {
    /// The card a fresh session opens with.
    Welcome { title: String, tagline: String },
    /// A card of tips: a label and bullet lines.
    Tips { label: String, lines: Vec<String> },
    /// A message of the user or the assistant; an assistant turn carries what it did (tool
    /// calls, journal and mind-map events) drawn inside its card.
    Turn { role: Role, time: String, lines: Vec<String>, attached: Vec<Item> },
    /// One tool call.
    Tool(ToolCall),
    /// A message that reached the session from outside (inbound-messages-*).
    Inbound(Inbound),
    /// A journal entry the agent wrote (journal#136).
    /// One pass of a chart when several run at once: a row, opened by the user (ADR 0012).
    FlowInstance(FlowInstanceView),
    /// The model's reasoning: inside a turn, above its answer (reasoning-*).
    Thinking(ThinkingView),
    Journal(JournalEvent),
    /// A mind map or a flowchart was created (no nodes yet: only the event shows).
    MapCreated(MapCreated),
    /// A mind map changed: the event and the map.
    MindMap(MindMapEvent),
    /// A flowchart changed: the event and the chart.
    Flowchart(FlowchartEvent),
    /// Hooks that ran on a loop event (IF-6): session start, compaction, before a tool, ...
    Hook(HookEvent),
}

#[derive(Debug, Clone)]
pub struct HookEvent {
    /// The loop event the hooks ran on, e.g. `SessionStart`, `PostCompact`, `PreToolUse`.
    pub event: String,
    /// What the event was about, e.g. the tool call a `PreToolUse` hook saw.
    pub subject: Option<String>,
    pub time: String,
    pub runs: Vec<HookRun>,
}

#[derive(Debug, Clone)]
pub struct HookRun {
    pub script: String,
    pub outcome: HookOutcome,
    pub duration: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HookOutcome {
    /// Ran and changed nothing.
    Ok,
    /// Added text to the agent's context (its first lines are shown).
    Context(Vec<String>),
    /// Vetoed the event (a before-event hook), with its reason.
    Blocked(String),
    /// Exited non-zero: the exit code and the stderr tail.
    Failed { code: i32, stderr: Vec<String> },
    /// Killed after the time limit.
    Timeout,
    Running,
}

#[derive(Debug, Clone)]
pub struct Inbound {
    pub kind: InboundKind,
    /// Who sent it: the Telegram user, the peer session's nick, the callback label.
    pub from: String,
    pub time: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InboundKind {
    Telegram,
    /// A dictated message: its length and the transcript in `text`.
    Voice { duration: String },
    /// Agent-to-agent: the sending session, and the a2a route when both sessions are open here.
    Agent { session: String, route: Option<String> },
    /// An HTTP or socket callback: transport and the reply status.
    Callback { transport: String, status: String },
    /// The session's own journal reminder.
    Reminder { id: u32, every: String },
    /// The harness itself telling the user something; only ever a toast.
    System,
    /// A game between agents (ADR 0029): drawn as a callback, in its own colour.
    Game { table: String },
    /// A protocol picked up (CON-223, journal#2097): drawn as a callback, its state as a pill.
    Protocol { state: String },
}

#[derive(Debug, Clone)]
pub struct JournalEvent {
    pub id: u32,
    pub category: String,
    pub tags: Vec<String>,
    pub date: String,
    pub text: String,
}

/// The two map tools (ADR 0011): a mind map maps what is known about a topic, a flowchart
/// shows how something flows from one point to another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MapTool {
    MindMap,
    Flowchart,
}

/// A map was created; it has no nodes yet, so only the event shows.
#[derive(Debug, Clone)]
pub struct MapCreated {
    pub tool: MapTool,
    pub id: u32,
    pub title: String,
    pub shared: bool,
}

/// A mind map changed: the event line and the map itself.
#[derive(Debug, Clone)]
pub struct MindMapEvent {
    pub id: u32,
    /// What changed, e.g. `+node n6 (ref #137)`.
    pub change: String,
    pub date: String,
    pub map: MindMap,
    /// The element whose journal entries are unfolded beside the map.
    pub open: Option<MapElement>,
    /// The one entry of the ticket shown in full; the others are folded to their header.
    pub focus: Option<u32>,
    /// How far the map is dragged: (columns, rows) scrolled into it.
    pub pan: (u16, u16),
}

/// A clickable part of a map: a journal ref of a node, a node, an arrow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MapElement {
    /// One journal entry, by id (a `#137` chip).
    Entry(u32),
    /// A node by index: its linked entries.
    Node(usize),
    /// An arrow by index: its linked entries.
    Arrow(usize),
    /// A reasoning block's header: a click folds or unfolds it.
    Thinking,
    /// A flowchart instance's row: a click opens or closes it.
    Instance,
    /// The map's area itself (pressing there starts a drag); how far it can be panned.
    Area(u16, u16),
}

/// A flowchart changed: the event line and the chart itself.
#[derive(Debug, Clone)]
pub struct FlowchartEvent {
    pub id: u32,
    /// What changed, e.g. `+node n4, +arrow n2->n4 (ref #137)`.
    pub change: String,
    pub date: String,
    pub chart: Flowchart,
    /// The element whose journal entries are unfolded beside the chart.
    pub open: Option<MapElement>,
    /// The one entry of the ticket shown in full; the others are folded to their header.
    pub focus: Option<u32>,
    /// How far the chart is dragged: (columns, rows) scrolled into it.
    pub pan: (u16, u16),
}

/// A tree of what is known about one topic: the first node is the root; branches join a parent
/// to a child, links join any two nodes with a label (e.g. "contradicts").
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MindMap {
    pub nodes: Vec<MindNode>,
    pub branches: Vec<Branch>,
    pub links: Vec<MindLink>,
}

/// A parent -> child branch of a mind map.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Branch {
    pub from: String,
    pub to: String,
    /// Flowcharts this branch points at (how the step from parent to child goes).
    pub flows: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MindNode {
    pub id: String,
    pub text: String,
    pub kind: MindKind,
    pub status: NodeStatus,
    /// Journal entries the node points at.
    pub refs: Vec<u32>,
    /// Flowcharts the node points at (how the thing it names works).
    pub flows: Vec<u32>,
    /// Changed by the event being shown.
    pub changed: bool,
}

/// The node kinds of a mind map.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MindKind {
    Topic,
    Goal,
    Decision,
    Fact,
    Hypothesis,
    Question,
    Task,
    Idea,
    DeadEnd,
    Note,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum NodeStatus {
    #[default]
    Open,
    Done,
    Dropped,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MindLink {
    pub from: String,
    pub to: String,
    pub label: String,
    /// Flowcharts this link points at.
    pub flows: Vec<u32>,
}

/// A directed flow from a start to an end, by the canon: ISO 5807 symbols and logic gates
/// joined by arrows that may carry a condition.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Flowchart {
    pub direction: FlowDirection,
    pub nodes: Vec<FlowNode>,
    pub arrows: Vec<Arrow>,
}

/// Which way the flow runs on screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum FlowDirection {
    /// Top to bottom (the backend's default).
    Down,
    /// Left to right.
    #[default]
    Right,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FlowNode {
    pub id: String,
    pub text: String,
    pub symbol: Symbol,
    pub refs: Vec<u32>,
    /// Changed by the event being shown.
    pub changed: bool,
    /// The node a live run is at now (ADR 0012): outlined in the accent.
    pub active: bool,
}

/// ISO 5807 symbols and logic gates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Symbol {
    Start,
    End,
    Process,
    Decision,
    Io,
    Subprocess,
    Document,
    Data,
    Manual,
    Prep,
    Connector,
    Delay,
    Note,
    Gate(Gate),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Gate {
    And,
    Or,
    Not,
    Nand,
    Nor,
    Xor,
    Xnor,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Arrow {
    pub from: String,
    pub to: String,
    /// A condition, e.g. "yes" or "no".
    pub label: Option<String>,
    /// Journal entries the arrow points at.
    pub refs: Vec<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    User,
    Assistant,
}

#[derive(Debug, Clone)]
pub struct ToolCall {
    pub name: String,
    /// The argument shown after the name; plain text, drawn muted except `args_strong`.
    pub args: String,
    /// Part of the arguments shown in the text colour, before `args` (e.g. `test` of `cargo test`).
    pub args_strong: Option<String>,
    pub state: ToolState,
    /// Outcome label on the right, e.g. `completed`, `3 matches`, `applied`.
    pub outcome: String,
    pub outcome_tone: Tone,
    /// Diff counts shown after the outcome: (+added, -removed).
    pub diffstat: Option<(u32, u32)>,
    pub duration: String,
    pub expanded: bool,
    pub body: ToolBody,
    pub icon: ToolIcon,
    /// Where its spinner is, while it runs: the clock of the last tick.
    pub spin_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolState {
    Running,
    Done,
    Failed,
}

/// How an outcome label is coloured.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Success,
    Neutral,
    Error,
}

#[derive(Debug, Clone, Default)]
pub enum ToolBody {
    #[default]
    None,
    Diff(Diff),
    /// Command output: numbered file lines (`cat`), a stderr tail, or live output. Drawn as a
    /// card (tool-calls-*), folded after `lines` with `+N more lines`.
    Output { label: Option<String>, lines: Vec<String>, numbered: bool, more: usize },
    /// An outgoing message shown as what was sent (telegram_send).
    Bubble(String),
    /// A one-line result under the card header (agent_send, journal_add).
    Note(String),
}

/// The glyph a tool card starts with (tool-calls-*).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ToolIcon {
    #[default]
    None,
    Shell,
    Send,
    Agent,
    Journal,
}

#[derive(Debug, Clone)]
pub struct Diff {
    /// `@@ -18,6 +18,10 @@`
    pub hunk: String,
    /// Context shown after the hunk header, e.g. the enclosing function.
    pub context: String,
    pub lines: Vec<DiffLine>,
}

#[derive(Debug, Clone)]
pub enum DiffLine {
    Removed(String),
    Added(String),
    Context(String),
}

/// The line above the composer.
#[derive(Debug, Clone, Default)]
pub struct StatusLine {
    /// Label/value pairs, e.g. ("ADAPTER", "anthropic-api").
    pub fields: Vec<(String, String)>,
}

/// A speech model on the settings' page.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct VoiceModel {
    pub engine: String,
    pub name: String,
    pub size: String,
    /// Downloaded.
    pub there: bool,
}

/// An input device on the settings' page.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VoiceDevice {
    pub id: String,
    pub name: String,
}

/// How the page's test stands.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum VoiceTest {
    #[default]
    Idle,
    /// The microphone is on: how loud it is now, 0 to 1, and for how long so far.
    Listening { level: f32, seconds: usize },
    /// What was said is being turned into words.
    Hearing,
    Heard(String),
}

/// The settings' Speech to text page.
#[derive(Debug, Clone, Default)]
pub struct VoicePage {
    /// The chosen engine's id, none for off.
    pub engine: Option<String>,
    pub models: Vec<VoiceModel>,
    /// The chosen model's name.
    pub model: String,
    /// The runtime is here, or it comes with the first download: what it comes to, if it does.
    pub runtime_size: Option<String>,
    /// The chosen input device, none for the system's default.
    pub device: Option<VoiceDevice>,
    /// What the system listed when the dropdown last opened.
    pub devices: Vec<VoiceDevice>,
    /// What the system's default is named, when it says.
    pub default_device: Option<String>,
    /// 0 the engine, 1 the model, 2 the input device, 3 the download, 4 the test.
    pub cursor: usize,
    /// The dropdown of the row under the cursor is open, at this choice.
    pub menu: Option<usize>,
    /// A download is running: how far it has got.
    pub downloading: Option<String>,
    pub test: VoiceTest,
    /// How it stands, in words.
    pub status: String,
}

impl VoicePage {
    pub fn models_of_engine(&self) -> Vec<&VoiceModel> {
        self.models.iter().filter(|m| Some(&m.engine) == self.engine.as_ref()).collect()
    }

    pub fn chosen(&self) -> Option<&VoiceModel> {
        self.models_of_engine().into_iter().find(|m| m.name == self.model)
    }

    /// Choosing an engine chooses a model of it: one already here if there is one.
    pub fn choose_engine(&mut self, engine: Option<String>) {
        self.engine = engine;
        if self.chosen().is_none() {
            let of_engine = self.models_of_engine();
            let first = of_engine.iter().find(|m| m.there).or(of_engine.first());
            self.model = first.map_or(String::new(), |m| m.name.clone());
        }
    }
}

/// The settings' Games page (ADR 0029): games between agents on or off, and which.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GamesPage {
    pub enabled: bool,
    pub texas_holdem: bool,
    /// 0 games on or off, 1 Texas hold'em.
    pub cursor: usize,
    pub status: String,
}

/// Settings > Team (CON-225 as amended, journal#2216 p.4): a shared daemon's members, projects and
/// team feed, for an admin or this machine's own window.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TeamPage {
    pub members: Vec<TeamMember>,
    /// remote → the server's checkout.
    pub projects: Vec<(String, String)>,
    /// kind → wake, wait or off.
    pub feed: Vec<(String, String)>,
    /// The row: members first, then the feed's kinds.
    pub cursor: usize,
    pub mode: TeamMode,
    pub typed: String,
    /// A token just made, shown once with its member, gone when the box closes.
    pub token: Option<(String, String)>,
    pub status: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TeamMember {
    pub name: String,
    pub admin: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum TeamMode {
    #[default]
    Browse,
    AddMember { admin: bool },
    Project,
    ConfirmRemove,
}

/// The settings' Pipelines page (CON-216): PASM's run history, the project's pipelines, and the
/// kinds still to come.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PipelinesPage {
    /// Days closed runs are kept.
    pub keep_days: u64,
    /// The number being typed, while editing.
    pub typed: String,
    pub editing: bool,
    /// This project's PASM pipelines, each a line: its name, pool, open runs and queue.
    pub pipelines: Vec<String>,
    pub status: String,
}

/// One conversation on the Chats page.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChatRow {
    pub session: String,
    pub name: String,
    pub adapter: String,
    pub bytes: u64,
    /// How long ago it was last active, as read.
    pub age: String,
}

/// The settings' Chats page (CON-171): this project's conversations, dumped to a .zip and loaded.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChatsPage {
    /// Grouped by adapter, the newest first in each.
    pub rows: Vec<ChatRow>,
    pub cursor: usize,
    /// Loading: the .zip files of the project's folder to choose from, then a path typed.
    pub loading: bool,
    pub archives: Vec<String>,
    pub load_cursor: usize,
    pub typed: String,
    /// What the last dump or load did, or what it is doing.
    pub status: String,
    /// The row whose Dump button shows under it (CON-173).
    pub opened: Option<usize>,
    /// The system's file picker is open for a load.
    pub picking: bool,
}

/// The trackers the Journal page offers, and whether each is built (ADR 0028, CON-143).
pub const TRACKERS: [(&str, bool); 5] = [("github", true), ("clickup", true), ("asana", true), ("jira", true), ("gitlab", false)];

/// One storage backend offered in Settings > Journal (CON-231): built-in `sqlite` or a compiled
/// Rust adapter in `~/.harness/journal-adapters/<name>/`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct JournalAdapterRow {
    pub name: String,
    pub template: String,
    pub description: String,
    /// `"built-in"`, `"approved"`, `"unapproved"`, or `"changed"`.
    pub standing: String,
    pub problem: String,
    pub default_url: String,
    pub default_database: String,
    pub default_user: String,
    pub has_password: bool,
}

/// The settings' Journal page: the window's project's todos as issues in its tracker (ADR 0028)
/// and its pluggable journal/map storage backend & migration (CON-231).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct JournalPage {
    /// The project, as the window has it.
    pub project: String,
    /// Index into TRACKERS.
    pub tracker: usize,
    /// The gh configuration folder; empty for the project's own.
    pub gh_dir: String,
    /// The gh folder that will be used, shown when gh_dir is empty.
    pub gh_dir_used: String,
    /// As whom gh is signed in, or why not.
    pub account: String,
    /// owner/repo (GitHub), list_id (ClickUp), project_gid (Asana), or project_key (Jira).
    pub place: String,
    /// Jira Cloud site URL (e.g. https://acme.atlassian.net).
    pub site_url: String,
    /// Jira Cloud account email.
    pub email: String,
    /// Masked API token typed in TUI (saved 0600 in `<data_dir>/journal-trackers/<project>/token`).
    pub token: String,
    /// True when a token is already stored (file or env) for token-based trackers.
    pub has_token: bool,
    /// Where the token comes from (`"file"` or `"env:VAR"`), never the secret itself.
    pub token_source: String,
    /// "PUBLIC WRITE", "PRIVATE ADMIN" and the like, or empty when unknown.
    pub visibility: String,
    pub enabled: bool,
    pub public_ok: bool,
    /// Why nothing is sent, or empty when it is.
    pub why: String,
    pub queued: usize,
    pub issues: usize,
    /// Available storage adapters (`sqlite` at 0, followed by installed compiled adapters).
    pub adapters: Vec<JournalAdapterRow>,
    /// Selected index into `adapters`.
    pub adapter_index: usize,
    /// Currently active storage backend name (`sqlite`, `postgres`, `neo4j`, ...).
    pub active_adapter: String,
    /// Non-empty when `MULTITOOL_JOURNAL_ADAPTER` overrides `.harness/journal.toml` at runtime.
    pub env_override: String,
    pub adapter_url: String,
    pub adapter_database: String,
    pub adapter_user: String,
    /// Masked password typed in TUI; saved 0600 in `<data_dir>/daemon/journal_secrets.json`, never in `.harness/journal.toml`.
    pub adapter_password: String,
    /// True when a secret is already stored in `journal_secrets.json` (or env) for the selected adapter.
    pub adapter_has_password: bool,
    pub adapters_dir: String,
    /// Internal: when true, an async refresh preserves unsaved adapter draft edits in the open Settings form.
    pub preserve_draft: bool,
    /// 0 tracker, 1 gh folder, 2 send todos, 3 storage adapter, 4 url, 5 database, 6 user, 7 password, 8 migrate & switch.
    pub cursor: usize,
    pub editing: bool,
    pub typed: String,
    /// A public repository's sending waits for `y`.
    pub confirming: bool,
    pub status: String,
}

impl JournalPage {
    pub fn selected_adapter_row(&self) -> JournalAdapterRow {
        self.adapters.get(self.adapter_index).cloned().unwrap_or_else(|| JournalAdapterRow {
            name: "sqlite".into(),
            template: "built-in".into(),
            description: "built-in zero-setup SQLite store".into(),
            standing: "built-in".into(),
            ..Default::default()
        })
    }

    pub fn selected_adapter_name(&self) -> String {
        self.selected_adapter_row().name
    }
}

/// A row of Settings > Tools: an MCP server found for the own loop (CON-201).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct McpServerRow {
    pub name: String,
    /// Where it was found: `claude: user`, `plugin chrome-devtools-mcp`, `codex`, `harness`…
    pub source: String,
    pub on: bool,
    /// How many tools it listed when it last ran; None before it has.
    pub tools: Option<usize>,
}

/// Chrome extension bridge installation & live daemon status shown in Settings > Tools (journal#2657).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChromeBridgeView {
    pub installed: bool,
    pub connected: bool,
    pub extension_version: String,
    pub tabs_count: Option<u64>,
    pub ext_dir: String,
}

/// Settings > Tools: the Chrome bridge status/installer and the MCP servers the own loop finds (CON-201, CON-233, CON-237).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ToolsPage {
    pub chrome: ChromeBridgeView,
    pub servers: Vec<McpServerRow>,
    pub cursor: usize,
    pub status: String,
}

/// The settings' Memory page: the most nodes a map may hold (CON-114), the page of linked entries (CON-118).
#[derive(Clone, Default, PartialEq, Eq)]
pub struct MemoryPage {
    /// As saved in the config file; 200 when none is set.
    pub map_max_nodes: u64,
    /// As saved in the config file; 100 when none is set.
    pub search_max_linked: u64,
    /// The row under the cursor: 0 the map limit, 1 the page of linked entries.
    pub cursor: usize,
    pub editing: bool,
    /// What is typed while editing; the saved value is shown otherwise.
    pub typed: String,
    pub status: String,
}

impl std::fmt::Debug for MemoryPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MemoryPage").field("map_max_nodes", &self.map_max_nodes).field("search_max_linked", &self.search_max_linked).field("editing", &self.editing).finish()
    }
}

/// A line of the Profiles tab.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProfileRow {
    pub name: String,
    pub provider: String,
    pub model: String,
    /// Claude Code signed in: none when it could not be asked.
    pub claude: Option<bool>,
    pub chatgpt: bool,
    /// This window runs on it.
    pub current: bool,
    /// Its folder, shown by Edit.
    pub folder: String,
    /// Its provider row's kind, which says what it signs in to: `claude-code`, a ChatGPT plan, a key.
    pub kind: String,
    /// The Claude account it is signed in as: `email (plan)` (journal#808).
    pub claude_account: Option<String>,
    /// Antigravity (`agy`) signed in: none when `agy` is not installed.
    pub agy: Option<bool>,
    /// The Google account `agy` is signed in as: `email (Google OAuth)`.
    pub agy_account: Option<String>,
}

/// What the Profiles tab is doing besides showing the list.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum ProfilesMode {
    #[default]
    List,
    /// Add: the new name being typed.
    Naming(String),
    /// Delete asked; Enter or y confirms.
    Deleting,
}

/// The settings' Profiles tab (CON-125): the profiles as one list, the buttons beside it.
#[derive(Debug, Clone, Default)]
pub struct ProfilesPage {
    pub rows: Vec<ProfileRow>,
    pub cursor: usize,
    pub mode: ProfilesMode,
    /// Edit asked for the Provider page, where the profile's sign-ins are (journal#794).
    pub open_provider: bool,
    /// The keyboard is on the buttons beside the list: 0 Add, 1 Edit, 2 Delete, 3 Use (journal#802).
    pub button: Option<usize>,
    pub status: String,
}

/// Lifecycle events available for behavioral protocol hooks (CON-242 amended).
pub const PROTOCOL_HOOK_EVENTS: [&str; 14] = [
    "on-start",
    "on-compact",
    "pre-message",
    "post-message",
    "pre-tool-call",
    "post-tool-call",
    "pre-cron",
    "post-cron",
    "pre-monitor",
    "post-monitor",
    "pre-callback",
    "post-callback",
    "pre-a2a-message",
    "post-a2a-message",
];

/// Scopes available for behavioral protocol hooks (CON-242 amended).
pub const PROTOCOL_HOOK_SCOPES: [&str; 3] = ["session", "project", "global"];

/// One row of the Settings → Protocols boolean list (CON-242 amended).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProtocolRow {
    pub name: String,
    pub event: String,
    pub scope: String,
    pub enabled: bool,
    pub protocol: Option<String>,
    pub text: String,
    pub matcher: String,
    /// True if persisted as a hook; false if an unattached library protocol (toggling attaches it).
    pub attached: bool,
}

/// Inline Add/Edit draft on the Settings → Protocols tab (CON-242 amended).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProtocolDraft {
    pub original_name: Option<String>,
    pub original_scope: Option<String>,
    pub name: String,
    /// Index into `PROTOCOL_HOOK_EVENTS`.
    pub event: usize,
    /// Index into `PROTOCOL_HOOK_SCOPES`.
    pub scope: usize,
    pub matcher: String,
    pub text: String,
    /// Focused form field: 0 name, 1 event, 2 scope, 3 matcher, 4 text.
    pub field: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ProtocolsMode {
    #[default]
    List,
    Editing(ProtocolDraft),
    Deleting,
}

/// The settings' Protocols tab (CON-242 amended): Profiles-style boolean list + Add/Edit/Delete/Toggle.
#[derive(Debug, Clone, Default)]
pub struct ProtocolsPage {
    pub rows: Vec<ProtocolRow>,
    pub cursor: usize,
    pub mode: ProtocolsMode,
    /// Focused button beside the list: 0 Add, 1 Edit, 2 Delete, 3 Toggle.
    pub button: Option<usize>,
    pub status: String,
}

/// The settings' Policy tab (CON-252): boolean Zero Trust toggle, approver (`human` / `reviewer`),
/// danger handling (`escalate` / `deny`), reviewer provider/model, and `plan_first`.
#[derive(Debug, Clone)]
pub struct PolicyPage {
    pub zero_trust_enabled: bool,
    /// `"human"` or `"reviewer"` (used when `zero_trust_enabled == true`).
    pub approver: String,
    /// `"escalate"` or `"deny"` (used when `approver == "reviewer"`).
    pub on_danger: String,
    pub reviewer_provider: String,
    pub reviewer_model: String,
    /// `"remind"` | `"enforce"` | `"off"`.
    pub plan_first: String,
    pub cursor: usize,
    pub editing: bool,
    pub status: String,
}

impl Default for PolicyPage {
    fn default() -> Self {
        PolicyPage {
            zero_trust_enabled: false,
            approver: "reviewer".into(),
            on_danger: "escalate".into(),
            reviewer_provider: String::new(),
            reviewer_model: String::new(),
            plan_first: "remind".into(),
            cursor: 0,
            editing: false,
            status: String::new(),
        }
    }
}

impl PolicyPage {
    pub fn zero_trust_mode(&self) -> &'static str {
        if !self.zero_trust_enabled {
            "off"
        } else if self.approver == "human" {
            "human"
        } else {
            "reviewer"
        }
    }
}

/// The settings' Telegram page. A saved token is never here, only whether there is one.
#[derive(Clone, Default)]
pub struct TelegramPage {
    pub token_saved: bool,
    /// What has been typed for a new token, drawn only as dots.
    pub token: String,
    pub users: String,
    /// 0 the token, 1 the users.
    pub cursor: usize,
    pub editing: bool,
    /// How the channel stands, in words.
    pub status: String,
}

impl std::fmt::Debug for TelegramPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TelegramPage").field("token_saved", &self.token_saved).field("token", &"<hidden>").field("users", &self.users).finish()
    }
}

#[derive(Debug, Clone, Default)]
pub struct Composer {
    pub text: String,
    pub placeholder: String,
    pub focused: bool,
    pub hints: Vec<KeyHint>,
    /// How many characters the cursor stands before the end: what is typed goes there, and text
    /// set from outside leaves it at the end.
    pub back: usize,
    /// The width of its last drawing, for moving up and down its rows.
    pub drawn_width: std::cell::Cell<u16>,
    /// Where Up and Down stand in the messages sent before (CON-199).
    pub walk: Option<Walk>,
}

/// A walk through the sent messages: which one is shown, what was typed before, and the text as
/// shown, so an edit is seen as the end of the walk.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Walk {
    pub index: usize,
    pub draft: String,
    pub shown: String,
}

#[derive(Debug, Clone)]
pub struct KeyHint {
    pub key: String,
    pub label: String,
}

impl KeyHint {
    pub fn new(key: &str, label: &str) -> KeyHint {
        KeyHint { key: key.into(), label: label.into() }
    }
}

impl Composer {
    fn at(&mut self) -> usize {
        let len = self.text.chars().count();
        self.back = self.back.min(len);
        len - self.back
    }

    fn byte(&self, char_index: usize) -> usize {
        self.text.char_indices().nth(char_index).map_or(self.text.len(), |(byte, _)| byte)
    }

    /// Where the cursor stands, as a character index.
    pub fn cursor(&self) -> usize {
        let len = self.text.chars().count();
        len - self.back.min(len)
    }

    pub fn insert(&mut self, text: &str) {
        let at = self.at();
        let byte = self.byte(at);
        self.text.insert_str(byte, text);
    }

    pub fn backspace(&mut self) {
        let at = self.at();
        if at > 0 {
            let byte = self.byte(at - 1);
            self.text.remove(byte);
        }
    }

    pub fn delete(&mut self) {
        let at = self.at();
        if self.back > 0 {
            let byte = self.byte(at);
            self.text.remove(byte);
            self.back -= 1;
        }
    }

    pub fn left(&mut self) {
        let at = self.at();
        if at > 0 {
            self.back += 1;
        }
    }

    pub fn right(&mut self) {
        self.at();
        self.back = self.back.saturating_sub(1);
    }

    fn move_to(&mut self, index: usize) {
        self.back = self.text.chars().count().saturating_sub(index);
    }

    /// The start of the row the cursor is on, or its end: rows as they are drawn.
    pub fn home(&mut self) {
        let at = self.at();
        let rows = crate::widgets::text_rows(&self.text, self.drawn_width.get());
        let row = crate::widgets::row_of(&rows, at);
        self.move_to(rows[row].0);
    }

    pub fn end(&mut self) {
        let at = self.at();
        let rows = crate::widgets::text_rows(&self.text, self.drawn_width.get());
        let row = crate::widgets::row_of(&rows, at);
        self.move_to(rows[row].0 + rows[row].1);
    }

    /// The message sent before the one shown, or the newest when none is shown (CON-199): what was
    /// typed is kept as the draft, the cursor goes to the start, and the oldest stays. False when
    /// nothing was sent.
    pub fn history_back(&mut self, sent: &[String]) -> bool {
        if sent.is_empty() {
            return false;
        }
        let (index, draft) = match &self.walk {
            Some(w) if w.shown == self.text => (w.index, w.draft.clone()),
            _ => (sent.len(), self.text.clone()),
        };
        let index = index.saturating_sub(1).min(sent.len() - 1);
        self.text = sent[index].clone();
        self.move_to(0);
        self.walk = Some(Walk { index, draft, shown: self.text.clone() });
        true
    }

    /// The message sent after the one shown, and past the newest the draft back, the cursor at the
    /// end (CON-199). False when no walk is on.
    pub fn history_forward(&mut self, sent: &[String]) -> bool {
        let Some(w) = self.walk.take().filter(|w| w.shown == self.text) else { return false };
        if w.index + 1 < sent.len() {
            self.text = sent[w.index + 1].clone();
            self.walk = Some(Walk { index: w.index + 1, draft: w.draft, shown: self.text.clone() });
        } else {
            self.text = w.draft;
        }
        self.back = 0;
        true
    }

    /// One row up or down, keeping the column. False if there is no row that way.
    pub fn vertical(&mut self, up: bool) -> bool {
        let at = self.at();
        let rows = crate::widgets::text_rows(&self.text, self.drawn_width.get());
        let row = crate::widgets::row_of(&rows, at);
        let target = if up { row.checked_sub(1) } else { Some(row + 1).filter(|r| *r < rows.len()) };
        let Some(target) = target else { return false };
        let column = at - rows[row].0;
        self.move_to(rows[target].0 + column.min(rows[target].1));
        true
    }
}

#[cfg(test)]
mod title_tests {
    use super::*;

    /// CON-170: the terminal's title follows the active tab's agent.
    #[test]
    fn the_title_is_the_active_agent_and_the_folder() {
        let mut state = crate::fixtures::startup();
        assert_eq!(terminal_title(&state, "fbscout", 0), "multitool · fbscout", "the start page");
        state = crate::fixtures::main_session();
        let Mode::Session(w) = &mut state.mode else { panic!("a session") };
        w.tabs.iter_mut().for_each(|t| (t.view.generating, t.view.background) = (false, Vec::new()));
        w.tabs[w.active].view.agent_name = None;
        let plain = w.tabs[w.active].title.clone();
        assert_eq!(terminal_title(&state, "fbscout", 0), format!("{plain} · fbscout"), "no nick: the tab's title");
        let Mode::Session(w) = &mut state.mode else { unreachable!() };
        w.tabs[w.active].view.agent_name = Some("multitool-arch".into());
        assert_eq!(terminal_title(&state, "fbscout", 0), "multitool-arch · fbscout");
        assert_eq!(terminal_title(&state, "", 0), "multitool-arch");
    }

    /// CON-174: a busy window's title has a moon before it, a phase every 150 ms; idle, none.
    #[test]
    fn a_busy_window_has_a_moon_in_its_title() {
        let mut state = crate::fixtures::main_session();
        let Mode::Session(w) = &mut state.mode else { panic!("a session") };
        w.tabs.iter_mut().for_each(|t| (t.view.generating, t.view.background) = (false, Vec::new()));
        w.tabs[w.active].view.agent_name = Some("arch".into());
        assert_eq!(terminal_title(&state, "p", 300), "arch · p", "idle: no moon");
        let Mode::Session(w) = &mut state.mode else { unreachable!() };
        w.tabs[w.active].view.generating = true;
        assert_eq!(terminal_title(&state, "p", 0), "🌑 arch · p");
        assert_eq!(terminal_title(&state, "p", 149), "🌑 arch · p");
        assert_eq!(terminal_title(&state, "p", 150), "🌒 arch · p");
        assert_eq!(terminal_title(&state, "p", 1050), "🌘 arch · p");
        assert_eq!(terminal_title(&state, "p", 1200), "🌑 arch · p", "round again");
        // A background task is busy too, and so is a tab behind the active one.
        let Mode::Session(w) = &mut state.mode else { unreachable!() };
        w.tabs[w.active].view.generating = false;
        w.tabs[w.active].view.background = vec![BackgroundView { id: "b1".into(), description: "cargo build".into(), started_ms: 0 }];
        assert_eq!(terminal_title(&state, "p", 450), "🌔 arch · p");
        let Mode::Session(w) = &mut state.mode else { unreachable!() };
        w.tabs[w.active].view.background.clear();
        let behind = w.tabs.clone().into_iter().next().unwrap();
        w.tabs.push(behind);
        let last = w.tabs.len() - 1;
        w.tabs[last].view.generating = true;
        assert!(w.active != last);
        assert_eq!(terminal_title(&state, "p", 600), "🌕 arch · p", "a busy tab behind the active one");
    }
}
