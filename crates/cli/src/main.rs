//! `multitool`: the harness binary. The terminal UI runs real sessions (harness-session); the
//! debug commands `screen` and `trace` show a named UI state or a loop scenario on their own.

use std::path::PathBuf;

use anyhow::{Context, Result, anyhow, bail};
use clap::{Parser, Subcommand};
use frontend_tui::{Theme, fixtures};
use tui_snapshot::{Raster, side_by_side};

mod bridge;
mod callback_cmd;
mod chrome;
mod clipboard;
mod config;
mod file_picker;
mod journal_adapter_cmd;
mod plugins;
mod reload;
mod telegram_server;

/// Release builds pass `MULTITOOL_VERSION` (e.g. `0.1.1`) from `scripts/next-version.sh` (CON-193 amended).
const CLI_VERSION: &str = match option_env!("MULTITOOL_VERSION") {
    Some(v) if !v.is_empty() => v,
    _ => env!("CARGO_PKG_VERSION"),
};

#[derive(Parser)]
#[command(name = "multitool", version = CLI_VERSION, about = "harness-multitool")]
struct Cli {
    /// The profile this run works on, for this run only, as autostart wants it (CON-127). Without it,
    /// the one last chosen with Use in the settings, else `default`.
    #[arg(long, global = true)]
    profile: Option<String>,
    /// Work in this folder, as if started there: a terminal opened from Telegram names it (CON-167).
    #[arg(long, global = true)]
    dir: Option<PathBuf>,
    /// Open this conversation in a tab at once, with no start page (CON-167).
    #[arg(long, conflicts_with = "new")]
    resume: Option<String>,
    /// Open a new session tab at once, with no start page (CON-167).
    #[arg(long)]
    new: bool,
    /// Open a new session tab and propose this protocol at once: a name, a PROTOCOL.md path, or its link (CON-223).
    #[arg(long, conflicts_with = "resume")]
    protocol: Option<String>,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(clap::Subcommand)]
enum DaemonAction {
    /// Starts (or restarts) the daemon, optionally configuring Master Hub or Slave Peer failover
    /// mode (CON-241): e.g. `multitool daemon start --master` or `--slave 192.168.0.102`.
    Start {
        /// Run this daemon as the Master Hub (listens on `--listen`, default `0.0.0.0:40726`, and
        /// gracefully steps down any currently active Master).
        #[arg(long, conflicts_with = "slave")]
        master: bool,
        /// Connect this daemon as a Slave Peer to `<ip[:port]>` (default port `40726`), with
        /// automatic failover promotion if the Master becomes unreachable.
        #[arg(long, value_name = "IP[:PORT]")]
        slave: Option<String>,
        /// Hub listen address used as Master or upon failover promotion (default `0.0.0.0:40726`).
        #[arg(long)]
        listen: Option<String>,
        /// Explicit LAN IP or `ws://...` URL advertised to peers (auto-detected if omitted).
        #[arg(long)]
        advertise: Option<String>,
        /// Node label for this machine in Telegram and agent mesh menus.
        #[arg(long)]
        node: Option<String>,
    },
    /// Shows the running daemon's live status, Master/Slave failover role, and peer order (CON-241).
    Status {
        /// Output raw JSON stats.
        #[arg(long)]
        json: bool,
    },
    /// Stops the running daemon, its runs included, and starts this build's in its place, on the
    /// same port when it is free; open windows reopen their conversations in it (CON-128).
    Restart,
    /// Stops the running daemon, its runs included, and starts none (CON-128).
    Stop {
        /// Only if the running daemon is this process: the service's ExecStop names its own, so
        /// that stopping the service never stops a daemon it does not run (journal#1193).
        #[arg(long)]
        pid: Option<u32>,
    },
    /// Stops the agents' scopes that a multitool now gone left running (CON-182): run at every
    /// daemon's start and as the service's ExecStopPost.
    Reap,
}

#[derive(clap::Subcommand)]
enum DebugAction {
    /// Print the OpenAPI contract of a debug router.
    Contract,
    /// Test a running router against the contract; the token comes from MULTITOOL_DEBUG_TOKEN.
    Check {
        url: String,
        /// Also send approve with the token, which moves a waiting pipeline on.
        #[arg(long)]
        approve: bool,
    },
    /// Draw the open window as it is now into a PNG, and print where. For debugging any screen.
    Screenshot {
        /// The file to write; a temporary one by default.
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Write a conversation of this directory from one provider's form into another's, as the
    /// daemon does when it is moved (CON-134), and print the new id. The original is only read.
    Convert {
        /// `claude-code`, `codex` or `agy`
        from: String,
        /// `claude-code`, `codex` or `agy`
        to: String,
        id: String,
    },
    /// The saved runs of the project in this directory, newest first.
    Runs {
        #[arg(long, default_value_t = 5)]
        limit: usize,
    },
}

#[derive(clap::Subcommand)]
enum DocsAction {
    /// Ids present, statuses matching, indexes complete; the prose is not judged.
    Check,
}

#[derive(Subcommand)]
enum ProfileAction {
    /// Each profile, its adapter and model, and whether its Claude Code and ChatGPT are signed in.
    List,
    /// A new profile, entirely clean: built-in defaults, no key, no sign-in.
    Add { name: String },
}

#[derive(Subcommand)]
enum CallbackAction {
    /// Make .harness/callbacks/<name>/ here: a Rust project on the harness-callback crate, with
    /// its config.toml (journal#1373).
    New {
        name: String,
        /// The callback types it serves, comma-separated; its name by default.
        #[arg(long, value_delimiter = ',')]
        types: Vec<String>,
    },
    /// Build its handler (cargo build --release in its folder). A new build is approved again in
    /// Settings > Callbacks before it runs.
    Build { name: String },
    /// This project's callbacks, their types and what keeps one from running.
    List,
}

/// What .harness/graph/README.md says, made when a project turns the graph on.
const GRAPH_README: &str = "# The project's knowledge graph\n\nThis folder holds the project's journal, mind maps, flowcharts and commits as `multitool graph export` writes them before a push of main (CON-217 of harness-multitool): a public snapshot, with emails, addresses, home paths, token-like strings and this machine's private words (its user and host, the other projects, the Telegram bot, `~/.harness/public-deny`) replaced by marks such as ‹project›. The export is refused when one is left.\n\nOne item a line, sorted, so git keeps each version as a small change. The site of harness-multitool shows its own from here.\n";

/// The repository's top folder of a path, if it is in one.
fn git_toplevel(dir: &std::path::Path) -> Option<std::path::PathBuf> {
    let mut c = std::process::Command::new("git");
    harness_platform_native::no_window(&mut c);
    let out = c.arg("-C").arg(dir).args(["rev-parse", "--show-toplevel"]).output().ok()?;
    out.status.success().then(|| std::path::PathBuf::from(String::from_utf8_lossy(&out.stdout).trim()))
}

/// A snapshot as the repository keeps it: valid JSON, its items one a line, sorted by kind and then
/// by when and which, so a new export changes only the lines that changed.
fn graph_lines(snapshot: &serde_json::Value) -> String {
    let mut items: Vec<serde_json::Value> = snapshot["items"].as_array().cloned().unwrap_or_default();
    let rank = |t: &str| match t { "commit" => 0, "entry" => 1, "map" => 2, "flowchart" => 3, _ => 4 };
    let key = |i: &serde_json::Value| -> (u8, i64, String) {
        let t = i["t"].as_str().unwrap_or("");
        // A flowchart's item keeps its map under "map", beside its drawing.
        let body = if i[t].is_object() { &i[t] } else { &i["map"] };
        let at = body["at"].as_i64().or_else(|| body["id"].as_i64()).unwrap_or(0);
        let id = body["hash"].as_str().map(str::to_string).unwrap_or_else(|| body["id"].to_string());
        (rank(t), at, id)
    };
    items.sort_by_key(|i| key(i));
    let mut head = snapshot.clone();
    if let Some(obj) = head.as_object_mut() {
        obj.remove("items");
    }
    let head = head.to_string();
    let mut out = String::with_capacity(snapshot.to_string().len() + items.len() * 2);
    out.push_str(&head[..head.len() - 1]);
    out.push_str(",\"items\":[\n");
    for (n, item) in items.iter().enumerate() {
        out.push_str(&item.to_string());
        out.push_str(if n + 1 < items.len() { ",\n" } else { "\n" });
    }
    out.push_str("]}\n");
    out
}

/// A project's snapshot (CON-217): whole, or fit to publish, with every private word of this
/// machine masked (journal#1953) and refused when one is still in it.
fn public_or_whole_snapshot(data: &std::path::Path, root: &str, public: bool) -> Result<serde_json::Value> {
    use harness_daemon::project_dash::{Private, snapshot};
    if !public {
        return Ok(snapshot(data, root, None));
    }
    let tg = config::load().map(|c| c.telegram).unwrap_or_default();
    let token = std::env::var("MULTITOOL_TELEGRAM_TOKEN").ok().filter(|t| !t.is_empty()).or(tg.token.clone());
    let mut people = tg.allowed_users.clone();
    people.extend(tg.chat);
    let private = Private::of_machine(data, root, config::root().ok().as_deref(), token, people);
    let out = snapshot(data, root, Some(&private));
    let left = private.found(&out.to_string());
    if !left.is_empty() {
        let kinds: Vec<String> = left.iter().map(|(_, mark, n)| format!("{mark} ×{n}")).collect();
        return Err(anyhow!("the public snapshot still holds private words ({}): not written", kinds.join(", ")));
    }
    Ok(out)
}

#[derive(Subcommand)]
enum MembersAction {
    /// Add a member and print their token once: only its hash is kept. The daemon opens its port
    /// for remote windows at its next start (multitool daemon restart).
    Add {
        name: String,
        /// May restart the daemon and change its global settings.
        #[arg(long)]
        admin: bool,
    },
    /// The members, and who is an admin.
    List,
    /// Remove a member: their token is refused at their next connection.
    Remove { name: String },
}

#[derive(Subcommand)]
enum TeamAction {
    /// Serve a project to the members: its remote (any form: git@host:org/repo.git, https://...)
    /// and the server's checkout of it. Each member gets a worktree of it on first use.
    Project { remote: String },
    /// The projects served.
    List,
    /// How a kind of the team feed reaches colleagues' agents: plan_approved, spec or done; wake
    /// (starts a turn), wait (told with their next message) or off.
    Feed { kind: String, how: String },
}

#[derive(Subcommand)]
enum RemoteAction {
    /// Keep the member token for a shared daemon's address in ~/.harness/remotes.toml (0600). The
    /// token is read from standard input, so it is not left in the shell's history.
    Login { url: String },
    /// Forget the token for that address.
    Logout { url: String },
}

#[derive(Subcommand)]
enum BridgeAction {
    /// Serve `harness-desktop-bridge` over local HTTP (`/health`, `POST /rpc`) for Android/mobile frontends.
    Serve {
        /// Address to bind (default `127.0.0.1:40730`).
        #[arg(long, default_value = bridge::DEFAULT_BRIDGE_BIND)]
        bind: String,
        /// Default project workspace directory (default: current directory).
        #[arg(long)]
        project: Option<PathBuf>,
    },
    /// Invoke a single `harness-desktop-bridge` operation and print JSON to stdout.
    Call {
        /// Operation name (e.g. `authorized_models`, `settings_snapshot`, `journal_browse`).
        op: String,
        /// Optional JSON object payload for the operation.
        #[arg(long)]
        json: Option<String>,
        /// Project workspace directory (default: current directory).
        #[arg(long)]
        project: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
enum SearchAction {
    /// Measures the journal's search on a fixed set of queries over a graph export (CON-227,
    /// journal#2343): recall@10, MRR@10 and reach, per kind of query and in all.
    Bench {
        /// The queries: [{q, kind, query, expected: [ids]}].
        queries: std::path::PathBuf,
        /// The agents' `also` wordings, {q: [strings]}, for --mode expansion.
        #[arg(long)]
        also: Option<std::path::PathBuf>,
        /// The graph export to search in.
        #[arg(long, default_value = ".harness/graph/graph.json")]
        graph: std::path::PathBuf,
        /// lexical (the query alone) or expansion (the query and its `also`).
        #[arg(long, default_value = "lexical")]
        mode: String,
        /// Where to write the results as JSON.
        #[arg(long)]
        out: Option<std::path::PathBuf>,
        /// In expansion: how much the query counts against each `also` wording.
        #[arg(long, default_value_t = harness_memory_journal::journal::QUERY_WEIGHT)]
        query_weight: f64,
        /// Reach counts the hits' derived mentions too (CON-227 S2), as journal_search shows them.
        #[arg(long)]
        mentions: bool,
    },
}

#[derive(Subcommand)]
enum OllamaAction {
    /// Inspect or apply optimal local Ollama environment parameters (OLLAMA_FLASH_ATTENTION=1,
    /// OLLAMA_KV_CACHE_TYPE=q8_0, OLLAMA_NUM_PARALLEL=1, OLLAMA_MAX_LOADED_MODELS=2, OLLAMA_KEEP_ALIVE=-1).
    Tune {
        /// Only inspect current tuning status without modifying or restarting Ollama.
        #[arg(long)]
        status: bool,
        /// Override KV cache quantization type (q8_0, q4_0, or f16).
        #[arg(long = "kv-cache")]
        kv_cache: Option<String>,
    },
}

#[derive(Subcommand)]
enum GraphAction {
    /// Write .harness/graph/graph.json, one item a line, before a push of main. Only in a project
    /// that turned it on (the folder .harness/graph is there); refused when a private word is left.
    Export {
        /// Turn it on for this project first: make .harness/graph with its README.
        #[arg(long)]
        enable: bool,
    },
}

#[derive(Subcommand)]
enum DashboardAction {
    /// The project's state as its dashboard draws it, as JSON on standard output: commits, entries,
    /// mind maps and flowcharts, never the agents' conversations. Read from the journal and git, with
    /// no daemon (CON-217).
    Snapshot {
        /// Fit to publish: emails, IP addresses other than loopback, home paths and token-like
        /// strings replaced by marks, and the folder left out; this machine's private words too
        /// (its user and host, the other projects, the bot, ~/.harness/public-deny), and refused
        /// when one is still in it.
        #[arg(long)]
        public: bool,
    },
}

#[derive(Subcommand)]
enum TelegramAction {
    /// A local Bot API server: Telegram's own, built from source, run by the daemon (CON-207).
    Server {
        #[command(subcommand)]
        action: TelegramServerAction,
    },
}

#[derive(Subcommand)]
enum TelegramServerAction {
    /// Build github.com/tdlib/telegram-bot-api (a pinned commit) into the data dir, after checking
    /// what the build needs; it installs nothing on the system.
    Build,
    /// Keep your api_id and api_hash from my.telegram.org for the server.
    Setup,
    /// What is built, configured and running, and which server the bot is on.
    Status,
}

#[derive(Subcommand)]
enum ProtocolAction {
    /// The protocols here: the project's .harness/protocols and your ~/.harness/protocols (CON-223).
    List,
    /// One protocol whole, by its name or a file's path.
    Show { name: String },
    /// A new protocol's skeleton in this project's .harness/protocols/<name>/PROTOCOL.md, to fill in.
    New { name: String },
    /// Check a file or a protocol's folder: is it a protocol this multitool reads, and if not, why.
    Check { file: PathBuf },
    /// Download a protocol by its link (https://harness-multitool.dev/protocols/<name>) into this
    /// project's .harness/protocols.
    Get { link: String },
}

#[derive(Subcommand)]
enum ChatAction {
    /// Pack a conversation of this project, with its Claude Code form and the project's journal,
    /// mind maps and flowcharts, into a .zip in this folder; with none named, the newest. An
    /// existing file is never written over (CON-171).
    Dump {
        /// The conversation: its id, or its name as the start page shows it.
        conversation: Option<String>,
        /// Where the archive goes, instead of `multitool_dumps/<name>-<id>-<time>.zip` here.
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Bring a conversation in from such an archive, into this folder's project: under new ids
    /// (CON-175), its project paths moved here, the journal once (CON-171).
    Load {
        archive: PathBuf,
        /// List it under another name.
        #[arg(long)]
        name: Option<String>,
    },
    /// This project's conversations, as the Chats tab lists them.
    List,
}

#[derive(Subcommand)]
enum ChromeAction {
    /// Run the Chrome Native Messaging stdio host (invoked automatically by Chrome).
    NativeHost {
        /// Extra arguments passed by Chrome (caller origin `chrome-extension://<id>/` and on Windows `--parent-window=<hwnd>`).
        #[arg(trailing_var_arg = true, allow_hyphen_values = true, hide = true)]
        _args: Vec<String>,
    },
    /// Unpack the MV3 extension into `<data_dir>/chrome-extension/` and register the Native Messaging Host manifest.
    Install {
        /// Extra Chrome extension ID(s) to allow in addition to the deterministic built-in ID.
        #[arg(long)]
        extension_id: Vec<String>,
    },
    /// Show extension installation and live daemon bridge status.
    Status,
}

#[derive(Subcommand)]
enum ComputerAction {
    /// Show native Computer Use OS backend, drivers, display count, and Kill-Switch status (CON-250).
    Status,
    /// Emergency Kill-Switch: immediately pause all `computer_act` mutations (CON-250).
    Stop,
    /// Resume `computer_act` after an emergency stop (CON-250).
    Resume,
    /// Capture an annotated logical-coordinate PNG screenshot (with x/y grid & Set-of-Mark, CON-250).
    Screenshot {
        /// Output PNG file path.
        #[arg(long)]
        out: Option<PathBuf>,
        /// Draw x/y coordinate ruler grid (default true).
        #[arg(long, default_value_t = true)]
        grid: bool,
        /// Draw Set-of-Mark [u1]..[uN] Accessibility overlays (default true).
        #[arg(long, default_value_t = true)]
        som: bool,
    },
}

#[derive(Subcommand)]
enum DesktopAction {
    /// Launch/drive Harness Ultimatool v2 and render real PNG screenshots for automated agent
    /// visual self-debugging (CON-248).
    Screenshot {
        /// View(s) to capture: all, chat, inline-maps, flowcharts, mindmaps, updates, journal,
        /// games, agents, settings, palette.
        #[arg(long, default_value = "all")]
        view: String,
        /// Theme to capture: dark, light, or both.
        #[arg(long, default_value = "both")]
        theme: String,
        /// Output directory for rendered PNG screenshots.
        #[arg(long, default_value = "target/qa/desktop-v2")]
        out: PathBuf,
        /// Optional JSON state override passed to the renderer.
        #[arg(long)]
        state: Option<String>,
    },
    /// Query or mutate a running Ultimatool debug window (`MULTITOOL_DEBUG_MODE=1`) via
    /// `/debug/ui/state` and `/debug/ui/command` (CON-248).
    State {
        /// Debug router port on 127.0.0.1 (default 40729).
        #[arg(long, default_value_t = 40729)]
        port: u16,
        /// Bearer token (defaults to `MULTITOOL_DEBUG_TOKEN` or `dev-debug-token`).
        #[arg(long)]
        token: Option<String>,
        /// Optional JSON command to send via `POST /debug/ui/command`; omit to query `GET /debug/ui/state`.
        #[arg(long)]
        set: Option<String>,
    },
    /// Rebuild Harness Ultimatool locally from source, write the one-shot relaunch handoff
    /// (`ultimatool-relaunch.json`), swap only `harness-ultimatool` (never `multitool-daemon`
    /// or other sessions), and auto-reopen the project + session (CON-251).
    Reload {
        /// Project folder to auto-open after relaunch (defaults to current working directory).
        #[arg(long)]
        project: Option<PathBuf>,
        /// Session id to auto-select and attach via CON-249 shared mirroring.
        #[arg(long)]
        session: Option<String>,
        /// Active tab to restore after relaunch (chat, updates, journal, mindmaps, flowcharts, games, agents, settings).
        #[arg(long)]
        tab: Option<String>,
        /// Theme to restore after relaunch (dark, light, system).
        #[arg(long)]
        theme: Option<String>,
        /// Optional harness session callback URL notified on reload completion or build failure.
        #[arg(long)]
        callback_url: Option<String>,
        /// Skip rebuilding frontend + Tauri binary and immediately relaunch with the handoff file.
        #[arg(long, default_value_t = false)]
        no_build: bool,
        /// Also build and install the Linux `.deb` package (`npx tauri build --bundles deb` + `sudo -n dpkg -i`).
        #[arg(long, default_value_t = false)]
        install_deb: bool,
    },
}

#[derive(Subcommand)]
enum JournalAction {
    /// Bring in a journal and maps from a stream of JSON documents, keeping their ids. Run again it
    /// updates what changed.
    Import {
        /// A file, or - for standard input.
        file: String,
        /// Move what is here out of the way first; it is renamed, not deleted.
        #[arg(long)]
        aside: bool,
    },
    /// Print the journal and maps as that stream.
    Export,
    /// The project's todos as issues in its tracker (ADR 0028): status, on, off, connect, gh-dir, tracker.
    Issues {
        #[command(subcommand)]
        action: IssuesAction,
    },
    /// Compiled storage adapters for the journal, mind maps and flowcharts (CON-231, IF-28).
    Adapter {
        #[command(subcommand)]
        action: JournalAdapterAction,
    },
    /// Transfer this project's journal, mind maps and flowcharts onto another storage adapter and switch `.harness/journal.toml` (CON-231).
    Migrate {
        /// Target adapter: `sqlite` or an installed compiled adapter (`postgres`, `neo4j`, ...).
        #[arg(long)]
        to: String,
        /// Connection URL (non-secret; passwords go in Settings > Journal or MULTITOOL_JOURNAL_PASSWORD).
        #[arg(long)]
        url: Option<String>,
        /// Target database name (optional).
        #[arg(long)]
        database: Option<String>,
        /// Target database user (optional).
        #[arg(long)]
        user: Option<String>,
        /// Move any existing conflicting data on the target out of the way first.
        #[arg(long)]
        aside: bool,
    },
}

#[derive(Subcommand)]
enum JournalAdapterAction {
    /// List the active storage backend and every compiled adapter in ~/.harness/journal-adapters.
    List,
    /// Scaffold a new Rust storage adapter in ~/.harness/journal-adapters/<name>/ (`custom`, `postgres`, or `neo4j`).
    New {
        name: String,
        /// Template: `custom`, `postgres`, or `neo4j` (inferred from <name> when omitted).
        #[arg(long)]
        template: Option<String>,
    },
    /// Build ~/.harness/journal-adapters/<name>/ with `cargo build --release`.
    Build { name: String },
}

#[derive(Subcommand)]
enum IssuesAction {
    /// The settings, the connection, the place, and why nothing is sent if it is not.
    Status,
    /// Send this project's todos to issues: the open ones now, the rest as they come.
    On {
        /// The repository is public, and its issues may be too.
        #[arg(long)]
        public: bool,
    },
    /// Send nothing more; what was queued is dropped.
    Off,
    /// Sign gh in, by its own `gh auth login`, in the project's gh folder.
    Connect,
    /// Run gh with this configuration folder, one you already have (an account's); `-` for the project's own.
    GhDir { path: String },
    /// The tracker: github, clickup, asana, jira, or gitlab (gitlab is not implemented yet).
    Tracker { name: String },
    /// Tracker destination: ClickUp list_id, Asana project_gid, Jira project_key, or GitHub owner/repo override (`-` clears).
    Place { value: String },
    /// Jira Cloud site base URL (e.g. https://acme.atlassian.net; `-` clears).
    Url { site_url: String },
    /// Jira Cloud account email for Basic auth (`-` clears).
    Email { addr: String },
    /// Set or clear API token for ClickUp / Asana / Jira (stored 0600 locally, or `--env VAR`; `-` clears).
    Token {
        /// Environment variable name holding the token (instead of storing a token file).
        #[arg(long)]
        env: Option<String>,
        /// Raw API token (stored 0600 in `<data_dir>/journal-trackers/<project>/token`), or `-` to clear.
        value: Option<String>,
    },
    /// Queue an explicit status transition for a journal todo (`pending`, `in_progress`, `blocked`, `done`, `failed`).
    SetStatus {
        id: u64,
        status: String,
        note: Option<String>,
    },
}

#[derive(Subcommand)]
enum Command {
    /// Open the terminal UI on a named state (default: welcome). F2 cycles themes; /exit or Ctrl+C twice quits, Ctrl+C alone stops a run (docs/tui.md).
    Preview {
        #[arg(default_value = "welcome")]
        name: String,
        #[arg(long, default_value = "dark")]
        theme: String,
        /// Debug: new sessions run a named scenario on test doubles instead of a real model
        /// (see `multitool trace`).
        #[arg(long)]
        script: Option<String>,
        /// Continue from a hand-off file: the hot reload's new process starts this way.
        #[arg(long)]
        handoff: Option<PathBuf>,
    },
    /// Sign this profile in: `chatgpt` on OpenAI's own page, or `claude-code`, which hands the terminal
    /// to the unmodified `claude auth login` in the profile's own Claude Code directory (CON-123). The
    /// harness never sees a Claude token.
    Login {
        /// `chatgpt`, `claude-code`, `codex` or `agy`
        provider: String,
    },
    /// Sign this profile out: `chatgpt` revokes and clears the token; `claude-code` runs
    /// `claude auth logout` in the profile's Claude Code directory.
    Logout {
        /// `chatgpt`, `claude-code`, `codex` or `agy`
        provider: String,
    },
    /// The profiles: `list` them, or `add <name>` a new, clean one (CON-120, CON-125).
    Profile {
        #[command(subcommand)]
        action: ProfileAction,
    },
    /// Bring in a conversation another agent keeps for this directory; with no id, list them.
    /// The original is only read, and goes on in a fork (ADR 0022).
    Import {
        /// `claude-code`, `codex` or `agy`
        source: String,
        id: Option<String>,
    },
    /// The Telegram channel's own Bot API server, for files past the cloud's 20 MB (CON-207).
    Telegram {
        #[command(subcommand)]
        action: TelegramAction,
    },
    /// This project's custom callbacks: Rust programs in .harness/callbacks (CON-183).
    Callback {
        #[command(subcommand)]
        action: CallbackAction,
    },
    /// Protocols: files of rules and a result a person hands an agent for one action (CON-223).
    Protocol {
        #[command(subcommand)]
        action: ProtocolAction,
    },
    /// A conversation dumped to a .zip and loaded back, here or on another machine (CON-171).
    Chat {
        #[command(subcommand)]
        action: ChatAction,
    },
    /// This project's journal and maps, whole.
    Journal {
        #[command(subcommand)]
        action: JournalAction,
    },
    /// Native Chrome extension bridge (`install`, `status`, and Chrome Native Messaging `native-host`, CON-233).
    Chrome {
        #[command(subcommand)]
        action: ChromeAction,
    },
    /// Native Cross-Platform Computer Use (`status`, `stop`, `resume`, `screenshot`, CON-250).
    Computer {
        #[command(subcommand)]
        action: ComputerAction,
    },
    /// Harness Ultimatool v2 desktop visual self-debugging (`screenshot`, `state`, CON-248).
    Desktop {
        #[command(subcommand)]
        action: DesktopAction,
    },
    /// The harness's tools over MCP, on standard input and output: an agent backend starts this.
    #[command(hide = true)]
    Mcp {
        #[arg(long)]
        root: String,
        #[arg(long)]
        window: Option<String>,
        #[arg(long)]
        tab: Option<u64>,
        /// `mode`: serve the harness's modes alone.
        #[arg(long)]
        namespace: Option<String>,
        /// Isolated delegate or orchestra slave (`CON-61`, `CON-108`).
        #[arg(long)]
        isolated: bool,
        /// Prompt load tier (`strong` / `medium` / `weak`, CON-234).
        #[arg(long)]
        prompt_load: Option<String>,
    },
    /// Create what is missing of docs/ and .harness/, overwriting nothing.
    Init,
    /// The documentation: `check` compares the docs tree with itself and the journal.
    Docs {
        #[command(subcommand)]
        action: DocsAction,
    },
    /// Step-debug: the router's contract, its check, and the saved runs.
    Debug {
        #[command(subcommand)]
        action: DebugAction,
    },
    /// Debug the agent loop: run a named scenario on test doubles and print its log, one line per event.
    Trace {
        /// Scenario name; omit to list them.
        name: Option<String>,
        /// Print the log as JSON lines, as the session store keeps it.
        #[arg(long)]
        json: bool,
    },
    /// The members of a shared daemon (CON-225): who connects a window to this machine's daemon
    /// from another, with MULTITOOL_DAEMON_URL. Run on the daemon's machine.
    Members {
        #[command(subcommand)]
        action: MembersAction,
    },
    /// A shared daemon's projects (CON-225): which checkout on this server each remote is. Its
    /// members' windows name a project by its remote, and work in worktrees of that checkout.
    Team {
        #[command(subcommand)]
        action: TeamAction,
    },
    /// This machine's windows on a shared daemon (CON-225): keep or forget the member token for its
    /// address, used when MULTITOOL_DAEMON_URL names it.
    Remote {
        #[command(subcommand)]
        action: RemoteAction,
    },
    /// The project's knowledge graph kept in its repository (CON-217, journal#1957): a public
    /// snapshot, with nothing private, at .harness/graph/graph.json.
    Graph {
        #[command(subcommand)]
        action: GraphAction,
    },
    /// Local Ollama server tuning & environment provisioning (CON-190 amended, journal#3023).
    Ollama {
        #[command(subcommand)]
        action: OllamaAction,
    },
    /// The journal's search, measured (CON-227).
    Search {
        #[command(subcommand)]
        action: SearchAction,
    },
    /// Local JSON-over-HTTP / CLI RPC bridge exposing `harness-desktop-bridge` for Android & external frontends (CON-255).
    Bridge {
        #[command(subcommand)]
        action: BridgeAction,
    },
    /// The address of this folder's project dashboard (CON-212, CON-213): its journal, maps, flowcharts,
    /// agents, updates and games; it keeps working across daemon restarts.
    Dashboard {
        /// Open the project's dashboard in the browser.
        #[arg(long)]
        open: bool,
        /// Make a new dashboard token: every earlier project dashboard address stops working.
        #[arg(long)]
        rotate: bool,
        #[command(subcommand)]
        action: Option<DashboardAction>,
    },
    /// The daemon: the single entry point of callbacks (the terminal UI starts it when needed).
    Daemon {
        /// The port on localhost; by default one is picked.
        #[arg(long, default_value_t = 0)]
        port: u16,
        /// Don't start one: print what the running daemon counts.
        #[arg(long)]
        status: bool,
        #[command(subcommand)]
        action: Option<DaemonAction>,
    },
    /// Debug: one message through a real session with no UI; prints its log, one line per event.
    Run {
        /// The message for the agent; `-` reads it from stdin, which keeps it off the command line,
        /// where another program's `pkill -f` could match it.
        prompt: String,
        /// Answer every permission prompt with yes; otherwise no.
        #[arg(long)]
        yes: bool,
        /// Make it a task: done only when this command passes, and the project's acceptance
        /// checks. Repeatable.
        #[arg(long)]
        verify: Vec<String>,
        /// Make it a task with only the acceptance checks.
        #[arg(long)]
        task: bool,
        /// Start in plan mode: reads and plans, changes nothing.
        #[arg(long)]
        plan: bool,
        /// Start in step-debug mode.
        #[arg(long)]
        step_debug: bool,
    },
    /// Write the user's configuration (config.toml in the OS's config directory).
    Setup {
        /// How pictures (logo, icons, big text) are drawn: auto, sixel, kitty, iterm2 or off.
        #[arg(long, value_enum)]
        graphics: Option<config::Graphics>,
    },
    /// Render the logo to PNG at a given size, coloured for a theme, on its background.
    Logo {
        #[arg(long, default_value = "light")]
        theme: String,
        #[arg(long, default_value_t = 1080)]
        width: u32,
        #[arg(long)]
        png: PathBuf,
    },
    /// Render a named UI state to PNG, as the CLI would show it.
    Screen {
        /// Fixture name; omit with --list or --scenario.
        name: Option<String>,
        /// Debug: instead of a fixture, draw the session a scenario of `multitool trace` leaves.
        #[arg(long)]
        scenario: Option<String>,
        /// List the fixture names.
        #[arg(long)]
        list: bool,
        #[arg(long, default_value = "dark")]
        theme: String,
        /// Grid size in cells, COLSxROWS.
        #[arg(long, default_value = "136x34")]
        size: String,
        /// Output PNG.
        #[arg(long)]
        png: Option<PathBuf>,
        /// Put the reference mockup next to the render (docs/design/concept/<mockup>-<theme>.png).
        #[arg(long)]
        compare: bool,
        /// Show the text fallbacks, as a terminal without graphics does.
        #[arg(long)]
        no_graphics: bool,
        /// Draw the logo with its eyes shut (the blink frame).
        #[arg(long)]
        eyes_closed: bool,
        /// Where the mockups live.
        #[arg(long, default_value = "docs/design/concept")]
        mockups: PathBuf,
        /// Regular face instead of the built-in DejaVu Sans Mono (needs --font-bold too).
        #[arg(long, requires = "font_bold")]
        font: Option<PathBuf>,
        /// Bold face instead of the built-in one.
        #[arg(long, requires = "font")]
        font_bold: Option<PathBuf>,
        /// Font size in pixels; the cell width follows from it.
        #[arg(long, default_value_t = 20.0)]
        px: f32,
        /// Cell height in pixels.
        #[arg(long, default_value_t = 26)]
        cell_h: u32,
    },
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    if let Some(dir) = &cli.dir {
        std::env::set_current_dir(dir).with_context(|| format!("--dir {}", dir.display()))?;
    }
    // Every start: the profiles are made or moved in first (CON-120), then this run's is chosen.
    // --profile for this run only (autostart); else the one last chosen in the settings (CON-127).
    let profile = match cli.profile {
        Some(name) => name,
        None => config::starting()?,
    };
    // The user's own folders, for every multitool started from this one, before this profile's
    // are set (journal#1025).
    for (marker, value) in config::own_markers() {
        // SAFETY: first thing in main, before any thread is started.
        unsafe { std::env::set_var(marker, value) };
    }
    config::select(&profile)?;
    for (name, dir) in config::sign_in_environment()? {
        // SAFETY: first thing in main, before any thread is started. This process's environment is
        // what a window sends its daemon, so its sessions reach this profile's sign-ins (CON-122).
        unsafe { std::env::set_var(name, dir) };
    }
    // Bare `multitool` opens the start page, as run.sh does (journal#780).
    // --resume, --new and --protocol: one tab at once, as a reload hands its tabs over (CON-167, CON-223).
    let opened = match (&cli.resume, cli.new, &cli.protocol) {
        (Some(session), _, _) => Some((Some(resolve_cli_resume(session)?), None)),
        (None, _, Some(proto)) => Some((None, Some(proto.clone()))),
        (None, true, None) => Some((None, None)),
        (None, false, None) => None,
    };
    let command = match (cli.command, opened) {
        (Some(command), _) => command,
        (None, Some((session, protocol))) => Command::Preview { name: "splash".into(), theme: "dark".into(), script: None, handoff: Some(one_tab_handoff(session, protocol)?) },
        (None, None) => Command::Preview { name: "splash".into(), theme: "dark".into(), script: None, handoff: None },
    };
    match command {
        Command::Preview { name, theme, script, handoff } => {
            // A window: it never hangs on the daemon (CON-132).
            harness_daemon::client::this_is_a_window();
            let shown = preview(&name, &theme, script.as_deref(), handoff.as_deref());
            // A window that ran its sessions itself (Local) ends their delegates too (journal#1021),
            // and unloads the Ollama models they held (CON-190 point 11).
            harness_platform_native::children::end_all(std::time::Duration::from_secs(3));
            harness_provider_ollama::held::release_all(&harness_platform_native::NativeNet::default());
            shown
        }
        Command::Trace { name, json } => trace(name.as_deref(), json),
        Command::Login { provider } if provider == "claude-code" => claude_code_auth("login"),
        Command::Login { provider } if provider == "codex" => codex_auth(&config::current(), true),
        Command::Logout { provider } if provider == "codex" => codex_auth(&config::current(), false),
        Command::Login { provider } if provider == "agy" => agy_auth(&config::current(), true),
        Command::Logout { provider } if provider == "agy" => agy_auth(&config::current(), false),
        Command::Login { provider } => login(&provider),
        Command::Logout { provider } if provider == "claude-code" => claude_code_auth("logout"),
        Command::Profile { action: ProfileAction::Add { name } } => {
            let dir = config::create(&name)?;
            println!("Made the profile {name} in {}. Start a window on it with: multitool --profile {name}", dir.display());
            println!("Choose its adapter in the settings there; sign Claude Code in with: multitool --profile {name} login claude-code");
            Ok(())
        }
        Command::Profile { action: ProfileAction::List } => list_profiles(),
        Command::Logout { provider } => {
            only_chatgpt(&provider)?;
            let store = harness_session_store(&config::data_dir()?);
            let confirmed = harness_auth_chatgpt::logout(&store).map_err(|e| anyhow!(e))?;
            println!("{}", if confirmed { "signed out" } else { "signed out here, but OpenAI did not confirm the revocation: disconnect the app in ChatGPT's settings" });
            Ok(())
        }
        Command::Import { source, id } => import_conversation(&source, id.as_deref()),
        Command::Members { action } => {
            use harness_daemon::members::Members;
            let data = config::data_dir()?;
            let mut members = Members::load(&data);
            match action {
                MembersAction::Add { name, admin } => {
                    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
                    let token = members.add(&name, admin, now).map_err(|e| anyhow!(e))?;
                    members.save(&data).map_err(|e| anyhow!(e))?;
                    println!("{name} is a member{}. Their token, shown this once:\n\n  {token}\n", if admin { " (admin)" } else { "" });
                    println!("On their machine: MULTITOOL_DAEMON_URL=https://<this server> multitool, with the token in MULTITOOL_DAEMON_TOKEN or kept by `multitool remote login https://<this server>`.");
                    println!("The daemon opens its port for remote windows at its next start if it had no member before: multitool daemon restart (CON-225).");
                }
                MembersAction::List => {
                    if members.members.is_empty() {
                        println!("no members: this daemon takes no remote windows");
                    }
                    for m in &members.members {
                        println!("{}{}", m.name, if m.admin { " (admin)" } else { "" });
                    }
                }
                MembersAction::Remove { name } => {
                    if !members.remove(&name) {
                        return Err(anyhow!("{name} is not a member"));
                    }
                    members.save(&data).map_err(|e| anyhow!(e))?;
                    println!("{name} is no longer a member: their token is refused from their next connection");
                }
            }
            Ok(())
        }
        Command::Team { action: TeamAction::Project { remote } } => {
            let context = harness_daemon::team::add_project(&config::data_dir()?, &remote).map_err(|e| anyhow!(e))?;
            println!("{} is served: its journal, maps and team feed are kept in {}. Members bind their clones of it with MULTITOOL_DAEMON_URL; their sessions and sign-ins stay on their own machines.", harness_daemon::team::normalize_remote(&remote), context.display());
            Ok(())
        }
        Command::Team { action: TeamAction::Feed { kind, how } } => {
            harness_daemon::team::set_feed_policy(&config::data_dir()?, &kind, &how).map_err(|e| anyhow!(e))?;
            println!("{kind}: {how}");
            Ok(())
        }
        Command::Team { action: TeamAction::List } => {
            let projects = harness_daemon::team::projects(&config::data_dir()?);
            if projects.is_empty() {
                println!("no projects: `multitool team project <remote> <checkout>` serves one to the members");
            }
            for (remote, checkout) in projects {
                let worktrees: Vec<String> = std::fs::read_dir(checkout.join(".harness").join("worktrees")).map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
                println!("{remote} → {}{}", checkout.display(), if worktrees.is_empty() { String::new() } else { format!(" (worktrees: {})", worktrees.join(", ")) });
            }
            Ok(())
        }
        Command::Remote { action: RemoteAction::Login { url } } => {
            harness_daemon::remote::ws_url(&url).map_err(|e| anyhow!(e))?;
            eprintln!("The member token for {url} (from `multitool members add` on the daemon's machine):");
            let mut token = String::new();
            std::io::stdin().read_line(&mut token)?;
            if token.trim().is_empty() {
                return Err(anyhow!("no token given"));
            }
            let file = harness_daemon::remote::remember(&url, &token).map_err(|e| anyhow!(e))?;
            println!("kept in {}. Connect with: MULTITOOL_DAEMON_URL={url} multitool", file.display());
            Ok(())
        }
        Command::Remote { action: RemoteAction::Logout { url } } => {
            let gone = harness_daemon::remote::forget(&url).map_err(|e| anyhow!(e))?;
            println!("{}", if gone { "forgotten" } else { "no token was kept for that address" });
            Ok(())
        }
        Command::Search { action: SearchAction::Bench { queries, also, graph, mode, out, query_weight, mentions } } => search_bench(&queries, also.as_deref(), &graph, &mode, out.as_deref(), query_weight, mentions),
        Command::Bridge { action: BridgeAction::Serve { bind, project } } => {
            let data = config::data_dir()?;
            let proj = project.unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
            bridge::serve_http(&bind, data, proj)
        }
        Command::Bridge { action: BridgeAction::Call { op, json, project } } => {
            let data = config::data_dir()?;
            let proj = project.unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
            bridge::call_once(&op, json.as_deref(), data, proj)
        }
        Command::Graph { action: GraphAction::Export { enable } } => {
            let data = config::data_dir()?;
            let here = std::env::current_dir()?;
            let root = git_toplevel(&here).unwrap_or(here);
            let root_s = root.to_string_lossy().into_owned();
            refuse_if_shared(&data, &root_s)?;
            if !harness_daemon::project_dash::has_journal(&data, &root_s) {
                return Err(anyhow!("this folder's project has no journal yet"));
            }
            let dir = root.join(".harness").join("graph");
            if !dir.is_dir() {
                if !enable {
                    return Err(anyhow!("the graph in the repository is off for this project: `multitool graph export --enable` turns it on (it makes .harness/graph)"));
                }
                std::fs::create_dir_all(&dir)?;
                std::fs::write(dir.join("README.md"), GRAPH_README)?;
            }
            let snapshot = public_or_whole_snapshot(&data, &root_s, true)?;
            let text = graph_lines(&snapshot);
            let file = dir.join("graph.json");
            if std::fs::read_to_string(&file).ok().as_deref() == Some(text.as_str()) {
                println!("{} is up to date", file.display());
                return Ok(());
            }
            let partial = file.with_extension("json.partial");
            std::fs::write(&partial, &text)?;
            std::fs::rename(&partial, &file)?;
            let items = snapshot["items"].as_array().map_or(0, Vec::len);
            println!("{} written: {items} items, {} bytes; commit it on its own before the push", file.display(), text.len());
            Ok(())
        }
        Command::Dashboard { action: Some(DashboardAction::Snapshot { public }), .. } => {
            let data = config::data_dir()?;
            let root = std::env::current_dir()?.to_string_lossy().into_owned();
            refuse_if_shared(&data, &root)?;
            if !harness_daemon::project_dash::has_journal(&data, &root) {
                return Err(anyhow!("this folder's project has no journal yet"));
            }
            println!("{}", public_or_whole_snapshot(&data, &root, public)?);
            Ok(())
        }
        Command::Dashboard { open, rotate, action: None } => {
            let data = config::data_dir()?;
            if rotate {
                harness_daemon::rotate_dashboard_token(&data).map_err(|e| anyhow!(e))?;
                println!("A new dashboard token: every earlier project dashboard address has stopped working.");
            }
            let text = std::fs::read_to_string(harness_daemon::address_path(&data)).map_err(|_| anyhow!("no daemon is running: start multitool, or `multitool daemon`"))?;
            let address: harness_daemon::Address = serde_json::from_str(&text)?;
            let root = std::env::current_dir()?.to_string_lossy().into_owned();
            let project = dashboard_url(&root).map_err(|e| anyhow!(e))?;
            // A project bound to a shared daemon has its journal there, and its dashboard here
            // (CON-225 as amended, journal#2254 p.6).
            let client = harness_daemon::client::Client::find(&data);
            let bound = shared_url(&data, &root).is_some();
            let has_journal = bound || harness_daemon::project_dash::has_journal(&data, &root);
            if has_journal {
                // The daemon learns of this folder's project, so its page answers even before a
                // window of it is open (a read of the maps, nothing written).
                if let Some(client) = &client {
                    let _ = client.request("POST", "/memory", "", &serde_json::json!({"root": root, "owner": "dashboard", "call": {"op": "map_list"}}).to_string());
                }
                println!("{project}");
                println!("This project's dashboard: it keeps working across daemon restarts. Open it in a browser on this machine and keep it to yourself: it shows the journal and the agents' conversations.");
            } else {
                // Every project the daemon knows is listed on its /dashboard page (CON-213).
                println!("This folder's project has no journal yet, so no dashboard: run multitool here first.");
                println!("The projects' dashboards: http://127.0.0.1:{}/dashboard?token={}", address.port, address.admin);
            }
            if open && has_journal && !open_browser(&project) {
                println!("No browser could be opened here: copy the address above.");
            }
            Ok(())
        }
        Command::Telegram { action: TelegramAction::Server { action } } => match action {
            TelegramServerAction::Build => telegram_server::build(),
            TelegramServerAction::Setup => telegram_server::setup(),
            TelegramServerAction::Status => telegram_server::status(),
        },
        Command::Callback { action } => callback(action),
        Command::Chat { action } => chat(action),
        Command::Protocol { action } => protocol(action),
        Command::Journal { action } => {
            let root = std::env::current_dir()?.to_string_lossy().into_owned();
            let data_path = config::data_dir()?;
            let data = data_path.to_string_lossy().into_owned();
            match action {
                JournalAction::Import { file, aside } => {
                    let text = if file == "-" { std::io::read_to_string(std::io::stdin())? } else { std::fs::read_to_string(&file).with_context(|| format!("reading {file}"))? };
                    let report = harness_session::journal_import(&data, &root, &text, aside).map_err(|e| anyhow!(e))?;
                    println!("entries: {} new, {} updated; maps: {}", report.new, report.updated, report.maps);
                    if let Some(aside) = report.aside {
                        println!("what was here is now {aside}");
                    }
                }
                JournalAction::Export => print!("{}", harness_session::journal_export(&data, &root).map_err(|e| anyhow!(e))?),
                JournalAction::Issues { action } => journal_issues(&data, &root, action)?,
                JournalAction::Adapter { action } => match action {
                    JournalAdapterAction::List => journal_adapter_cmd::list(&data_path, &root)?,
                    JournalAdapterAction::New { name, template } => {
                        let dir = journal_adapter_cmd::new(&data_path, &name, template.as_deref())?;
                        println!("created {}", dir.display());
                        println!("next:   multitool journal adapter build {name}");
                        println!("then:   open Settings > Journal in multitool, select `{name}`, press `a` to approve its SHA-256, and `m` to migrate data (CON-231)");
                    }
                    JournalAdapterAction::Build { name } => {
                        let bin = journal_adapter_cmd::build(&data_path, &name)?;
                        println!("built {}", bin.display());
                        println!("approve its SHA-256 in Settings > Journal (`a` key) before using or migrating to `{name}` (CON-231)");
                    }
                },
                JournalAction::Migrate { to, url, database, user, aside } => {
                    journal_adapter_cmd::migrate(
                        &data_path,
                        &root,
                        &to,
                        url.as_deref(),
                        database.as_deref(),
                        user.as_deref(),
                        aside,
                    )?;
                }
            }
            Ok(())
        }
        Command::Mcp { root, window, tab, namespace, isolated, prompt_load } => {
            // Each server reads the config file as it starts: the limit it holds is the one saved then (CON-114).
            let (map_max_nodes, broken) = config::map_limit();
            if let Some(broken) = broken {
                eprintln!("{broken}");
            }
            let prompt_load = prompt_load.as_deref().and_then(harness_api::PromptLoad::parse).unwrap_or_else(config::prompt_load);
            let serving = harness_session::mcp::Serving { data_dir: config::data_dir()?, root, window: window.zip(tab), namespace, map_max_nodes, search_max_linked: config::search_page(), isolated, prompt_load };
            harness_session::mcp::serve(&serving, std::io::stdin().lock(), std::io::stdout().lock()).map_err(|e| anyhow!(e))
        }
        Command::Chrome { action } => {
            let data_path = config::data_dir()?;
            match action {
                ChromeAction::NativeHost { .. } => chrome::run_native_host(&data_path).map_err(|e| anyhow!(e)),
                ChromeAction::Install { extension_id } => chrome::run_install(&data_path, &extension_id).map_err(|e| anyhow!(e)),
                ChromeAction::Status => chrome::run_status(&data_path).map_err(|e| anyhow!(e)),
            }
        }
        Command::Ollama { action } => match action {
            OllamaAction::Tune { status, kv_cache } => {
                let settings = config::load().map(|c| c.session).unwrap_or_default();
                let base_url = provider_base_url(&settings, "ollama");
                let row = settings.providers.get("ollama").cloned().unwrap_or_else(|| serde_json::json!({}));
                let mut cfg = harness_provider_ollama::tuning::OllamaTuningConfig::from_settings(&row);
                if let Some(kv) = kv_cache {
                    cfg.kv_cache_type = harness_provider_ollama::tuning::sanitize_kv_cache_type(&kv);
                }
                if status {
                    let info = harness_provider_ollama::tuning::inspect_local_ollama_tuning(&base_url, &cfg);
                    println!("{}", serde_json::to_string_pretty(&info)?);
                    return Ok(());
                }
                let outcome = harness_provider_ollama::tuning::apply_local_ollama_tuning(&base_url, &cfg, true);
                println!("{}", serde_json::to_string_pretty(&outcome.to_json())?);
                if let harness_provider_ollama::tuning::TuneOutcome::Error(e) = outcome {
                    return Err(anyhow!(e));
                }
                Ok(())
            }
        },
        Command::Init => {
            let root = std::env::current_dir()?.to_string_lossy().into_owned();
            let created = init_project(&root).map_err(|e| anyhow!(e))?;
            println!("created {} files", created.len());
            created.iter().for_each(|f| println!("{f}"));
            Ok(())
        }
        Command::Docs { action: DocsAction::Check } => docs_check(),
        Command::Debug { action: DebugAction::Convert { from, to, id } } => {
            let root = std::env::current_dir()?.to_string_lossy().into_owned();
            // How far it got, on stderr, as a window's toast shows it (CON-144).
            harness_api::platform::progress::bind(harness_session::throttled(|p| {
                let unit = if p.unit == harness_api::platform::progress::Unit::Bytes { "bytes" } else { "messages" };
                eprintln!("{}: {} / {} {unit}", p.what, p.done, p.total);
            }));
            let source = harness_session::conversation_source(&from).map_err(|e| anyhow!(e))?;
            let target = harness_session::conversation_source(&to).map_err(|e| anyhow!(e))?;
            let read = source.read(&root, &id).map_err(|e| anyhow!(e.to_string()))?;
            let state = harness_api::SessionState::fold(read.entries.iter().map(|e| &e.event));
            let history = harness_api::provider_ready(&state.messages[state.compacted_upto.min(state.messages.len())..]);
            let written = target.write(&root, &read.info.title, &history).map_err(|e| anyhow!(e.to_string()))?;
            println!("{} messages of {from} {id} written as {to} {written}", history.len());
            Ok(())
        }
        Command::Debug { action: DebugAction::Screenshot { out } } => {
            let path = std::env::current_dir()?.join(out.unwrap_or_else(|| std::env::temp_dir().join(format!("multitool-screen-{}.png", std::process::id()))));
            // The window writes the file into this folder; if it is missing, no picture can come, so say that now.
            let Some(dir) = path.parent().filter(|dir| dir.is_dir()) else {
                bail!("the folder of {} does not exist", path.display());
            };
            // A folder the window cannot write into would only show as a 10 s timeout (journal#554): probe it now.
            let probe = dir.join(format!(".multitool-probe-{}", std::process::id()));
            if let Err(e) = std::fs::File::create_new(&probe) {
                bail!("cannot write the picture to {}: {e}", dir.display());
            }
            let _ = std::fs::remove_file(&probe);
            let client = harness_daemon::client::Client::find(&config::data_dir()?).ok_or_else(|| anyhow!("the daemon is not running, so no window is open"))?;
            let _ = std::fs::remove_file(&path);
            client.conversation_op(&serde_json::json!({"window": "-", "op": "screenshot", "text": path})).map_err(|e| anyhow!(e))?;
            let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while !path.exists() {
                if std::time::Instant::now() > end {
                    bail!("no window wrote the picture in 10 s");
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            println!("{}", path.display());
            Ok(())
        }
        Command::Debug { action: DebugAction::Contract } => {
            print!("{}", harness_daemon::stepdebug::CONTRACT);
            Ok(())
        }
        Command::Debug { action: DebugAction::Check { url, approve } } => {
            let token = std::env::var("MULTITOOL_DEBUG_TOKEN").ok().filter(|t| !t.is_empty());
            let report = harness_daemon::stepdebug::check_router(&url, token.as_deref(), approve);
            report.iter().for_each(|c| println!("{} {}", if c.ok { "ok  " } else { "FAIL" }, c.line));
            if report.iter().any(|c| !c.ok) {
                bail!("the router breaks the contract");
            }
            Ok(())
        }
        Command::Debug { action: DebugAction::Runs { limit } } => {
            let root = std::env::current_dir()?.to_string_lossy().into_owned();
            for run in harness_daemon::stepdebug::runs(&root, limit).map_err(|e| anyhow!(e))? {
                println!("run #{} map {} instance {} steps {}", run.id, run.map, run.instance, run.steps.len());
                run.steps.iter().for_each(|s| println!("  {} node {} {}{} {}", s.at_ms, s.node, s.state, if s.off_chart { " off-chart" } else { "" }, s.data));
            }
            Ok(())
        }
        Command::Computer { action } => {
            let data_dir = config::data_dir()?;
            let client = harness_daemon::client::Client::find(&data_dir)
                .ok_or_else(|| anyhow!("multitool-daemon is not running"))?;
            match action {
                ComputerAction::Status => {
                    let st = client.computer_status().map_err(|e| anyhow!(e))?;
                    println!("{}", serde_json::to_string_pretty(&st)?);
                }
                ComputerAction::Stop => {
                    let st = client.computer_stop().map_err(|e| anyhow!(e))?;
                    println!("{}", serde_json::to_string_pretty(&st)?);
                }
                ComputerAction::Resume => {
                    let st = client.computer_resume().map_err(|e| anyhow!(e))?;
                    println!("{}", serde_json::to_string_pretty(&st)?);
                }
                ComputerAction::Screenshot { out, grid, som } => {
                    use base64::Engine;
                    let res = client
                        .computer_call("screenshot", &serde_json::json!({"grid": grid, "som": som}))
                        .map_err(|e| anyhow!(e))?;
                    let b64 = res["png_base64"].as_str().ok_or_else(|| anyhow!("no png_base64 returned"))?;
                    let bytes = base64::engine::general_purpose::STANDARD.decode(b64)?;
                    let dest = out.unwrap_or_else(|| data_dir.join("computer-screenshots").join("cli-shot.png"));
                    if let Some(parent) = dest.parent() {
                        std::fs::create_dir_all(parent)?;
                    }
                    std::fs::write(&dest, &bytes)?;
                    println!("saved {} ({} bytes, {}x{})", dest.display(), bytes.len(), res["width"], res["height"]);
                }
            }
            Ok(())
        }
        Command::Desktop { action: DesktopAction::Screenshot { view, theme, out, state } } => {
            let cwd = std::env::current_dir()?;
            let repo_root = git_toplevel(&cwd).unwrap_or_else(|| cwd.clone());
            let script = repo_root.join("apps/ultimatool/scripts/visual-qa.mjs");
            if !script.is_file() {
                bail!("Ultimatool visual QA runner not found at {}", script.display());
            }
            let out_abs = if out.is_absolute() { out } else { cwd.join(out) };
            let mut cmd = std::process::Command::new("node");
            cmd.current_dir(repo_root.join("apps/ultimatool"))
                .arg(&script)
                .arg("--view")
                .arg(&view)
                .arg("--theme")
                .arg(&theme)
                .arg("--out")
                .arg(&out_abs);
            if let Some(st) = state {
                let _: serde_json::Value = serde_json::from_str(&st)
                    .with_context(|| "invalid JSON for --state")?;
                cmd.arg("--state").arg(st);
            }
            let status = cmd.status().context("failed to launch node visual-qa.mjs")?;
            if !status.success() {
                bail!("ultimatool visual-qa exited with {status}");
            }
            Ok(())
        }
        Command::Desktop { action: DesktopAction::State { port, token, set } } => {
            use std::io::{Read, Write};
            let tok = token
                .or_else(|| std::env::var("MULTITOOL_DEBUG_TOKEN").ok())
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| "dev-debug-token".to_string());
            let (method, path, body) = match set {
                Some(raw) => {
                    let _: serde_json::Value = serde_json::from_str(&raw)
                        .with_context(|| "invalid JSON for --set")?;
                    ("POST", "/debug/ui/command", raw)
                }
                None => ("GET", "/debug/ui/state", String::new()),
            };
            let addr = format!("127.0.0.1:{port}");
            let mut stream = std::net::TcpStream::connect(&addr)
                .with_context(|| format!("connect Ultimatool debug router at {addr} (start app with MULTITOOL_DEBUG_MODE=1)"))?;
            let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(5)));
            let req = format!(
                "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {tok}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(req.as_bytes())?;
            let mut resp = String::new();
            stream.read_to_string(&mut resp)?;
            let status_line = resp.lines().next().unwrap_or_default();
            let resp_body = resp.split_once("\r\n\r\n").map_or("", |(_, b)| b).trim();
            if !status_line.contains("200 OK") {
                bail!("debug router returned {status_line}: {resp_body}");
            }
            println!("{resp_body}");
            Ok(())
        }
        Command::Desktop {
            action:
                DesktopAction::Reload {
                    project,
                    session,
                    tab,
                    theme,
                    callback_url,
                    no_build,
                    install_deb,
                },
        } => {
            run_desktop_reload(project, session, tab, theme, callback_url, no_build, install_deb)
        }
        Command::Run { prompt, yes, verify, task, plan, step_debug } => {
            let ran = run_once(&prompt, yes, plan, step_debug, (task || !verify.is_empty()).then_some(verify));
            // Its one session has ended: the Ollama model it held goes (CON-190 point 11).
            harness_provider_ollama::held::release_all(&harness_platform_native::NativeNet::default());
            ran
        }
        Command::Daemon {
            action: Some(DaemonAction::Start { master, slave, listen, advertise, node }),
            ..
        } => {
            if master || slave.is_some() || listen.is_some() || advertise.is_some() || node.is_some() {
                let tg = config::save_telegram_mesh(master, slave.as_deref(), listen.as_deref(), advertise.as_deref(), node.as_deref())?;
                if master {
                    println!(
                        "configured daemon as Master Hub (listen: {})",
                        tg.hub_listen.as_deref().unwrap_or(harness_daemon::telegram_hub::DEFAULT_LISTEN)
                    );
                } else if let Some(url) = tg.hub_url.as_deref() {
                    println!(
                        "configured daemon as Slave Peer -> {url} (failover listen: {})",
                        tg.hub_listen.as_deref().unwrap_or(harness_daemon::telegram_hub::DEFAULT_LISTEN)
                    );
                }
            }
            daemon_restart(true, None)
        }
        Command::Daemon { action: Some(DaemonAction::Status { json }), .. } => {
            let client = harness_daemon::client::Client::find(&config::data_dir()?).ok_or_else(|| anyhow!("no daemon is running"))?;
            let stats = client.stats().map_err(|e| anyhow!(e))?;
            if json {
                println!("{stats}");
                return Ok(());
            }
            let pid = stats["pid"].as_u64().map_or("?".to_string(), |p| p.to_string());
            println!("daemon pid {pid} on port {}", client.port());
            let tg = &stats["telegram"];
            if tg["on"] != true {
                println!("telegram: off");
                return Ok(());
            }
            let role = tg["role"].as_str().unwrap_or("single");
            let role_label = match role {
                "hub" => "master (hub)",
                "peer" => "slave (peer)",
                "short_poll" => "shared_bot (short-poll)",
                _ => "standalone",
            };
            println!("telegram role: {role_label}");
            if let Some(node) = tg["node"].as_str() {
                println!("node: {node}");
            }
            if let Some(url) = tg["master_url"].as_str() {
                println!("master url: {url}");
            }
            if let Some(port) = tg["hub_port"].as_u64() {
                println!("hub port: {port}");
            }
            if let Some(connected) = tg["hub_connected"].as_bool() {
                println!("hub connected: {connected}");
            }
            if let Some(peers) = tg["peers"].as_u64() {
                println!("connected slaves: {peers}");
            }
            if let Some(list) = tg["failover_peers"].as_array()
                && !list.is_empty()
            {
                println!("failover order:");
                for (i, p) in list.iter().enumerate() {
                    let n = p["node"].as_str().unwrap_or("?");
                    let u = p["url"].as_str().unwrap_or("?");
                    println!("  #{} {n} ({u})", i + 1);
                }
            }
            if let Some(err) = tg["last_error"].as_str() {
                println!("last error: {err}");
            }
            Ok(())
        }
        Command::Daemon { action: Some(DaemonAction::Restart), .. } => daemon_restart(true, None),
        Command::Daemon { action: Some(DaemonAction::Stop { pid }), .. } => daemon_restart(false, pid),
        Command::Daemon { status: true, .. } => {
            let client = harness_daemon::client::Client::find(&config::data_dir()?).ok_or_else(|| anyhow!("no daemon is running"))?;
            println!("{}", client.stats().map_err(|e| anyhow!(e))?);
            Ok(())
        }
        Command::Daemon { action: Some(DaemonAction::Reap), .. } => {
            let stopped = harness_platform_native::scope::reap();
            if stopped.is_empty() {
                println!("no agent's scope was left by a multitool that is gone");
            }
            for unit in stopped {
                println!("stopped {unit}: its multitool is gone");
            }
            Ok(())
        }
        Command::Daemon { port, .. } => {
            let dir = config::data_dir()?;
            // What a daemon that died without a clean end left running goes (CON-182), on a thread
            // of its own: this start never waits for it.
            std::thread::spawn(|| {
                for unit in harness_platform_native::scope::reap() {
                    eprintln!("stopped {unit}: the daemon that started it is gone");
                }
            });
            // The port it had before if it is free: callback URLs stay as they were.
            let wanted = if port == 0 { harness_daemon::last_port(&dir).unwrap_or(0) } else { port };
            // A daemon that just stopped can hold its port a while: up to CLOSING (5 s) for its runs and
            // 3 s for its delegates to end (journal#1021). Wait for it rather than drift to another port,
            // which would leave every open dashboard and callback URL pointing nowhere (journal#1054).
            let mut started = harness_daemon::Daemon::start_with(&dir, wanted, plugins::callback_handlers());
            let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while started.is_err() && wanted != 0 && std::time::Instant::now() < until {
                std::thread::sleep(std::time::Duration::from_millis(100));
                started = harness_daemon::Daemon::start_with(&dir, wanted, plugins::callback_handlers());
            }
            let daemon = started.or_else(|_| harness_daemon::Daemon::start_with(&dir, port, plugins::callback_handlers())).map_err(|e| anyhow!(e))?;
            daemon.telegram_from(std::sync::Arc::new(config::telegram));
            daemon.search_page_from(std::sync::Arc::new(config::search_page));
            // Ollama models a daemon before this one held when it died are unloaded, and this one's
            // holds are kept in the same file from now on (CON-190 point 11). Only once this daemon
            // has its place, so a second start never unloads what a live daemon holds.
            for (url, model) in harness_provider_ollama::held::take_leftovers(&dir.join("ollama-held.json"), &harness_platform_native::NativeNet::default()) {
                eprintln!("unloaded {model} at {url}: a daemon before this one held it");
            }
            // The conversations run here, whichever window asks (ADR 0024).
            let make_host: harness_session::remote::MakeHost = std::sync::Arc::new(|settings, note, reload| host_for(note, reload, selection_summary(settings)));
            let host = harness_session::remote::DaemonHost::new(&dir, make_host);
            host.set_mesh(daemon.clone());
            // A member's sessions run on their own server profile, made here if it is missing
            // (CON-225 as amended, journal#2216 p.1).
            daemon.host_conversations(host);
            println!("daemon on 127.0.0.1:{}", daemon.port());
            // systemd's stop and Ctrl+C end it cleanly, its delegates with it (CON-182).
            let on_signal = daemon.clone();
            harness_daemon::signals::on_stop_signal(move || on_signal.shut_down());
            daemon.wait_for_shutdown();
            // A run still going holds its delegate, and its thread is not unwound at exit: end
            // them all, so none outlives this daemon (journal#1021).
            harness_platform_native::children::end_all(std::time::Duration::from_secs(3));
            // Nor do its sessions let go of their Ollama models: unloaded now (CON-190 point 11).
            harness_provider_ollama::held::release_all(&harness_platform_native::NativeNet::default());
            Ok(())
        }
        Command::Setup { graphics } => {
            let mut c = config::load()?;
            if let Some(g) = graphics {
                c.terminal.graphics = g;
            }
            let p = config::save(&c)?;
            let mut shown = c.clone();
            shown.telegram.token = shown.telegram.token.map(|_| "<hidden>".to_string());
            println!("{}\n{}", p.display(), toml::to_string_pretty(&shown)?);
            Ok(())
        }
        Command::Logo { theme, width, png } => {
            let theme = Theme::builtin(&theme)?;
            let height = width * 82 / 530;
            let pic = frontend_tui::images::rasterize(&frontend_tui::images::Graphic::Logo(frontend_tui::images::Eyes::Open), &theme, width, height);
            let bg = match theme.background {
                ratatui::style::Color::Rgb(r, g, b) => image::Rgba([r, g, b, 255]),
                _ => image::Rgba([0, 0, 0, 255]),
            };
            let mut out = image::RgbaImage::from_pixel(width, height, bg);
            image::imageops::overlay(&mut out, &pic, 0, 0);
            out.save(&png)?;
            println!("{} {width}x{height}", png.display());
            Ok(())
        }
        Command::Screen { name, scenario, list, theme, size, png, compare, no_graphics, eyes_closed, mockups, font, font_bold, px, cell_h } => {
            if list {
                for f in fixtures::ALL {
                    println!("{}\t{}", f.name, f.mockup);
                }
                return Ok(());
            }
            let scenario_state = scenario.as_deref().map(scenario_session).transpose()?;
            let name = if scenario.is_some() { "welcome".to_string() } else { name.ok_or_else(|| anyhow!("a screen name is required (see --list)"))? };
            let fixture = fixtures::by_name(&name).ok_or_else(|| anyhow!("unknown screen {name:?} (see --list)"))?;
            let theme = Theme::builtin(&theme)?;
            let (cols, rows) = size
                .split_once('x')
                .and_then(|(c, r)| Some((c.parse::<u16>().ok()?, r.parse::<u16>().ok()?)))
                .ok_or_else(|| anyhow!("--size must be COLSxROWS, got {size:?}"))?;
            let Some(out) = png else { bail!("--png <file> is required") };

            let raster = match (&font, &font_bold) {
                (Some(r), Some(b)) => Raster::with_fonts(r, b, px, cell_h)?,
                _ => Raster::new(px, cell_h)?,
            };
            let mut state = scenario_state.unwrap_or_else(|| (fixture.build)());
            if eyes_closed {
                state.eyes = frontend_tui::images::Eyes::Closed;
            }
            let mut img = raster.render_with(&state, &theme, cols, rows, !no_graphics);
            if compare {
                let path = mockups.join(format!("{}-{}.png", fixture.mockup, theme.id));
                let mockup = image::open(&path).with_context(|| format!("mockup {}", path.display()))?.to_rgb8();
                img = side_by_side(&mockup, &img);
            }
            img.save(&out).with_context(|| format!("writing {}", out.display()))?;
            println!("{} {}x{} px, {cols}x{rows} cells of {}x{} px", out.display(), img.width(), img.height(), raster.cell_w, raster.cell_h);
            Ok(())
        }
    }
}

/// How a speech model's download stands, between its thread and the window.
#[derive(Default)]
struct VoiceDownload {
    how_far: String,
    end: Option<Result<(), String>>,
}

/// The settings' test of speech to text, between the microphone, the engine and the page.
struct VoiceTestRun {
    /// On until it is stopped.
    recording: Option<harness_speech::Recording>,
    model: harness_speech::Model,
    heard: std::sync::Arc<std::sync::Mutex<Option<Result<String, String>>>>,
}

/// How the Telegram channel stands, in words, as the daemon says. Holds no token.
fn telegram_status() -> String {
    let stats = config::data_dir().ok().and_then(|d| harness_daemon::client::Client::find(&d)).and_then(|c| c.stats().ok());
    let Some(telegram) = stats.map(|s| s["telegram"].clone()) else { return "The daemon is not running.".to_string() };
    if telegram["on"] != true {
        return "Off: no token.".to_string();
    }
    match telegram["last_error"].as_str() {
        Some(error) => format!("On, with a problem: {error}"),
        None => format!("On. Chats bound: {}. Messages waiting: {}.", telegram["bound"], telegram["held"]),
    }
}

/// The window's state as a picture, at the sizes `multitool screen` uses. The file appears whole.
fn draw_to_file(state: &frontend_tui::AppState, theme: &Theme, cols: u16, rows: u16, path: &std::path::Path) -> Result<()> {
    let image = Raster::new(20.0, 26)?.render_with(state, theme, cols, rows, true);
    let partial = path.with_extension("partial.png");
    image.save(&partial)?;
    std::fs::rename(&partial, path)?;
    Ok(())
}

/// A log time as a card's stamp.
/// What the thread bringing in a Claude Code conversation says: how far it got, then the end.
enum Linking {
    Progress(harness_api::platform::progress::Progress),
    Done(Result<harness_session::SessionInfo, String>),
}

/// A tab's conversation starts being moved or brought in line: its toast goes up (CON-144).
fn start_moving(w: &mut frontend_tui::model::Workspace, tab: u64, name: &str, what: &str, to: &str) {
    w.moving.retain(|m| m.tab != tab);
    let now_ms = chrono::Utc::now().timestamp_millis() as u64;
    w.moving.push(frontend_tui::model::Moving { tab, name: name.to_string(), what: what.to_string(), to: to.to_string(), now_ms, ..Default::default() });
}

/// What a send into a conversation being moved is told (CON-144).
fn moving_refusal(m: &frontend_tui::model::Moving) -> String {
    if m.to.is_empty() {
        "Not sent: this conversation is being brought in line. Send it again when its progress toast is gone.".to_string()
    } else {
        format!("Not sent: this conversation is being moved to {}. Send it again when its progress toast is gone.", m.to)
    }
}

/// An adapter's name for the user.
fn provider_label(provider: &str) -> String {
    match provider {
        "claude-code" => "Claude Code".to_string(),
        "codex" => "Codex".to_string(),
        "agy" => "Antigravity".to_string(),
        "opencode" => "OpenCode".to_string(),
        other => other.to_string(),
    }
}


fn local_time(at_ms: u64) -> String {
    use chrono::TimeZone;
    chrono::Local.timestamp_millis_opt(at_ms as i64).single().map_or_else(String::new, |t| t.format("%H:%M").to_string())
}

/// The line that tells a tab's agent where callbacks reach it.
fn callback_note(urls: &std::sync::Mutex<std::collections::HashMap<u64, String>>, tab: u64) -> Option<String> {
    urls.lock().ok()?.get(&tab).map(|url| {
        format!("Callbacks from outside reach this session at {url}: POST JSON with a unique uuid, a type (notification, journal, flowstate_update, or a type of this project) and its fields.")
    })
}

/// What a session gets from this binary.
fn host_for(note: std::sync::Arc<dyn Fn(u64) -> Option<String> + Send + Sync>, reload: std::sync::Arc<std::sync::atomic::AtomicBool>, summary: serde_json::Value) -> harness_session::Host {
    let plugins = std::sync::Arc::new(move || {
        let mut all = summary.clone();
        let handlers = config::data_dir().ok().and_then(|d| harness_daemon::client::Client::find(&d)).and_then(|c| c.handlers().ok()).unwrap_or_default();
        all["callback_handlers_custom"] = serde_json::json!(handlers.iter().map(|(name, types)| serde_json::json!({"name": name, "types": types})).collect::<Vec<_>>());
        all["callback_handlers_standard"] = serde_json::json!(["notification", "journal", "flowstate_update"]);
        all
    });
    harness_session::Host { note, plugins, reload, environment: None, window: None, choices: Default::default() }
}

fn selection_summary(s: &harness_session::Settings) -> serde_json::Value {
    serde_json::json!({"provider": s.provider, "model": s.model, "tools": s.tools, "hooks": s.hooks.iter().map(|h| h.name.clone().unwrap_or_else(|| h.command.clone())).collect::<Vec<_>>()})
}

/// A card that belongs to no turn of the agent's goes straight into the transcript.
fn push_card(view: &mut frontend_tui::model::SessionView, card: frontend_tui::model::Item, _now: &str) {
    view.transcript.push(card);
    view.scroll = 0;
}

/// How long ago, as the startup page says it.
fn age(ms: u64) -> String {
    match ms / 60_000 {
        0 => "just now".to_string(),
        m @ 1..=59 => format!("{m} min ago"),
        m @ 60..=1439 => format!("{} h ago", m / 60),
        1440..=2879 => "1 day ago".to_string(),
        m => format!("{} days ago", m / 1440),
    }
}

/// The working directory as the header shows it.
fn shown_cwd() -> String {
    let cwd = std::env::current_dir().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    match dirs::home_dir().and_then(|h| cwd.strip_prefix(&*h.to_string_lossy()).map(str::to_string)) {
        Some(rest) => format!("~{rest}"),
        None => cwd,
    }
}

/// The current git branch, when this is a repository root on a branch.
fn git_branch() -> Option<String> {
    let head = std::fs::read_to_string(".git/HEAD").ok()?;
    head.trim().strip_prefix("ref: refs/heads/").map(str::to_string)
}

/// A fresh session view on the given model: the status line says what will really run.
fn live_session(provider: &str, model: &str, budget: &str) -> frontend_tui::AppState {
    let mut state = fixtures::welcome();
    state.header.cwd = shown_cwd();
    state.header.branch = git_branch();
    if let frontend_tui::model::Mode::Session(w) = &mut state.mode {
        w.live = true;
        // Settings > Behaviour, and what an exit does without asking (CON-181).
        let behaviour = behaviour_now();
        w.on_exit = behaviour.exit().0.map(|leave| leave.as_str().to_string());
        w.behaviour = Some(behaviour_page(&behaviour, String::new()));
        let profile = profile_label();
        let adapter = frontend_tui::live::adapter_shown(provider);
        w.view_mut().status.fields = [("MODE", "normal"), ("PROFILE", profile.as_str()), ("ADAPTER", adapter.as_str()), ("MODEL", model), ("TOKENS", "0"), ("COST", "$0.00"), ("BUDGET", budget)]
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .to_vec();
    }
    state
}

/// Settings > Behaviour as the configuration has it (CON-181).
fn behaviour_now() -> config::Behaviour {
    config::load().map(|c| c.behaviour).unwrap_or_default()
}

fn behaviour_page(b: &config::Behaviour, status: String) -> frontend_tui::model::BehaviourPage {
    let warnings: Vec<String> = [b.exit().1, b.loss().1].into_iter().flatten().collect();
    let status = if status.is_empty() { warnings.join("; ") } else { status };
    frontend_tui::model::BehaviourPage { cursor: 0, on_exit: b.exit().0.map(|l| l.as_str().to_string()), on_loss: b.loss().0.as_str().to_string(), status }
}

/// The screen a scenario of `multitool trace` leaves: the debug view of the UI's wiring.
fn scenario_session(name: &str) -> Result<frontend_tui::AppState> {
    let setup = harness_scenarios::setup(name).ok_or_else(|| anyhow!("unknown scenario {name:?} (run `multitool trace` for the list)"))?;
    let t = harness_scenarios::run(setup);
    let mut state = live_session("scripted", "scripted-1", "none");
    if let frontend_tui::model::Mode::Session(w) = &mut state.mode {
        let mut feed = frontend_tui::live::Feed::new(local_time, 200_000);
        for entry in &t.stored {
            feed.apply(w.view_mut(), entry);
        }
        feed.run_ended(w.view_mut());
    }
    Ok(state)
}

/// An event from the daemon for one tab.
type TabEvent = (u64, harness_daemon::WindowEvent);

/// The sessions behind the tabs, and what ties them to the view.
/// A sign-in's outcome: the account and its models, or why it failed.
/// A provider row's models, or why there are none.
type ModelList = (String, Result<Vec<frontend_tui::model::ModelChoice>, String>);
type LoginOutcome = Result<(Option<String>, Vec<frontend_tui::model::ModelChoice>), String>;
type LoginEvents = (std::sync::mpsc::Sender<LoginOutcome>, std::sync::mpsc::Receiver<LoginOutcome>);

struct Live {
    /// The project's checks as last shown for approval.
    checks_shown: Option<String>,
    /// What each tab's plan usage would cost on the API, in micro-dollars.
    plan_cost: std::collections::HashMap<u64, u64>,
    /// Tabs to move to new settings when their run ends.
    rebind_after: std::collections::HashSet<u64>,
    toast_shown: Option<(String, std::time::Instant)>,
    /// Set while a browser sign-in waits: setting the flag cancels it.
    login_cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    login_events: LoginEvents,
    /// The Journal page as a check of gh found it, off the window's thread (CON-132).
    journal_checks: (std::sync::mpsc::Sender<frontend_tui::model::JournalPage>, std::sync::mpsc::Receiver<frontend_tui::model::JournalPage>),
    /// What a Chats tab's dump or load came to (CON-171).
    chat_jobs: (std::sync::mpsc::Sender<ChatJob>, std::sync::mpsc::Receiver<ChatJob>),
    /// The number the next dump or load of the Chats tab gets, for its toast (CON-172).
    chat_job_next: u64,
    plan_models: (std::sync::mpsc::Sender<ModelList>, std::sync::mpsc::Receiver<ModelList>),
    step_debug_tabs: std::collections::HashSet<u64>,
    window_ids: std::collections::HashMap<u64, (harness_daemon::client::Client, String)>,
    first_start_done: bool,
    /// When the locked prompt on screen first showed.
    prompt_opened: Option<std::time::Instant>,
    sessions: harness_session::remote::SessionLink,
    /// Tabs opened on a run still on: entries up to this number came from the log.
    shown_up_to: std::collections::HashMap<u64, u64>,
    /// Messages typed in by a launcher, until there is a session to take them.
    held_inbound: Vec<(String, String)>,
    /// The user chose the context window: what a model reports does not change it (CON-80).
    context_chosen: bool,
    feeds: std::collections::HashMap<u64, frontend_tui::live::Feed>,
    /// A room's tab and the room it shows (CON-203).
    room_tabs: std::collections::HashMap<u64, String>,
    /// Permission prompts waiting for the one on screen to be answered.
    asks: std::collections::VecDeque<frontend_tui::model::PermissionView>,
    context_window: u64,
    root: String,
    /// On real plugins, not a debug script: only then are settings and stored sessions real.
    real: bool,
    /// This folder's stored sessions, as the startup page lists them.
    recent: Vec<harness_session::SessionInfo>,
    provider: String,
    model: String,
    budget: String,
    /// Each tab's callback URL, for its agent's system prompt.
    urls: std::sync::Arc<std::sync::Mutex<std::collections::HashMap<u64, String>>>,
    /// Tabs already registered with the daemon.
    windows: std::collections::HashSet<u64>,
    /// Each tab's window at the daemon, for the hand-off.
    registered: std::collections::HashMap<u64, harness_daemon::client::Registered>,
    /// A speech model on its way, if one is.
    voice_download: Option<std::sync::Arc<std::sync::Mutex<VoiceDownload>>>,
    /// A profile's Claude Code sign-in or sign-out, waiting for the loop to hand it the terminal.
    terminal_wanted: Option<(String, ClaudeStep)>,
    /// The environment of the profile this window moved onto, for the sessions it runs itself;
    /// None while it is on the one it started on, whose sign-ins are this process's own (journal#824).
    local_env: Option<harness_session::WindowEnv>,
    /// The reload waiting for its safe point builds nothing: the window restarts on the installed
    /// binary (CON-129).
    installed_swap: bool,
    /// Each loss and each connection made of the window's connection to the daemon (CON-131).
    connection: Option<std::sync::mpsc::Receiver<harness_daemon::client::Connection>>,
    voice_test: Option<VoiceTestRun>,
    voice_devices: Option<std::sync::Arc<std::sync::Mutex<Option<harness_speech::InputDevices>>>>,
    /// The agent's `plugins_reload` tool raises this.
    reload_asked: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// Tabs whose conversation the daemon is bringing in line: the window waits (CON-81).
    syncing: std::collections::HashSet<u64>,
    /// What to go back to if the change of adapter under way fails.
    previous_adapter: Option<(String, String)>,
    /// A conversation of Claude Code's or Antigravity's being linked, off the window's thread.
    linking: Option<std::sync::mpsc::Receiver<Linking>>,
    /// Open workspace parked while `/resume` shows the session picker.
    parked_workspace: Option<frontend_tui::model::Workspace>,
    /// Raised by `/resume` with no argument to open the session picker after `send`.
    resume_requested: bool,
    /// The reload in hand was the user's own.
    reload_by_user: bool,
    /// The binding to a shared daemon as the first registration told it (CON-225 as amended):
    /// said again with the first connection's toast, which would cover it.
    shared_note: Option<String>,
    /// The tab to tell how the reload in hand went.
    reload_for: Option<u64>,
    /// A rebuild in progress.
    reloading: Option<std::sync::mpsc::Receiver<Result<reload::Built, String>>>,
    /// Built; the swap waits for a safe point.
    ready_to_swap: bool,
    /// When the daemon was last asked to step aside for the swap.
    swap_tried: Option<std::time::Instant>,
    window_events: (std::sync::mpsc::Sender<TabEvent>, std::sync::mpsc::Receiver<TabEvent>),
}

impl Live {
    /// Gives each new tab of a real session its window at the daemon, and listens to it.
    fn connect_windows(&mut self, state: &mut frontend_tui::AppState) {
        let frontend_tui::model::Mode::Session(w) = &mut state.mode else { return };
        if !w.live || !self.real {
            return;
        }
        let tabs: Vec<u64> = w.tabs.iter().map(|t| t.id).collect();
        let before = self.windows.len();
        for tab in tabs {
            if self.windows.contains(&tab) {
                continue;
            }
            // This window's own connection, never waited for here (CON-132): a tab not yet
            // registered is tried again on a later turn, once the connection is there.
            let client = match self.sessions.client() {
                Some(client) => client,
                None => {
                    let (Ok(dir), Ok(program)) = (config::data_dir(), harness_daemon::own_program()) else { continue };
                    harness_daemon::client::Client::for_window(&dir, &program)
                }
            };
            if !client.current() {
                continue;
            }
            let Ok(window) = client.register_tab(&self.root, self.sessions.window_id(), tab) else { continue };
            // The project bound to a shared daemon (CON-225 as amended, journal#2254): said once.
            let toast = |text: String| frontend_tui::model::Toast { kind: frontend_tui::model::InboundKind::System, from: "daemon".into(), text };
            if self.windows.is_empty() {
                let note = if let Some(error) = window.shared["error"].as_str() {
                    Some(format!("The shared daemon at {}: {error}", window.shared["url"].as_str().unwrap_or_default()))
                } else {
                    window.shared["url"].as_str().map(|url| format!("This project's journal, maps and team feed are on the shared daemon at {url}; your sessions and sign-ins stay here."))
                };
                if let Some(note) = note {
                    w.toast = Some(toast(note.clone()));
                    self.shared_note = Some(note);
                }
            }
            self.windows.insert(tab);
            self.listen(tab, client, window);
        }
        // The daemon may have just started: the settings should say so.
        if self.windows.len() != before {
            w.callbacks = Some(self.callbacks_page());
            w.telegram = Some(self.telegram_page());
            w.voice = Some(self.voice_page());
            w.memory = Some(self.memory_page());
            w.tools = Some(self.tools_page(String::new()));
            w.journal_issues = Some(self.journal_issues_page(String::new()));
            w.games = Some(games_page(String::new()));
            w.pipelines = Some(pipelines_page(&self.root, String::new()));
            w.team = team_page(&self.root, String::new());
            w.chats = Some(chats_page(&self.root, String::new()));
            w.skills = Some(harness_session::skills::skills(&self.root, harness_session::skills::users_skills_dir().as_deref()).into_iter().map(|s| (s.name, s.description, s.from.to_string())).collect());
            w.protocols = Some(protocol_list(&self.root));
            w.protocols_page = Some(self.protocols_page(w.tabs.get(w.active).and_then(|t| self.sessions.session_of(t.id)), String::new()));
            w.policy = Some(self.policy_page(String::new()));
            w.profiles = Some(self.profiles_page(String::new()));
            w.auth = Some(self.auth_page(w.auth.clone()));
            self.fetch_models();
        }
    }

    /// Remembers a tab's window and hears its events from now on.
    fn listen(&mut self, tab: u64, client: harness_daemon::client::Client, window: harness_daemon::client::Registered) {
        if self.step_debug_tabs.contains(&tab) {
            let _ = client.set_step_debug(&window.window, true);
        }
        self.window_ids.insert(tab, (client.clone(), window.window.clone()));
        if let Ok(mut urls) = self.urls.lock() {
            urls.insert(tab, window.url.clone());
            drop(urls);
            if let Some(note) = callback_note(&self.urls, tab) {
                self.sessions.note(tab, note);
            }
        }
        self.registered.insert(tab, window.clone());
        let sender = self.window_events.0.clone();
        // Pushed by the daemon on this window's connection (CON-130), subscribed again by the
        // client after a loss.
        let batches = client.subscribe("events", &window.window, 0);
        std::thread::spawn(move || {
            for batch in batches {
                for event in batch {
                    let Ok(numbered) = serde_json::from_value::<harness_daemon::Numbered>(event) else { continue };
                    if sender.send((tab, numbered.event)).is_err() {
                        return;
                    }
                }
            }
        });
    }

    /// The new process after a hot reload: every tab back from its session's log.
    fn restore(&mut self, handoff: &reload::Handoff) -> frontend_tui::AppState {
        use frontend_tui::model::{Mode, Tab, TabIcon, TabMark};
        let mut state = self.fresh_session();
        let data = config::data_dir().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
        let client = match (config::data_dir(), harness_daemon::own_program()) {
            (Ok(dir), Ok(program)) => harness_daemon::client::Client::find_or_start(&dir, &program).ok(),
            _ => None,
        };
        let Mode::Session(w) = &mut state.mode else { return state };
        let template = w.view().clone();
        w.tabs.clear();
        for (index, saved) in handoff.tabs.iter().enumerate() {
            let mut view = template.clone();
            if saved.session.is_some() {
                view.transcript.clear();
            }
            view.composer.text = saved.draft.clone();
            view.scroll = saved.scroll;
            let tab = Tab::new(&saved.title, TabIcon::Prompt, TabMark::None, view);
            let id = tab.id;
            w.tabs.push(tab);
            let view = &mut w.tabs.last_mut().expect("just pushed").view;
            if let Some(session) = &saved.session {
                let mut feed = frontend_tui::live::Feed::new(local_time, self.context_window);
                for entry in harness_session::read_log(&data, &self.root, session) {
                    if let harness_api::Event::StepDebug { on, .. } = entry.event {
                        self.note_step_debug(id, on);
                    }
                    feed.apply(view, &entry);
                    w.journal.extend(feed.take_known());
                }
                feed.replayed(view);
                self.feeds.insert(id, feed);
                frontend_tui::live::name_tab(w.tabs.last_mut().expect("just pushed"));
            }
            if let (Some(client), Some(window), Some(url)) = (&client, &saved.window, &saved.url) {
                self.windows.insert(id);
                self.listen(id, client.clone(), harness_daemon::client::Registered { window: window.clone(), url: url.clone(), shared: serde_json::Value::Null });
            }
            // After the URL is known: the session's agent is told it.
            if let Some(session) = &saved.session {
                self.sessions.resume(id, session);
                // It asked for this: it goes on by itself.
                if handoff.tell == Some(index) {
                    w.tabs[index].view.generating = true;
                    let what = if handoff.installed {
                        "You asked for a reload: the harness has been restarted on the installed binary, with no build since it is not a local build, and this conversation is here. Go on with what you were doing."
                    } else {
                        "You asked for a reload: the harness has been rebuilt and restarted with your changes, and this conversation is here. Go on with what you were doing."
                    };
                    self.sessions.inbound(id, harness_api::HARNESS_LABEL.to_string(), what.to_string());
                }
            }
            if let Some(proto) = &saved.protocol {
                w.outbox.push(frontend_tui::model::Outgoing::Protocol { tab: id, name: Some(proto.clone()) });
            }
        }
        w.active = handoff.active.min(w.tabs.len().saturating_sub(1));
        w.callbacks = Some(self.callbacks_page());
            w.telegram = Some(self.telegram_page());
            w.voice = Some(self.voice_page());
            w.memory = Some(self.memory_page());
            w.tools = Some(self.tools_page(String::new()));
            w.journal_issues = Some(self.journal_issues_page(String::new()));
            w.games = Some(games_page(String::new()));
            w.pipelines = Some(pipelines_page(&self.root, String::new()));
            w.team = team_page(&self.root, String::new());
            w.chats = Some(chats_page(&self.root, String::new()));
            w.skills = Some(harness_session::skills::skills(&self.root, harness_session::skills::users_skills_dir().as_deref()).into_iter().map(|s| (s.name, s.description, s.from.to_string())).collect());
            w.protocols = Some(protocol_list(&self.root));
            w.protocols_page = Some(self.protocols_page(w.tabs.get(w.active).and_then(|t| self.sessions.session_of(t.id)), String::new()));
            w.policy = Some(self.policy_page(String::new()));
            w.profiles = Some(self.profiles_page(String::new()));
        self.fetch_models();
        state
    }

    /// Moves a hot reload along: the build's result, then the swap at a safe point.
    /// The daemon saves runs only for a window whose session is in the mode. A failure here costs
    /// a saved run, not the session.
    fn note_step_debug(&mut self, tab: u64, on: bool) {
        if on {
            self.step_debug_tabs.insert(tab);
        } else {
            self.step_debug_tabs.remove(&tab);
        }
        if let Some((client, window)) = self.window_ids.get(&tab) {
            let _ = client.set_step_debug(window, on);
        }
    }

    /// The harness's own toasts go by themselves; a message from outside waits to be closed.
    fn tick_toast(&mut self, w: &mut frontend_tui::model::Workspace) -> bool {
        const SHOWN: std::time::Duration = std::time::Duration::from_secs(8);
        if !matches!(w.toast.as_ref().map(|t| &t.kind), Some(frontend_tui::model::InboundKind::System)) {
            self.toast_shown = None;
            return false;
        }
        let text = w.toast.as_ref().map(|t| t.text.clone()).unwrap_or_default();
        let shown = self.toast_shown.get_or_insert_with(|| (text.clone(), std::time::Instant::now()));
        if shown.0 != text {
            *shown = (text, std::time::Instant::now());
            return false;
        }
        if shown.1.elapsed() < SHOWN {
            return false;
        }
        w.toast = None;
        self.toast_shown = None;
        true
    }

    /// CON-44: the one time this project is asked about its docs tree.
    fn tick_first_start(&mut self, w: &mut frontend_tui::model::Workspace) {
        if std::mem::replace(&mut self.first_start_done, true) || !self.real {
            return;
        }
        let asks = config::data_dir().is_ok_and(|d| harness_session::first_start_asks(&d.to_string_lossy(), &self.root));
        if asks {
            let lines = vec!["This project has no docs/ and no .harness/. /init creates them, overwriting nothing, and the agent then keeps the documentation in step with its journal. This is asked only once; /init works any time.".to_string()];
            w.view_mut().transcript.push(frontend_tui::model::Item::Tips { label: "INITIALIZE THE PROJECT?".into(), lines });
        }
    }

    /// A prompt takes its answer only after this long on screen: see `PermissionView::locked`.
    fn tick_prompt(&mut self, w: &mut frontend_tui::model::Workspace) -> bool {
        const GRACE: std::time::Duration = std::time::Duration::from_millis(800);
        let Some(frontend_tui::model::Overlay::Permission(p)) = &mut w.overlay else {
            self.prompt_opened = None;
            return false;
        };
        if !p.locked {
            self.prompt_opened = None;
            return false;
        }
        if self.prompt_opened.get_or_insert_with(std::time::Instant::now).elapsed() < GRACE {
            return false;
        }
        p.locked = false;
        self.prompt_opened = None;
        true
    }

    fn tick_reload(&mut self, state: &mut frontend_tui::AppState, theme: &str) -> Result<bool> {
        use frontend_tui::model::{Item, Mode, Overlay};
        let Mode::Session(w) = &mut state.mode else { return Ok(false) };
        let note = |w: &mut frontend_tui::model::Workspace, text: String| {
            w.view_mut().transcript.push(Item::Tips { label: "RELOAD".into(), lines: text.lines().map(str::to_string).collect() });
        };
        let mut changed = false;
        if self.reload_asked.swap(false, std::sync::atomic::Ordering::SeqCst) && self.reloading.is_none() && !self.ready_to_swap {
            // The agent asked, unless the user did: then it hears how it went.
            let asked_by = self.sessions.reload_asked_by();
            self.reload_for = if std::mem::take(&mut self.reload_by_user) { None } else { Some(asked_by.unwrap_or(w.tabs[w.active].id)) };
            self.reloading = Some(reload::start_build());
            note(w, "Reloading…".to_string());
            changed = true;
        }
        if let Some(result) = self.reloading.as_ref().and_then(|r| r.try_recv().ok()) {
            self.reloading = None;
            changed = true;
            match result {
                Ok(built) => {
                    self.ready_to_swap = true;
                    self.installed_swap = built == reload::Built::Installed;
                    if self.installed_swap {
                        note(w, "Restarting on the installed binary: it is not a local build, so nothing is built (CON-129).".to_string());
                    }
                }
                Err(message) => {
                    note(w, format!("Nothing was swapped: {message}"));
                    if let Some(tab) = self.reload_for.take() {
                        if let Some(t) = w.tabs.iter_mut().find(|t| t.id == tab) {
                            t.view.generating = true;
                        }
                        self.sessions.inbound(tab, harness_api::HARNESS_LABEL.to_string(), format!("The build you asked for failed, and nothing was swapped: the harness is as it was.\n{message}"));
                    }
                }
            }
        }
        // CON-50: never during a model turn or a tool call, never over a permission prompt.
        let busy = w.tabs.iter().any(|t| t.view.generating) || matches!(w.overlay, Some(Overlay::Permission(_))) || !self.asks.is_empty();
        if !self.ready_to_swap || busy {
            return Ok(changed);
        }
        if self.swap_tried.is_some_and(|at| at.elapsed() < std::time::Duration::from_millis(200)) {
            return Ok(changed);
        }
        self.swap_tried = Some(std::time::Instant::now());
        let dir = config::data_dir()?;
        let tell = self.reload_for.and_then(|tab| w.tabs.iter().position(|t| t.id == tab));
        // Before the daemon goes: it knows the tabs' sessions.
        let handoff = reload::Handoff {
            tell,
            installed: self.installed_swap,
            active: w.active,
            theme: theme.to_string(),
            tabs: w
                .tabs
                .iter()
                .map(|t| reload::TabHandoff {
                    title: t.title.clone(),
                    session: self.sessions.session_of(t.id),
                    window: self.registered.get(&t.id).map(|r| r.window.clone()),
                    url: self.registered.get(&t.id).map(|r| r.url.clone()),
                    scroll: t.view.scroll,
                    draft: t.view.composer.text.clone(),
                    protocol: None,
                })
                .collect(),
        };
        // The daemon holds the custom handlers, so one of another build is replaced too when it is
        // idle, and the new process starts this build's. When other windows' runs are on in it, it
        // is left as it is: this window's reload never waits on them (CON-130, journal#848), and
        // the new process works with it, since it speaks the same protocol.
        if let Some(client) = harness_daemon::client::Client::find(&dir) {
            // This window's own run may be starting there before it shows here: that one it waits for.
            if let Some(window) = self.sessions.window_id()
                && client.conversation_op(&serde_json::json!({"window": window, "op": "window_busy"})).is_ok_and(|r| r["busy"] == true)
            {
                return Ok(changed);
            }
            if client.build().is_some_and(|b| b != harness_daemon::build_on_disk()) {
                let _ = client.shutdown_if_idle();
            }
        }
        let path = reload::write_handoff(&dir, &handoff)?;
        reload::swap(&path, theme)?;
        Ok(true)
    }

    /// What the daemon said reaches the view, or the agent.
    /// CON-131: a toast every time the connection to the daemon is lost and every time one is made,
    /// the first included.
    fn receive_connection(&mut self, state: &mut frontend_tui::AppState) -> bool {
        use harness_daemon::client::Connection;
        if self.connection.is_none() {
            let client = self.sessions.client().or_else(|| self.window_ids.values().next().map(|(c, _)| c.clone()));
            self.connection = client.map(|c| c.watch());
        }
        // Only a session shows toasts: on the start page nothing is taken, so what happened there,
        // the first connection included, shows on the first session view (journal#873).
        let frontend_tui::model::Mode::Session(w) = &mut state.mode else { return false };
        if let Some(why) = LOCAL_REASON.lock().expect("reason").take() {
            w.toast = Some(frontend_tui::model::Toast { kind: frontend_tui::model::InboundKind::System, from: "daemon".into(), text: format!("This window runs its conversations itself: {why}.") });
            return true;
        }
        let now_ms = chrono::Utc::now().timestamp_millis() as u64;
        // The reconnecting toast's bar pulses: it is drawn again on every turn of the loop.
        let mut changed = match &mut w.reconnecting {
            Some(r) => {
                r.now_ms = now_ms;
                true
            }
            None => false,
        };
        let Some(watch) = &self.connection else { return changed };
        let toast = |text: String| frontend_tui::model::Toast { kind: frontend_tui::model::InboundKind::System, from: "daemon".into(), text };
        for event in watch.try_iter().collect::<Vec<_>>() {
            changed = true;
            match event {
                Connection::Connected { pid, again } => {
                    w.reconnecting = None;
                    let which = format!("the daemon, pid {pid}");
                    let mut said = if again { format!("Reconnected to {which}.") } else { format!("Connected to {which}.") };
                    // Said with the first connection, which would cover a toast of its own (CON-183).
                    if !again && let Some(n) = self.callbacks_to_approve().filter(|n| *n > 0) {
                        said.push_str(&format!(" This project has {n} callback handler{} to approve: Settings > Callbacks.", if n == 1 { "" } else { "s" }));
                    }
                    // The shared daemon's binding, told once, is not covered by this toast.
                    if !again && let Some(note) = self.shared_note.take() {
                        said.push(' ');
                        said.push_str(&note);
                    }
                    w.toast = Some(toast(said));
                }
                Connection::Lost => {
                    w.reconnecting = Some(frontend_tui::model::Reconnecting { attempt: 0, reason: String::new(), now_ms });
                    let which = "the daemon".to_string();
                    w.toast = Some(toast(format!("Connection to {which} lost: trying again every 2 s.")));
                }
                Connection::Trying { attempt, reason } => {
                    w.reconnecting = Some(frontend_tui::model::Reconnecting { attempt, reason, now_ms });
                }
            }
        }
        changed
    }

    fn receive_daemon(&mut self, state: &mut frontend_tui::AppState) -> bool {
        use frontend_tui::model::{Item, Mode};
        use harness_daemon::WindowEvent;
        let events: Vec<_> = self.window_events.1.try_iter().collect();
        let any = !events.is_empty();
        let Mode::Session(w) = &mut state.mode else { return any };
        let now = local_time(chrono::Utc::now().timestamp_millis() as u64);
        let window_size = self.context_window;
        for (tab, event) in events {
            let Some(index) = w.tabs.iter().position(|t| t.id == tab) else { continue };
            match event {
                WindowEvent::Notification { label, text, .. } => {
                    if label == harness_api::TELEGRAM_LABEL {
                        w.toast = Some(frontend_tui::model::Toast { kind: frontend_tui::model::InboundKind::Telegram, from: "operator".into(), text: text.clone() });
                    }
                    w.tabs[index].view.generating = true;
                    self.sessions.inbound(tab, label, text);
                }
                WindowEvent::Journal { record } => {
                    let card = frontend_tui::live::journal_card(&record, &now);
                    w.journal.push(card.clone());
                    push_card(&mut w.tabs[index].view, Item::Journal(card), &now);
                }
                WindowEvent::Flow { map, instance, node, state, off_chart, path, run } => {
                    if let Some(run) = run {
                        let line = format!("Pass {instance} reached the end of {}: saved as run #{run} in .harness/debug/runs.sqlite, and the chart starts over.", map.title);
                        w.tabs[index].view.transcript.push(Item::Tips { label: "CYCLE SAVED".into(), lines: vec![line] });
                    }
                    let feed = self.feeds.entry(tab).or_insert_with(|| frontend_tui::live::Feed::new(local_time, window_size));
                    feed.flow(&mut w.tabs[index].view, &map, &instance, node, &state, off_chart, &path, &now, chrono::Utc::now().timestamp_millis() as u64);
                }
            }
        }
        any
    }

    fn new(script: Option<&str>) -> Result<Live> {
        let root = std::env::current_dir()?.to_string_lossy().into_owned();
        let settings = config::load()?.session;
        label_ollama(&settings);
        let context_chosen = settings.providers.get(&settings.provider).is_some_and(|row| row["context_chosen"] == true);
        let budget = settings.max_cost_usd.map_or("none".to_string(), |d| format!("${d:.2}"));
        let urls: std::sync::Arc<std::sync::Mutex<std::collections::HashMap<u64, String>>> = Default::default();
        let reload_asked: std::sync::Arc<std::sync::atomic::AtomicBool> = Default::default();
        let link_settings = settings.clone();
        let (factory, provider, model, context_window): (harness_session::Factory, String, String, u64) = match script {
            Some(name) => {
                harness_scenarios::setup(name).ok_or_else(|| anyhow!("unknown scenario {name:?} (run `multitool trace` for the list)"))?;
                let name = name.to_string();
                let factory: harness_session::Factory = std::sync::Arc::new(move |_, _| Ok(harness_scenarios::parts(harness_scenarios::setup(&name).expect("checked above"))));
                (factory, "scripted".into(), "scripted-1".into(), 200_000)
            }
            None => {
                let (provider, model, window) = (settings.provider.clone(), settings.model.clone(), settings.context_window());
                // A tab's agent is told its callback URL once the daemon gave it one.
                let urls = urls.clone();
                let note = std::sync::Arc::new(move |tab: u64| callback_note(&urls, tab));
                let host = host_for(note, reload_asked.clone(), selection_summary(&settings));
                (harness_session::with_host(settings, root.clone(), config::data_dir()?, host), provider, model, window)
            }
        };
        let local = harness_session::Sessions::new(factory, root.clone()).with_data_dir(&config::data_dir()?.to_string_lossy());
        // Everything goes through the daemon; a scripted run, or no daemon to be had, stays here.
        let remote = match script {
            Some(_) => None,
            None => {
                let opened = harness_daemon::own_program()
                    .map_err(|e| e.to_string())
                    .and_then(|program| harness_session::remote::daemon_for_this_build(&config::data_dir().map_err(|e| e.to_string())?, &program))
                    .and_then(|client| harness_session::remote::RemoteSessions::open(client, &root, &link_settings, reload_asked.clone()));
                match opened {
                    Ok(remote) => Some(remote),
                    Err(why) => {
                        // Said once on screen, never silent (CON-130).
                        *LOCAL_REASON.lock().expect("reason") = Some(why);
                        None
                    }
                }
            }
        };
        let live = Live { sessions: remote.map_or(harness_session::remote::SessionLink::Local(local), harness_session::remote::SessionLink::Remote), syncing: Default::default(), previous_adapter: None, linking: None, parked_workspace: None, resume_requested: false, reload_by_user: false, shared_note: None, reload_for: None, shown_up_to: Default::default(), held_inbound: Vec::new(), context_chosen, checks_shown: None, plan_cost: Default::default(), rebind_after: Default::default(), toast_shown: None, login_cancel: None, login_events: std::sync::mpsc::channel(), journal_checks: std::sync::mpsc::channel(), chat_jobs: std::sync::mpsc::channel(), chat_job_next: 1, plan_models: std::sync::mpsc::channel(), step_debug_tabs: Default::default(), window_ids: Default::default(), prompt_opened: None, first_start_done: false, feeds: Default::default(), room_tabs: Default::default(), asks: Default::default(), context_window, root, real: script.is_none(), recent: Vec::new(), provider, model, budget, urls, windows: Default::default(), window_events: std::sync::mpsc::channel(), registered: Default::default(), reload_asked, reloading: None, ready_to_swap: false, swap_tried: None, voice_download: None, voice_test: None, voice_devices: None, terminal_wanted: None, local_env: None, installed_swap: false, connection: None };
        // What its conversations do if this window is lost (CON-181): the daemon holds it.
        live.sessions.set_on_loss(behaviour_now().loss().0);
        Ok(live)
    }

    fn fresh_session(&self) -> frontend_tui::AppState {
        let mut state = live_session(&self.provider, &self.model, &self.budget);
        if let frontend_tui::model::Mode::Session(w) = &mut state.mode {
            w.callbacks = Some(self.callbacks_page());
            w.telegram = Some(self.telegram_page());
            w.voice = Some(self.voice_page());
            w.memory = Some(self.memory_page());
            w.tools = Some(self.tools_page(String::new()));
            w.journal_issues = Some(self.journal_issues_page(String::new()));
            w.games = Some(games_page(String::new()));
            w.pipelines = Some(pipelines_page(&self.root, String::new()));
            w.team = team_page(&self.root, String::new());
            w.chats = Some(chats_page(&self.root, String::new()));
            w.skills = Some(harness_session::skills::skills(&self.root, harness_session::skills::users_skills_dir().as_deref()).into_iter().map(|s| (s.name, s.description, s.from.to_string())).collect());
            w.protocols = Some(protocol_list(&self.root));
            w.protocols_page = Some(self.protocols_page(w.tabs.get(w.active).and_then(|t| self.sessions.session_of(t.id)), String::new()));
            w.policy = Some(self.policy_page(String::new()));
            w.profiles = Some(self.profiles_page(String::new()));
            if w.auth.is_none() {
                w.auth = Some(self.auth_page(None));
            }
        }
        state
    }

    /// The project's callback handlers that could run and wait for the user's approval (CON-183).
    fn callbacks_to_approve(&self) -> Option<usize> {
        let found = harness_daemon::project_callbacks::found(&self.root);
        if found.is_empty() {
            return Some(0);
        }
        let trust = harness_daemon::project_callbacks::Trust::load(&config::data_dir().ok()?.join("daemon"));
        Some(found.iter().filter(|f| f.problem.is_none() && trust.standing(&self.root, f) != harness_daemon::project_callbacks::Standing::Approved).count())
    }

    /// A project callback op of the daemon for a tab's conversation (CON-183).
    fn project_callback_op(&self, tab: u64, mut op: serde_json::Value) -> Result<serde_json::Value, String> {
        let window = self.sessions.window_id().ok_or("this window is not in the daemon")?;
        let client = config::data_dir().ok().and_then(|d| harness_daemon::client::Client::find(&d)).ok_or("the daemon is not running")?;
        op["window"] = serde_json::json!(window);
        op["tab"] = serde_json::json!(tab);
        op["root"] = serde_json::json!(self.root);
        let said = client.conversation_op(&op)?;
        match said["error"].as_str() {
            Some(e) => Err(e.to_string()),
            None => Ok(said),
        }
    }

    /// The tab's project callbacks into the Callbacks tab, with a toast of what was just done.
    fn project_callbacks(&self, w: &mut frontend_tui::model::Workspace, tab: u64, note: Option<String>) {
        let (rows, status, url) = match self.project_callback_op(tab, serde_json::json!({"op": "project_callbacks"})) {
            Ok(said) => {
                let rows = said["callbacks"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|c| frontend_tui::model::ProjectCallbackRow {
                        name: c["name"].as_str().unwrap_or_default().to_string(),
                        description: c["description"].as_str().unwrap_or_default().to_string(),
                        types: c["types"].as_array().into_iter().flatten().filter_map(|t| t.as_str().map(str::to_string)).collect(),
                        standing: c["standing"].as_str().unwrap_or("unapproved").to_string(),
                        subscribed: c["subscribed"].as_str().unwrap_or("no").to_string(),
                        problem: c["problem"].as_str().map(str::to_string),
                        handler: c["handler"].as_str().unwrap_or_default().to_string(),
                    })
                    .collect();
                (rows, note.clone().unwrap_or_default(), said["url"].as_str().unwrap_or_default().to_string())
            }
            Err(e) => (Vec::new(), format!("Project callbacks not read: {e}"), String::new()),
        };
        for page in w.callbacks.iter_mut().chain(match &mut w.overlay {
            Some(frontend_tui::model::Overlay::Settings(s)) => Some(&mut s.callbacks),
            _ => None,
        }) {
            page.project = rows.clone();
            page.project_status = status.clone();
            page.project_url = url.clone();
            page.cursor = page.cursor.min(page.rows().saturating_sub(1));
        }
        if let Some(note) = note {
            w.toast = Some(frontend_tui::overlay::system_toast(&note));
        }
    }

    /// What the settings' Callbacks tab shows: this project's files and this build's handlers.
    fn callbacks_page(&self) -> frontend_tui::model::CallbacksPage {
        use frontend_tui::model::{CallbacksPage, ConditionRow, CustomRow};
        let project = harness_daemon::conditions::read_project(&self.root).unwrap_or_default();
        let client = config::data_dir().ok().and_then(|d| harness_daemon::client::Client::find(&d));
        let handlers = client.as_ref().and_then(|c| c.handlers().ok()).unwrap_or_default();
        let mut standard = frontend_tui::overlay::standard_rows();
        for row in &mut standard {
            // Any handler of this build can stand in for a standard type.
            for (name, _) in &handlers {
                row.implementations.insert(row.implementations.len() - 1, name.clone());
            }
            if let Some(chosen) = project.handlers.get(&row.name).and_then(|h| row.implementations.iter().position(|i| i == h)) {
                row.chosen = chosen;
            }
        }
        let conditions = harness_daemon::conditions::read_configs(&self.root)
            .unwrap_or_default()
            .into_iter()
            .map(|c| {
                let window = c.within_s.map_or(String::new(), |s| format!(" in {s} s"));
                let rule = format!("{} signal(s){window}, {} s quiet", c.at_least, c.cooldown_s);
                ConditionRow { on: !project.disabled.contains(&c.name), name: c.name, listens_to: c.on, rule, policy: c.policies.join(", ") }
            })
            .collect();
        let custom = handlers
            .iter()
            .filter(|(_, types)| !types.is_empty())
            .map(|(name, types)| CustomRow { name: name.clone(), implementation: types.join(", "), on: !project.disabled.contains(name) })
            .collect();
        let daemon = client.map_or("not running".to_string(), |c| format!("running on 127.0.0.1:{}", c.port()));
        CallbacksPage { standard, custom, conditions, daemon, cursor: 0, open: None, ..Default::default() }
    }

    fn voice_page(&self) -> frontend_tui::model::VoicePage {
        let voice = config::load().map(|c| c.voice).unwrap_or_default();
        let data = config::data_dir().ok();
        let chosen = voice.chosen();
        let models = harness_speech::MODELS.iter().map(|m| frontend_tui::model::VoiceModel { engine: m.engine.id().to_string(), name: m.name.to_string(), size: m.size.to_string(), there: data.as_ref().is_some_and(|d| harness_speech::model_present(d, *m)) }).collect();
        let runtime_size = (!data.as_ref().is_some_and(|d| harness_speech::runtime_present(d))).then(|| harness_speech::RUNTIME_SIZE.to_string());
        let device = voice.device.clone().map(|id| frontend_tui::model::VoiceDevice { name: voice.device_name.clone().unwrap_or_else(|| id.clone()), id });
        frontend_tui::model::VoicePage { engine: chosen.map(|m| m.engine.id().to_string()), model: chosen.map_or(String::new(), |m| m.name.to_string()), models, runtime_size, device, ..Default::default() }
    }

    /// Moves a speech download along on the page.
    fn tick_voice_download(&mut self, w: &mut frontend_tui::model::Workspace) -> bool {
        let Some(progress) = &self.voice_download else { return false };
        let (how_far, end) = {
            let mut p = progress.lock().expect("download");
            (p.how_far.clone(), p.end.take())
        };
        if end.is_none() {
            let Some(frontend_tui::model::Overlay::Settings(s)) = &mut w.overlay else { return false };
            let changed = s.voice.downloading.as_deref() != Some(how_far.as_str());
            s.voice.downloading = Some(how_far);
            return changed;
        }
        self.voice_download = None;
        // A channel that started without it hears notes from now on.
        if let Some(client) = config::data_dir().ok().and_then(|d| harness_daemon::client::Client::find(&d)) {
            let _ = client.telegram_reload();
        }
        let fresh = self.voice_page();
        if let Some(frontend_tui::model::Overlay::Settings(s)) = &mut w.overlay {
            s.voice.models = fresh.models.clone();
            s.voice.runtime_size = fresh.runtime_size.clone();
            s.voice.downloading = None;
            s.voice.status = match end {
                Some(Ok(())) => "Downloaded.".to_string(),
                Some(Err(why)) => why,
                None => String::new(),
            };
        }
        w.voice = Some(fresh);
        true
    }

    /// What the system listed reaches the open dropdown.
    fn tick_voice_devices(&mut self, w: &mut frontend_tui::model::Workspace) -> bool {
        let Some(asked) = &self.voice_devices else { return false };
        let Some(found) = asked.lock().expect("devices").take() else { return false };
        self.voice_devices = None;
        let Some(frontend_tui::model::Overlay::Settings(s)) = &mut w.overlay else { return false };
        s.voice.devices = found.list.into_iter().map(|d| frontend_tui::model::VoiceDevice { id: d.id, name: d.name }).collect();
        s.voice.default_device = found.default;
        // The list may have got shorter under the highlight.
        s.voice.menu = s.voice.menu.map(|at| at.min(s.voice.devices.len()));
        true
    }

    /// The settings' test: the level while the microphone is on, then the words.
    fn tick_voice_test(&mut self, w: &mut frontend_tui::model::Workspace) -> bool {
        use frontend_tui::model::VoiceTest;
        let Some(test) = &mut self.voice_test else { return false };
        let Some(frontend_tui::model::Overlay::Settings(s)) = &mut w.overlay else {
            // The settings closed: the microphone goes off with them.
            self.voice_test = None;
            return false;
        };
        if let Some(recording) = &test.recording {
            if !recording.finished() {
                let now = VoiceTest::Listening { level: recording.level(), seconds: recording.seconds() };
                let changed = s.voice.test != now;
                // A press of Enter is on its way here as a stop, not to be drawn over.
                if matches!(s.voice.test, VoiceTest::Listening { .. }) {
                    s.voice.test = now;
                }
                return changed;
            }
            s.voice.test = VoiceTest::Hearing;
            self.stop_voice_test();
            return true;
        }
        let Some(result) = test.heard.lock().expect("heard").take() else { return false };
        self.voice_test = None;
        match result {
            Ok(words) => s.voice.test = VoiceTest::Heard(words),
            Err(why) => {
                s.voice.test = VoiceTest::Idle;
                s.voice.status = why;
            }
        }
        true
    }

    /// The microphone off, and what it heard to the engine, off the window's thread.
    fn stop_voice_test(&mut self) {
        let Some(test) = &mut self.voice_test else { return };
        let Some(recording) = test.recording.take() else { return };
        let (model, heard) = (test.model, test.heard.clone());
        let Ok(data) = config::data_dir() else { return };
        std::thread::spawn(move || {
            let samples = recording.stop();
            let result = harness_speech::transcribe_samples(&data, model, &samples);
            *heard.lock().expect("heard") = Some(result);
        });
    }

    fn hook_places(&self, session_id: Option<String>) -> harness_session::message_hooks::HookPlaces {
        let data_dir = config::data_dir().unwrap_or_else(|_| std::env::temp_dir().join("harness-multitool"));
        let sid = session_id;
        harness_session::message_hooks::HookPlaces::from_env(
            &|name| std::env::var(name).ok(),
            &self.root,
            data_dir,
            None,
            std::sync::Arc::new(move || sid.clone()),
        )
    }

    /// The Protocols tab (CON-242 amended): persisted hooks across session/project/global +
    /// unattached library protocols available to toggle on.
    fn protocols_page(&self, session_id: Option<String>, status: String) -> frontend_tui::model::ProtocolsPage {
        let places = self.hook_places(session_id);
        let mut rows: Vec<frontend_tui::model::ProtocolRow> = places
            .load_all()
            .into_iter()
            .map(|(scope, h)| frontend_tui::model::ProtocolRow {
                name: h.name,
                event: h.event.as_str().to_string(),
                scope: scope.as_str().to_string(),
                enabled: h.enabled,
                protocol: h.protocol,
                text: h.text.unwrap_or_default(),
                matcher: h.matcher.unwrap_or_default(),
                attached: true,
            })
            .collect();
        let users = harness_session::protocols::users_dir(&|name| std::env::var(name).ok());
        for found in harness_session::protocols::library(&self.root, users.as_deref()) {
            let pname = found.protocol.name.clone();
            if rows.iter().any(|r| r.name == pname || r.protocol.as_deref() == Some(pname.as_str())) {
                continue;
            }
            rows.push(frontend_tui::model::ProtocolRow {
                name: pname.clone(),
                event: "on-start".to_string(),
                scope: "session".to_string(),
                enabled: false,
                protocol: Some(pname),
                text: found.protocol.title,
                matcher: String::new(),
                attached: false,
            });
        }
        frontend_tui::model::ProtocolsPage { rows, status, ..Default::default() }
    }

    /// The Policy tab (CON-252): Zero Trust mode, approver, on_danger, reviewer model, plan_first.
    fn policy_page(&self, status: String) -> frontend_tui::model::PolicyPage {
        let session = config::load().map(|c| c.session).unwrap_or_default();
        let zt = session.zero_trust;
        frontend_tui::model::PolicyPage {
            zero_trust_enabled: zt.is_active(),
            approver: if zt.mode == harness_api::ZeroTrustMode::Human { "human".into() } else { "reviewer".into() },
            on_danger: zt.on_danger.as_str().to_string(),
            reviewer_provider: zt.reviewer_provider.unwrap_or_default(),
            reviewer_model: zt.reviewer_model.unwrap_or_default(),
            plan_first: session.plan_first.unwrap_or_else(|| "remind".into()),
            cursor: 0,
            editing: false,
            status,
        }
    }

    /// The Profiles tab as the profiles stand now (CON-125), with a line to say.
    fn profiles_page(&self, status: String) -> frontend_tui::model::ProfilesPage {
        let current = config::current();
        let rows = match config::overview() {
            Ok(lines) => lines
                .into_iter()
                .map(|l| frontend_tui::model::ProfileRow {
                    current: l.name == current,
                    folder: config::profile_dir(&l.name).map(|d| d.display().to_string()).unwrap_or_default(),
                    name: l.name,
                    provider: l.provider,
                    model: l.model,
                    claude: l.claude,
                    chatgpt: l.chatgpt,
                    kind: l.kind,
                    claude_account: l.claude_account,
                    agy: l.agy,
                    agy_account: l.agy_account,
                })
                .collect(),
            Err(e) => return frontend_tui::model::ProfilesPage { status: format!("The profiles cannot be read: {e:#}"), ..Default::default() },
        };
        frontend_tui::model::ProfilesPage { rows, status, ..Default::default() }
    }

    /// Use (CON-127): this window, every tab in it and the next bare start move onto `name`.
    fn use_profile(&mut self, w: &mut frontend_tui::model::Workspace, name: &str) -> Result<()> {
        let env = config::environment_for(harness_session::this_environment(), name)?;
        self.sessions.set_environment(env.clone()).map_err(|e| anyhow!(e))?;
        // Sessions this window runs itself take the profile's environment from the factory (journal#824).
        self.local_env = Some(std::sync::Arc::new(env));
        config::switch(name)?;
        // The next bare start runs on it too (CON-127).
        config::keep(name)?;
        let c = config::load()?;
        self.provider = c.session.provider.clone();
        self.model = c.session.model.clone();
        self.rebuild_factory(c.session)?;
        let label = profile_label();
        // A tab nothing was said in has no session yet: it opens on the new profile, its adapter and model.
        let unstarted = |t: &frontend_tui::model::Tab| !t.view.transcript.iter().any(|i| matches!(i, frontend_tui::model::Item::Turn { .. } | frontend_tui::model::Item::Tool(_) | frontend_tui::model::Item::Inbound(_)));
        for t in w.tabs.iter_mut() {
            frontend_tui::live::set_status(&mut t.view, "PROFILE", &label);
            if unstarted(t) {
                frontend_tui::live::set_status(&mut t.view, "ADAPTER", &self.provider);
                frontend_tui::live::set_status(&mut t.view, "MODEL", &self.model);
            }
        }
        // Every started tab moves too, whatever its adapter (CON-127): its session starts again by
        // its id on the factory that now has this profile's sign-ins, history and all; one whose run
        // is on moves when that run ends. It keeps its own adapter and model.
        for t in &w.tabs {
            if t.view.generating || !self.sessions.rebind(t.id) {
                self.rebind_after.insert(t.id);
            }
        }
        // Every settings page is the new profile's from now on, the open window included (journal#791).
        self.refresh_pages(w);
        Ok(())
    }

    /// The settings pages read again from this window's profile; an open settings window is drawn
    /// again from them, on the section it was on.
    fn refresh_pages(&mut self, w: &mut frontend_tui::model::Workspace) {
        // Keep shared OS-keyring `agy` model choices visible until the fresh `fetch_models()` pass returns.
        let kept_agy = w
            .auth
            .as_ref()
            .and_then(|a| a.provider_models.iter().find(|(p, _)| p == frontend_tui::model::AGY_PROVIDER).cloned());
        let mut auth = self.auth_page(None);
        if let Some(agy_entry) = kept_agy {
            auth.provider_models.push(agy_entry);
        }
        w.auth = Some(auth);
        self.fetch_models();
        w.memory = Some(self.memory_page());
            w.tools = Some(self.tools_page(String::new()));
            w.journal_issues = Some(self.journal_issues_page(String::new()));
            w.games = Some(games_page(String::new()));
            w.pipelines = Some(pipelines_page(&self.root, String::new()));
            w.team = team_page(&self.root, String::new());
            w.chats = Some(chats_page(&self.root, String::new()));
            w.skills = Some(harness_session::skills::skills(&self.root, harness_session::skills::users_skills_dir().as_deref()).into_iter().map(|s| (s.name, s.description, s.from.to_string())).collect());
            w.protocols = Some(protocol_list(&self.root));
        if let Some(frontend_tui::model::Overlay::Settings(s)) = &w.overlay {
            let (section, focus, profiles) = (s.section, s.focus, s.profiles.clone());
            let mut fresh = frontend_tui::overlay::settings_for(w);
            (fresh.section, fresh.focus, fresh.profiles) = (section, focus, profiles);
            // On the Provider page the cursor starts on the profile's own adapter.
            fresh.cursor = fresh.provider;
            w.overlay = Some(frontend_tui::model::Overlay::Settings(fresh));
        }
    }

    /// The Journal page of this window's project (ADR 0028) from its files alone: gh is asked only by
    /// a check, off the window's thread, since it goes over the network (CON-132).
    fn journal_issues_page(&self, status: String) -> frontend_tui::model::JournalPage {
        journal_page_for(&self.root, status, false)
    }

    /// Checks gh for the Journal page on a thread of its own; the page comes back by journal_checks.
    fn check_journal_issues(&self, status: String) {
        let (root, sender) = (self.root.clone(), self.journal_checks.0.clone());
        std::thread::spawn(move || {
            let mut page = journal_page_for(&root, status, true);
            page.preserve_draft = true;
            let _ = sender.send(page);
        });
    }

    /// What a check of gh found reaches the Journal page, its cursor kept.
    /// The window quits: the way it leaves its conversations, asked or set, goes to the daemon,
    /// and a remembered choice becomes 'On exit' (CON-181).
    fn leave_now(&mut self, state: &mut frontend_tui::AppState) {
        let frontend_tui::model::Mode::Session(w) = &mut state.mode else { return };
        let Some(at) = w.outbox.iter().rposition(|o| matches!(o, frontend_tui::model::Outgoing::Leave { .. })) else { return };
        let frontend_tui::model::Outgoing::Leave { mode, remember } = w.outbox.remove(at) else { return };
        let Some(leave) = harness_session::remote::Leave::parse(&mode) else { return };
        if remember {
            let _ = config::load().and_then(|mut c| {
                c.behaviour.on_exit = Some(mode.clone());
                config::save(&c)
            });
        }
        self.sessions.leave(leave);
    }

    /// A Chats tab's dump or load: its progress moves its toast (CON-172); when it has finished the
    /// toast goes, the page shows the outcome with its list read again, and a toast says it when
    /// the Chats page is not open.
    fn tick_chat_jobs(&mut self, w: &mut frontend_tui::model::Workspace) -> bool {
        let mut changed = false;
        while let Ok(job) = self.chat_jobs.1.try_recv() {
            changed = true;
            match job {
                ChatJob::Progress { job, done, total } => {
                    if let Some(m) = w.archiving.iter_mut().find(|m| m.tab == job) {
                        (m.done, m.total) = (done, total);
                    }
                }
                ChatJob::Picked(picked) => {
                    if let Some(frontend_tui::model::Overlay::Settings(s)) = &mut w.overlay {
                        s.chats.picking = false;
                    }
                    if let Some(page) = &mut w.chats {
                        page.picking = false;
                    }
                    match picked {
                        file_picker::Picked::Path(path) => self.start_chat_load(w, path.to_string_lossy().into_owned()),
                        file_picker::Picked::Cancelled => self.chats_status(w, "No archive chosen.".to_string(), false),
                        // No picker here: the in-window list of archives instead.
                        file_picker::Picked::Unavailable(why) => self.chats_status(w, format!("{why}. Choose from the list, or type a path."), true),
                    }
                }
                ChatJob::Done { job, said } => {
                    w.archiving.retain(|m| m.tab != job);
                    let page = chats_page(&self.root, said.clone());
                    let on_chats = match &mut w.overlay {
                        Some(frontend_tui::model::Overlay::Settings(s)) => {
                            let cursor = s.chats.cursor.min(page.rows.len().saturating_sub(1));
                            let opened = s.chats.opened.filter(|&i| i < page.rows.len());
                            s.chats = frontend_tui::model::ChatsPage { cursor, opened, picking: s.chats.picking, ..page.clone() };
                            s.sections.get(s.section).is_some_and(|n| n == frontend_tui::overlay::CHATS_SECTION)
                        }
                        _ => false,
                    };
                    if !on_chats {
                        w.toast = Some(frontend_tui::overlay::system_toast(&said));
                    }
                    w.chats = Some(page);
                }
            }
        }
        changed
    }

    /// The Chats page says `said`; with `list`, it opens its in-window list of archives (CON-173).
    fn chats_status(&mut self, w: &mut frontend_tui::model::Workspace, said: String, list: bool) {
        let fresh = chats_page(&self.root, said);
        for page in [w.overlay.as_mut().and_then(|o| if let frontend_tui::model::Overlay::Settings(s) = o { Some(&mut s.chats) } else { None }), w.chats.as_mut()].into_iter().flatten() {
            page.status.clone_from(&fresh.status);
            page.archives.clone_from(&fresh.archives);
            if list {
                page.loading = true;
                page.load_cursor = 0;
            }
        }
    }

    /// A load of the Chats tab, with its toast (CON-172).
    fn start_chat_load(&mut self, w: &mut frontend_tui::model::Workspace, path: String) {
        let root = self.root.clone();
        let file = if std::path::Path::new(&path).is_absolute() { std::path::PathBuf::from(&path) } else { std::path::Path::new(&root).join(&path) };
        let shown = file.file_name().map_or_else(|| path.clone(), |n| n.to_string_lossy().into_owned());
        self.start_chat_job(w, format!("Loading {shown}"), move |progress| match config::data_dir() {
            Ok(data) => match harness_session::chat_archive::load_progress(&data.to_string_lossy(), &root, &file, &harness_session::chat_archive::LoadOptions { name: None }, progress) {
                Ok(l) => format!("Loaded {} as {}: paths moved from {}; journal {} written, {} already here; {} proof files written. It is on the start page.", l.name, l.session, l.moved_from, l.journal_written, l.journal_merged, l.proofs_written),
                Err(e) => format!("Not loaded: {e}"),
            },
            Err(e) => format!("Not loaded: {e}"),
        });
    }

    /// Starts a dump or a load of the Chats tab off the window's thread, with its toast (CON-172).
    fn start_chat_job(&mut self, w: &mut frontend_tui::model::Workspace, what: String, run: impl FnOnce(&dyn Fn(u64, u64)) -> String + Send + 'static) {
        let job = self.chat_job_next;
        self.chat_job_next += 1;
        let now_ms = chrono::Utc::now().timestamp_millis() as u64;
        w.archiving.push(frontend_tui::model::Moving { tab: job, what, bytes: true, now_ms, ..Default::default() });
        let sender = self.chat_jobs.0.clone();
        std::thread::spawn(move || {
            let progress = |done, total| {
                let _ = sender.send(ChatJob::Progress { job, done, total });
            };
            let said = run(&progress);
            let _ = sender.send(ChatJob::Done { job, said });
        });
    }

    fn tick_journal_checks(&mut self, w: &mut frontend_tui::model::Workspace) -> bool {
        let mut changed = false;
        while let Ok(page) = self.journal_checks.1.try_recv() {
            changed = true;
            if let Some(frontend_tui::model::Overlay::Settings(s)) = &mut w.overlay {
                let prev = &s.journal;
                let cursor = prev.cursor;
                if page.preserve_draft {
                    let prev_name = prev.selected_adapter_name();
                    let adapter_index = page
                        .adapters
                        .iter()
                        .position(|a| a.name == prev_name)
                        .unwrap_or(page.adapter_index);
                    let adapter_has_password = page
                        .adapters
                        .get(adapter_index)
                        .map_or(page.adapter_has_password, |a| a.has_password);
                    s.journal = frontend_tui::model::JournalPage {
                        cursor,
                        editing: prev.editing,
                        typed: prev.typed.clone(),
                        adapter_index,
                        adapter_url: prev.adapter_url.clone(),
                        adapter_database: prev.adapter_database.clone(),
                        adapter_user: prev.adapter_user.clone(),
                        adapter_password: prev.adapter_password.clone(),
                        adapter_has_password,
                        preserve_draft: false,
                        ..page.clone()
                    };
                } else {
                    s.journal = frontend_tui::model::JournalPage { cursor, preserve_draft: false, ..page.clone() };
                }
            }
            let mut clean = page;
            clean.preserve_draft = false;
            w.journal_issues = Some(clean);
        }
        changed
    }

    /// Saves the Journal page for this project; turning sending on queues its open todos (ADR 0028, CON-143).
    #[allow(clippy::too_many_arguments)]
    fn save_journal_issues(
        &self,
        tracker: &str,
        gh_dir: &str,
        place: &str,
        site_url: &str,
        email: &str,
        token: &str,
        enabled: bool,
        public_ok: bool,
    ) -> Result<String, String> {
        use harness_daemon::trackers;
        let data = config::data_dir().map_err(|e| e.to_string())?.to_string_lossy().into_owned();
        let folder = harness_session::tracker_folder(&data, &self.root);
        let mut settings = trackers::read_settings(&folder);
        let was = settings.enabled;
        settings.tracker = Some(tracker.to_string());
        settings.gh_config_dir = (!gh_dir.trim().is_empty()).then(|| std::path::PathBuf::from(gh_dir.trim()));
        if tracker != "github" {
            settings.place = (!place.trim().is_empty()).then(|| place.trim().to_string());
        }
        if tracker == "jira" {
            settings.site_url = (!site_url.trim().is_empty()).then(|| site_url.trim().to_string());
            settings.email = (!email.trim().is_empty()).then(|| email.trim().to_string());
        }
        if !token.trim().is_empty() {
            trackers::write_token(&folder, token).map_err(|e| e.to_string())?;
        }
        settings.enabled = enabled;
        settings.public_ok = public_ok;
        trackers::write_settings(&folder, &settings).map_err(|e| e.to_string())?;
        if enabled && !was {
            let todos = harness_session::open_todos(&data, &self.root)?;
            for id in &todos {
                trackers::enqueue(&folder, &trackers::Item { root: self.root.clone(), action: trackers::Action::Open { id: *id } }).map_err(|e| e.to_string())?;
            }
            return Ok(format!("Saved for this project: on, {} open todos queued.", todos.len()));
        }
        Ok(format!("Saved for this project: {}.", if enabled { "on" } else { "off" }))
    }

    /// Settings > Tools: the Chrome bridge status and MCP servers found for the own loop (CON-201, CON-233, CON-237).
    fn tools_page(&self, status: String) -> frontend_tui::model::ToolsPage {
        let settings = config::load().map(|c| c.session).unwrap_or_default();
        let data = config::data_dir().unwrap_or_default();
        let rows = harness_session::mcp_rows(&settings, &self.root, &data, &|name| std::env::var(name).ok());
        let servers = rows.into_iter().map(|r| frontend_tui::model::McpServerRow { name: r.name, source: r.source, on: r.on, tools: r.tools }).collect();
        let snap = chrome::status_snapshot(&data);
        let chrome = frontend_tui::model::ChromeBridgeView {
            installed: snap.installed,
            connected: snap.connected,
            extension_version: snap.extension_version,
            tabs_count: snap.tabs_count,
            ext_dir: snap.ext_dir,
        };
        frontend_tui::model::ToolsPage { chrome, servers, status, cursor: 0 }
    }

    /// What the daemon says of a room of the orchestrator in `master` (CON-203): opened, a
    /// message, closed. A room is a tab of the orchestra's group, marked (R), that shows its feed.
    fn room_event(&mut self, w: &mut frontend_tui::model::Workspace, master: u64, event: &serde_json::Value) {
        use frontend_tui::model::{Inbound, InboundKind, Item};
        match event["kind"].as_str() {
            Some("room_open") => {
                let room = &event["room"];
                let (id, topic) = (room["room"].as_str().unwrap_or_default().to_string(), room["topic"].as_str().unwrap_or("room").to_string());
                let was = w.tabs[w.active].id;
                frontend_tui::debug::open_tab(w, &topic);
                let Some(mut opened) = w.tabs.pop() else { return };
                opened.view.orchestra = Some("room".to_string());
                opened.view.background.clear();
                let members: Vec<String> = room["members"].as_array().map(|a| a.iter().filter_map(|m| m.as_str().map(str::to_string)).collect()).unwrap_or_default();
                let mut lines = vec![format!("Room {id}: a group chat of agents (CON-203). Every message reaches every member."), format!("Members: {}", members.join(", "))];
                if let Some(goal) = room["goal"].as_str().filter(|g| !g.is_empty()) {
                    lines.push(format!("Goal: {goal}"));
                }
                lines.push("What you type here goes to every member as your words. /room close closes the room.".into());
                opened.view.transcript = vec![Item::Tips { label: format!("ROOM · {topic}"), lines }];
                self.room_tabs.insert(opened.id, id);
                let mut at = w.tabs.iter().position(|t| t.id == master).map_or(w.tabs.len(), |i| i + 1);
                while w.tabs.get(at).is_some_and(|t| matches!(t.view.orchestra.as_deref(), Some("slave" | "room"))) {
                    at += 1;
                }
                w.tabs.insert(at, opened);
                w.active = w.tabs.iter().position(|t| t.id == was).unwrap_or(0);
            }
            Some("room_message") => {
                let room = event["room"].as_str().unwrap_or_default();
                let Some(tab) = self.room_tabs.iter().find(|(_, r)| r.as_str() == room).map(|(t, _)| *t) else { return };
                let active = w.tabs[w.active].id;
                let Some(t) = w.tabs.iter_mut().find(|t| t.id == tab) else { return };
                let m = &event["message"];
                let author = m["author_nick"].as_str().unwrap_or_default();
                let to = m["to_nick"].as_str().map(|to| format!(" → {to}")).unwrap_or_default();
                let from = format!("#{} {}{to}", m["n"], if author == harness_session::rooms::USER { "you" } else { author });
                let time = chrono::Local::now().format("%H:%M").to_string();
                t.view.transcript.push(Item::Inbound(Inbound { kind: InboundKind::Agent { session: String::new(), route: None }, from, time, text: m["text"].as_str().unwrap_or_default().to_string() }));
                if active != tab {
                    t.mark = frontend_tui::model::TabMark::Unread(match t.mark {
                        frontend_tui::model::TabMark::Unread(n) => n + 1,
                        _ => 1,
                    });
                }
            }
            Some("room_closed") => {
                let room = event["room"].as_str().unwrap_or_default();
                if let Some(tab) = self.room_tabs.iter().find(|(_, r)| r.as_str() == room).map(|(t, _)| *t)
                    && let Some(t) = w.tabs.iter_mut().find(|t| t.id == tab)
                {
                    t.view.transcript.push(Item::Tips { label: "ROOM CLOSED".into(), lines: vec![event["text"].as_str().unwrap_or("The room is closed.").to_string()] });
                }
            }
            _ => {}
        }
    }

    fn memory_page(&self) -> frontend_tui::model::MemoryPage {
        let (map_max_nodes, broken) = config::map_limit();
        frontend_tui::model::MemoryPage { map_max_nodes, search_max_linked: config::search_page(), status: broken.unwrap_or_default(), ..Default::default() }
    }

    fn telegram_page(&self) -> frontend_tui::model::TelegramPage {
        let file = config::load().map(|c| c.telegram).unwrap_or_default();
        frontend_tui::model::TelegramPage { token_saved: file.token.is_some(), users: file.allowed_users.iter().map(i64::to_string).collect::<Vec<_>>().join(", "), status: telegram_status(), ..Default::default() }
    }

    fn reload_daemon(&self) -> String {
        let reply = config::data_dir().ok().and_then(|d| harness_daemon::client::Client::find(&d)).map(|c| c.reload());
        match reply {
            Some(Ok(_)) => "The daemon read the project's callback files again.".to_string(),
            Some(Err(e)) => format!("The daemon did not reload: {e}"),
            None => "The daemon is not running; it will read the files when it starts.".to_string(),
        }
    }

    /// Saves the choice and makes it the base of new sessions. A running session keeps its model.
    /// The sign-in state as things stand, keeping what the user is doing on it.
    /// External CLI account probes (`claude`, `codex`, `agy` — ~1.8s total) run only when `keep`
    /// is `None` (fresh start, profile switch, or CLI login/logout), never on routine in-window
    /// model-list arrivals or setting saves (`CON-132`, journal#2539).
    fn auth_page(&self, keep: Option<frontend_tui::model::AuthPage>) -> frontend_tui::model::AuthPage {
        let probe_clis = keep.is_none();
        let mut page = keep.unwrap_or_default();
        let loaded = config::load().ok();
        let session = loaded.as_ref().map(|c| c.session.clone()).unwrap_or_default();
        let keys = harness_auth_apikey::ApiKeyAuth::new(|name| std::env::var(name).ok(), &serde_json::json!(session.auth));
        page.keys = ["Anthropic API", "OpenAI-compatible", "Ollama", "Local"].iter().map(|row| (row.to_string(), keys.source(&provider_id(row)))).collect();
        page.delegate = cfg!(feature = "claude-code");
        // A row not there yet starts in the user's own environment, asking permissions.
        page.delegate_row = session.providers.get("claude-code").map_or((true, false), |row| (row["environment"] == "user", row["permissions"] == "skip"));
        page.contexts = session.providers.iter().filter(|(_, row)| row["context_chosen"] == true).filter_map(|(id, row)| Some((id.clone(), row["context_window"].as_u64()?))).collect();
        page.prompt_load = session.prompt_load;
        page.hooks_off = session.hooks_off.clone();
        page.ollama_url = provider_base_url(&session, "ollama");
        page.own_loop_skip = session
            .providers
            .get(&session.provider)
            .filter(|_| !matches!(session.provider.as_str(), "claude-code" | "codex" | "agy" | "opencode"))
            .and_then(|row| row.get("permissions"))
            .and_then(|v| v.as_str())
            .map(|s| s == "skip")
            .or_else(|| {
                session
                    .providers
                    .get("ollama")
                    .and_then(|row| row.get("permissions"))
                    .and_then(|v| v.as_str())
                    .map(|s| s == "skip")
            })
            .unwrap_or(session.delegate_skip);
        if let Ok(dir) = config::data_dir() {
            (page.signed_in, page.plan_status) = harness_auth_chatgpt::status(&harness_session_store(&dir));
        }
        page.pending = self.login_cancel.is_some();
        // This window's profile and its own Claude Code sign-in (journal#791).
        page.profile = config::current();
        // Antigravity (`agy`) CLI row toggles from config; User sessions skip permission prompts by default unless `"ask"`.
        page.agy_row = session.providers.get("agy").map_or((true, true), |row| {
            let ask = matches!(row.get("permissions"), Some(serde_json::Value::String(s)) if matches!(s.as_str(), "ask" | "prompt"))
                || row.get("permissions") == Some(&serde_json::Value::Bool(false));
            (row["environment"] == "user", !ask)
        });
        // OpenCode (`opencode`) CLI row toggles from config; user sessions skip permission prompts by default unless `"ask"`.
        page.opencode_row = session.providers.get("opencode").map_or((true, true), |row| {
            let ask = matches!(row.get("permissions"), Some(serde_json::Value::String(s)) if matches!(s.as_str(), "ask" | "prompt"))
                || row.get("permissions") == Some(&serde_json::Value::Bool(false));
            (row["environment"] == "user", !ask)
        });
        if probe_clis {
            let oc_bin = loaded.as_ref().map_or_else(|| "opencode".to_string(), config::opencode_binary);
            page.opencode_installed = Some(config::opencode_installed(&oc_bin));
            page.claude_note = config::claude_note();
            let account = loaded.as_ref().and_then(|c| config::claude_account(&config::claude_binary(c), &config::claude_dir(&page.profile).ok()?));
            page.claude_signed = account.as_ref().map(|a| a.signed_in);
            page.claude_account = account.as_ref().and_then(config::claude_account_words);
            // Codex in this profile's own folder (journal#913); none when it is not on this machine.
            page.codex_signed = loaded.as_ref().and_then(|c| config::codex_signed_in(&config::codex_binary(c), &config::codex_dir(&page.profile).ok()?));
            if let Some((signed, agy_acc)) = loaded.as_ref().and_then(|c| config::agy_account(&config::agy_binary(c))) {
                page.agy_signed = Some(signed);
                page.agy_account = agy_acc;
            }
        }
        page
    }

    /// Changes the sign-in state both where it is drawn and where it is kept.
    fn update_auth(&self, w: &mut frontend_tui::model::Workspace, change: impl FnOnce(&mut frontend_tui::model::AuthPage)) {
        use frontend_tui::model::Overlay;
        let open = match &w.overlay {
            Some(Overlay::Settings(s)) => Some(s.auth.clone()),
            _ => w.auth.clone(),
        };
        let mut page = self.auth_page(open);
        change(&mut page);
        if let Some(Overlay::Settings(s)) = &mut w.overlay {
            s.auth = page.clone();
        }
        w.auth = Some(page);
    }

    /// What was saved reaches the open tabs: each session goes on with its history under the new
    /// settings, a running one once its run ends. The status line says so at once, which is also
    /// where the settings window reads the current choice from.
    /// A tab's conversation goes on this adapter and model (CON-94); the others stay as they are.
    fn apply_to_tab(&mut self, w: &mut frontend_tui::model::Workspace, tab: u64, provider: &str, model: &str) {
        if let Some(feed) = self.feeds.get_mut(&tab) {
            feed.set_context_window(self.context_window);
        }
        let Some(t) = w.tabs.iter_mut().find(|t| t.id == tab) else { return };
        frontend_tui::live::set_status(&mut t.view, "ADAPTER", provider);
        frontend_tui::live::set_status(&mut t.view, "PROFILE", &profile_label());
        frontend_tui::live::set_status(&mut t.view, "MODEL", model);
        frontend_tui::live::show_context_window(&mut t.view, self.context_window);
        let has_session = self.sessions.session_of(tab).is_some();
        let name = t.title.clone();
        match self.sessions.choose(tab, provider, model) {
            Ok(true) if has_session => {
                self.syncing.insert(tab);
                start_moving(w, tab, &name, "Bringing the conversation in line", &provider_label(provider));
            }
            Ok(_) => {}
            Err(why) => t.view.transcript.push(frontend_tui::model::Item::Tips { label: "SETTINGS".into(), lines: vec![why] }),
        }
    }

    /// The gpt-subscription pipeline: a listener, the browser, a thread that waits for the
    /// callback. Its outcome comes back through `tick_login`.
    fn start_login(&mut self, w: &mut frontend_tui::model::Workspace) {
        if self.login_cancel.is_some() {
            return;
        }
        let Ok(dir) = config::data_dir() else { return };
        let session = config::load().map(|c| c.session).unwrap_or_default();
        let issuer = session.auth.get("chatgpt").and_then(|a| a["issuer"].as_str()).unwrap_or(harness_auth_chatgpt::ISSUER).to_string();
        let base = plan_base_url(&session);
        let store = harness_session_store(&dir);
        let pending = match harness_auth_chatgpt::begin_login(&store, &issuer, 1455) {
            Ok(pending) => pending,
            Err(e) => {
                self.update_auth(w, |a| a.message = vec![format!("Could not start the sign-in: {e}")]);
                return;
            }
        };
        let opened = open_browser(&pending.url);
        let url = pending.url.clone();
        let cancel: std::sync::Arc<std::sync::atomic::AtomicBool> = Default::default();
        self.login_cancel = Some(cancel.clone());
        let sender = self.login_events.0.clone();
        std::thread::spawn(move || {
            let outcome = pending.finish_or_cancel(&store, std::time::Duration::from_secs(600), &cancel);
            let event = outcome.map(|credential| {
                let models = harness_auth_chatgpt::list_models(&base, &credential.access_token).map(|m| choices(frontend_tui::model::PLAN_PROVIDER, m)).unwrap_or_default();
                (credential.email, models)
            });
            let _ = sender.send(event);
        });
        self.update_auth(w, |a| {
            a.pending = true;
            let first = if opened { "Sign in on the page that opened. If none did, open this:" } else { "Open this in your browser and sign in:" };
            let kept = format!("The whole address is also in {}", harness_auth_chatgpt::login_url_path(&harness_session_store(&dir)).display());
            a.message = [first.to_string(), url, String::new(), kept].into_iter().chain(harness_auth_chatgpt::remote_hint(1455)).collect();
        });
    }

    /// Each provider's models, in the background, for the Provider page. A server that is down
    /// or a key that is missing costs its list, and the page says so only for the chosen one.
    fn fetch_models(&mut self) {
        let Ok(dir) = config::data_dir() else { return };
        let loaded = config::load().ok();
        let agy_bin = loaded.as_ref().map_or_else(|| "agy".to_string(), config::agy_binary);
        let opencode_bin = loaded.as_ref().map_or_else(|| "opencode".to_string(), config::opencode_binary);
        let session = loaded.map(|c| c.session).unwrap_or_default();
        // Spawn `opencode models` on its own thread so slow or missing binaries never block
        // the Provider model dropdown; falls back to OpenCode Zen free models (CON-236).
        let opencode_sender = self.plan_models.0.clone();
        std::thread::spawn(move || {
            let parsed = harness_backend_opencode::list_models(&opencode_bin, None);
            let oc_choices = parsed
                .into_iter()
                .map(|(id, detail)| {
                    let context = Some(harness_backend_opencode::model_context_window(&id));
                    frontend_tui::model::ModelChoice { id, detail, context }
                })
                .collect();
            let _ = opencode_sender.send((frontend_tui::model::OPENCODE_PROVIDER.to_string(), Ok(oc_choices)));
        });
        // Spawn `agy models` on its own thread so slow or unreachable HTTP endpoints never delay
        // the Antigravity / Google Gemini model dropdown (journal#2539).
        let agy_sender = self.plan_models.0.clone();
        std::thread::spawn(move || {
            let mut agy_cmd = std::process::Command::new(harness_platform_native::scope::program_path(&agy_bin));
            harness_platform_native::no_window(&mut agy_cmd);
            if let Ok(out) = agy_cmd
                .arg("models")
                .stdin(std::process::Stdio::null())
                .output()
                && out.status.success()
            {
                let parsed = harness_backend_agy::parse_models_output(&String::from_utf8_lossy(&out.stdout));
                if !parsed.is_empty() {
                    let agy_choices = parsed
                        .into_iter()
                        .map(|(id, detail)| {
                            let context = Some(harness_backend_agy::model_context_window(&id));
                            frontend_tui::model::ModelChoice { id, detail, context }
                        })
                        .collect();
                    let _ = agy_sender.send((frontend_tui::model::AGY_PROVIDER.to_string(), Ok(agy_choices)));
                }
            }
        });
        let sender = self.plan_models.0.clone();
        std::thread::spawn(move || {
            let plan = harness_auth_chatgpt::ChatGptAuth::with_store(harness_session_store(&dir));
            if harness_auth_chatgpt::status(&harness_session_store(&dir)).0 {
                let answer = pollster::block_on(harness_api::Auth::credentials(&plan, "chatgpt")).map_err(|e| e.to_string()).and_then(|token| harness_auth_chatgpt::list_models(&plan_base_url(&session), token.expose()));
                let _ = sender.send((frontend_tui::model::PLAN_PROVIDER.to_string(), answer.map(|m| choices(frontend_tui::model::PLAN_PROVIDER, m))));
            }
            let keys = harness_auth_apikey::ApiKeyAuth::new(|name| std::env::var(name).ok(), &serde_json::json!(session.auth));
            if let Ok(key) = pollster::block_on(harness_api::Auth::credentials(&keys, "anthropic")) {
                let base = session.providers.get("anthropic").and_then(|p| p["base_url"].as_str()).map_or("https://api.anthropic.com/v1".to_string(), |b| format!("{}/v1", b.trim_end_matches('/').trim_end_matches("/v1")));
                let answer = harness_auth_chatgpt::list_anthropic_models(&base, key.expose(), harness_provider_anthropic::API_VERSION);
                let _ = sender.send(("Anthropic API".to_string(), answer.map(|m| choices("Anthropic API", m))));
            }
            // Ollama's own list, with each model's capabilities and window (CON-190).
            let ollama_key = pollster::block_on(harness_api::Auth::credentials(&keys, "ollama")).map(|k| k.expose().to_string()).unwrap_or_default();
            let answer = harness_auth_chatgpt::list_ollama_models(&provider_base_url(&session, "ollama"), harness_provider_ollama::DEFAULT_CONTEXT, &ollama_key);
            let _ = sender.send(("Ollama".to_string(), answer.map(|m| choices("Ollama", m))));
            for row in ["OpenAI-compatible", "Local"] {
                let id = provider_id(row);
                let token = pollster::block_on(harness_api::Auth::credentials(&keys, &id)).map(|k| k.expose().to_string()).ok();
                // With no key there is nothing to ask a paid API; a local server needs none.
                let Some(token) = token.or((id == "local").then(String::new)) else { continue };
                let answer = harness_auth_chatgpt::list_models(&provider_base_url(&session, &id), &token);
                let _ = sender.send((row.to_string(), answer.map(|m| choices(row, m))));
            }
        });
    }

    /// Triggers a background model fetch when Settings opens and installed `agy` has no live list yet.
    fn ensure_agy_models(&mut self, w: &frontend_tui::model::Workspace) {
        let missing_agy = w.auth.as_ref().is_some_and(|a| {
            a.agy_signed.is_some()
                && !a.provider_models.iter().any(|(p, m)| p == frontend_tui::model::AGY_PROVIDER && !m.is_empty())
        });
        if missing_agy {
            self.fetch_models();
        }
    }

    /// A sign-in that ended. True if something changed.
    fn tick_login(&mut self, w: &mut frontend_tui::model::Workspace) -> bool {
        let mut changed = false;
        while let Ok((row, answer)) = self.plan_models.1.try_recv() {
            changed = true;
            let on_plan = row == frontend_tui::model::PLAN_PROVIDER;
            self.update_auth(w, |a| match answer {
                Ok(models) if on_plan => a.models = models,
                Ok(models) => {
                    a.provider_models.retain(|(p, _)| *p != row);
                    a.provider_models.push((row.clone(), models));
                }
                Err(reason) => a.message = vec![format!("{row}: {reason}")],
            });
            if let Some(frontend_tui::model::Overlay::Settings(s)) = &mut w.overlay {
                frontend_tui::overlay::fit_model(s);
            }
        }
        let Ok(event) = self.login_events.1.try_recv() else { return changed };
        self.login_cancel = None;
        let told = match &event {
            Ok(_) => "Signed in to ChatGPT.".to_string(),
            Err(reason) => reason.chars().take(90).collect(),
        };
        w.toast = Some(frontend_tui::overlay::system_toast(&told));
        // Signing in says what is wanted: the plan is put to use, with its first model, at once.
        let use_plan = event.as_ref().ok().and_then(|(_, models)| models.first().map(|m| m.id.clone()));
        let plan_context = event.as_ref().ok().and_then(|(_, models)| models.first().and_then(|m| m.context));
        let (mut applied, email) = (false, event.as_ref().ok().and_then(|(email, _)| email.clone()));
        if let Some(model) = &use_plan
            && self.save_settings("chatgpt", model, plan_context, config::load().ok().and_then(|c| c.session.providers.get("chatgpt").filter(|row| row["context_chosen"] == true).and_then(|row| row["context_window"].as_u64()))).is_ok()
        {
            let tab = w.tabs[w.active].id;
            self.apply_to_tab(w, tab, "chatgpt", model);
            applied = true;
        }
        self.update_auth(w, |a| match event {
            Ok((_, models)) => {
                let who = email.map_or(String::new(), |e| format!(" as {e}"));
                a.message = vec![if applied { format!("Signed in{who}, and in use now. Choose another model below if you like; Ctrl+S saves it.") } else { format!("Signed in{who}. Its models could not be listed.") }];
                a.models = models;
            }
            Err(reason) => a.message = vec![reason],
        });
        let _ = std::fs::remove_file(config::data_dir().map(|d| harness_auth_chatgpt::login_url_path(&harness_session_store(&d))).unwrap_or_default());
        if let Some(frontend_tui::model::Overlay::Settings(s)) = &mut w.overlay {
            frontend_tui::overlay::fit_model(s);
            if applied {
                if let Some(i) = s.providers.iter().position(|p| p.name == frontend_tui::model::PLAN_PROVIDER) {
                    s.provider = i;
                }
                s.saved = (s.provider, use_plan.clone().unwrap_or_default());
                if let Some(model) = use_plan {
                    s.model = model;
                }
            }
        }
        true
    }

    /// Saves a typed key and rebuilds the sessions' factory. Returns the provider's id.
    fn save_key(&mut self, row: &str, key: &harness_api::Secret) -> Result<String> {
        let id = provider_id(row);
        let mut c = config::load()?;
        let entry = c.session.auth.entry(id.clone()).or_insert_with(|| serde_json::json!({}));
        entry["key"] = serde_json::json!(key.expose());
        config::save(&c)?;
        self.rebuild_factory(c.session)?;
        Ok(id)
    }

    /// A provider row's server address in this profile's configuration, the row's other settings
    /// kept (CON-190 point 12).
    fn save_address(&mut self, row: &str, url: &str) -> Result<String> {
        let id = provider_id(row);
        let mut c = config::load()?;
        let kind = if id == "ollama" { "ollama" } else { "openai" };
        let entry = c.session.providers.entry(id.clone()).or_insert_with(|| serde_json::json!({"kind": kind}));
        entry["base_url"] = serde_json::json!(url);
        if id == "ollama" {
            c.session.auth.entry(id.clone()).or_insert_with(|| serde_json::json!({"none": true}));
        }
        config::save(&c)?;
        self.rebuild_factory(c.session)?;
        Ok(config::current())
    }

    fn rebuild_factory(&mut self, session: harness_session::Settings) -> Result<()> {
        label_ollama(&session);
        if self.real {
            let note = {
                let urls = self.urls.clone();
                std::sync::Arc::new(move |tab: u64| callback_note(&urls, tab))
            };
            let mut host = host_for(note, self.reload_asked.clone(), selection_summary(&session));
            // Its profile's sign-ins, once the window moved off the one it started on (journal#824).
            host.environment = self.local_env.clone();
            let (root, data) = (self.root.clone(), config::data_dir()?);
            let for_link = session.clone();
            self.sessions.configure(&root, &for_link, || harness_session::with_host(session, root.clone(), data, host)).map_err(|e| anyhow!(e))?;
        }
        Ok(())
    }

    fn save_settings(&mut self, provider: &str, model: &str, context: Option<u64>, chosen: Option<u64>) -> Result<()> {
        self.save_settings_with(provider, model, context, chosen, None, None, None)
    }

    #[allow(clippy::too_many_arguments)]
    fn save_settings_with(
        &mut self,
        provider: &str,
        model: &str,
        context: Option<u64>,
        chosen: Option<u64>,
        delegate: Option<(bool, bool)>,
        prompt_load: Option<harness_api::PromptLoad>,
        hooks_off: Option<Vec<String>>,
    ) -> Result<()> {
        let mut c = config::load()?;
        c.session.provider = provider.to_string();
        c.session.model = model.to_string();
        if let Some(tier) = prompt_load {
            c.session.prompt_load = tier;
        }
        if let Some(off) = hooks_off {
            c.session.hooks_off = off;
        }
        if provider == "claude-code" {
            c.session.providers.entry("claude-code".to_string()).or_insert_with(|| serde_json::json!({"kind": "claude-code", "context_window": 200_000}));
        }
        if provider == "codex" {
            c.session.providers.entry("codex".to_string()).or_insert_with(|| serde_json::json!({"kind": "codex", "context_window": 272_000}));
        }
        if provider == "agy" {
            c.session.providers.entry("agy".to_string()).or_insert_with(|| {
                serde_json::json!({"kind": "agy", "environment": "user", "permissions": "skip"})
            });
        }
        if provider == "opencode" {
            c.session.providers.entry("opencode".to_string()).or_insert_with(|| {
                serde_json::json!({"kind": "opencode", "environment": "user", "permissions": "skip"})
            });
        }
        if provider == "ollama" {
            c.session.providers.entry("ollama".to_string()).or_insert_with(|| serde_json::json!({"kind": "ollama", "base_url": harness_provider_ollama::DEFAULT_BASE_URL}));
            c.session.auth.entry("ollama".to_string()).or_insert_with(|| serde_json::json!({"none": true}));
        }
        if provider == "local" {
            c.session.providers.entry("local".to_string()).or_insert_with(|| serde_json::json!({"kind": "openai", "base_url": LOCAL_BASE_URL}));
            c.session.auth.entry("local".to_string()).or_insert_with(|| serde_json::json!({"none": true}));
        }
        if provider == "chatgpt" {
            c.session.providers.entry("chatgpt".to_string()).or_insert_with(|| serde_json::json!({"kind": "openai-responses"}));
            c.session.auth.entry("chatgpt".to_string()).or_insert_with(|| serde_json::json!({"oauth": "chatgpt"}));
        }
        // What the server said this model holds: TOKENS and compaction go by it.
        // How the user has Claude Code or Antigravity run: their word alone (CON-70).
        if matches!(provider, "claude-code" | "agy" | "opencode")
            && let (Some((own, skip)), Some(object)) = (delegate, c.session.providers.get_mut(provider).and_then(|row| row.as_object_mut()))
        {
            if own {
                object.insert("environment".to_string(), serde_json::json!("user"));
            } else {
                object.remove("environment");
            }
            if skip {
                object.insert("permissions".to_string(), serde_json::json!("skip"));
            } else if matches!(provider, "agy" | "opencode") {
                object.insert("permissions".to_string(), serde_json::json!("ask"));
            } else {
                object.remove("permissions");
            }
        }
        // Own-loop providers (Ollama, Local, OpenAI, Anthropic, ChatGPT): persist "No permission prompts" (CON-190).
        if matches!(provider, "ollama" | "local" | "openai" | "anthropic" | "chatgpt")
            && let Some((_, skip)) = delegate
        {
            let row = c.session.providers.entry(provider.to_string()).or_insert_with(|| serde_json::json!({}));
            if let Some(object) = row.as_object_mut() {
                object.insert("permissions".to_string(), serde_json::json!(if skip { "skip" } else { "ask" }));
            }
            c.session.delegate_skip = skip;
        }
        // Or what the user chose, which outranks it (CON-80).
        let row = c.session.providers.entry(provider.to_string()).or_insert_with(|| serde_json::json!({}));
        if let Some(object) = row.as_object_mut() {
            match (chosen, context) {
                (Some(window), _) => {
                    object.insert("context_window".to_string(), serde_json::json!(window));
                    object.insert("context_chosen".to_string(), serde_json::json!(true));
                }
                (None, known) => {
                    object.remove("context_chosen");
                    if let Some(window) = known {
                        object.insert("context_window".to_string(), serde_json::json!(window));
                    } else {
                        object.remove("context_window");
                    }
                }
            }
        }
        if self.real {
            let context_window = c.session.context_window();
            let note = {
                let urls = self.urls.clone();
                std::sync::Arc::new(move |tab: u64| callback_note(&urls, tab))
            };
            let host = host_for(note, self.reload_asked.clone(), selection_summary(&c.session));
            let (root, data) = (self.root.clone(), config::data_dir()?);
            let for_link = c.session.clone();
            let session = c.session.clone();
            self.sessions.configure(&root, &for_link, || harness_session::with_host(session, root.clone(), data, host)).map_err(|e| anyhow!(e))?;
            self.context_window = context_window;
            self.context_chosen = chosen.is_some();
            self.provider = provider.to_string();
            self.model = model.to_string();
        }
        config::save(&c)?;
        Ok(())
    }

    /// The startup page, listing this folder's real sessions.
    fn startup(&mut self) -> frontend_tui::AppState {
        let mut state = fixtures::startup();
        state.header.cwd = shown_cwd();
        state.header.branch = git_branch();
        self.recent = config::data_dir().map(|d| all_project_sessions(&d, &self.root)).unwrap_or_default();
        if !self.real {
            self.recent.clear();
        }
        if let frontend_tui::model::Mode::Startup(v) = &mut state.mode {
            if self.real {
                for (name, value) in &mut v.status.fields {
                    match name.as_str() {
                        "ADAPTER" => value.clone_from(&self.provider),
                        "MODEL" => value.clone_from(&self.model),
                        _ => {}
                    }
                }
            }
            let now = chrono::Utc::now().timestamp_millis() as u64;
            v.sessions = self
                .recent
                .iter()
                .map(|s| frontend_tui::model::RecentSession {
                    title: s.title.clone(),
                    path: shown_cwd(),
                    branch: git_branch().unwrap_or_default(),
                    age: age(now.saturating_sub(s.last_ms)),
                    model: s.model.clone(),
                })
                .collect();
            v.selected_session = 0;
        }
        state
    }

    /// Opens stored or foreign session `i`: its log is drawn, and the next message continues it.
    fn open_recent(&mut self, i: usize) -> Option<frontend_tui::AppState> {
        let info = self.recent.get(i)?.clone();
        self.open_session_info(info)
    }

    fn open_session_info(&mut self, info: harness_session::SessionInfo) -> Option<frontend_tui::AppState> {
        // A conversation of Claude Code's or Antigravity's: linked, one conversation from here on
        // (INV-21). It can be gigabytes, so off this thread, and the window waits (CON-81).
        if info.foreign {
            let (data, root) = (config::data_dir().ok()?, self.root.clone());
            let name: String = info.title.chars().take(30).collect();
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let reports = std::sync::Mutex::new(tx.clone());
                harness_api::platform::progress::bind(harness_session::throttled(move |progress| {
                    if let Ok(to) = reports.lock() {
                        let _ = to.send(Linking::Progress(progress));
                    }
                }));
                let source_name = if info.model == "agy" { "agy" } else { "claude-code" };
                let conv_id = info.id.clone();
                let linked = import_foreign_conversation(&data, &root, source_name, &conv_id, Some(info));
                let _ = tx.send(Linking::Done(linked));
            });
            self.linking = Some(rx);
            let mut state = self.fresh_session();
            if let frontend_tui::model::Mode::Session(w) = &mut state.mode {
                let tab = w.tabs[w.active].id;
                self.syncing.insert(tab);
                start_moving(w, tab, &name, "Bringing in the conversation", "");
            }
            return Some(state);
        }
        self.open_stored(info)
    }

    /// Merges a single-tab `opened` state into `dest` as a new tab (or replaces `dest`'s sole blank
    /// welcome tab when nothing was said in it yet).
    fn merge_opened_into_workspace(&mut self, dest: &mut frontend_tui::model::Workspace, opened: frontend_tui::AppState) {
        let frontend_tui::model::Mode::Session(mut new_ws) = opened.mode else { return };
        let moving = std::mem::take(&mut new_ws.moving);
        let fresh = new_ws.tabs.swap_remove(new_ws.active);
        let single_blank = dest.tabs.len() == 1
            && !dest.tabs[0].view.generating
            && dest.tabs[0]
                .view
                .transcript
                .iter()
                .all(|item| matches!(item, frontend_tui::model::Item::Welcome { .. } | frontend_tui::model::Item::Tips { .. }));
        if single_blank {
            let old_tab = dest.tabs[0].id;
            self.windows.remove(&old_tab);
            dest.tabs[0] = fresh;
            dest.active = 0;
        } else {
            dest.tabs.push(fresh);
            dest.active = dest.tabs.len() - 1;
        }
        dest.moving.extend(moving);
        dest.chats = Some(chats_page(&self.root, String::new()));
    }

    fn merge_into_parked_if_any(&mut self, opened: frontend_tui::AppState) -> frontend_tui::AppState {
        let Some(mut parked) = self.parked_workspace.take() else { return opened };
        let header = opened.header.clone();
        let eyes = opened.eyes;
        let pictures = opened.pictures;
        self.merge_opened_into_workspace(&mut parked, opened);
        frontend_tui::AppState { header, mode: frontend_tui::model::Mode::Session(parked), eyes, pictures }
    }

    /// A conversation that was being linked is ready: it opens. Otherwise the window goes on.
    fn tick_linking(&mut self, state: &mut frontend_tui::AppState) {
        let mut done = None;
        while let Some(said) = self.linking.as_ref().and_then(|rx| rx.try_recv().ok()) {
            match said {
                Linking::Progress(progress) => {
                    if let frontend_tui::model::Mode::Session(w) = &mut state.mode
                        && let Some(m) = w.moving.first_mut()
                    {
                        m.what = progress.what;
                        m.done = progress.done;
                        m.total = progress.total;
                        m.bytes = progress.unit == harness_api::platform::progress::Unit::Bytes;
                    }
                }
                Linking::Done(result) => {
                    done = Some(result);
                    break;
                }
            }
        }
        let Some(done) = done else { return };
        self.linking = None;
        // The tab it was being brought into; others opened meanwhile stay (CON-144).
        let mut into = None;
        if let frontend_tui::model::Mode::Session(w) = &mut state.mode
            && let Some(at) = w.moving.iter().position(|m| self.syncing.contains(&m.tab) && w.tabs.iter().any(|t| t.id == m.tab))
        {
            let m = w.moving.remove(at);
            self.syncing.remove(&m.tab);
            into = Some(m.tab);
        }
        match done {
            Ok(info) => {
                if let Some(mut opened) = self.open_stored(info) {
                    let others = matches!(&state.mode, frontend_tui::model::Mode::Session(w) if w.tabs.len() > 1);
                    match (&mut state.mode, &mut opened.mode, into) {
                        // Only the placeholder tab is replaced by the conversation's.
                        (frontend_tui::model::Mode::Session(w), frontend_tui::model::Mode::Session(new), Some(tab)) if others => {
                            let moving = std::mem::take(&mut new.moving);
                            let fresh = new.tabs.swap_remove(new.active);
                            if let Some(at) = w.tabs.iter().position(|t| t.id == tab) {
                                w.tabs[at] = fresh;
                                w.active = at;
                            }
                            w.moving.extend(moving);
                        }
                        _ => *state = opened,
                    }
                }
            }
            Err(message) => {
                if let frontend_tui::model::Mode::Session(w) = &mut state.mode {
                    w.toast = Some(frontend_tui::overlay::system_toast(&format!("Could not bring the conversation in: {}", message.lines().next().unwrap_or_default())));
                    w.view_mut().transcript.push(frontend_tui::model::Item::Tips { label: "COULD NOT BRING IT IN".into(), lines: message.lines().map(str::to_string).collect() });
                }
            }
        }
    }

    fn open_stored(&mut self, info: harness_session::SessionInfo) -> Option<frontend_tui::AppState> {
        let data = config::data_dir().ok()?;
        let mut state = self.fresh_session();
        if let frontend_tui::model::Mode::Session(w) = &mut state.mode {
            let tab = w.tabs[w.active].id;
            // Opened first and read after: what a run on says from here comes as events, and all
            // before is in the log. What both have shows once, by its number.
            let opened = self.sessions.resume(tab, &info.id);
            // What was sent and did not go in comes back to the composer, for the user to send.
            let left = self.sessions.left_waiting(tab, &info.id);
            let mut feed = frontend_tui::live::Feed::new(local_time, self.context_window);
            let view = w.view_mut();
            view.transcript.clear();
            // Line by line into the view: the log is never held whole beside it (journal#955).
            let (context_chosen, mut step_debug) = (self.context_chosen, None);
            let last = harness_session::each_logged(&data.to_string_lossy(), &self.root, &info.id, |entry| {
                if let harness_api::Event::StepDebug { on, .. } = entry.event {
                    step_debug = Some(on);
                }
                if !(context_chosen && matches!(entry.event, harness_api::Event::ContextWindow { .. })) {
                    feed.apply(view, &entry);
                }
            });
            if let Some(on) = step_debug {
                self.note_step_debug(tab, on);
            }
            if opened == harness_session::remote::Opened::Attached {
                view.generating = true;
            } else {
                feed.replayed(view);
            }
            self.shown_up_to.insert(tab, last.unwrap_or(0));
            let typed: Vec<&str> = left.iter().filter_map(|m| if let harness_api::PendingMessage::User { text } = m { Some(text.as_str()) } else { None }).collect();
            view.composer.text.push_str(&typed.join("\n\n"));
            for message in &left {
                if let harness_api::PendingMessage::Inbound { label, text } = message {
                    self.sessions.inbound(tab, label.clone(), text.clone());
                }
            }
            // What the next message goes through, not what the last one went through.
            let choice = self.sessions.choice_of(tab);
            frontend_tui::live::set_status(view, "ADAPTER", choice.as_ref().map_or(&self.provider, |c| &c.provider));
            frontend_tui::live::set_status(view, "PROFILE", &profile_label());
            frontend_tui::live::set_status(view, "MODEL", choice.as_ref().map_or(&self.model, |c| &c.model));
            if let Some(choice) = &choice {
                let window = config::load().map_or(self.context_window, |c| harness_session::Settings { provider: choice.provider.clone(), ..c.session }.context_window());
                feed.set_context_window(window);
                frontend_tui::live::show_context_window(view, window);
            }
            self.feeds.insert(tab, feed);
            let active = w.active;
            frontend_tui::live::name_tab(&mut w.tabs[active]);
            if opened == harness_session::remote::Opened::Ready {
                self.syncing.insert(tab);
                let name = w.tabs[active].title.clone();
                start_moving(w, tab, &name, "Catching up with the conversation", "");
            }
        }
        Some(state)
    }

    /// What the user did goes to the sessions; returns whether anything changed on screen.
    fn send(&mut self, state: &mut frontend_tui::AppState) {
        use frontend_tui::model::{Mode, Outgoing, Overlay};
        let Mode::Session(w) = &mut state.mode else { return };
        // CON-131: while the window has no connection to the daemon, what the user sends is refused
        // at once and said so; a typed message goes back to the composer. Nothing waits for later.
        let down = self.sessions.client().is_some_and(|c| !c.current());
        for out in std::mem::take(&mut w.outbox) {
            let to_daemon = matches!(out, Outgoing::Prompt { .. } | Outgoing::Task { .. } | Outgoing::Answer { .. } | Outgoing::Stop { .. } | Outgoing::Research { .. } | Outgoing::Plan { .. } | Outgoing::Protocol { .. } | Outgoing::Monitors { .. } | Outgoing::MobileQr { .. } | Outgoing::StepDebug { .. } | Outgoing::Nick { .. } | Outgoing::Unqueue { .. } | Outgoing::ProfileUse { .. });
            // CON-144: only a conversation being moved is held; what is sent into it is refused.
            let into = match &out {
                Outgoing::Prompt { tab, .. } | Outgoing::Task { tab, .. } | Outgoing::Answer { tab, .. } | Outgoing::Research { tab, .. } | Outgoing::Plan { tab, .. } => Some(*tab),
                _ => None,
            };
            if let Some(m) = into.and_then(|tab| w.moving.iter().find(|m| m.tab == tab)).cloned() {
                if let Outgoing::Prompt { tab, text } | Outgoing::Task { tab, text, .. } = &out
                    && let Some(t) = w.tabs.iter_mut().find(|t| t.id == *tab)
                {
                    t.view.composer.text = text.clone();
                    t.view.composer.back = 0;
                }
                w.toast = Some(frontend_tui::overlay::system_toast(&moving_refusal(&m)));
                continue;
            }
            if down && to_daemon {
                if let Outgoing::Prompt { tab, text } | Outgoing::Task { tab, text, .. } = &out
                    && let Some(t) = w.tabs.iter_mut().find(|t| t.id == *tab)
                {
                    t.view.composer.text = text.clone();
                    t.view.composer.back = 0;
                }
                w.toast = Some(frontend_tui::model::Toast { kind: frontend_tui::model::InboundKind::System, from: "daemon".into(), text: "Not sent: no connection to the daemon. Reconnecting; send it again once it is back.".into() });
                continue;
            }
            match out {
                Outgoing::Prompt { tab, text } => {
                    if let Some(t) = w.tabs.iter_mut().find(|t| t.id == tab) {
                        t.view.generating = true;
                    }
                    self.sessions.prompt(tab, text);
                }
                Outgoing::Task { tab, text, steps } => {
                    use harness_session::TaskRefused;
                    let refused = self.sessions.task(tab, text.clone(), steps.clone()).err();
                    let Some(t) = w.tabs.iter_mut().find(|t| t.id == tab) else { continue };
                    match refused {
                        None => t.view.generating = true,
                        Some(TaskRefused::Invalid(reason)) => t.view.transcript.push(frontend_tui::model::Item::Tips { label: "TASK REFUSED".into(), lines: vec![reason] }),
                        Some(TaskRefused::NotApproved { commands, text: file }) => {
                            // Nothing is lost: the message and its steps wait for the answer.
                            self.checks_shown = Some(file);
                            t.view.task = Some(steps);
                            t.view.composer.text = text;
                            let mut lines = vec!["This project's .harness/acceptance.toml is new or changed. A task would run on this machine:".to_string()];
                            lines.extend(commands.iter().map(|c| format!("$ {c}")));
                            lines.push("/task trust approves exactly this, then Enter sends your message. /task off cancels.".to_string());
                            t.view.transcript.push(frontend_tui::model::Item::Tips { label: "APPROVE THE CHECKS".into(), lines });
                        }
                    }
                }
                Outgoing::ProfileAdd { name } => {
                    let status = match config::create(&name) {
                        Ok(_) => format!("Made {name}: clean, nothing signed in. Use it, then choose its adapter on the Provider page."),
                        Err(e) => format!("Not made: {e:#}"),
                    };
                    w.profiles = Some(self.profiles_page(status));
                    show_profiles(w);
                }
                Outgoing::ProfileDelete { name } => {
                    let status = match config::delete(&name) {
                        Ok(()) => format!("Deleted {name}. Your conversations stay."),
                        Err(e) => format!("Not deleted: {e:#}"),
                    };
                    w.profiles = Some(self.profiles_page(status));
                    show_profiles(w);
                }
                Outgoing::ProfileUse { name } => {
                    let status = match self.use_profile(w, &name) {
                        Ok(()) => format!("This window is on {name} now: new tabs run on it; tabs already started keep theirs."),
                        Err(e) => format!("Still on {}: {e:#}", config::current()),
                    };
                    w.profiles = Some(self.profiles_page(status));
                    w.memory = Some(self.memory_page());
            w.tools = Some(self.tools_page(String::new()));
            w.journal_issues = Some(self.journal_issues_page(String::new()));
            w.games = Some(games_page(String::new()));
            w.pipelines = Some(pipelines_page(&self.root, String::new()));
            w.team = team_page(&self.root, String::new());
            w.chats = Some(chats_page(&self.root, String::new()));
            w.skills = Some(harness_session::skills::skills(&self.root, harness_session::skills::users_skills_dir().as_deref()).into_iter().map(|s| (s.name, s.description, s.from.to_string())).collect());
            w.protocols = Some(protocol_list(&self.root));
                    show_profiles(w);
                }
                Outgoing::ProfileClaude { name, login } => self.terminal_wanted = Some((name, if login { ClaudeStep::Login } else { ClaudeStep::Logout })),
                Outgoing::ProfileClaudeSwitch { name } => self.terminal_wanted = Some((name, ClaudeStep::Switch)),
                Outgoing::ProfileCodex { name, login } => self.terminal_wanted = Some((name, if login { ClaudeStep::CodexLogin } else { ClaudeStep::CodexLogout })),
                Outgoing::ProfileAgy { name, login } => self.terminal_wanted = Some((name, if login { ClaudeStep::AgyLogin } else { ClaudeStep::AgyLogout })),
                Outgoing::JournalCheck => self.check_journal_issues("Checking gh...".to_string()),
                // CON-171: a dump or a load runs off the window's thread; its outcome comes back.
                Outgoing::ChatDump { session } => {
                    let root = self.root.clone();
                    let name = w.chats.as_ref().and_then(|p| p.rows.iter().find(|r| r.session == session)).map_or_else(|| session.clone(), |r| r.name.clone());
                    self.start_chat_job(w, format!("Dumping {name}"), move |progress| match config::data_dir() {
                        Ok(data) => match resolve_chat_row_session(&data, &root, &session) {
                            Ok(resolved) => match harness_session::chat_archive::dump_progress(&data.to_string_lossy(), &root, &resolved, None, progress) {
                                Ok(d) => format!("Dumped {} to {}: {:.1} MB{}.", d.name, d.path.display(), d.bytes as f64 / 1e6, if d.journal { format!(", with the journal, its maps and {} proof files{}", d.proofs, if d.proofs_missing > 0 { format!(" ({} named but not there)", d.proofs_missing) } else { String::new() }) } else { ", without the journal (none could be read)".to_string() }),
                                Err(e) => format!("Not dumped: {e}"),
                            },
                            Err(e) => format!("Not dumped: {e}"),
                        },
                        Err(e) => format!("Not dumped: {e}"),
                    });
                }
                Outgoing::ChatOpen { session } => {
                    let display_name = w.chats.as_ref().and_then(|p| p.rows.iter().find(|r| r.session == session)).map(|r| r.name.clone()).unwrap_or_else(|| session.clone());
                    let info = if let Some((source, conv_id)) = parse_foreign_row(&session) {
                        Some(harness_session::SessionInfo {
                            id: conv_id.to_string(),
                            title: display_name,
                            model: source.to_string(),
                            last_ms: 0,
                            imported: None,
                            linked: false,
                            foreign: true,
                            holds: Vec::new(),
                        })
                    } else {
                        config::data_dir().ok().and_then(|data| {
                            harness_session::recent(&data.to_string_lossy(), &self.root).into_iter().find(|s| s.id == session)
                        })
                    };
                    match info.and_then(|i| self.open_session_info(i)) {
                        Some(opened) => {
                            w.overlay = None;
                            self.merge_opened_into_workspace(w, opened);
                        }
                        None => self.chats_status(w, format!("Could not open {session}."), false),
                    }
                }
                Outgoing::OpenResume { query } => match query {
                    None => {
                        self.resume_requested = true;
                    }
                    Some(wanted) => {
                        match config::data_dir().map_err(|e| e.to_string()).and_then(|d| find_session_to_open(&d, &self.root, &wanted)) {
                            Ok(info) => match self.open_session_info(info) {
                                Some(opened) => self.merge_opened_into_workspace(w, opened),
                                None => w.view_mut().transcript.push(frontend_tui::model::Item::Tips {
                                    label: "RESUME".into(),
                                    lines: vec![format!("Could not open {wanted:?}.")],
                                }),
                            },
                            Err(why) => w.view_mut().transcript.push(frontend_tui::model::Item::Tips {
                                label: "RESUME".into(),
                                lines: vec![why],
                            }),
                        }
                    }
                },
                Outgoing::ChatLoad { path } => self.start_chat_load(w, path),
                // CON-189: the editor opens on the log as it is now.
                Outgoing::ChatEditOpen { session, name } => match config::data_dir().map_err(|e| e.to_string()).and_then(|d| {
                    let resolved = resolve_chat_row_session(&d, &self.root, &session)?;
                    Ok((d, resolved))
                }) {
                    Ok((data, session)) => {
                        let log = harness_session::read_log(&data.to_string_lossy(), &self.root, &session);
                        use frontend_tui::chat_edit::CardKind as K;
                        let cards = harness_session::chat_edit::cards(&log)
                            .into_iter()
                            .map(|c| {
                                let kind = match c.kind {
                                    harness_session::chat_edit::CardKind::User => K::User,
                                    harness_session::chat_edit::CardKind::Inbound => K::Inbound,
                                    harness_session::chat_edit::CardKind::Answer => K::Answer,
                                    harness_session::chat_edit::CardKind::Tool => K::Tool,
                                };
                                (kind, c.seqs, c.children)
                            })
                            .collect();
                        if let Some(frontend_tui::model::Overlay::Settings(s)) = w.overlay.take() {
                            w.overlay = Some(frontend_tui::model::Overlay::ChatEdit(frontend_tui::chat_edit::ChatEditView::new(session, name, &log, cards, local_time, s)));
                        }
                    }
                    Err(e) => self.chats_status(w, format!("Not opened: {e}"), false),
                },
                // CON-189: the copy is written off the window's thread; the list then shows it.
                Outgoing::ChatEditSave { session, name, last_seq, deleted, cards } => {
                    let root = self.root.clone();
                    self.start_chat_job(w, format!("Saving {name} (edited)"), move |_| match config::data_dir() {
                        Ok(data) => {
                            let deleted: std::collections::HashSet<u64> = deleted.into_iter().collect();
                            match harness_session::chat_edit::save(&data.to_string_lossy(), &root, &session, &name, last_seq, &deleted, cards) {
                                Ok(saved) => format!("Saved \"{}\" as {}: {} left out. The original is kept as it was.", saved.name, saved.session, if saved.deleted == 1 { "1 card".to_string() } else { format!("{} cards", saved.deleted) }),
                                Err(e) => format!("Not saved: {e}"),
                            }
                        }
                        Err(e) => format!("Not saved: {e}"),
                    });
                }
                // CON-173: the system's file picker, off the window's thread.
                Outgoing::ChatPick => {
                    let dumps = std::path::Path::new(&self.root).join(harness_session::chat_archive::DUMPS_DIR);
                    let start = if dumps.is_dir() { dumps } else { std::path::PathBuf::from(&self.root) };
                    let sender = self.chat_jobs.0.clone();
                    std::thread::spawn(move || {
                        let _ = sender.send(ChatJob::Picked(file_picker::pick(&start)));
                    });
                }
                // CON-181: Settings > Behaviour saved; the daemon hears the new loss at once.
                Outgoing::ProjectCallbacks { tab } => self.project_callbacks(w, tab, None),
                Outgoing::SubscribeCallback { tab, name, on, approve } => {
                    // Turning one on approves its handler as it is now when that is needed
                    // (journal#1382); a refused approval subscribes nothing.
                    let approved = if approve { self.project_callback_op(tab, serde_json::json!({"op": "callback_approve", "name": name})).map(|_| ()) } else { Ok(()) };
                    let said = approved.and_then(|()| self.project_callback_op(tab, serde_json::json!({"op": "callback_subscribe", "name": name, "on": on})));
                    let note = match (said, on) {
                        (Ok(_), true) if approve => format!("{name} approved as it is now, and on for this conversation."),
                        (Ok(_), true) => format!("{name} is on for this conversation."),
                        (Ok(_), false) => format!("{name} is off for this conversation."),
                        (Err(e), _) => format!("{name} not turned {}: {e}", if on { "on" } else { "off" }),
                    };
                    self.project_callbacks(w, tab, Some(note));
                }
                Outgoing::SaveBehaviour { on_exit, on_loss } => {
                    let said = config::load().and_then(|mut c| {
                        c.behaviour = config::Behaviour { on_exit: Some(on_exit.clone().unwrap_or_else(|| "ask".to_string())), on_loss: Some(on_loss.clone()) };
                        config::save(&c).map(|_| c.behaviour)
                    });
                    match said {
                        Ok(b) => {
                            w.on_exit = b.exit().0.map(|l| l.as_str().to_string());
                            self.sessions.set_on_loss(b.loss().0);
                            w.behaviour = Some(behaviour_page(&b, "Saved.".to_string()));
                        }
                        Err(e) => w.behaviour = Some(behaviour_page(&behaviour_now(), format!("Not saved: {e}"))),
                    }
                    if let (Some(frontend_tui::model::Overlay::Settings(s)), Some(page)) = (&mut w.overlay, &w.behaviour) {
                        s.behaviour = page.clone();
                    }
                }
                // Done where the window quits (leave_now): it is the last thing it does.
                Outgoing::Leave { .. } => {}
                Outgoing::SaveGames { enabled, texas_holdem } => {
                    let said = config::data_dir().map_err(|e| e.to_string()).and_then(|data| {
                        let settings = harness_daemon::games::GameSettings { enabled, texas_holdem, ..harness_daemon::games::read_settings(&data) };
                        harness_daemon::games::write_settings(&data, &settings).map_err(|e| e.to_string())
                    });
                    let page = games_page(match said {
                        Ok(()) => format!("Saved: games are {}.", if enabled { "on: make a table on the dashboard (`multitool dashboard`)" } else { "off" }),
                        Err(e) => format!("Not saved: {e}"),
                    });
                    if let Some(frontend_tui::model::Overlay::Settings(s)) = &mut w.overlay {
                        let cursor = s.games.cursor;
                        s.games = frontend_tui::model::GamesPage { cursor, ..page.clone() };
                    }
                    w.games = Some(page);
                }
                // Settings > Team (CON-225 as amended, journal#2216 p.4): the daemon's own routes,
                // which write what the CLI's commands do.
                Outgoing::TeamAddMember { .. } | Outgoing::TeamRemoveMember { .. } | Outgoing::TeamProject { .. } | Outgoing::TeamFeed { .. } | Outgoing::TeamRefresh => {
                    use serde_json::{Value, json};
                    let (path, body, what, adding) = match &out {
                        Outgoing::TeamAddMember { name, admin } => ("/team/member", json!({"name": name, "admin": admin, "root": self.root}), format!("{name} is a member"), Some(name.clone())),
                        Outgoing::TeamRemoveMember { name } => ("/team/member/remove", json!({"name": name, "root": self.root}), format!("{name} is no longer a member"), None),
                        Outgoing::TeamProject { remote } => ("/team/project", json!({"remote": remote, "root": self.root}), format!("{remote} is served"), None),
                        Outgoing::TeamFeed { kind, how } => ("/team/feed_policy", json!({"kind": kind, "how": how, "root": self.root}), format!("{kind}: {how}"), None),
                        _ => ("", Value::Null, String::new(), None),
                    };
                    let (mut said, mut token) = (String::new(), None);
                    if !path.is_empty() {
                        let answer = config::data_dir().ok().and_then(|d| harness_daemon::client::Client::find(&d)).ok_or_else(|| "the daemon is not reachable".to_string()).and_then(|c| c.request("POST", path, "", &body.to_string()));
                        said = match answer {
                            Ok((200, r)) => {
                                if let (Some(name), Some(t)) = (&adding, r["token"].as_str()) {
                                    token = Some((name.clone(), t.to_string()));
                                }
                                if r["restart_needed"] == true { format!("{what}. Restart the daemon to open its port for remote windows.") } else { format!("{what}.") }
                            }
                            Ok((_, r)) => format!("Not done: {}", r["error"].as_str().unwrap_or("refused")),
                            Err(e) => format!("Not done: {e}"),
                        };
                    }
                    if let Some(mut page) = team_page(&self.root, said) {
                        page.token = token;
                        if let Some(frontend_tui::model::Overlay::Settings(s)) = &mut w.overlay {
                            let cursor = s.team.cursor.min((page.members.len() + page.feed.len()).saturating_sub(1));
                            s.team = frontend_tui::model::TeamPage { cursor, ..page.clone() };
                        }
                        // The token is shown once, in the open settings only: never kept.
                        page.token = None;
                        w.team = Some(page);
                    }
                }
                Outgoing::SavePipelineRetention { days } => {
                    let said = config::data_dir().map_err(|e| e.to_string()).and_then(|data| harness_daemon::pasm::set_keep_days(&data, days).map_err(|e| e.to_string()));
                    let page = pipelines_page(&self.root, match said {
                        Ok(()) => format!("Saved: closed runs are kept {days} days."),
                        Err(e) => format!("Not saved: {e}"),
                    });
                    if let Some(frontend_tui::model::Overlay::Settings(s)) = &mut w.overlay {
                        s.pipelines = page.clone();
                    }
                    w.pipelines = Some(page);
                }
                Outgoing::JournalConnect => {
                    if let Ok(data) = config::data_dir() {
                        let folder = harness_session::tracker_folder(&data.to_string_lossy(), &self.root);
                        let dir = harness_daemon::trackers::gh_dir(&folder, &harness_daemon::trackers::read_settings(&folder));
                        self.terminal_wanted = Some((dir.to_string_lossy().into_owned(), ClaudeStep::GhLogin));
                    }
                }
                Outgoing::SaveJournalIssues { tracker, gh_dir, place, site_url, email, token, enabled, public_ok } => {
                    let said = self.save_journal_issues(&tracker, &gh_dir, &place, &site_url, &email, &token, enabled, public_ok).unwrap_or_else(|e| format!("Not saved: {e}"));
                    let has_adapter_save = w.outbox.iter().any(|o| matches!(o, Outgoing::SaveJournalAdapter { .. }));
                    if !has_adapter_save {
                        self.check_journal_issues(said.clone());
                        let page = self.journal_issues_page(said);
                        if let Some(frontend_tui::model::Overlay::Settings(s)) = &mut w.overlay {
                            let cursor = s.journal.cursor;
                            s.journal = frontend_tui::model::JournalPage { cursor, ..page.clone() };
                        }
                        w.journal_issues = Some(page);
                    }
                }
                Outgoing::ApproveJournalAdapter { name } => {
                    let (root, sender) = (self.root.clone(), self.journal_checks.0.clone());
                    std::thread::spawn(move || {
                        let res = config::data_dir().map_err(|e| e.to_string()).and_then(|data| {
                            if let Some(client) = harness_daemon::client::Client::find(&data) {
                                client.journal_adapter_approve(&name).map(|_| ())
                            } else {
                                harness_daemon::journal_adapters::approve_adapter(
                                    &data,
                                    &name,
                                    &harness_daemon::journal_adapters::shared_pool(),
                                )
                            }
                        });
                        let status = match res {
                            Ok(()) => format!("Approved SHA-256 of `{name}`: press `m` to migrate data & switch, or Ctrl+S to switch empty."),
                            Err(e) => format!("Could not approve `{name}`: {e}"),
                        };
                        let mut page = journal_page_for(&root, status, false);
                        page.preserve_draft = true;
                        let _ = sender.send(page);
                    });
                }
                Outgoing::SaveJournalAdapter { adapter, url, database, user, password } => {
                    let (root, sender) = (self.root.clone(), self.journal_checks.0.clone());
                    std::thread::spawn(move || {
                        let res = config::data_dir().map_err(|e| e.to_string()).and_then(|data| {
                            if let Some(client) = harness_daemon::client::Client::find(&data) {
                                client
                                    .journal_adapter_save(&root, &adapter, &url, &database, &user, &password)
                                    .map(|_| ())
                            } else {
                                let mut cfg = harness_daemon::journal_adapters::read_project_config(&root).unwrap_or_default();
                                cfg.adapter = adapter.clone();
                                cfg.url = (!url.trim().is_empty()).then(|| url.trim().to_string());
                                cfg.database = (!database.trim().is_empty()).then(|| database.trim().to_string());
                                cfg.user = (!user.trim().is_empty()).then(|| user.trim().to_string());
                                let pw = (!password.is_empty()).then_some(password.as_str());
                                harness_daemon::journal_adapters::save_project_adapter(
                                    &data,
                                    &root,
                                    &cfg,
                                    pw,
                                    false,
                                    &harness_daemon::journal_adapters::shared_pool(),
                                )
                            }
                        });
                        let (status, preserve_draft) = match res {
                            Ok(()) => (format!("Saved for this project (storage adapter: `{adapter}`)."), false),
                            Err(e) => (format!("Not saved: {e}"), true),
                        };
                        let mut page = journal_page_for(&root, status, true);
                        page.preserve_draft = preserve_draft;
                        let _ = sender.send(page);
                    });
                }
                Outgoing::MigrateJournalAdapter { adapter, url, database, user, password } => {
                    let (root, sender) = (self.root.clone(), self.journal_checks.0.clone());
                    std::thread::spawn(move || {
                        let res = config::data_dir().map_err(|e| e.to_string()).and_then(|data| {
                            if let Some(client) = harness_daemon::client::Client::find(&data) {
                                client.journal_migrate(&root, &adapter, &url, &database, &user, &password, false)
                            } else {
                                let mut cfg = harness_daemon::journal_adapters::read_project_config(&root).unwrap_or_default();
                                cfg.adapter = adapter.clone();
                                cfg.url = (!url.trim().is_empty()).then(|| url.trim().to_string());
                                cfg.database = (!database.trim().is_empty()).then(|| database.trim().to_string());
                                cfg.user = (!user.trim().is_empty()).then(|| user.trim().to_string());
                                let pw = (!password.is_empty()).then_some(password.as_str());
                                harness_daemon::journal_adapters::migrate_project(
                                    &data,
                                    &root,
                                    harness_daemon::journal_adapters::shared_pool(),
                                    None,
                                    &cfg,
                                    pw,
                                    false,
                                )
                            }
                        });
                        let (status, preserve_draft) = match res {
                            Ok(r) => (
                                format!(
                                    "Migrated {} → {}: {} new entries, {} updated, {} maps (.harness/journal.toml switched; old store intact).",
                                    r.from_adapter, r.to_adapter, r.new_entries, r.updated_entries, r.maps
                                ),
                                false,
                            ),
                            Err(e) => (format!("Migration failed (nothing switched): {e}"), true),
                        };
                        let mut page = journal_page_for(&root, status, false);
                        page.preserve_draft = preserve_draft;
                        let _ = sender.send(page);
                    });
                }
                Outgoing::Login => self.start_login(w),
                Outgoing::LoginCancel => {
                    if let Some(cancel) = &self.login_cancel {
                        cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                }
                Outgoing::Logout => {
                    let line = match config::data_dir().map(|d| harness_session_store(&d)).map_err(|e| e.to_string()).and_then(|s| harness_auth_chatgpt::logout(&s)) {
                        Ok(true) => "Signed out, and the token is revoked.".to_string(),
                        Ok(false) => "Signed out here, but OpenAI did not confirm the revocation: disconnect the app in ChatGPT's settings.".to_string(),
                        Err(e) => format!("Could not sign out: {e}"),
                    };
                    self.update_auth(w, |a| {
                        a.message = vec![line];
                        a.models.clear();
                    });
                }
                Outgoing::SaveKey { provider, key } => {
                    let saved = self.save_key(&provider, &key);
                    if saved.is_ok() {
                        self.fetch_models();
                        for t in &w.tabs {
                            if t.view.generating || !self.sessions.rebind(t.id) {
                                self.rebind_after.insert(t.id);
                            }
                        }
                    }
                    let line = match saved {
                        Ok(id) => format!("Saved for {id} in the configuration, readable only by you. New sessions use it; a key in the environment still wins."),
                        Err(e) => format!("Could not save the key: {e}"),
                    };
                    w.toast = Some(frontend_tui::overlay::system_toast(if line.starts_with("Saved") { "The key is saved." } else { "The key was not saved." }));
                    self.update_auth(w, |a| a.message = vec![line]);
                }
                // Ollama's server, typed in Settings (CON-190 point 12).
                Outgoing::ProviderAddress { provider, url } => {
                    let saved = self.save_address(&provider, &url);
                    if saved.is_ok() {
                        self.fetch_models();
                        for t in &w.tabs {
                            if t.view.generating || !self.sessions.rebind(t.id) {
                                self.rebind_after.insert(t.id);
                            }
                        }
                    }
                    let line = match saved {
                        Ok(id) => format!("{provider}'s server is {url} for {id}: new sessions use it, and its models are read from it."),
                        Err(e) => format!("Could not save the address: {e}"),
                    };
                    w.toast = Some(frontend_tui::overlay::system_toast(if line.starts_with("Could") { "The address was not saved." } else { "The address is saved." }));
                    self.update_auth(w, |a| {
                        a.message = vec![line];
                        a.ollama_url = url.clone();
                    });
                }
                Outgoing::Research { tab, on } => self.sessions.research(tab, on),
                Outgoing::Plan { tab, on } => self.sessions.plan(tab, on),
                Outgoing::Protocol { tab, name } => {
                    let said = self.sessions.protocol(tab, name.as_deref()).unwrap_or_else(|why| format!("No protocol: {why}"));
                    if let Some(t) = w.tabs.iter_mut().find(|t| t.id == tab) {
                        t.view.transcript.push(frontend_tui::model::Item::Tips { label: "PROTOCOL".into(), lines: vec![said] });
                    }
                }
                Outgoing::MobileQr { tab, action, arg } => {
                    let mut lines = Vec::new();
                    if let Some(client) = self.sessions.client() {
                        match action.as_deref() {
                            Some("install") => match client.conversation_op(&serde_json::json!({"op": "ngrok_install"})) {
                                Ok(v) => lines.push(format!("Installed ngrok: {}", v["binary"].as_str().unwrap_or("ok"))),
                                Err(e) => lines.push(format!("ngrok install failed: {e}")),
                            },
                            Some("start") => {
                                let mut payload = serde_json::json!({"op": "ngrok_start"});
                                if let Some(tok) = arg.as_deref() {
                                    payload["authtoken"] = serde_json::json!(tok);
                                }
                                match client.conversation_op(&payload) {
                                    Ok(v) => lines.push(format!("ngrok tunnel started: {}", v["public_url"].as_str().unwrap_or("starting..."))),
                                    Err(e) => lines.push(format!("ngrok start failed: {e}")),
                                }
                            }
                            Some("stop") => {
                                let _ = client.conversation_op(&serde_json::json!({"op": "ngrok_stop"}));
                                lines.push("ngrok tunnel stopped.".to_string());
                            }
                            _ => {}
                        }
                        match client.conversation_op(&serde_json::json!({"op": "pair_info"})) {
                            Ok(info) => {
                                let uri = info["pair_uri"].as_str().unwrap_or_default();
                                let preferred = info["preferred_url"].as_str().unwrap_or_default();
                                let name = info["name"].as_str().unwrap_or("PC");
                                lines.push(format!("Host: {name}  |  URL: {preferred}"));
                                if let Ok(code) = qrcode::QrCode::new(uri.as_bytes()) {
                                    let rendered = code
                                        .render::<qrcode::render::unicode::Dense1x2>()
                                        .dark_color(qrcode::render::unicode::Dense1x2::Light)
                                        .light_color(qrcode::render::unicode::Dense1x2::Dark)
                                        .quiet_zone(true)
                                        .build();
                                    lines.extend(rendered.lines().map(str::to_string));
                                }
                                lines.push(format!("URI: {uri}"));
                                lines.push("Tip: /ngrok install | /ngrok start [authtoken] | /ngrok stop".to_string());
                            }
                            Err(e) => lines.push(format!("Could not fetch pairing QR: {e}")),
                        }
                    } else {
                        lines.push("No daemon connected.".to_string());
                    }
                    if let Some(t) = w.tabs.iter_mut().find(|t| t.id == tab) {
                        t.view.transcript.push(frontend_tui::model::Item::Tips { label: "MOBILE QR".into(), lines });
                    }
                }
                Outgoing::Monitors { tab, stop } => {
                    let session = self.sessions.session_of(tab);
                    let mut lines = Vec::new();
                    if let Some(client) = self.sessions.client() {
                        if let Some(id) = stop {
                            match client.monitor_stop(&id, session.as_deref()) {
                                Ok(info) => lines.push(format!("Stopped monitor {} ({}).", info["id"].as_str().unwrap_or(&id), info["name"].as_str().unwrap_or_default())),
                                Err(why) => lines.push(format!("Could not stop {id}: {why}")),
                            }
                        }
                        match client.monitor_list(session.as_deref()) {
                            Ok(val) => {
                                let active = val["active"].as_array().cloned().unwrap_or_default();
                                let sync_list: Vec<(String, String, u64)> = active
                                    .iter()
                                    .map(|m| {
                                        let id = m["id"].as_str().unwrap_or_default().to_string();
                                        let name = m["name"].as_str().unwrap_or_default();
                                        let desc = m["description"].as_str().unwrap_or_default();
                                        let started = m["started_at_ms"].as_u64().unwrap_or(0);
                                        (id, format!("[monitor] {name}: {desc}"), started)
                                    })
                                    .collect();
                                if let Some(t) = w.tabs.iter_mut().find(|t| t.id == tab) {
                                    frontend_tui::live::sync_monitors(&mut t.view, &sync_list);
                                }
                                if active.is_empty() && lines.is_empty() {
                                    lines.push("No active monitors for this session.".to_string());
                                }
                                for m in &active {
                                    lines.push(format!(
                                        "{:<8} {:<16} {}  (lines: {})",
                                        m["id"].as_str().unwrap_or_default(),
                                        m["name"].as_str().unwrap_or_default(),
                                        m["description"].as_str().unwrap_or_default(),
                                        m["lines_sent"].as_u64().unwrap_or(0),
                                    ));
                                }
                                let recent = val["recent"].as_array().cloned().unwrap_or_default();
                                if !recent.is_empty() {
                                    lines.push("Recent:".to_string());
                                    for m in recent.iter().rev().take(5) {
                                        lines.push(format!(
                                            "{:<8} {:<16} [{}] {}",
                                            m["id"].as_str().unwrap_or_default(),
                                            m["name"].as_str().unwrap_or_default(),
                                            m["status"].as_str().unwrap_or_default(),
                                            m["description"].as_str().unwrap_or_default(),
                                        ));
                                    }
                                }
                            }
                            Err(why) => lines.push(format!("Could not list monitors: {why}")),
                        }
                    } else {
                        lines.push("The daemon is not running.".to_string());
                    }
                    if let Some(t) = w.tabs.iter_mut().find(|t| t.id == tab) {
                        t.view.transcript.push(frontend_tui::model::Item::Tips { label: "MONITORS".into(), lines });
                    }
                }
                Outgoing::StepDebug { tab, on } => self.sessions.step_debug(tab, on),
                Outgoing::Nick { tab, name } => self.sessions.nick(tab, name),
                Outgoing::Unqueue { tab, text } => {
                    self.sessions.unqueue(tab, &text);
                }
                Outgoing::OpenDashboard { tab } => {
                    let text = match dashboard_url(&self.root) {
                        Ok(url) if can_open_browser() && open_browser(&url) => "Opened the project's dashboard in the browser.".to_string(),
                        Ok(url) => {
                            // No browser here (an ssh window): the address on a line of its own, to copy.
                            if let Some(t) = w.tabs.iter_mut().find(|t| t.id == tab) {
                                t.view.transcript.push(frontend_tui::model::Item::Tips { label: "DASHBOARD".into(), lines: vec!["Open it in a browser on the daemon's machine:".into(), url] });
                            }
                            "No browser here: the dashboard's address is in the conversation.".to_string()
                        }
                        Err(why) => why,
                    };
                    w.toast = Some(frontend_tui::model::Toast { kind: frontend_tui::model::InboundKind::System, from: "dashboard".into(), text });
                }
                Outgoing::Init { tab } => {
                    let lines = match init_project(&self.root) {
                        Ok(created) if created.is_empty() => vec!["Nothing to do: the docs tree and .harness/ are already here.".to_string()],
                        Ok(created) => std::iter::once(format!("Created {} files:", created.len())).chain(created).collect(),
                        Err(e) => vec![format!("Could not initialize: {e}")],
                    };
                    if let Some(t) = w.tabs.iter_mut().find(|t| t.id == tab) {
                        t.view.transcript.push(frontend_tui::model::Item::Tips { label: "INIT".into(), lines });
                    }
                }
                Outgoing::ApproveChecks { tab } => {
                    let line = match self.checks_shown.take() {
                        None => "No checks are waiting for approval.".to_string(),
                        Some(file) => match config::data_dir().map_err(|e| e.to_string()).and_then(|d| harness_session::approve_acceptance(&d.to_string_lossy(), &self.root, &file)) {
                            Ok(()) => "Approved. If the file changes, a task asks again.".to_string(),
                            Err(e) => format!("Not approved: {e}"),
                        },
                    };
                    if let Some(t) = w.tabs.iter_mut().find(|t| t.id == tab) {
                        t.view.transcript.push(frontend_tui::model::Item::Tips { label: "CHECKS".into(), lines: vec![line] });
                    }
                }
                Outgoing::Answer { tab, choice } => {
                    let answer = match choice {
                        0 => harness_api::Answer::AllowOnce,
                        1 => harness_api::Answer::AlwaysAllow,
                        _ => harness_api::Answer::Deny,
                    };
                    self.sessions.answer(tab, answer);
                    if w.overlay.is_none() {
                        w.overlay = self.asks.pop_front().map(Overlay::Permission);
                    }
                }
                Outgoing::Stop { tab } => self.sessions.stop(tab),
                // A room's tab is only a view: closing it leaves the room as it is (CON-203).
                Outgoing::CloseTab { tab } if self.room_tabs.contains_key(&tab) => {
                    self.room_tabs.remove(&tab);
                }
                Outgoing::CloseTab { tab } => self.sessions.close_tab(tab),
                Outgoing::RoomPost { tab, text } => {
                    let Some(room) = self.room_tabs.get(&tab).cloned() else { continue };
                    if let Err(why) = self.sessions.room_user("room_user_post", tab, serde_json::json!({"room": room, "text": text}))
                        && let Some(t) = w.tabs.iter_mut().find(|t| t.id == tab)
                    {
                        t.view.transcript.push(frontend_tui::model::Item::Tips { label: "NOT SENT".into(), lines: vec![why] });
                    }
                }
                Outgoing::RoomClose { tab } => {
                    let Some(room) = self.room_tabs.get(&tab).cloned() else { continue };
                    if let Err(why) = self.sessions.room_user("room_user_close", tab, serde_json::json!({"room": room}))
                        && let Some(t) = w.tabs.iter_mut().find(|t| t.id == tab)
                    {
                        t.view.transcript.push(frontend_tui::model::Item::Tips { label: "ROOM".into(), lines: vec![why] });
                    }
                }
                Outgoing::SaveTelegram { token, users } => {
                    let saved = config::load().and_then(|mut c| {
                        if let Some(token) = token {
                            c.telegram.token = Some(token);
                        }
                        c.telegram.allowed_users = users;
                        config::save(&c)
                    });
                    let reloaded = saved.map_err(|e| e.to_string()).and_then(|_| {
                        let client = config::data_dir().ok().and_then(|d| harness_daemon::client::Client::find(&d)).ok_or("the daemon is not running")?;
                        client.telegram_reload()
                    });
                    let status = match reloaded {
                        Ok(_) => telegram_status(),
                        Err(error) => format!("Could not save: {error}"),
                    };
                    if let Some(frontend_tui::model::Overlay::Settings(s)) = &mut w.overlay {
                        s.telegram.status = status;
                    }
                    w.telegram = Some(self.telegram_page());
                    w.voice = Some(self.voice_page());
                    w.memory = Some(self.memory_page());
            w.tools = Some(self.tools_page(String::new()));
            w.journal_issues = Some(self.journal_issues_page(String::new()));
            w.games = Some(games_page(String::new()));
            w.pipelines = Some(pipelines_page(&self.root, String::new()));
            w.team = team_page(&self.root, String::new());
            w.chats = Some(chats_page(&self.root, String::new()));
            w.skills = Some(harness_session::skills::skills(&self.root, harness_session::skills::users_skills_dir().as_deref()).into_iter().map(|s| (s.name, s.description, s.from.to_string())).collect());
            w.protocols = Some(protocol_list(&self.root));
            w.protocols_page = Some(self.protocols_page(w.tabs.get(w.active).and_then(|t| self.sessions.session_of(t.id)), String::new()));
            w.policy = Some(self.policy_page(String::new()));
            w.profiles = Some(self.profiles_page(String::new()));
                }
                Outgoing::SaveMapLimit { limit } => {
                    let saved = config::load().and_then(|mut c| {
                        c.session.map_max_nodes = limit;
                        config::save(&c)
                    });
                    if let Err(error) = saved && let Some(frontend_tui::model::Overlay::Settings(s)) = &mut w.overlay {
                        s.memory.status = format!("Could not save: {error}");
                    }
                    w.memory = Some(self.memory_page());
            w.tools = Some(self.tools_page(String::new()));
            w.journal_issues = Some(self.journal_issues_page(String::new()));
            w.games = Some(games_page(String::new()));
            w.pipelines = Some(pipelines_page(&self.root, String::new()));
            w.team = team_page(&self.root, String::new());
            w.chats = Some(chats_page(&self.root, String::new()));
            w.skills = Some(harness_session::skills::skills(&self.root, harness_session::skills::users_skills_dir().as_deref()).into_iter().map(|s| (s.name, s.description, s.from.to_string())).collect());
            w.protocols = Some(protocol_list(&self.root));
            w.protocols_page = Some(self.protocols_page(w.tabs.get(w.active).and_then(|t| self.sessions.session_of(t.id)), String::new()));
            w.policy = Some(self.policy_page(String::new()));
            w.profiles = Some(self.profiles_page(String::new()));
                }
                Outgoing::SaveMcpServer { name, on } => {
                    let saved = config::load().and_then(|mut c| {
                        c.session.mcp_off.retain(|n| *n != name);
                        if !on {
                            c.session.mcp_off.push(name.clone());
                        }
                        config::save(&c)?;
                        if self.real {
                            let note = {
                                let urls = self.urls.clone();
                                std::sync::Arc::new(move |tab: u64| callback_note(&urls, tab))
                            };
                            let host = host_for(note, self.reload_asked.clone(), selection_summary(&c.session));
                            let (root, data) = (self.root.clone(), config::data_dir()?);
                            let for_link = c.session.clone();
                            let session = c.session.clone();
                            let _ = self.sessions.configure(&root, &for_link, || harness_session::with_host(session, root.clone(), data, host));
                        }
                        Ok(())
                    });
                    if let Err(error) = saved && let Some(frontend_tui::model::Overlay::Settings(s)) = &mut w.overlay {
                        s.tools.status = format!("Could not save: {error}");
                    }
                }
                Outgoing::SyncMcpServers => {
                    let status = match config::load().and_then(|mut c| {
                        let (added, refreshed) = harness_session::sync_delegate_mcp_servers(
                            &mut c.session,
                            &self.root,
                            &|name| std::env::var(name).ok(),
                        );
                        config::save(&c)?;
                        if self.real {
                            let note = {
                                let urls = self.urls.clone();
                                std::sync::Arc::new(move |tab: u64| callback_note(&urls, tab))
                            };
                            let host = host_for(note, self.reload_asked.clone(), selection_summary(&c.session));
                            let (root, data) = (self.root.clone(), config::data_dir()?);
                            let for_link = c.session.clone();
                            let session = c.session.clone();
                            let _ = self.sessions.configure(&root, &for_link, || harness_session::with_host(session, root.clone(), data, host));
                        }
                        Ok((added, refreshed, c.session.mcp_servers.len()))
                    }) {
                        Ok((added, refreshed, total)) => format!(
                            "Updated: {added} added, {refreshed} refreshed ({total} in multitool). Applies on new tab / restart."
                        ),
                        Err(error) => format!("Could not update MCP servers: {error}"),
                    };
                    let page = self.tools_page(status);
                    if let Some(frontend_tui::model::Overlay::Settings(s)) = &mut w.overlay {
                        s.tools = page.clone();
                    }
                    w.tools = Some(page);
                }
                Outgoing::InstallChromeBridge => {
                    let status = match config::data_dir()
                        .map_err(|e| e.to_string())
                        .and_then(|data| chrome::install_default(&data))
                    {
                        Ok(report) => format!(
                            "Chrome bridge installed ({} manifest(s)). Load unpacked in chrome://extensions: {}",
                            report.manifests.len(),
                            report.ext_dir.display()
                        ),
                        Err(error) => format!("Chrome bridge install failed: {error}"),
                    };
                    let page = self.tools_page(status);
                    if let Some(frontend_tui::model::Overlay::Settings(s)) = &mut w.overlay {
                        let cursor = s.tools.cursor;
                        s.tools = frontend_tui::model::ToolsPage { cursor, ..page.clone() };
                    }
                    w.tools = Some(page);
                }
                Outgoing::SaveSearchPage { limit } => {
                    let saved = config::load().and_then(|mut c| {
                        c.session.search_max_linked = limit;
                        config::save(&c)
                    });
                    if let Err(error) = saved && let Some(frontend_tui::model::Overlay::Settings(s)) = &mut w.overlay {
                        s.memory.status = format!("Could not save: {error}");
                    }
                    w.memory = Some(self.memory_page());
            w.tools = Some(self.tools_page(String::new()));
            w.journal_issues = Some(self.journal_issues_page(String::new()));
            w.games = Some(games_page(String::new()));
            w.pipelines = Some(pipelines_page(&self.root, String::new()));
            w.team = team_page(&self.root, String::new());
            w.chats = Some(chats_page(&self.root, String::new()));
            w.skills = Some(harness_session::skills::skills(&self.root, harness_session::skills::users_skills_dir().as_deref()).into_iter().map(|s| (s.name, s.description, s.from.to_string())).collect());
            w.protocols = Some(protocol_list(&self.root));
            w.protocols_page = Some(self.protocols_page(w.tabs.get(w.active).and_then(|t| self.sessions.session_of(t.id)), String::new()));
            w.policy = Some(self.policy_page(String::new()));
            w.profiles = Some(self.profiles_page(String::new()));
                }
                Outgoing::DownloadVoiceModel { model } => {
                    let progress: std::sync::Arc<std::sync::Mutex<VoiceDownload>> = Default::default();
                    self.voice_download = Some(progress.clone());
                    let wanted = harness_speech::model(&model).ok_or_else(|| format!("no model {model}"));
                    let data = config::data_dir().map_err(|e| e.to_string());
                    std::thread::spawn(move || {
                        let ours = progress.clone();
                        let end = wanted.and_then(|wanted| {
                            harness_speech::install(&data?, wanted, &mut |step| {
                                let mb = |bytes: u64| bytes / (1024 * 1024);
                                ours.lock().expect("download").how_far = match step {
                                    harness_speech::Progress::Fetching { what, have, whole: Some(whole) } => format!("{what}: {} of {} MB", mb(have), mb(whole)),
                                    harness_speech::Progress::Fetching { what, have, whole: None } => format!("{what}: {} MB", mb(have)),
                                    harness_speech::Progress::Unpacking { what } => format!("{what}: unpacking"),
                                };
                            })
                        });
                        progress.lock().expect("download").end = Some(end);
                    });
                }
                Outgoing::ListVoiceDevices => {
                    let asked: std::sync::Arc<std::sync::Mutex<Option<harness_speech::InputDevices>>> = Default::default();
                    self.voice_devices = Some(asked.clone());
                    std::thread::spawn(move || *asked.lock().expect("devices") = Some(harness_speech::input_devices()));
                }
                Outgoing::SaveVoice { engine, model, device } => {
                    let saved = config::load().and_then(|mut c| {
                        c.voice.backend = engine;
                        c.voice.model = Some(model).filter(|m| !m.is_empty());
                        (c.voice.device, c.voice.device_name) = device.map_or((None, None), |d| (Some(d.id), Some(d.name)));
                        config::save(&c)
                    });
                    let reloaded = saved.map_err(|e| e.to_string()).and_then(|_| {
                        let client = config::data_dir().ok().and_then(|d| harness_daemon::client::Client::find(&d)).ok_or("the daemon is not running")?;
                        client.telegram_reload()
                    });
                    if let (Err(error), Some(frontend_tui::model::Overlay::Settings(s))) = (&reloaded, &mut w.overlay) {
                        s.voice.status = format!("Could not save: {error}");
                    }
                    w.voice = Some(self.voice_page());
                    w.memory = Some(self.memory_page());
            w.tools = Some(self.tools_page(String::new()));
            w.journal_issues = Some(self.journal_issues_page(String::new()));
            w.games = Some(games_page(String::new()));
            w.pipelines = Some(pipelines_page(&self.root, String::new()));
            w.team = team_page(&self.root, String::new());
            w.chats = Some(chats_page(&self.root, String::new()));
            w.skills = Some(harness_session::skills::skills(&self.root, harness_session::skills::users_skills_dir().as_deref()).into_iter().map(|s| (s.name, s.description, s.from.to_string())).collect());
            w.protocols = Some(protocol_list(&self.root));
            w.protocols_page = Some(self.protocols_page(w.tabs.get(w.active).and_then(|t| self.sessions.session_of(t.id)), String::new()));
            w.policy = Some(self.policy_page(String::new()));
            w.profiles = Some(self.profiles_page(String::new()));
                }
                Outgoing::StartVoiceTest { model, device } => {
                    let started = harness_speech::model(&model).ok_or_else(|| format!("no model {model}")).and_then(|model| Ok((model, harness_speech::Recording::start(device.as_deref())?)));
                    match started {
                        Ok((model, recording)) => self.voice_test = Some(VoiceTestRun { recording: Some(recording), model, heard: Default::default() }),
                        Err(why) => {
                            if let Some(frontend_tui::model::Overlay::Settings(s)) = &mut w.overlay {
                                s.voice.test = frontend_tui::model::VoiceTest::Idle;
                                s.voice.status = why;
                            }
                        }
                    }
                }
                Outgoing::StopVoiceTest => self.stop_voice_test(),
                Outgoing::SaveCallbacks { handlers, disabled } => {
                    let settings = harness_daemon::conditions::ProjectCallbacks { handlers: handlers.into_iter().collect(), disabled };
                    let note = match harness_daemon::conditions::write_project(&self.root, &settings) {
                        Ok(()) => format!("Saved .harness/callbacks.toml. {}", self.reload_daemon()),
                        Err(e) => format!("Could not save: {e}"),
                    };
                    w.callbacks = Some(self.callbacks_page());
                    w.telegram = Some(self.telegram_page());
                    w.voice = Some(self.voice_page());
                    w.memory = Some(self.memory_page());
            w.tools = Some(self.tools_page(String::new()));
            w.journal_issues = Some(self.journal_issues_page(String::new()));
            w.games = Some(games_page(String::new()));
            w.pipelines = Some(pipelines_page(&self.root, String::new()));
            w.team = team_page(&self.root, String::new());
            w.chats = Some(chats_page(&self.root, String::new()));
            w.skills = Some(harness_session::skills::skills(&self.root, harness_session::skills::users_skills_dir().as_deref()).into_iter().map(|s| (s.name, s.description, s.from.to_string())).collect());
            w.protocols = Some(protocol_list(&self.root));
            w.protocols_page = Some(self.protocols_page(w.tabs.get(w.active).and_then(|t| self.sessions.session_of(t.id)), String::new()));
            w.policy = Some(self.policy_page(String::new()));
            w.profiles = Some(self.profiles_page(String::new()));
                    w.view_mut().transcript.push(frontend_tui::model::Item::Tips { label: "CALLBACKS".into(), lines: vec![note] });
                }
                Outgoing::Reload => {
                    self.reload_by_user = true;
                    self.reload_asked.store(true, std::sync::atomic::Ordering::SeqCst);
                }
                Outgoing::ReloadCallbacks => {
                    let note = self.reload_daemon();
                    w.view_mut().transcript.push(frontend_tui::model::Item::Tips { label: "CALLBACKS".into(), lines: vec![note] });
                }
                Outgoing::SaveSettings { provider, model, context: chosen, delegate, prompt_load, hooks_off } => {
                    let provider = provider_id(&provider);
                    // CON-144: a conversation being moved is not moved again until it is done.
                    if let Some(m) = w.moving.iter().find(|m| m.tab == w.tabs[w.active].id) {
                        w.toast = Some(frontend_tui::overlay::system_toast(&moving_refusal(m)));
                        continue;
                    }
                    let auth = w.auth.clone().unwrap_or_default();
                    let context = auth.models.iter().chain(auth.provider_models.iter().flat_map(|(_, m)| m)).find(|m| m.id == model).and_then(|m| m.context);
                    let tab = w.tabs[w.active].id;
                    let now = self.sessions.choice_of(tab).map_or_else(|| (self.provider.clone(), self.model.clone()), |c| (c.provider, c.model));
                    let previous = Some(now).filter(|(p, m)| (p, m) != (&provider, &model));
                    let note = match self.save_settings_with(&provider, &model, context, chosen, Some(delegate), Some(prompt_load), Some(hooks_off)) {
                        Ok(()) => {
                            self.previous_adapter = previous;
                            self.apply_to_tab(w, tab, &provider, &model);
                            // Rebind every other open tab (or queue `rebind_after` if busy) so updated
                            // permission policy (`permissions = "skip"` / `delegate_skip`, hooks, prompt
                            // load) applies across all open tabs while each keeps its own model choice (journal#3285).
                            for t in &w.tabs {
                                if t.id != tab && (t.view.generating || !self.sessions.rebind(t.id)) {
                                    self.rebind_after.insert(t.id);
                                }
                            }
                            // The settings open next time as they were saved.
                            w.auth = Some(self.auth_page(w.auth.take()));
                            let model = if model.is_empty() { "its own default model".to_string() } else { model.clone() };
                            format!("This conversation and new ones use {provider} / {model} (prompt load: {}). Other conversations stay on theirs.", prompt_load.as_str())
                        }
                        Err(e) => format!("Could not save the settings: {e}"),
                    };
                    w.view_mut().transcript.push(frontend_tui::model::Item::Tips { label: "SETTINGS".into(), lines: vec![note] });
                }
                Outgoing::ProtocolHookToggle { name, scope, event, enabled, attached, protocol, text } => {
                    let sid = w.tabs.get(w.active).and_then(|t| self.sessions.session_of(t.id));
                    let places = self.hook_places(sid.clone());
                    let status = match harness_session::message_hooks::HookScope::parse(&scope) {
                        Ok(sc) => {
                            let res = if attached {
                                places.set_enabled(sc, &name, enabled).map(|_| ())
                            } else {
                                let ev = harness_session::message_hooks::HookEventKind::parse(&event)
                                    .unwrap_or(harness_session::message_hooks::HookEventKind::OnStart);
                                let mut hooks = places.load_scope(sc);
                                hooks.push(harness_session::message_hooks::MessageHook {
                                    name: name.clone(),
                                    event: ev,
                                    protocol,
                                    text: if text.trim().is_empty() { None } else { Some(text) },
                                    matcher: None,
                                    continue_turn: ev.is_post_turn(),
                                    enabled,
                                });
                                places.save_scope(sc, &hooks).map(|_| ())
                            };
                            match res {
                                Ok(()) => format!("{} {} ({}).", if enabled { "Enabled" } else { "Disabled" }, name, scope),
                                Err(e) => format!("Could not update {name}: {e}"),
                            }
                        }
                        Err(e) => format!("Invalid scope: {e}"),
                    };
                    w.protocols_page = Some(self.protocols_page(sid, status));
                    show_protocols(w);
                }
                Outgoing::ProtocolHookSave { original_name, original_scope, name, event, scope, matcher, text } => {
                    let sid = w.tabs.get(w.active).and_then(|t| self.sessions.session_of(t.id));
                    let places = self.hook_places(sid.clone());
                    let res = (|| -> std::result::Result<String, String> {
                        let clean_name = harness_session::message_hooks::validate_name(&name)?;
                        let ev = harness_session::message_hooks::HookEventKind::parse(&event)?;
                        let sc = harness_session::message_hooks::HookScope::parse(&scope)?;
                        let clean_text = text.trim().to_string();
                        if clean_text.is_empty() {
                            return Err("instructions cannot be empty".into());
                        }
                        if let (Some(orig_n), Some(orig_s)) = (original_name.as_deref(), original_scope.as_deref())
                            && (orig_n != clean_name || orig_s != sc.as_str())
                            && let Ok(old_sc) = harness_session::message_hooks::HookScope::parse(orig_s)
                        {
                            let mut old_hooks = places.load_scope(old_sc);
                            let before = old_hooks.len();
                            old_hooks.retain(|h| h.name != orig_n);
                            if old_hooks.len() != before {
                                let _ = places.save_scope(old_sc, &old_hooks);
                            }
                        }
                        let mut hooks = places.load_scope(sc);
                        let matcher_opt = if matches!(ev, harness_session::message_hooks::HookEventKind::PreToolCall | harness_session::message_hooks::HookEventKind::PostToolCall) {
                            let m = matcher.trim();
                            (!m.is_empty()).then(|| m.to_string())
                        } else {
                            None
                        };
                        let existing_enabled = hooks.iter().find(|h| h.name == clean_name).map(|h| h.enabled).unwrap_or(true);
                        let entry = harness_session::message_hooks::MessageHook {
                            name: clean_name.clone(),
                            event: ev,
                            protocol: None,
                            text: Some(clean_text),
                            matcher: matcher_opt,
                            continue_turn: ev == harness_session::message_hooks::HookEventKind::PostMessage,
                            enabled: existing_enabled,
                        };
                        if let Some(slot) = hooks.iter_mut().find(|h| h.name == clean_name) {
                            *slot = entry;
                        } else {
                            hooks.push(entry);
                        }
                        places.save_scope(sc, &hooks)?;
                        Ok(format!("Saved {} ({} · {}).", clean_name, ev.as_str(), sc.as_str()))
                    })();
                    let status = match res {
                        Ok(msg) => msg,
                        Err(e) => format!("Not saved: {e}"),
                    };
                    w.protocols_page = Some(self.protocols_page(sid, status));
                    show_protocols(w);
                }
                Outgoing::ProtocolHookDelete { name, scope } => {
                    let sid = w.tabs.get(w.active).and_then(|t| self.sessions.session_of(t.id));
                    let places = self.hook_places(sid.clone());
                    let status = match harness_session::message_hooks::HookScope::parse(&scope) {
                        Ok(sc) => {
                            let mut hooks = places.load_scope(sc);
                            let before = hooks.len();
                            hooks.retain(|h| h.name != name);
                            if hooks.len() == before {
                                format!("No hook named {name} in {scope} scope.")
                            } else {
                                match places.save_scope(sc, &hooks) {
                                    Ok(_) => format!("Removed {name} ({scope})."),
                                    Err(e) => format!("Could not remove {name}: {e}"),
                                }
                            }
                        }
                        Err(e) => format!("Invalid scope: {e}"),
                    };
                    w.protocols_page = Some(self.protocols_page(sid, status));
                    show_protocols(w);
                }
                Outgoing::SavePolicy { zero_trust_mode, zero_trust_on_danger, reviewer_provider, reviewer_model, plan_first } => {
                    let res = config::load().and_then(|mut c| {
                        c.session.zero_trust.mode = harness_api::ZeroTrustMode::parse(&zero_trust_mode).unwrap_or_default();
                        c.session.zero_trust.on_danger = harness_api::ZeroTrustOnDanger::parse(&zero_trust_on_danger).unwrap_or_default();
                        c.session.zero_trust.reviewer_provider = (!reviewer_provider.trim().is_empty()).then(|| reviewer_provider.trim().to_string());
                        c.session.zero_trust.reviewer_model = (!reviewer_model.trim().is_empty()).then(|| reviewer_model.trim().to_string());
                        c.session.plan_first = (!plan_first.trim().is_empty()).then(|| plan_first.trim().to_string());
                        config::save(&c)?;
                        self.rebuild_factory(c.session)
                    });
                    let status = match res {
                        Ok(_) => {
                            for t in &w.tabs {
                                if t.view.generating || !self.sessions.rebind(t.id) {
                                    self.rebind_after.insert(t.id);
                                }
                            }
                            format!("Saved: Zero Trust = {zero_trust_mode} ({zero_trust_on_danger}), plan_first = {plan_first}.")
                        }
                        Err(e) => format!("Not saved: {e:#}"),
                    };
                    let page = self.policy_page(status);
                    w.policy = Some(page.clone());
                    if let Some(frontend_tui::model::Overlay::Settings(s)) = &mut w.overlay {
                        let cursor = s.policy.cursor;
                        s.policy = frontend_tui::model::PolicyPage { cursor, ..page };
                    }
                }
            }
        }
    }

    /// What the sessions said reaches the view. Returns whether anything did.
    fn receive(&mut self, state: &mut frontend_tui::AppState) -> bool {
        use frontend_tui::live::{Feed, permission};
        use frontend_tui::model::{Item, Mode, Overlay, TabMark};
        use harness_session::FromSession;
        let messages = self.sessions.drain();
        let any = !messages.is_empty();
        let Mode::Session(w) = &mut state.mode else { return any };
        let active = w.tabs.get(w.active).map(|t| t.id);
        for message in messages {
            let window = self.context_window;
            match message {
                FromSession::Spawn { tab: master, nick, provider, model, task } => {
                    // A tab of the master's group, beside it; the user stays where they are.
                    let was = w.tabs[w.active].id;
                    frontend_tui::debug::open_tab(w, &nick);
                    let Some(mut opened) = w.tabs.pop() else { continue };
                    let id = opened.id;
                    opened.view.agent_name = Some(nick.clone());
                    opened.view.orchestra = Some("slave".to_string());
                    frontend_tui::live::show_mode(&mut opened.view);
                    opened.view.background.clear();
                    frontend_tui::live::set_status(&mut opened.view, "ADAPTER", &provider);
                    frontend_tui::live::set_status(&mut opened.view, "PROFILE", &profile_label());
                    frontend_tui::live::set_status(&mut opened.view, "MODEL", &model);
                    let mut at = w.tabs.iter().position(|t| t.id == master).map_or(w.tabs.len(), |i| i + 1);
                    while w.tabs.get(at).is_some_and(|t| t.view.orchestra.as_deref() == Some("slave")) {
                        at += 1;
                    }
                    w.tabs.insert(at, opened);
                    w.active = w.tabs.iter().position(|t| t.id == was).unwrap_or(0);
                    if let Err(why) = self.sessions.adopt(id, master, &nick, &provider, &model, task) {
                        w.view_mut().transcript.push(frontend_tui::model::Item::Tips { label: "ORCHESTRA".into(), lines: vec![why] });
                    }
                }
                FromSession::Room { tab: master, event } => self.room_event(w, master, &event),
                FromSession::CloseTab { tab } => {
                    if let Some(at) = w.tabs.iter().position(|t| t.id == tab)
                        && w.tabs.len() > 1
                    {
                        let was = w.tabs[w.active].id;
                        w.tabs.remove(at);
                        self.feeds.remove(&tab);
                        w.active = w.tabs.iter().position(|t| t.id == was).unwrap_or(at.min(w.tabs.len() - 1));
                    }
                }
                FromSession::Queued { tab, message } => {
                    if let Some(t) = w.tabs.iter_mut().find(|t| t.id == tab) {
                        t.view.queued.push(message);
                    }
                }
                FromSession::Entry { tab, entry } => {
                    if self.shown_up_to.get(&tab).is_some_and(|seq| entry.seq <= *seq) {
                        continue;
                    }
                    if self.context_chosen && matches!(entry.event, harness_api::Event::ContextWindow { .. }) {
                        continue;
                    }
                    if let harness_api::Event::StepDebug { on, .. } = entry.event {
                        self.note_step_debug(tab, on);
                    }
                    let feed = self.feeds.entry(tab).or_insert_with(|| Feed::new(local_time, window));
                    if let Some(t) = w.tabs.iter_mut().find(|t| t.id == tab) {
                        feed.apply(&mut t.view, &entry);
                        frontend_tui::live::name_tab(t);
                        // A plan is not billed per token: its COST says so, and what the same
                        // tokens would cost on the API.
                        if let harness_api::Event::TurnFinished { usage, .. } = &entry.event {
                            let field = |name: &str| t.view.status.fields.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone()).unwrap_or_default();
                            let (adapter, model, cost) = (field("ADAPTER"), field("MODEL"), field("COST"));
                            // What Claude Code itself reports; it may be covered by a plan.
                            if adapter == "claude-code" {
                                frontend_tui::live::set_status(&mut t.view, "COST", &format!("~{cost} by Claude Code"));
                            }
                            if adapter == "chatgpt" {
                                let total = self.plan_cost.entry(tab).or_default();
                                *total += harness_provider_openai::prices::cost_micro_usd(&model, usage).unwrap_or(0);
                                frontend_tui::live::set_status(&mut t.view, "COST", &format!("in plan (~${:.2} at API)", *total as f64 / 1e6));
                            }
                        }
                        w.journal.extend(feed.take_known());
                        if Some(tab) != active && matches!(entry.event, harness_api::Event::TurnFinished { .. }) {
                            t.mark = match t.mark {
                                TabMark::Unread(n) => TabMark::Unread(n + 1),
                                _ => TabMark::Unread(1),
                            };
                        }
                    }
                }
                FromSession::Ask { tab, call, capabilities } => {
                    if let Some(a) = w.tabs.iter_mut().find(|t| t.id == tab).and_then(|t| t.view.activity.as_mut()) {
                        a.state = "Waiting for your answer".to_string();
                    }
                    let view = permission(tab, &call, &capabilities, &self.root);
                    if w.overlay.is_none() {
                        w.overlay = Some(Overlay::Permission(view));
                    } else {
                        self.asks.push_back(view);
                    }
                }
                FromSession::AskWithdrawn { tab, call_id, approved } => {
                    // Answered elsewhere (CON-163): its card goes, shown or queued, and a key
                    // pressed now answers nothing of it; a toast says how (journal#1188).
                    let tool = withdraw_ask(&mut w.overlay, &mut self.asks, tab, &call_id);
                    // A card replaced by a newer one of the same protocol was answered nowhere: no toast.
                    if let Some(text) = withdrawn_toast(tool.as_deref().unwrap_or("mode__plan_exit"), approved) {
                        w.toast = Some(frontend_tui::model::Toast { kind: frontend_tui::model::InboundKind::System, from: "telegram".into(), text: text.to_string() });
                    }
                    if let Some(a) = w.tabs.iter_mut().find(|t| t.id == tab).and_then(|t| t.view.activity.as_mut())
                        && a.state == "Waiting for your answer"
                    {
                        a.state = if approved { "Approved on Telegram" } else { "Rejected on Telegram" }.to_string();
                    }
                }
                FromSession::Ended { tab, end } => {
                    if self.rebind_after.contains(&tab) && self.sessions.rebind(tab) {
                        self.rebind_after.remove(&tab);
                    }
                    let feed = self.feeds.entry(tab).or_insert_with(|| Feed::new(local_time, window));
                    if let Some(t) = w.tabs.iter_mut().find(|t| t.id == tab) {
                        feed.run_ended(&mut t.view);
                        if end == harness_core::RunEnd::Abandoned {
                            t.view.transcript.push(frontend_tui::model::Item::Tips { label: "STOPPED".into(), lines: vec!["Stopped. Say what to do instead.".to_string()] });
                        }
                    }
                }
                FromSession::Progress { tab, progress } => {
                    if let Some(m) = w.moving.iter_mut().find(|m| m.tab == tab) {
                        m.what = progress.what;
                        m.done = progress.done;
                        m.total = progress.total;
                        m.bytes = progress.unit == harness_api::platform::progress::Unit::Bytes;
                    }
                }
                FromSession::Synced { tab, error } => {
                    self.syncing.remove(&tab);
                    w.moving.retain(|m| m.tab != tab);
                    if let Some(message) = &error {
                        let first = message.lines().next().unwrap_or_default();
                        w.toast = Some(frontend_tui::overlay::system_toast(&format!("Could not move the conversation: {first}. It stays where it was.")));
                    }
                    if let Some(message) = error {
                        if let Some(t) = w.tabs.iter_mut().find(|t| t.id == tab) {
                            t.view.transcript.push(Item::Tips { label: "COULD NOT SYNC THE CONVERSATION".into(), lines: message.lines().map(str::to_string).collect() });
                        }
                        // CON-81: it stays on the adapter it had.
                        if let Some((provider, model)) = self.previous_adapter.take()
                            && self.save_settings(&provider, &model, None, None).is_ok()
                        {
                            self.apply_to_tab(w, tab, &provider, &model);
                        }
                    } else if self.syncing.is_empty() {
                        self.previous_adapter = None;
                    }
                }
                FromSession::Unavailable { tab, message } => {
                    self.syncing.remove(&tab);
                    w.moving.retain(|m| m.tab != tab);
                    if let Some(t) = w.tabs.iter_mut().find(|t| t.id == tab) {
                        t.view.generating = false;
                        t.view.transcript.push(Item::Tips { label: "CANNOT START THE SESSION".into(), lines: message.lines().map(str::to_string).collect() });
                    }
                }
            }
        }
        any
    }
}

/// `multitool run`: a real session without the UI, for debugging a provider or a tool.
/// A provider row of the settings as the configuration names it.
fn provider_id(row: &str) -> String {
    match row {
        "Anthropic API" => "anthropic".to_string(),
        "OpenAI-compatible" => "openai".to_string(),
        "Local" => "local".to_string(),
        "Ollama" => "ollama".to_string(),
        frontend_tui::model::PLAN_PROVIDER => "chatgpt".to_string(),
        frontend_tui::model::DELEGATE_PROVIDER => "claude-code".to_string(),
        other => other.to_string(),
    }
}

/// This profile's ChatGPT credential store (CON-122); the data directory's if it cannot be named.
fn harness_session_store(data_dir: &std::path::Path) -> harness_auth_chatgpt::Store {
    config::chatgpt_dir().map_or_else(|_| harness_auth_chatgpt::Store::new(data_dir), |dir| harness_auth_chatgpt::Store::at(&dir))
}

fn plan_base_url(session: &harness_session::Settings) -> String {
    provider_base_url(session, "chatgpt")
}

/// Where a provider's server is: as configured, or its usual place.
fn provider_base_url(session: &harness_session::Settings, id: &str) -> String {
    let usual = match id {
        "local" => LOCAL_BASE_URL,
        "ollama" => harness_provider_ollama::DEFAULT_BASE_URL,
        _ => "https://api.openai.com/v1",
    };
    session.providers.get(id).and_then(|p| p["base_url"].as_str()).unwrap_or(usual).to_string()
}

/// Ollama's address, the usual local server.
const LOCAL_BASE_URL: &str = "http://127.0.0.1:11434/v1";

/// Opens the user's browser. MULTITOOL_BROWSER names another command, or `none`.
/// The address of a project's dashboard (CON-206): the daemon's page of this folder's project,
/// with the dashboard token (CON-212). The project is named by a hash of its key, not by its folder.
fn dashboard_url(root: &str) -> Result<String, String> {
    let data = config::data_dir().map_err(|e| e.to_string())?;
    let text = std::fs::read_to_string(harness_daemon::address_path(&data)).map_err(|_| "The dashboard is the daemon's: no daemon is running here.".to_string())?;
    let address: harness_daemon::Address = serde_json::from_str(&text).map_err(|e| format!("The daemon's address is unreadable: {e}"))?;
    // The dashboard token, which outlives the daemon's restarts (CON-212), not the admin one.
    let token = harness_daemon::dashboard_token(&data)?;
    Ok(format!("http://127.0.0.1:{}/dashboard/project/{}?token={token}", address.port, harness_daemon::project_dash::id_of_folder(&data, root)))
}

/// Whether this window can show a browser: on Linux and the BSDs only with a display; an ssh
/// session without one gets the address instead (CON-206).
fn can_open_browser() -> bool {
    if std::env::var("MULTITOOL_BROWSER").is_ok() || cfg!(any(target_os = "macos", windows)) {
        return true;
    }
    std::env::var_os("DISPLAY").is_some() || std::env::var_os("WAYLAND_DISPLAY").is_some()
}

fn open_browser(url: &str) -> bool {
    use std::process::{Command, Stdio};
    let mut command = match std::env::var("MULTITOOL_BROWSER") {
        Ok(name) if name == "none" => return false,
        Ok(name) => Command::new(name),
        Err(_) if cfg!(target_os = "macos") => Command::new("open"),
        Err(_) if cfg!(windows) => {
            let mut c = Command::new("cmd");
            c.args(["/C", "start", ""]);
            c
        }
        Err(_) => Command::new("xdg-open"),
    };
    command.arg(url).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().is_ok()
}

/// What a provider's models cost and hold, as lines for the dropdown. A plan's tokens are not
/// charged, so its line says so, with the API's price for comparison.
fn choices(row: &str, models: Vec<harness_auth_chatgpt::ListedModel>) -> Vec<frontend_tui::model::ModelChoice> {
    let money = |(input, output): (f64, f64)| format!("${input:.2} in / ${output:.2} out per 1M");
    models
        .into_iter()
        .map(|m| {
            let known = m.per_million.or_else(|| if row == "Anthropic API" { harness_provider_anthropic::per_million(&m.id) } else { harness_provider_openai::prices::per_million(&m.id) });
            let cost = match (row, known) {
                ("Local", _) => "local, free".to_string(),
                // What it can do decides what the harness sends it (CON-190).
                ("Ollama", _) => {
                    let can: Vec<&str> = ["tools", "thinking", "vision"].into_iter().filter(|c| m.capabilities.iter().any(|x| x == c)).collect();
                    let can = if can.first() == Some(&"tools") { can.join(", ") } else { std::iter::once("no tools: talks only").chain(can).collect::<Vec<_>>().join(", ") };
                    format!("{}free · {can}", if m.name.is_empty() { String::new() } else { format!("{} · ", m.name) })
                }
                (frontend_tui::model::PLAN_PROVIDER, Some(price)) => format!("in your plan (API {})", money(price)),
                (frontend_tui::model::PLAN_PROVIDER, None) => "in your plan".to_string(),
                (_, Some(price)) => money(price),
                (_, None) => "price unknown".to_string(),
            };
            let context = m.context.map_or(String::new(), |c| format!(" · {}k", c / 1000));
            frontend_tui::model::ModelChoice { id: m.id, detail: format!("{cost}{context}"), context: m.context }
        })
        .collect()
}

/// What the terminal is handed to `claude auth` for, on a profile's Claude Code directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ClaudeStep {
    Login,
    Logout,
    /// Out, then in again with another account.
    Switch,
    /// Codex's own sign-in and sign-out, in the profile's Codex folder (journal#913).
    CodexLogin,
    CodexLogout,
    /// Antigravity's own `agy login` and `agy logout` (ADR 0033).
    AgyLogin,
    AgyLogout,
    /// gh's own sign-in, in a project's gh folder (ADR 0028); the name carries the folder.
    GhLogin,
}

/// The open settings show the Profiles tab as it now stands, the line under the cursor kept.
fn show_profiles(w: &mut frontend_tui::model::Workspace) {
    let Some(page) = w.profiles.clone() else { return };
    if let Some(frontend_tui::model::Overlay::Settings(s)) = &mut w.overlay {
        let cursor = s.profiles.cursor.min(page.rows.len().saturating_sub(1));
        s.profiles = frontend_tui::model::ProfilesPage { cursor, ..page };
    }
}

/// The open settings show the Protocols tab as it now stands, keeping cursor in range (CON-242 amended).
fn show_protocols(w: &mut frontend_tui::model::Workspace) {
    let Some(page) = w.protocols_page.clone() else { return };
    if let Some(frontend_tui::model::Overlay::Settings(s)) = &mut w.overlay {
        let cursor = s.protocols.cursor.min(page.rows.len().saturating_sub(1));
        s.protocols = frontend_tui::model::ProtocolsPage { cursor, ..page };
    }
}

/// The status line's word for this window's profile, with where its Claude Code runs when that is
/// not its own (CON-120).
/// `multitool daemon restart|stop` (CON-128): stops the daemon this data directory has, whatever
/// it is doing, and with `start` starts the installed build's, which takes the port it had.
fn daemon_restart(start: bool, only_pid: Option<u32>) -> Result<()> {
    let dir = config::data_dir()?;
    let running = harness_daemon::client::Client::find(&dir);
    let old = running.as_ref().map(|old| {
        let stats = old.stats().unwrap_or_default();
        (stats["pid"].as_u64().map_or("?".to_string(), |p| p.to_string()), stats["conversations"]["busy"].as_u64().unwrap_or(0), old.port())
    });
    // The service's stop: another daemon holding the folder is not the service's to stop.
    if let (Some(want), Some((pid, ..))) = (only_pid, &old)
        && *pid != want.to_string()
    {
        println!("the daemon running is pid {pid}, not {want}: left as it is");
        return Ok(());
    }
    let runs = |busy: u64| match busy {
        0 => "no run was going on".to_string(),
        1 => "1 window's run was stopped".to_string(),
        n => format!("{n} windows' runs were stopped"),
    };
    // Run by a user service (CON-162): a restart is one step of it, so no window can start a
    // daemon of its own in between (journal#1181). `stop` stays below: it is the service's ExecStop.
    if start && let Some(kind) = harness_daemon::service::installed_for(&dir) {
        // One running outside the service makes way first, cleanly.
        if let Some(old) = &running
            && !harness_daemon::service::active(kind)
        {
            old.shutdown().map_err(|e| anyhow!(e))?;
        }
        harness_daemon::service::restart(kind).map_err(|e| anyhow!("the daemon's service would not restart: {e}"))?;
        if let Some((pid, busy, port)) = &old {
            println!("stopped the daemon (pid {pid}, port {port}): {}", runs(*busy));
        }
        let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
        let new = loop {
            if let Some(client) = harness_daemon::client::Client::find(&dir)
                && let Ok(stats) = client.stats()
                && old.as_ref().is_none_or(|(pid, ..)| stats["pid"].as_u64().map(|p| p.to_string()).as_deref() != Some(pid))
            {
                break (client, stats);
            }
            if std::time::Instant::now() > until {
                bail!("the service was restarted, and no new daemon answered in 20 s: see `{}`", harness_daemon::service::status_command(kind));
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        };
        let pid = new.1["pid"].as_u64().map_or("?".to_string(), |p| p.to_string());
        println!("started the daemon through its service (pid {pid}, port {}): open windows reopen their conversations in it", new.0.port());
        return Ok(());
    }
    if let (Some(old), Some((pid, busy, port))) = (&running, &old) {
        old.shutdown().map_err(|e| anyhow!(e))?;
        println!("stopped the daemon (pid {pid}, port {port}): {}", runs(*busy));
    } else {
        println!("no daemon was running");
    }
    if !start {
        return Ok(());
    }
    let program = harness_daemon::own_program()?;
    let new = harness_daemon::client::Client::find_or_start(&dir, &program).map_err(|e| anyhow!(e))?;
    let pid = new.stats().ok().and_then(|s| s["pid"].as_u64()).map_or("?".to_string(), |p| p.to_string());
    println!("started the daemon (pid {pid}, port {}): open windows reopen their conversations in it", new.port());
    Ok(())
}

/// A hand-off of one tab, for `--resume <session>` (its conversation), `--new`, or `--protocol <name|file|link>`.
fn one_tab_handoff(session: Option<String>, protocol: Option<String>) -> Result<PathBuf> {
    let handoff = reload::Handoff {
        active: 0,
        theme: "dark".into(),
        tabs: vec![reload::TabHandoff {
            title: if session.is_some() { "resumed".into() } else { "new".into() },
            session,
            window: None,
            url: None,
            scroll: 0,
            draft: String::new(),
            protocol,
        }],
        tell: None,
        installed: false,
    };
    let dir = config::data_dir()?.join("opened");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("handoff-{}.json", std::process::id()));
    std::fs::write(&path, serde_json::to_string(&handoff)?)?;
    Ok(path)
}

/// The toast of a card answered on Telegram: a plan's (CON-163, journal#1188), a protocol's or its
/// result's (CON-223). None for a protocol's card a newer one replaced, which nobody answered.
fn withdrawn_toast(tool: &str, approved: bool) -> Option<&'static str> {
    Some(match (tool, approved) {
        ("mode__protocol", true) => "✅ Протокол взят в работу в Telegram",
        ("mode__protocol", false) => return None,
        ("mode__protocol_done", true) => "✅ Результат протокола принят в Telegram",
        ("mode__protocol_done", false) => "✏️ Результат протокола не принят в Telegram",
        (_, true) => "✅ План одобрен в Telegram",
        (_, false) => "✏️ План не одобрен в Telegram",
    })
}

/// A question answered elsewhere (CON-163): its card goes, shown or queued, and the next queued
/// one shows in its place. Nothing else is touched.
/// Answers the tool of the card it took away, if one was there.
fn withdraw_ask(overlay: &mut Option<frontend_tui::model::Overlay>, asks: &mut std::collections::VecDeque<frontend_tui::model::PermissionView>, tab: u64, call_id: &str) -> Option<String> {
    let it = |v: &frontend_tui::model::PermissionView| v.tab == Some(tab) && v.call_id == call_id;
    let mut tool = asks.iter().find(|v| it(v)).map(|v| v.tool.clone());
    asks.retain(|v| !it(v));
    if let Some(frontend_tui::model::Overlay::Permission(v)) = overlay.as_ref()
        && it(v)
    {
        tool = Some(v.tool.clone());
        *overlay = asks.pop_front().map(frontend_tui::model::Overlay::Permission);
    }
    tool
}


/// Why this window could not have its conversations in the daemon, to say once on screen.
static LOCAL_REASON: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

fn profile_label() -> String {
    // Short: the status line holds more after it. The full note is on the Profiles tab and in `profile list`.
    match config::claude_note() {
        Some(_) => format!("{} (your Claude)", config::current()),
        None => config::current(),
    }
}

/// `multitool login|logout claude-code`: the unmodified `claude auth login|logout`, run in this
/// profile's Claude Code directory with the terminal handed to it (CON-123). Nothing of the
/// harness's own Claude Code environment reaches it, and the harness reads nothing of what it saves.
/// `multitool login|logout codex`: the unmodified `codex login` (or `codex logout`) in this profile's
/// own Codex folder (journal#913), as Claude Code's sign-in is (CON-123). The harness reads,
/// stores and passes on none of what Codex saves there.
fn codex_auth(profile: &str, login: bool) -> Result<()> {
    let c = config::load_profile(profile)?;
    let binary = config::codex_binary(&c);
    let dir = config::codex_dir(profile)?;
    config::prepare_codex(&dir, &config::users_codex_dir()?)?;
    let what = if login { "login" } else { "logout" };
    println!("Profile {profile}: running `{binary} {what}` in {}", dir.display());
    if login {
        println!("In the browser, sign in with the ChatGPT account this profile is for.");
    }
    let status = std::process::Command::new(&binary).arg(what).env("CODEX_HOME", &dir).status().with_context(|| format!("running {binary}"))?;
    if !status.success() {
        bail!("`{binary} {what}` ended with {status}");
    }
    let signed = config::codex_signed_in(&binary, &dir);
    println!("Profile {profile}: Codex {}", match signed {
        Some(true) => "signed in",
        Some(false) => "not signed in",
        None => "cannot be asked",
    });
    Ok(())
}

/// `multitool login|logout agy`: the unmodified `agy login` (or `agy logout`), handing the terminal
/// to it (ADR 0033, CON-123). The harness never reads or stores what `agy` saves in the keyring.
fn agy_auth(profile: &str, login: bool) -> Result<()> {
    let c = config::load_profile(profile)?;
    let binary = config::agy_binary(&c);
    let what = if login { "login" } else { "logout" };
    println!("Running `{binary} {what}`:");
    if login {
        println!("In the browser, sign in with your Google account for Antigravity.");
    }
    let status = std::process::Command::new(harness_platform_native::scope::program_path(&binary))
        .arg(what)
        .status()
        .with_context(|| format!("running {binary}"))?;
    if !status.success() {
        bail!("`{binary} {what}` ended with {status}");
    }
    match config::agy_account(&binary) {
        Some((true, Some(acc))) => println!("Antigravity: signed in as {acc}"),
        Some((true, None)) => println!("Antigravity: signed in"),
        Some((false, _)) => println!("Antigravity: not signed in"),
        None => println!("Antigravity: cannot be asked"),
    }
    Ok(())
}

fn claude_code_auth(what: &str) -> Result<()> {
    claude_code_auth_for(&config::current(), what)
}

/// The same for a named profile: the Profiles tab's sign-in buttons.
fn claude_code_auth_for(profile: &str, what: &str) -> Result<()> {
    let c = config::load_profile(profile)?;
    let binary = config::claude_binary(&c);
    let dir = config::claude_dir(profile)?;
    config::prepare_claude(&dir, &config::users_claude_dir()?)?;
    let mut command = std::process::Command::new(&binary);
    command.args(["auth", what]);
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("CLAUDE") {
            command.env_remove(name);
        }
    }
    println!("Profile {profile}: running `{binary} auth {what}` in {}", dir.display());
    if what == "logout" {
        println!("This signs out only this profile's own Claude Code login; your other logins on this machine stay.");
    }
    if what == "login" {
        // The browser approves with whatever account it is signed in to (journal#802).
        println!("In the browser, sign in with the account this profile is for. If the browser is signed in to claude.ai");
        println!("with another account it will approve that one: press c to copy the address and open it in a private");
        println!("window, or sign out of claude.ai in the browser first.");
    }
    let status = command.env("CLAUDE_CONFIG_DIR", &dir).status().with_context(|| format!("running {binary}"))?;
    if !status.success() {
        bail!("`{binary} auth {what}` ended with {status}");
    }
    let signed = config::claude_signed_in(&binary, &dir);
    println!("Claude Code for the profile {profile}: {}", match signed { Some(true) => "signed in", Some(false) => "not signed in", None => "status unknown" });
    Ok(())
}

/// `multitool profile list`.
fn list_profiles() -> Result<()> {
    for name in config::list()? {
        let c = config::load_profile(&name)?;
        let claude = match config::claude_account(&config::claude_binary(&c), &config::claude_dir(&name)?) {
            Some(account) => config::claude_account_words(&account).unwrap_or_else(|| "not signed in".to_string()),
            None => "unknown".to_string(),
        };
        let chatgpt = if harness_auth_chatgpt::status(&harness_auth_chatgpt::Store::at(&config::profile_dir(&name)?.join("chatgpt"))).0 { "signed in" } else { "not signed in" };
        let agy_tail = match config::agy_account(&config::agy_binary(&c)) {
            Some((true, Some(acc))) => format!("  Antigravity: {acc}"),
            Some((true, None)) => "  Antigravity: signed in".to_string(),
            Some((false, _)) => "  Antigravity: not signed in".to_string(),
            None => String::new(),
        };
        let mark = if name == config::current() { "*" } else { " " };
        println!("{mark} {name:<16} {:<14} {:<24} Claude Code: {claude:<32} ChatGPT: {chatgpt}{agy_tail}", c.session.provider, c.session.model);
    }
    Ok(())
}

fn only_chatgpt(provider: &str) -> Result<()> {
    match provider {
        "chatgpt" => Ok(()),
        "claude" | "anthropic" => bail!("the harness takes no Claude subscription token (CON-56): sign this profile's Claude Code in with `multitool login claude-code`, which runs Claude Code's own sign-in, or set ANTHROPIC_API_KEY with a key from Claude Console"),
        other => bail!("no sign-in for {other:?}: chatgpt, claude-code, codex or agy"),
    }
}

/// `multitool login chatgpt`: the user signs in on OpenAI's page; nothing here sees a password.
fn login(provider: &str) -> Result<()> {
    only_chatgpt(provider)?;
    let store = harness_session_store(&config::data_dir()?);
    let session = config::load()?.session;
    let issuer = session.auth.get("chatgpt").and_then(|a| a["issuer"].as_str()).unwrap_or(harness_auth_chatgpt::ISSUER).to_string();
    let base = session.providers.get("chatgpt").and_then(|p| p["base_url"].as_str()).unwrap_or("https://api.openai.com/v1").to_string();
    let pending = harness_auth_chatgpt::begin_login(&store, &issuer, 1455).map_err(|e| anyhow!(e))?;
    println!("Open this in your browser and sign in:\n\n{}\n\nWaiting for it (up to 10 minutes)...", pending.url);
    let credential = pending.finish(&store, std::time::Duration::from_secs(600)).map_err(|e| anyhow!(e))?;
    println!("Signed in{}.", credential.email.map_or(String::new(), |e| format!(" as {e}")));
    match harness_auth_chatgpt::list_models(&base, &credential.access_token) {
        Ok(models) => {
            println!("Models this account can use:");
            models.iter().for_each(|m| println!("  {}  {}", m.id, m.name));
        }
        Err(e) => println!("Could not list the models: {e}"),
    }
    println!("\nIn {}:\n\n[session]\nprovider = \"chatgpt\"\nmodel = \"<one of the above>\"\n\n[session.providers.chatgpt]\nkind = \"openai-responses\"\n\n[session.auth.chatgpt]\noauth = \"chatgpt\"", config::path()?.display());
    Ok(())
}

fn init_project(root: &str) -> Result<Vec<String>, String> {
    pollster::block_on(harness_docs_mirror::project_init(&harness_platform_native::NativeFs, root)).map_err(|e| e.to_string())
}

/// `multitool docs check`: exit 1 on a finding. With no docs tree there is nothing to compare.
fn docs_check() -> Result<()> {
    let root = std::env::current_dir()?.to_string_lossy().into_owned();
    let fs = harness_platform_native::NativeFs;
    let Some(tree) = pollster::block_on(harness_docs_mirror::Tree::load(&fs, &root)) else {
        println!("no docs tree here: multitool init creates one");
        return Ok(());
    };
    let mut found = tree.check_files();
    let memory = harness_session::project_memory(&config::data_dir()?.to_string_lossy(), &root).map_err(|e| anyhow!(e))?;
    found.extend(pollster::block_on(tree.check_journal(&memory)).map_err(|e| anyhow!(e.to_string()))?);
    found.iter().for_each(|f| println!("{}", f.0));
    if found.is_empty() {
        println!("the documentation and the journal agree");
        return Ok(());
    }
    bail!("{} findings", found.len())
}

fn run_once(prompt: &str, yes: bool, plan: bool, step_debug: bool, task: Option<Vec<String>>) -> Result<()> {
    let from_stdin = if prompt == "-" { Some(std::io::read_to_string(std::io::stdin()).context("reading the prompt from stdin")?) } else { None };
    let prompt = from_stdin.as_deref().unwrap_or(prompt);
    use harness_session::{FromSession, Sessions, real_factory};
    let root = std::env::current_dir()?.to_string_lossy().into_owned();
    let data = config::data_dir()?;
    let settings = config::load()?.session;
    // Step-debug needs what a window has: a daemon, a callback URL, and the daemon told the mode.
    let window = if step_debug {
        let client = harness_daemon::client::Client::find_or_start(&data, &harness_daemon::own_program()?).map_err(|e| anyhow!(e))?;
        let registered = client.register(&root).map_err(|e| anyhow!(e))?;
        client.set_step_debug(&registered.window, true).map_err(|e| anyhow!(e))?;
        println!("window      {} on the daemon; callbacks go to {}", registered.window, registered.url);
        Some((client, registered))
    } else {
        None
    };
    let factory = match &window {
        Some((_, registered)) => {
            let urls: std::sync::Arc<std::sync::Mutex<std::collections::HashMap<u64, String>>> = Default::default();
            if let Ok(mut known) = urls.lock() {
                known.insert(1, registered.url.clone());
            }
            let note = std::sync::Arc::new(move |tab: u64| callback_note(&urls, tab));
            let summary = selection_summary(&settings);
            harness_session::with_host(settings, root.clone(), data.clone(), host_for(note, Default::default(), summary))
        }
        None => real_factory(settings, root.clone(), data.clone()),
    };
    let mut sessions = Sessions::new(factory, root).with_data_dir(&data.to_string_lossy());
    if plan {
        sessions.plan(1, true);
    }
    if step_debug {
        sessions.step_debug(1, true);
    }
    match task {
        Some(steps) => {
            let mut answer = sessions.task(1, prompt.to_string(), steps.clone());
            if let (true, Err(harness_session::TaskRefused::NotApproved { commands, text })) = (yes, &answer) {
                println!("approved    the project's checks: {}", commands.join("; "));
                sessions.approve_acceptance(text).map_err(|e| anyhow!(e))?;
                answer = sessions.task(1, prompt.to_string(), steps);
            }
            answer.map_err(|e| anyhow!("{e}; --yes approves them"))?;
        }
        None => sessions.prompt(1, prompt.to_string()),
    }
    loop {
        let Some(message) = sessions.next(std::time::Duration::from_secs(3600)) else { bail!("no event for an hour") };
        match message {
            FromSession::Entry { entry, .. } => {
                println!("{}", harness_scenarios::line(&entry));
                if let (harness_api::Event::StepDebug { on, .. }, Some((client, registered))) = (&entry.event, &window) {
                    let _ = client.set_step_debug(&registered.window, *on);
                }
            }
            FromSession::Ask { tab, call, .. } => {
                println!("ask         {} {} -> {}", call.name, call.input, if yes { "yes" } else { "no" });
                sessions.answer(tab, if yes { harness_api::Answer::AllowOnce } else { harness_api::Answer::Deny });
            }
            FromSession::Ended { end, .. } => {
                println!("ended: {end:?}");
                return Ok(());
            }
            FromSession::Synced { .. } | FromSession::Progress { .. } | FromSession::AskWithdrawn { .. } => {}
            FromSession::Unavailable { message, .. } => bail!("{message}"),
            FromSession::Spawn { .. } | FromSession::CloseTab { .. } | FromSession::Room { .. } | FromSession::Queued { .. } => {}
        }
    }
}

/// The Games page, from the daemon's games settings (ADR 0029).
/// The Chats page of this window's project (CON-171): its conversations by adapter, and the .zip
/// files in its folder to load.
/// What a Chats tab's dump or load tells the window (CON-172).
enum ChatJob {
    Progress { job: u64, done: u64, total: u64 },
    Done { job: u64, said: String },
    /// What the system's file picker gave, for a load (CON-173).
    Picked(file_picker::Picked),
}

/// Lists stored harness sessions alongside unlinked native `claude-code` and `agy` conversations of `root`.
fn all_project_sessions(data: &std::path::Path, root: &str) -> Vec<harness_session::SessionInfo> {
    let mut recent = harness_session::recent(&data.to_string_lossy(), root);
    let mut linked: Vec<String> = recent
        .iter()
        .filter(|s| s.linked)
        .filter_map(|s| s.imported.clone())
        .chain(recent.iter().flat_map(|s| s.holds.iter().cloned()))
        .collect();
    for source_name in ["claude-code", "agy"] {
        if let Ok(conversations) = harness_session::conversation_source(source_name) {
            for c in conversations.list(root).unwrap_or_default() {
                if !linked.contains(&c.id) {
                    linked.push(c.id.clone());
                    let title = if c.title.is_empty() { c.id.chars().take(8).collect() } else { c.title };
                    recent.push(harness_session::SessionInfo {
                        id: c.id,
                        title,
                        model: source_name.to_string(),
                        last_ms: c.last_ms,
                        imported: None,
                        linked: false,
                        foreign: true,
                        holds: Vec::new(),
                    });
                }
            }
        }
    }
    recent.sort_by_key(|s| std::cmp::Reverse(s.last_ms));
    recent
}

fn parse_foreign_row(session: &str) -> Option<(&str, &str)> {
    let rest = session.strip_prefix("foreign:")?;
    let (source, id) = rest.split_once(':')?;
    (!source.is_empty() && !id.is_empty()).then_some((source, id))
}

fn import_foreign_conversation(
    data: &std::path::Path,
    root: &str,
    source_name: &str,
    conv_id: &str,
    template: Option<harness_session::SessionInfo>,
) -> Result<harness_session::SessionInfo, String> {
    let data_str = data.to_string_lossy();
    if let Some(existing_id) = harness_session::linked_session(&data_str, root, source_name, conv_id)
        && let Some(found) = harness_session::recent(&data_str, root).into_iter().find(|s| s.id == existing_id)
    {
        return Ok(found);
    }
    let imported = harness_session::conversation_source(source_name)?.read(root, conv_id).map_err(|e| e.to_string())?;
    let now_ms = chrono::Utc::now().timestamp_millis() as u64;
    let id = harness_session::store_imported(&data_str, root, &imported, now_ms)?;
    if let Ok(mut c) = config::load()
        && !c.session.providers.contains_key(source_name)
    {
        let row = if source_name == "agy" {
            serde_json::json!({"kind": "agy", "environment": "user", "permissions": "skip"})
        } else {
            serde_json::json!({"kind": "claude-code", "environment": "user"})
        };
        c.session.providers.insert(source_name.to_string(), row);
        let _ = config::save(&c);
    }
    Ok(match template {
        Some(info) => harness_session::SessionInfo { id, foreign: false, ..info },
        None => harness_session::SessionInfo {
            id,
            title: imported.info.title,
            model: source_name.to_string(),
            last_ms: now_ms,
            imported: Some(conv_id.to_string()),
            linked: true,
            foreign: false,
            holds: vec![conv_id.to_string()],
        },
    })
}

fn resolve_chat_row_session(data: &std::path::Path, root: &str, session: &str) -> Result<String, String> {
    if let Some((source, conv_id)) = parse_foreign_row(session) {
        return import_foreign_conversation(data, root, source, conv_id, None).map(|s| s.id);
    }
    Ok(session.to_string())
}

fn find_session_to_open(data: &std::path::Path, root: &str, wanted: &str) -> Result<harness_session::SessionInfo, String> {
    let wanted = wanted.trim();
    let all = all_project_sessions(data, root);
    if let Some(exact) = all.iter().find(|s| s.id == wanted) {
        return Ok(exact.clone());
    }
    let lower = wanted.to_lowercase();
    let matches: Vec<harness_session::SessionInfo> = all
        .into_iter()
        .filter(|s| s.id.to_lowercase().starts_with(&lower) || s.title.to_lowercase() == lower || s.title.to_lowercase().contains(&lower))
        .collect();
    match matches.as_slice() {
        [one] => return Ok(one.clone()),
        many if many.len() > 1 => {
            let names: Vec<String> = many.iter().take(5).map(|s| format!("{} ({})", s.title, s.id)).collect();
            return Err(format!("{} sessions match {wanted:?}: {}", many.len(), names.join(", ")));
        }
        _ => {}
    }
    // Fallback: allow connecting a native `agy` or `claude-code` conversation by exact UUID even if
    // it was started from another workspace folder.
    for source_name in ["agy", "claude-code"] {
        if let Ok(src) = harness_session::conversation_source(source_name)
            && src.exists(root, wanted)
        {
            return Ok(harness_session::SessionInfo {
                id: wanted.to_string(),
                title: wanted.chars().take(8).collect(),
                model: source_name.to_string(),
                last_ms: 0,
                imported: None,
                linked: false,
                foreign: true,
                holds: Vec::new(),
            });
        }
    }
    Err(format!("No session or native Antigravity / Claude Code conversation matches {wanted:?}. Type /resume to browse all sessions."))
}

fn resolve_cli_resume(wanted: &str) -> Result<String> {
    let data = config::data_dir()?;
    let root = std::env::current_dir()?.to_string_lossy().into_owned();
    let stored = harness_session::recent(&data.to_string_lossy(), &root);
    if stored.iter().any(|s| s.id == wanted) {
        return Ok(wanted.to_string());
    }
    if let Ok(info) = find_session_to_open(&data, &root, wanted) {
        if info.foreign {
            let source_name = if info.model == "agy" { "agy" } else { "claude-code" };
            let conv_id = info.id.clone();
            let linked = import_foreign_conversation(&data, &root, source_name, &conv_id, Some(info)).map_err(|e| anyhow!(e))?;
            return Ok(linked.id);
        }
        return Ok(info.id);
    }
    Ok(wanted.to_string())
}

fn chats_page(root: &str, status: String) -> frontend_tui::model::ChatsPage {
    let Ok(data) = config::data_dir() else { return frontend_tui::model::ChatsPage { status, ..Default::default() } };
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    let age = |ms: u64| {
        let s = now.saturating_sub(ms) / 1000;
        match s {
            0..=3599 => format!("{} min ago", s / 60),
            3600..=86_399 => format!("{} h ago", s / 3600),
            _ => format!("{} days ago", s / 86_400),
        }
    };
    let data_str = data.to_string_lossy();
    let stored = harness_session::recent(&data_str, root);
    let mut linked: Vec<String> = stored
        .iter()
        .filter(|s| s.linked)
        .filter_map(|s| s.imported.clone())
        .chain(stored.iter().flat_map(|s| s.holds.iter().cloned()))
        .collect();
    let mut rows: Vec<frontend_tui::model::ChatRow> = harness_session::chat_archive::listed(&data_str, root)
        .into_iter()
        .map(|(s, adapter, bytes)| frontend_tui::model::ChatRow { session: s.id, name: s.title, adapter, bytes, age: age(s.last_ms) })
        .collect();
    for source_name in ["claude-code", "agy"] {
        if let Ok(conversations) = harness_session::conversation_source(source_name) {
            for c in conversations.list(root).unwrap_or_default() {
                if !linked.contains(&c.id) {
                    linked.push(c.id.clone());
                    let title = if c.title.is_empty() { c.id.chars().take(8).collect() } else { c.title };
                    rows.push(frontend_tui::model::ChatRow {
                        session: format!("foreign:{source_name}:{}", c.id),
                        name: title,
                        adapter: source_name.to_string(),
                        bytes: c.bytes,
                        age: age(c.last_ms),
                    });
                }
            }
        }
    }
    // Grouped by adapter; within one the newest first, as listed.
    rows.sort_by(|a, b| a.adapter.cmp(&b.adapter));
    // The dumps' folder first, then older dumps left in the project's root (journal#1288).
    let zips = |dir: &std::path::Path| -> Vec<String> {
        let mut found: Vec<String> = std::fs::read_dir(dir).map(|d| d.flatten().filter_map(|e| e.file_name().to_str().filter(|n| n.ends_with(".zip")).map(str::to_string)).collect()).unwrap_or_default();
        found.sort();
        found
    };
    let dumps = harness_session::chat_archive::DUMPS_DIR;
    let mut archives: Vec<String> = zips(&std::path::Path::new(root).join(dumps)).into_iter().map(|n| format!("{dumps}/{n}")).collect();
    archives.extend(zips(std::path::Path::new(root)));
    frontend_tui::model::ChatsPage { rows, archives, status, ..Default::default() }
}

fn games_page(status: String) -> frontend_tui::model::GamesPage {
    let settings = config::data_dir().map(|data| harness_daemon::games::read_settings(&data)).unwrap_or_default();
    frontend_tui::model::GamesPage { enabled: settings.enabled, texas_holdem: settings.texas_holdem, status, ..Default::default() }
}

/// Settings > Team (CON-225 as amended, journal#2216 p.4), from the daemon: none where it has no
/// members or this window may not change them (a member who is no admin is refused).
/// The shared daemon this machine's daemon has bound `root`'s project to, if any (CON-225 as
/// amended): its journal is there, not here.
fn shared_url(data: &std::path::Path, root: &str) -> Option<String> {
    let client = harness_daemon::client::Client::find(data)?;
    let (code, r) = client.request("GET", "/shared", &format!("root={}", url_encode(root)), "").ok()?;
    (code == 200).then(|| r["url"].as_str().map(str::to_string)).flatten()
}

/// What reads a project's local journal refuses a project bound to a shared daemon, saying where
/// its journal is (journal#2290).
fn refuse_if_shared(data: &std::path::Path, root: &str) -> Result<()> {
    match shared_url(data, root) {
        Some(url) => Err(anyhow!("this project's journal is on the shared daemon at {url} (CON-225): this reads a local journal; ask an admin there")),
        None => Ok(()),
    }
}

/// The status line names an Ollama row's server when it is not this machine: `ollama@<host>`
/// (CON-190 point 12, journal#2333). Set at start and whenever the settings change.
fn label_ollama(session: &harness_session::Settings) {
    let base = provider_base_url(session, "ollama");
    let label = (!harness_provider_ollama::is_local(&base)).then(|| {
        let rest = base.split_once("://").map_or(base.as_str(), |(_, r)| r);
        format!("ollama@{}", rest.split('/').next().unwrap_or(rest))
    });
    frontend_tui::live::set_adapter_label("ollama", label);
}

/// `multitool search bench` (CON-227 S0, journal#2343): the graph export loaded into a journal of
/// its own in a temporary folder, the queries run, the scores printed and kept.
fn search_bench(queries: &std::path::Path, also: Option<&std::path::Path>, graph: &std::path::Path, mode: &str, out: Option<&std::path::Path>, query_weight: f64, mentions: bool) -> Result<()> {
    use harness_memory_journal::bench;
    let mode = match mode {
        "lexical" => bench::Mode::Lexical,
        "expansion" => bench::Mode::Expansion(query_weight),
        other => return Err(anyhow!("--mode is lexical or expansion, not {other}")),
    };
    let mut set: Vec<bench::Query> = serde_json::from_str(&std::fs::read_to_string(queries).with_context(|| format!("reading {}", queries.display()))?)?;
    if let Some(also) = also {
        let wordings: std::collections::HashMap<String, Vec<String>> = serde_json::from_str(&std::fs::read_to_string(also).with_context(|| format!("reading {}", also.display()))?)?;
        for q in &mut set {
            q.also = wordings.get(&q.q).cloned().unwrap_or_default();
        }
    }
    let export: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(graph).with_context(|| format!("reading {}", graph.display()))?)?;
    let dir = tempfile::tempdir()?;
    let mut conn = harness_memory_journal::journal::open_at(&dir.path().join("bench.db"), std::path::Path::new("bench"), true)?.ok_or_else(|| anyhow!("the bench journal did not open"))?;
    let loaded = bench::load_graph(&mut conn, &export)?;
    let (outcomes, by_kind) = bench::run(&conn, &set, mode, mentions)?;
    let named = format!("{}{}", match mode { bench::Mode::Lexical => "lexical".to_string(), bench::Mode::Expansion(w) => format!("expansion, query weight {w}") }, if mentions { ", mentions" } else { "" });
    println!("{loaded} entries, {} queries, mode {named}", set.len());
    println!("{:<12} {:>7} {:>10} {:>8} {:>7}", "kind", "queries", "recall@10", "MRR@10", "reach");
    for (kind, s) in &by_kind {
        println!("{kind:<12} {:>7} {:>10.3} {:>8.3} {:>7.3}", s.queries, s.recall_at_10, s.mrr_at_10, s.reach);
    }
    if let Some(out) = out {
        let result = serde_json::json!({"mode": named, "entries": loaded, "scores": by_kind, "outcomes": outcomes});
        std::fs::write(out, serde_json::to_string_pretty(&result)? + "\n").with_context(|| format!("writing {}", out.display()))?;
    }
    Ok(())
}

/// A value for a query string: unreserved characters and '/' as they are, the rest %XX.
fn url_encode(text: &str) -> String {
    text.bytes().map(|b| if b.is_ascii_alphanumeric() || b"/-_.".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

fn team_page(root: &str, status: String) -> Option<frontend_tui::model::TeamPage> {
    let client = harness_daemon::client::Client::find(&config::data_dir().ok()?)?;
    // For a project bound to a shared daemon, its team is that daemon's (journal#2254 p.5).
    let (code, r) = client.request("GET", "/team", &format!("root={}", url_encode(root)), "").ok()?;
    if code != 200 {
        return None;
    }
    let members: Vec<frontend_tui::model::TeamMember> = r["members"]
        .as_array()?
        .iter()
        .map(|m| frontend_tui::model::TeamMember {
            name: m["name"].as_str().unwrap_or_default().to_string(),
            admin: m["admin"] == true,
        })
        .collect();
    if members.is_empty() {
        return None;
    }
    let projects = r["projects"].as_array().map(|v| v.iter().map(|p| (p["remote"].as_str().unwrap_or_default().to_string(), p["checkout"].as_str().unwrap_or_default().to_string())).collect()).unwrap_or_default();
    let feed = ["plan_approved", "spec", "done"].iter().map(|k| (k.to_string(), r["feed"][k].as_str().unwrap_or("wake").to_string())).collect();
    Some(frontend_tui::model::TeamPage { members, projects, feed, status, ..Default::default() })
}

/// Settings > Pipelines (CON-216): the days closed PASM runs are kept, and this project's pipelines.
fn pipelines_page(root: &str, status: String) -> frontend_tui::model::PipelinesPage {
    let Ok(data) = config::data_dir() else { return Default::default() };
    let project = harness_daemon::project_dash::id_of_folder(&data, root);
    let pipelines = harness_daemon::pasm::Store::open(&data)
        .ok()
        .map(|store| {
            store
                .pipelines(&project)
                .unwrap_or_default()
                .into_iter()
                .map(|name| match store.status(&project, &name) {
                    Ok(v) => format!("{name}: {} in the pool, {} open, {} queued", v["pool"].as_array().map_or(0, |a| a.len()), v["open"].as_array().map_or(0, |a| a.len()), v["queued"].as_array().map_or(0, |a| a.len())),
                    Err(_) => name,
                })
                .collect()
        })
        .unwrap_or_default();
    frontend_tui::model::PipelinesPage { keep_days: harness_daemon::pasm::keep_days(&data), pipelines, status, ..Default::default() }
}

/// The Journal page of a project (ADR 0028). With `check`, gh is asked who it is and what the
/// repository is: network calls, never on the window's thread (CON-132).
fn journal_page_for(root: &str, status: String, check: bool) -> frontend_tui::model::JournalPage {
    use harness_daemon::trackers;
    let Ok(data) = config::data_dir() else { return Default::default() };
    let folder = harness_session::tracker_folder(&data.to_string_lossy(), root);
    let settings = trackers::read_settings(&folder);
    let place = trackers::effective_place(root, &settings);
    let tracker = trackers::tracker(&folder, &settings);
    let token_src = trackers::token_source(&folder, &settings);
    let (account, visibility, why) = if check {
        (
            tracker.connected().unwrap_or_else(|e| format!("not connected: {e}")),
            place.as_deref().and_then(|p| tracker.visibility(p).ok()).unwrap_or_default(),
            trackers::why_not(&settings, place.as_deref(), tracker.as_ref()).unwrap_or_default(),
        )
    } else {
        let why = if settings.enabled { String::new() } else { "off: 'Send todos to issues' is not turned on".to_string() };
        ("not checked yet: r checks tracker".to_string(), String::new(), why)
    };
    let adapter_view = if check
        && let Some(client) = harness_daemon::client::Client::find(&data)
        && let Ok(v) = client.journal_adapters_view(root)
    {
        v
    } else {
        harness_daemon::journal_adapters::view_for_project(&data, root)
    };
    let mut adapters = vec![frontend_tui::model::JournalAdapterRow {
        name: "sqlite".into(),
        template: "built-in".into(),
        description: "built-in zero-setup SQLite store".into(),
        standing: "built-in".into(),
        ..Default::default()
    }];
    if let Some(arr) = adapter_view["adapters"].as_array() {
        for item in arr {
            adapters.push(frontend_tui::model::JournalAdapterRow {
                name: item["name"].as_str().unwrap_or_default().to_string(),
                template: item["template"].as_str().unwrap_or_default().to_string(),
                description: item["description"].as_str().unwrap_or_default().to_string(),
                standing: item["standing"].as_str().unwrap_or("unapproved").to_string(),
                problem: item["problem"].as_str().unwrap_or_default().to_string(),
                default_url: item["default_url"].as_str().unwrap_or_default().to_string(),
                default_database: item["default_database"].as_str().unwrap_or_default().to_string(),
                default_user: item["default_user"].as_str().unwrap_or_default().to_string(),
                has_password: item["has_password"] == true,
            });
        }
    }
    let configured = adapter_view["configured_adapter"].as_str().unwrap_or("sqlite");
    let adapter_index = adapters.iter().position(|a| a.name == configured).unwrap_or(0);
    let status = if status.is_empty() {
        adapter_view["config_error"].as_str().unwrap_or_default().to_string()
    } else {
        status
    };

    frontend_tui::model::JournalPage {
        project: root.to_string(),
        tracker: frontend_tui::model::TRACKERS.iter().position(|(n, _)| Some(*n) == settings.tracker.as_deref()).unwrap_or(0),
        gh_dir: settings.gh_config_dir.as_ref().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default(),
        gh_dir_used: folder.join("gh").to_string_lossy().into_owned(),
        account,
        place: place.unwrap_or_default(),
        site_url: settings.site_url.unwrap_or_default(),
        email: settings.email.unwrap_or_default(),
        token: String::new(),
        has_token: token_src.is_some(),
        token_source: token_src.unwrap_or_default(),
        visibility,
        enabled: settings.enabled,
        public_ok: settings.public_ok,
        why,
        queued: std::fs::read_to_string(folder.join("queue.jsonl")).map_or(0, |t| t.lines().count()),
        issues: trackers::issues(&folder).len(),
        adapters,
        adapter_index,
        active_adapter: adapter_view["active_adapter"].as_str().unwrap_or("sqlite").to_string(),
        env_override: adapter_view["env_override"].as_str().unwrap_or_default().to_string(),
        adapter_url: adapter_view["url"].as_str().unwrap_or_default().to_string(),
        adapter_database: adapter_view["database"].as_str().unwrap_or_default().to_string(),
        adapter_user: adapter_view["user"].as_str().unwrap_or_default().to_string(),
        adapter_password: String::new(),
        adapter_has_password: adapter_view["has_password"] == true,
        adapters_dir: adapter_view["adapters_dir"].as_str().unwrap_or_default().to_string(),
        status,
        ..Default::default()
    }
}

/// `multitool journal issues` (ADR 0028, CON-143): a project's tracker settings, per project (CON-142).
fn journal_issues(data: &str, root: &str, action: IssuesAction) -> Result<()> {
    use harness_daemon::trackers;
    let folder = harness_session::tracker_folder(data, root);
    let mut settings = trackers::read_settings(&folder);
    match action {
        IssuesAction::Status => {}
        IssuesAction::Tracker { name } => {
            if !trackers::TRACKERS.contains(&name.as_str()) {
                bail!("no tracker {name:?}; there are: {}", trackers::TRACKERS.join(", "));
            }
            settings.tracker = Some(name);
            trackers::write_settings(&folder, &settings)?;
        }
        IssuesAction::GhDir { path } => {
            settings.gh_config_dir = (path != "-").then(|| std::path::PathBuf::from(path));
            trackers::write_settings(&folder, &settings)?;
        }
        IssuesAction::Place { value } => {
            settings.place = (value.trim() != "-" && !value.trim().is_empty()).then(|| value.trim().to_string());
            trackers::write_settings(&folder, &settings)?;
        }
        IssuesAction::Url { site_url } => {
            settings.site_url = (site_url.trim() != "-" && !site_url.trim().is_empty()).then(|| site_url.trim().to_string());
            trackers::write_settings(&folder, &settings)?;
        }
        IssuesAction::Email { addr } => {
            settings.email = (addr.trim() != "-" && !addr.trim().is_empty()).then(|| addr.trim().to_string());
            trackers::write_settings(&folder, &settings)?;
        }
        IssuesAction::Token { env, value } => {
            if let Some(var) = env {
                settings.token_env = (var.trim() != "-" && !var.trim().is_empty()).then(|| var.trim().to_string());
                trackers::write_settings(&folder, &settings)?;
            } else if let Some(val) = value {
                if val.trim() == "-" {
                    trackers::write_token(&folder, "")?;
                    settings.token_env = None;
                    trackers::write_settings(&folder, &settings)?;
                } else {
                    trackers::write_token(&folder, &val)?;
                }
            } else {
                bail!("provide a token (`multitool journal issues token <TOKEN>`), `--env <VAR>`, or `-` to clear");
            }
        }
        IssuesAction::SetStatus { id, status, note } => {
            let parsed = trackers::IssueStatus::parse(&status).ok_or_else(|| {
                anyhow!("unknown status {status:?}; expected one of: pending, in_progress, blocked, done, failed")
            })?;
            trackers::enqueue(
                &folder,
                &trackers::Item {
                    root: root.to_string(),
                    action: trackers::Action::SetStatus { id, status: parsed, note },
                },
            )?;
            println!("queued status `{}` for journal#{id}", parsed.as_str());
        }
        IssuesAction::Connect => {
            let dir = trackers::gh_dir(&folder, &settings);
            std::fs::create_dir_all(&dir)?;
            let binary = settings.gh_binary.clone().unwrap_or_else(|| "gh".to_string());
            println!("gh auth login, in {} (GH_CONFIG_DIR)", dir.display());
            let status = std::process::Command::new(&binary).args(["auth", "login"]).env("GH_CONFIG_DIR", &dir).status().with_context(|| format!("running {binary}"))?;
            if !status.success() {
                bail!("gh auth login did not finish");
            }
        }
        IssuesAction::Off => {
            settings.enabled = false;
            trackers::write_settings(&folder, &settings)?;
        }
        IssuesAction::On { public } => {
            let tracker = trackers::tracker(&folder, &settings);
            let place = trackers::effective_place(root, &settings).ok_or_else(|| {
                if tracker.name() == "github" {
                    anyhow!("this project has no GitHub remote (git remote get-url origin) and no place configured")
                } else {
                    anyhow!("no destination configured for {} — set one with `multitool journal issues place <id>`", tracker.name())
                }
            })?;
            tracker.connected().map_err(|e| {
                if tracker.name() == "github" {
                    anyhow!("not connected: {e}. Run `multitool journal issues connect`, or `gh-dir` with an account's gh folder")
                } else {
                    anyhow!("not connected: {e}. Configure token with `multitool journal issues token <TOKEN>` (or `--env VAR`)")
                }
            })?;
            let visibility = tracker.visibility(&place).map_err(|e| anyhow!("{place}: {e}"))?;
            if tracker.name() == "github" && visibility.starts_with("PUBLIC") && !public && !settings.public_ok {
                bail!("{place} is public: its issues are seen by everyone. Run `multitool journal issues on --public` to send its todos there anyway");
            }
            let was = settings.enabled;
            settings.enabled = true;
            settings.public_ok |= public;
            trackers::write_settings(&folder, &settings)?;
            if !was {
                let todos = harness_session::open_todos(data, root).map_err(|e| anyhow!(e))?;
                for id in &todos {
                    trackers::enqueue(&folder, &trackers::Item { root: root.to_string(), action: trackers::Action::Open { id: *id } })?;
                }
                println!("on: {} open todos queued for {place}; the daemon sends them", todos.len());
            }
        }
    }
    let place = trackers::effective_place(root, &settings);
    let tracker = trackers::tracker(&folder, &settings);
    println!("project:  {root}");
    println!("tracker:  {}{}", tracker.name(), if trackers::is_implemented(tracker.name()) { String::new() } else { " (not implemented yet)".to_string() });
    if tracker.name() == "github" {
        println!("gh:       {}", trackers::gh_dir(&folder, &settings).display());
    } else {
        let token_desc = match trackers::token_source(&folder, &settings) {
            Some(src) => format!("set ({src})"),
            None => "missing".to_string(),
        };
        println!("token:    {token_desc}");
        if tracker.name() == "jira" {
            println!("url:      {}", settings.site_url.as_deref().unwrap_or("none"));
            println!("email:    {}", settings.email.as_deref().unwrap_or("none"));
        }
    }
    println!("as:       {}", tracker.connected().unwrap_or_else(|e| format!("not connected ({e})")));
    println!("place:    {}", place.as_deref().unwrap_or("none"));
    println!("sending:  {}", match trackers::why_not(&settings, place.as_deref(), tracker.as_ref()) {
        None => "on".to_string(),
        Some(why) => why,
    });
    let queued = std::fs::read_to_string(folder.join("queue.jsonl")).map_or(0, |t| t.lines().count());
    println!("queued:   {queued}; issues opened: {}", trackers::issues(&folder).len());
    if let Ok(last) = std::fs::read_to_string(folder.join("last-error.txt")) {
        println!("last error: {last}");
    }
    Ok(())
}

/// `multitool import`: lists a source's conversations, or brings one in as a session here.
/// A dump's or a load's progress on one line of stderr, when it is a terminal (CON-172).
fn progress_line(what: &'static str) -> impl Fn(u64, u64) {
    use std::io::IsTerminal;
    let shown = std::io::stderr().is_terminal();
    move |done, total| {
        if shown {
            let share = (done.min(total) * 100).checked_div(total).unwrap_or(0);
            eprint!("\r{what}: {:.1} / {:.1} MB · {share}%   ", done as f64 / 1e6, total as f64 / 1e6);
        }
    }
}

fn end_progress_line() {
    use std::io::IsTerminal;
    if std::io::stderr().is_terminal() {
        eprintln!();
    }
}

/// `multitool chat dump|load|list` (CON-171): what the Chats tab runs, on the command line.
fn callback(action: CallbackAction) -> Result<()> {
    let root = std::env::current_dir()?;
    let data = config::data_dir()?;
    match action {
        CallbackAction::New { name, types } => {
            let dir = callback_cmd::new(&root, &data, &name, &types)?;
            println!("made {}\nwrite its logic in src/main.rs, then: multitool callback build {name}", dir.display());
        }
        CallbackAction::Build { name } => {
            let program = callback_cmd::build(&root, &data, &name)?;
            println!("built {}\napprove it in Settings > Callbacks, and subscribe the conversations it serves", program.display());
        }
        CallbackAction::List => {
            let found = harness_daemon::project_callbacks::found(&root.to_string_lossy());
            if found.is_empty() {
                println!("no callbacks in {}", root.join(".harness/callbacks").display());
            }
            for f in found {
                let state = f.problem.as_deref().unwrap_or("ready");
                println!("{}\t{}\t{}", f.name, f.types.join(","), state);
            }
        }
    }
    Ok(())
}

/// The protocols here, for `/protocols` (CON-223): name, title, where from.
fn protocol_list(root: &str) -> Vec<(String, String, String)> {
    let users = harness_session::protocols::users_dir(&|name| std::env::var(name).ok());
    harness_session::protocols::library(root, users.as_deref()).into_iter().map(|f| (f.protocol.name, f.protocol.title, f.from)).collect()
}

fn protocol(action: ProtocolAction) -> Result<()> {
    use harness_session::protocols;
    let root = std::env::current_dir()?.to_string_lossy().into_owned();
    let users = protocols::users_dir(&|name| std::env::var(name).ok());
    match action {
        ProtocolAction::List => {
            let all = protocols::library(&root, users.as_deref());
            if all.is_empty() {
                println!("no protocols in {} or {}", protocols::project_dir(&root).display(), users.as_deref().map_or_else(|| "~/.harness/protocols".into(), |u| u.display().to_string()));
            }
            for f in all {
                println!("{}\t{}\t{}\t{}", f.protocol.name, f.from, f.protocol.title, f.protocol.description);
            }
        }
        ProtocolAction::Show { name } => {
            let f = protocols::find(&root, users.as_deref(), &name).map_err(|e| anyhow!(e))?;
            println!("# {} ({}, {})\n", f.protocol.name, f.from, f.path.display());
            print!("{}", f.protocol.text);
        }
        ProtocolAction::New { name } => {
            protocols::valid_name(&name).map_err(|e| anyhow!(e))?;
            let path = protocols::project_dir(&root).join(&name).join(protocols::FILE);
            if path.exists() {
                bail!("{} is there already", path.display());
            }
            std::fs::create_dir_all(protocols::project_dir(&root).join(&name))?;
            std::fs::write(&path, protocols::skeleton(&name))?;
            println!("wrote {}: fill in its sections; `multitool protocol check {}` says what is missing", path.display(), path.display());
        }
        ProtocolAction::Check { file } => {
            let file = if file.is_dir() { file.join(protocols::FILE) } else { file };
            let text = std::fs::read_to_string(&file).with_context(|| format!("reading {}", file.display()))?;
            let p = protocols::parse(&text).map_err(|e| anyhow!("{}: {e}", file.display()))?;
            println!("{}: a protocol, format {}: {} ({}), {} result items", file.display(), protocols::FORMAT, p.name, p.title, p.result.len());
        }
        ProtocolAction::Get { link } => {
            let (p, url) = protocols::fetch(&link).map_err(|e| anyhow!(e))?;
            let (path, written) = protocols::install(&root, &p).map_err(|e| anyhow!(e))?;
            println!("{} {} ({}) from {url} at {}", if written { "saved" } else { "already had" }, p.name, p.title, path.display());
        }
    }
    Ok(())
}

fn chat(action: ChatAction) -> Result<()> {
    use harness_session::chat_archive;
    let root = std::env::current_dir()?.to_string_lossy().into_owned();
    let data = config::data_dir()?.to_string_lossy().into_owned();
    match action {
        ChatAction::Dump { conversation, out } => {
            let session = match conversation {
                Some(wanted) => chat_archive::resolve(&data, &root, &wanted).map_err(|e| anyhow!(e))?,
                None => harness_session::recent(&data, &root).into_iter().next().map(|s| s.id).ok_or_else(|| anyhow!("this folder has no conversation to dump"))?,
            };
            let dumped = chat_archive::dump_progress(&data, &root, &session, out.as_deref(), &progress_line("Dumping"));
            end_progress_line();
            let dumped = dumped.map_err(|e| anyhow!(e))?;
            println!("dumped {} ({session}) to {}: {:.1} MB, {} files{}", dumped.name, dumped.path.display(), dumped.bytes as f64 / 1e6, dumped.files, if dumped.journal { ", the journal with its maps in it" } else { "; the journal is NOT in it (none could be read)" });
            if dumped.journal {
                println!("proofs: {} files in it{}", dumped.proofs, if dumped.proofs_missing > 0 { format!(", {} named under .harness/proofs/ but not there", dumped.proofs_missing) } else { String::new() });
            }
            println!("on the other machine, from the project's folder: multitool chat load {}", dumped.path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned()));
        }
        ChatAction::Load { archive, name } => {
            let loaded = chat_archive::load_progress(&data, &root, &archive, &chat_archive::LoadOptions { name }, &progress_line("Loading"));
            end_progress_line();
            let loaded = loaded.map_err(|e| anyhow!(e))?;
            println!("loaded {} as {}{}", loaded.name, loaded.session, loaded.claude_id.as_deref().map_or_else(String::new, |id| format!(", Claude Code's {id}")));
            println!("project paths moved from {} to {root}", loaded.moved_from);
            println!("journal: {} entries written, {} already here; {} proof files written", loaded.journal_written, loaded.journal_merged, loaded.proofs_written);
            println!("open it from the start page here, or: multitool --resume {}", loaded.session);
        }
        ChatAction::List => {
            for (s, adapter, bytes) in chat_archive::listed(&data, &root) {
                println!("{:<12} {:>8.1} MB  {}  {}", adapter, bytes as f64 / 1e6, s.id, s.title);
            }
        }
    }
    Ok(())
}

fn import_conversation(source: &str, id: Option<&str>) -> Result<()> {
    let root = std::env::current_dir()?.to_string_lossy().into_owned();
    let conversations = harness_session::conversation_source(source).map_err(|e| anyhow!(e))?;
    let Some(id) = id else {
        let found = conversations.list(&root).map_err(|e| anyhow!(e.to_string()))?;
        if found.is_empty() {
            println!("{source} has no conversations for this directory");
        }
        for c in found {
            println!("{}  {:>8.1} MB  {}", c.id, c.bytes as f64 / 1e6, c.title);
        }
        return Ok(());
    };
    let data_dir = config::data_dir()?;
    // One conversation, wherever it is opened: it is linked once, and an open catches up.
    if let Some(session) = harness_session::linked_session(&data_dir.to_string_lossy(), &root, source, id) {
        println!("already here, linked: session {session}");
        println!("Opening it brings in what {source} gained since. Open it from the start page, in this directory.");
        return Ok(());
    }
    let imported = conversations.read(&root, id).map_err(|e| anyhow!(e.to_string()))?;
    let now_ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis() as u64;
    let session = harness_session::store_imported(&data_dir.to_string_lossy(), &root, &imported, now_ms).map_err(|e| anyhow!(e))?;
    println!("imported \"{}\": {} entries, {} damaged lines passed over", imported.info.title, imported.entries.len(), imported.damaged);
    println!("session: {session}");
    println!("It is linked, not copied: one conversation in {source} and here, under the same id. Only one of them can write at a time.");
    println!("Open it from the start page, in this directory.");
    Ok(())
}

/// `multitool trace`: the debug view of the loop.
fn trace(name: Option<&str>, json: bool) -> Result<()> {
    use harness_scenarios::{NAMES, line, run, setup};
    let Some(name) = name else {
        NAMES.iter().for_each(|n| println!("{n}"));
        return Ok(());
    };
    let setup = setup(name).ok_or_else(|| anyhow!("unknown scenario {name:?} (run `multitool trace` for the list)"))?;
    let t = run(setup);
    for entry in &t.stored {
        if json {
            println!("{}", harness_api::event::to_line(entry));
        } else {
            println!("{}", line(entry));
        }
    }
    if !json {
        println!("ends: {:?}; task: {:?}; {} messages, {} turns, asked {}", t.ends, t.state.task, t.state.messages.len(), t.state.turns, t.asked);
    }
    Ok(())
}

/// The live terminal UI on a fixture state. Same `AppState` and `draw` as `screen`; keys and
/// clicks go through `frontend_tui::input`, and the next screen's data comes from fixtures until
/// the core exists.
fn preview(name: &str, theme: &str, script: Option<&str>, handoff: Option<&std::path::Path>) -> Result<()> {
    use std::collections::HashMap;

    use frontend_tui::images::{self, Graphic};
    use frontend_tui::input::{self, Key, Outcome};
    use frontend_tui::model::{ActionKind, Mode};
    use frontend_tui::theme::BUILTIN;
    use frontend_tui::view::Drawn;
    use ratatui::crossterm::event::{
        self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture, Event, KeyCode, KeyEventKind, KeyModifiers, MouseButton,
        MouseEventKind,
    };
    use ratatui::crossterm::execute;
    use ratatui::layout::Size;
    use ratatui_image::picker::{Picker, ProtocolType};
    use ratatui_image::protocol::Protocol;
    use ratatui_image::{Image, Resize};

    let fixture = fixtures::by_name(name).ok_or_else(|| anyhow!("unknown screen {name:?} (see `screen --list`)"))?;
    let mut live = Live::new(script)?;
    // The welcome state is a new session: it is real. The other states are design fixtures.
    let mut state = match (handoff, fixture.name) {
        (Some(path), _) => live.restore(&reload::take_handoff(path)?),
        (None, "welcome") => live.fresh_session(),
        (None, "startup") => live.startup(),
        _ => (fixture.build)(),
    };
    let mut theme_idx = BUILTIN.iter().position(|(id, _)| *id == theme).ok_or_else(|| anyhow!("unknown theme {theme:?}"))?;
    let mut current = Theme::builtin(BUILTIN[theme_idx].0)?;

    let mut terminal = ratatui::init();
    // 256 colours where the terminal has no 24-bit colour, as macOS Terminal (journal#1615).
    let color_depth = frontend_tui::colors::depth(|k| std::env::var(k).ok());
    // Blocks as filled cells where the font's leave gaps between rows (journal#1619).
    let font_blocks = frontend_tui::colors::font_blocks(|k| std::env::var(k).ok());
    frontend_tui::colors::set_font_blocks(font_blocks);
    execute!(std::io::stdout(), EnableMouseCapture, EnableBracketedPaste)?;
    // ratatui's own hook gives the terminal back, but knows nothing of these: after a panic the
    // shell would be typed mouse reports at (journal#595).
    let restores_terminal = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        // A panic while drawing is caught, and the window goes on: the terminal stays as it is,
        // and its words go to a file, for they would spoil the screen (CON-113).
        if frontend_tui::transcript::in_guarded_draw() {
            if let Ok(dir) = config::data_dir()
                && let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("draw-errors.log"))
            {
                let _ = std::io::Write::write_fmt(&mut file, format_args!("{} {info}\n", chrono::Utc::now().to_rfc3339()));
            }
            return;
        }
        let _ = execute!(std::io::stdout(), DisableMouseCapture, DisableBracketedPaste);
        restores_terminal(info);
    }));
    let mut ctrl_c_at = None;
    // Text that came as a paste and has no composer to go to yet (the start page, a prompt on
    // screen), with whether its Enter came too. An Enter right after a paste belongs to the paste:
    // it must not open a session or answer a prompt.
    let (mut held_paste, mut held_enter, mut pasted_at) = (String::new(), false, None::<std::time::Instant>);
    let mut inbound_at = None::<std::time::Instant>;
    // The settings were opened from the start page: closing them goes back there, the new choice shown.
    let mut settings_from_start = false;
    // Which graphics protocol the terminal speaks and its cell size in pixels; asked once, after
    // raw mode is on (ratatui-image 11 examples). Halfblocks means no real graphics: keep the
    // text fallback the view already drew.
    let mode = config::graphics();
    let forced = match mode {
        config::Graphics::Sixel => Some(ProtocolType::Sixel),
        config::Graphics::Kitty => Some(ProtocolType::Kitty),
        config::Graphics::Iterm2 => Some(ProtocolType::Iterm2),
        _ => None,
    };
    let ask = match mode {
        config::Graphics::Off => false,
        config::Graphics::Auto => graphics_terminal(),
        _ => true,
    };
    // The terminal's answer decides whether pictures are possible at all: a terminal that
    // answers no graphics query (Halfblocks) shows the text fallbacks, whatever was forced.
    // Forcing a protocol on such a terminal printed kitty placeholders as boxes in Ptyxis
    // (operator, 2026-11-01). A forced protocol only picks among what the terminal supports.
    let picker = ask
        .then(|| Picker::from_query_stdio().ok())
        .flatten()
        .filter(|p| p.protocol_type() != ProtocolType::Halfblocks)
        .map(|mut p| {
            if let Some(proto) = forced {
                p.set_protocol_type(proto);
            }
            p
        });
    let launched = std::time::Instant::now();
    let mut pictures: HashMap<(Graphic, String, u16, u16), Protocol> = HashMap::new();
    let result = (|| -> Result<()> {
        let mut drawn = Drawn::default();
        // The frame the selection was made on, to read its text from on release (CON-188).
        let mut selected_frame: Option<ratatui::buffer::Buffer> = None;
        // Only a change is worth a frame: an idle session must not spin on drawing.
        let mut dirty = true;
        // The terminal tab's name as last set (CON-170), and the project folder it carries.
        let mut last_title = String::new();
        let mut settings_were_open = false;
        let title_folder = std::env::current_dir().ok().and_then(|d| d.file_name().map(|n| n.to_string_lossy().into_owned())).unwrap_or_default();
        loop {
            // A profile's Claude Code sign-in: Claude Code's own, in the terminal, then back here (CON-123).
            if let Some((profile, step)) = live.terminal_wanted.take() {
                let _ = execute!(std::io::stdout(), DisableMouseCapture, DisableBracketedPaste);
                ratatui::restore();
                let (program, what) = match step {
                    ClaudeStep::Login => ("Claude Code", "login"),
                    ClaudeStep::Logout => ("Claude Code", "logout"),
                    ClaudeStep::Switch => ("Claude Code", "account switch"),
                    ClaudeStep::CodexLogin => ("Codex", "login"),
                    ClaudeStep::CodexLogout => ("Codex", "logout"),
                    ClaudeStep::AgyLogin => ("Antigravity", "login"),
                    ClaudeStep::AgyLogout => ("Antigravity", "logout"),
                    ClaudeStep::GhLogin => ("gh", "auth login"),
                };
                let done = match step {
                    ClaudeStep::Logout => claude_code_auth_for(&profile, "logout"),
                    ClaudeStep::Login => claude_code_auth_for(&profile, "login"),
                    // Its own login out, then in again: the other logins on this machine stay (journal#802).
                    ClaudeStep::Switch => claude_code_auth_for(&profile, "logout").and_then(|()| claude_code_auth_for(&profile, "login")),
                    ClaudeStep::CodexLogin => codex_auth(&profile, true),
                    ClaudeStep::CodexLogout => codex_auth(&profile, false),
                    ClaudeStep::AgyLogin => agy_auth(&profile, true),
                    ClaudeStep::AgyLogout => agy_auth(&profile, false),
                    ClaudeStep::GhLogin => {
                        println!("gh auth login, in {profile} (GH_CONFIG_DIR)");
                        let _ = std::fs::create_dir_all(&profile);
                        match std::process::Command::new("gh").args(["auth", "login"]).env("GH_CONFIG_DIR", &profile).status() {
                            Ok(s) if s.success() => Ok(()),
                            Ok(s) => Err(anyhow!("gh auth login ended: {s}")),
                            Err(e) => Err(anyhow!("running gh: {e}")),
                        }
                    }
                };
                let said = match done {
                    Ok(()) => format!("{program} {what} for {profile} done."),
                    Err(e) => format!("{program} {what} for {profile}: {e:#}"),
                };
                println!("\n{said} Press Enter to go back to the harness.");
                let mut line = String::new();
                let _ = std::io::stdin().read_line(&mut line);
                terminal = ratatui::init();
                // A new terminal draws the whole frame; what the sign-in printed is cleared first, by the
                // terminal itself: Terminal::clear asks the cursor's position, which not every terminal answers.
                execute!(std::io::stdout(), ratatui::crossterm::terminal::Clear(ratatui::crossterm::terminal::ClearType::All), EnableMouseCapture, EnableBracketedPaste)?;
                if let frontend_tui::model::Mode::Session(w) = &mut state.mode {
                    // This window's own profile signed in or out: its new tabs run on what it now has
                    // (default leaves the user's own Claude Code once its own is signed in).
                    if profile == config::current() {
                        let moved = config::environment_for(harness_session::this_environment(), &profile).map_err(|e| e.to_string()).and_then(|env| {
                            live.sessions.set_environment(env.clone())?;
                            live.local_env = Some(std::sync::Arc::new(env));
                            Ok(())
                        });
                        if moved.is_ok() && let Ok(c) = config::load() {
                            let _ = live.rebuild_factory(c.session);
                        }
                    }
                    w.profiles = Some(live.profiles_page(said));
                    show_profiles(w);
                    live.refresh_pages(w);
                }
                dirty = true;
            }
            state.pictures = picker.is_some();
            live.connect_windows(&mut state);
            if matches!(&state.mode, frontend_tui::model::Mode::Session(w) if !w.outbox.is_empty())
                && live.sessions.client().is_none_or(|c| c.current())
            {
                live.send(&mut state);
                dirty = true;
            }
            live.tick_linking(&mut state);
            dirty |= live.receive(&mut state);
            dirty |= live.receive_daemon(&mut state);
            dirty |= live.receive_connection(&mut state);
            dirty |= live.tick_reload(&mut state, &current.id)?;
            // Telegram's Exit (CON-192): this window leaves as /exit with that choice would.
            if let Some(mode) = live.sessions.exit_asked() {
                if let frontend_tui::model::Mode::Session(w) = &mut state.mode {
                    w.outbox.push(frontend_tui::model::Outgoing::Leave { mode, remember: false });
                }
                live.leave_now(&mut state);
                return Ok(());
            }
            if let Some(path) = live.sessions.screenshot_asked() {
                let size = terminal.size()?;
                // A failure here is the debug call's to report, by its timeout: the window goes on.
                let _ = draw_to_file(&state, &current, size.width, size.height, std::path::Path::new(&path));
            }
            for sw in live.sessions.take_model_switched() {
                if let frontend_tui::model::Mode::Session(w) = &mut state.mode {
                    let tab_name = w.tabs.iter().find(|t| t.id == sw.tab).map(|t| t.title.clone()).unwrap_or_default();
                    if let Some(t) = w.tabs.iter_mut().find(|t| t.id == sw.tab) {
                        frontend_tui::live::set_status(&mut t.view, "ADAPTER", &sw.provider);
                        frontend_tui::live::set_status(&mut t.view, "MODEL", &sw.model);
                    }
                    if sw.error.is_none() {
                        live.syncing.insert(sw.tab);
                        start_moving(w, sw.tab, &tab_name, "Switching model", &provider_label(&sw.provider));
                    } else if let Some(err) = sw.error {
                        w.toast = Some(frontend_tui::overlay::system_toast(&format!("Model switch failed ({err}); stayed on {}/{}", sw.provider, sw.model)));
                    }
                    dirty = true;
                }
            }
            if let frontend_tui::model::Mode::Session(w) = &mut state.mode {
                // CON-79, CON-94: a conversation's adapter stays as it is while that conversation runs.
                let run_on = w.tabs[w.active].view.generating || matches!(w.overlay, Some(frontend_tui::model::Overlay::Permission(_))) || !live.asks.is_empty();
                if let Some(frontend_tui::model::Overlay::Settings(s)) = &mut w.overlay
                    && s.run_on != run_on
                {
                    s.run_on = run_on;
                    if run_on {
                        s.model_menu = None;
                        s.editing_model = false;
                    }
                    dirty = true;
                }
                // Whether its conversations can outlive the window: the exit dialog says so (CON-181).
                w.in_daemon = live.sessions.in_daemon();
                // A moving conversation's bar moves (CON-144).
                if !w.moving.is_empty() || !w.archiving.is_empty() {
                    let now_ms = chrono::Utc::now().timestamp_millis() as u64;
                    w.moving.iter_mut().chain(w.archiving.iter_mut()).for_each(|m| m.now_ms = now_ms);
                    dirty = true;
                }
                // Messages go to the tab in front, once there is one; a run on takes them after it.
                // One being moved takes them once it is done (CON-144).
                let front = w.tabs.get(w.active).map(|t| t.id);
                let waiting_for_daemon = w.moving.iter().any(|m| Some(m.tab) == front);
                for (label, body) in if waiting_for_daemon { Vec::new() } else { std::mem::take(&mut live.held_inbound) } {
                    let (kind, from) = frontend_tui::live::inbound_kind(&label);
                    w.toast = Some(frontend_tui::model::Toast { kind, from, text: body.clone() });
                    let tab = w.tabs[w.active].id;
                    w.tabs[w.active].view.generating = true;
                    live.sessions.inbound(tab, label, body);
                    dirty = true;
                }
                // What a paste left waiting has its composer now.
                if !held_paste.is_empty() && w.overlay.is_none() {
                    w.view_mut().composer.insert(&std::mem::take(&mut held_paste));
                    dirty = true;
                    if std::mem::take(&mut held_enter) {
                        input::key(&mut state, Key::Enter);
                        live.send(&mut state);
                    }
                }
            }
            if let frontend_tui::model::Mode::Session(w) = &mut state.mode {
                let now = chrono::Utc::now().timestamp_millis() as u64;
                dirty |= w.tabs.iter_mut().fold(false, |any, t| frontend_tui::live::tick_pulses(&mut t.view, now) | any);
                dirty |= w.tabs.iter_mut().fold(false, |any, t| frontend_tui::live::tick_activity(&mut t.view, now) | any);
                dirty |= live.tick_prompt(w);
                live.tick_first_start(w);
                dirty |= live.tick_toast(w);
                dirty |= live.tick_login(w);
                dirty |= live.tick_journal_checks(w);
                dirty |= live.tick_chat_jobs(w);
                w.new_tab_runs_on = Some((live.provider.clone(), live.model.clone()));
                dirty |= live.tick_voice_download(w);
                dirty |= live.tick_voice_test(w);
                dirty |= live.tick_voice_devices(w);
            }
            // Input still queued (a burst of wheel events, fast typing) is handled first and
            // drawn once after, instead of one frame per event.
            if !event::poll(std::time::Duration::ZERO)? {
                // The Chats tab lists what is in the project now, each time the settings open
                // (CON-171): the conversations of the window's run are in it.
                let settings_open = matches!(&state.mode, frontend_tui::model::Mode::Session(w) if matches!(w.overlay, Some(frontend_tui::model::Overlay::Settings(_))));
                if settings_open && !settings_were_open
                    && let frontend_tui::model::Mode::Session(w) = &mut state.mode
                {
                    let page = chats_page(&live.root, String::new());
                    if let Some(frontend_tui::model::Overlay::Settings(s)) = &mut w.overlay {
                        s.chats = page.clone();
                    }
                    w.chats = Some(page);
                    live.ensure_agy_models(w);
                    dirty = true;
                }
                settings_were_open = settings_open;
                // The terminal's tab is named after the active tab's agent (CON-170), with a moon
                // while the window is busy (CON-174); written only when that changed.
                let title = frontend_tui::model::terminal_title(&state, &title_folder, chrono::Utc::now().timestamp_millis() as u64);
                if title != last_title {
                    let _ = execute!(std::io::stdout(), ratatui::crossterm::terminal::SetTitle(&title));
                    last_title = title;
                }
                if dirty {
                    dirty = false;
                    terminal.draw(|f| {
                    drawn = frontend_tui::draw(f, &state, &current);
                    // The selection, drawn over the frame, and the frame kept for its text (CON-188).
                    selected_frame = None;
                    if let frontend_tui::model::Mode::Session(w) = &state.mode
                        && let Some(sel) = &w.selection
                    {
                        selected_frame = Some(f.buffer_mut().clone());
                        frontend_tui::selection::highlight(f.buffer_mut(), sel);
                    }
                    if let Some(picker) = &picker {
                    for p in &drawn.placements {
                        let key = (p.graphic.clone(), current.id.clone(), p.rect.width, p.rect.height);
                        if !pictures.contains_key(&key) {
                            let fs = picker.font_size();
                            let px = images::rasterize(&p.graphic, &current, (p.rect.width * fs.width) as u32, (p.rect.height * fs.height) as u32);
                            if let Ok(proto) = picker.new_protocol(
                                image::DynamicImage::ImageRgba8(px),
                                Size::new(p.rect.width, p.rect.height),
                                Resize::Fit(None),
                            ) {
                                pictures.insert(key.clone(), proto);
                            }
                        }
                        if let Some(proto) = pictures.get(&key) {
                            f.render_widget(Image::new(proto), p.rect);
                        }
                    }
                    }
                    if font_blocks {
                        frontend_tui::colors::fill_blocks(f.buffer_mut());
                    }
                    frontend_tui::colors::fit_buffer(f.buffer_mut(), color_depth);
                    })?;
                }
                // The launch blink: redraw when the eyes change.
                let (eyes, next) = images::eyes_at(launched.elapsed().as_millis() as u64);
                if state.eyes != eyes {
                    state.eyes = eyes;
                    dirty = true;
                    continue;
                }
                // Wait for input, for the next blink frame, or for a session's next event.
                const SESSION_TICK_MS: u64 = 16;
                let wait = next.map_or(SESSION_TICK_MS, |n| n.saturating_sub(launched.elapsed().as_millis() as u64).min(SESSION_TICK_MS));
                if !event::poll(std::time::Duration::from_millis(wait))? {
                    continue;
                }
            }
            dirty = true;
            let outcome = match event::read()? {
                Event::Paste(text) => {
                    pasted_at = Some(std::time::Instant::now());
                    // A message a launcher typed in is that message, with its own card: not the
                    // user's words, and its Enter is nobody's.
                    if let Some((label, body)) = frontend_tui::live::parse_inbound(&text) {
                        inbound_at = pasted_at;
                        live.held_inbound.push((label, body));
                        continue;
                    }
                    match &mut state.mode {
                        frontend_tui::model::Mode::Session(w) if w.overlay.is_none() => w.view_mut().composer.insert(&text),
                        // A field being typed in takes it, line breaks aside.
                        frontend_tui::model::Mode::Session(w) if matches!(&w.overlay, Some(frontend_tui::model::Overlay::Settings(s)) if s.editing_model || s.telegram.editing || s.memory.editing || s.auth.entry.is_some()) => {
                            pasted_at = None;
                            for c in text.chars().filter(|c| !c.is_control()) {
                                input::key(&mut state, Key::Char(c));
                            }
                        }
                        _ => held_paste.push_str(&text),
                    }
                    continue;
                }
                Event::Key(k) if k.kind == KeyEventKind::Press && k.code == KeyCode::Enter && inbound_at.take().is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(1)) => continue,
                Event::Key(k) if k.kind == KeyEventKind::Press && k.code == KeyCode::Enter && !held_paste.is_empty() && pasted_at.is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(1)) => {
                    held_enter = true;
                    continue;
                }
                Event::Key(k) if k.kind == KeyEventKind::Press => {
                    if k.code == KeyCode::Char('c') && k.modifiers.contains(KeyModifiers::CONTROL) {
                        if frontend_tui::input::interrupt(&mut state, &mut ctrl_c_at, std::time::Instant::now()) == frontend_tui::input::Outcome::Quit {
                            live.leave_now(&mut state);
                            return Ok(());
                        }
                        live.send(&mut state);
                        dirty = true;
                        continue;
                    }
                    if k.code == KeyCode::F(2) {
                        theme_idx = (theme_idx + 1) % BUILTIN.len();
                        current = Theme::builtin(BUILTIN[theme_idx].0)?;
                        continue;
                    }
                    let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
                    let alt = k.modifiers.contains(KeyModifiers::ALT);
                    let key = match k.code {
                        KeyCode::Char(c) if ctrl => Key::Ctrl(c.to_ascii_lowercase()),
                        KeyCode::Char(c) if alt => Key::Alt(c),
                        KeyCode::PageUp => Key::PageUp,
                        KeyCode::PageDown => Key::PageDown,
                        KeyCode::Home => Key::Home,
                        KeyCode::End => Key::End,
                        KeyCode::Delete => Key::Delete,
                        KeyCode::Enter => Key::Enter,
                        KeyCode::Esc => Key::Esc,
                        KeyCode::Up => Key::Up,
                        KeyCode::Down => Key::Down,
                        KeyCode::Left => Key::Left,
                        KeyCode::Right => Key::Right,
                        KeyCode::Tab | KeyCode::BackTab => Key::Tab,
                        KeyCode::Backspace => Key::Backspace,
                        KeyCode::Char(c) => Key::Char(c),
                        _ => continue,
                    };
                    input::key(&mut state, key)
                }
                Event::Mouse(m) if m.kind == MouseEventKind::Down(MouseButton::Left) => {
                    input::click(&mut state, &drawn, m.column, m.row)
                }
                // Dragging a map pans it; the release ends the drag (or unfolds a ticket).
                Event::Mouse(m) if m.kind == MouseEventKind::Drag(MouseButton::Left) => {
                    input::drag(&mut state, m.column, m.row);
                    continue;
                }
                Event::Mouse(m) if m.kind == MouseEventKind::Up(MouseButton::Left) => {
                    // A release after a drag that selected copies the text (CON-188); where the
                    // button was let go is the selection's end, as the last move may not be.
                    if let frontend_tui::model::Mode::Session(w) = &state.mode
                        && w.drag.is_none()
                        && w.press.is_some()
                    {
                        input::drag(&mut state, m.column, m.row);
                    }
                    if let Outcome::Copy(sel) = input::release(&mut state)
                        && let Some(frame) = &selected_frame
                    {
                        let text = frontend_tui::selection::text(frame, &sel);
                        if !text.trim().is_empty() {
                            let said = clipboard::copy(&text);
                            if let frontend_tui::model::Mode::Session(w) = &mut state.mode {
                                w.toast = Some(frontend_tui::overlay::system_toast(&said));
                            }
                        }
                    }
                    continue;
                }
                // A sideways wheel or touchpad swipe, or Shift with the wheel, over a map pans it
                // (journal#886); anywhere else the wheel scrolls the transcript.
                Event::Mouse(m) if matches!(m.kind, MouseEventKind::ScrollLeft | MouseEventKind::ScrollRight) => {
                    let step = if m.kind == MouseEventKind::ScrollRight { input::PAN_STEP } else { -input::PAN_STEP };
                    input::pan_at(&mut state, &drawn, m.column, m.row, step);
                    continue;
                }
                Event::Mouse(m) if matches!(m.kind, MouseEventKind::ScrollUp | MouseEventKind::ScrollDown) => {
                    let step = if m.kind == MouseEventKind::ScrollDown { input::PAN_STEP } else { -input::PAN_STEP };
                    if !(m.modifiers.contains(KeyModifiers::SHIFT) && input::pan_at(&mut state, &drawn, m.column, m.row, step)) {
                        input::scroll(&mut state, if m.kind == MouseEventKind::ScrollUp { 3 } else { -3 });
                    }
                    continue;
                }
                _ => continue,
            };
            match outcome {
                Outcome::Quit => {
                    live.leave_now(&mut state);
                    return Ok(());
                }
                Outcome::LeaveSplash => state = live.startup(),
                Outcome::CancelStartup => {
                    if let Some(parked) = live.parked_workspace.take() {
                        state.mode = Mode::Session(parked);
                    }
                }
                Outcome::OpenSession(i) => {
                    if let Some(opened) = live.open_recent(i) {
                        state = live.merge_into_parked_if_any(opened);
                    }
                }
                Outcome::Action(i) => {
                    let kind = match &state.mode {
                        Mode::Startup(v) => v.actions.get(i).map(|a| a.kind),
                        _ => None,
                    };
                    match kind {
                        Some(ActionKind::NewSession) => {
                            let fresh = live.fresh_session();
                            state = live.merge_into_parked_if_any(fresh);
                        }
                        // Resume: the newest session of this folder, or a new one if none.
                        Some(ActionKind::Resume) => {
                            let opened = live.open_recent(0).unwrap_or_else(|| live.fresh_session());
                            state = live.merge_into_parked_if_any(opened);
                        }
                        Some(ActionKind::Settings) => {
                            state = match live.parked_workspace.take() {
                                Some(parked) => frontend_tui::AppState { mode: Mode::Session(parked), ..state },
                                None => {
                                    settings_from_start = true;
                                    live.fresh_session()
                                }
                            };
                            if let Mode::Session(w) = &mut state.mode {
                                frontend_tui::overlay::open_settings(w);
                                live.ensure_agy_models(w);
                            }
                        }
                        // Settings, tour and help screens come in later stages.
                        _ => {}
                    }
                }
                Outcome::Stay | Outcome::OpenSettings | Outcome::Copy(_) => {}
            }
            live.send(&mut state);
            if live.resume_requested {
                live.resume_requested = false;
                let mut resume_screen = live.startup();
                if let Mode::Startup(v) = &mut resume_screen.mode
                    && !v.sessions.is_empty()
                {
                    v.focus = frontend_tui::model::StartupPanel::Sessions;
                }
                let prev_mode = std::mem::replace(&mut state.mode, resume_screen.mode);
                if let Mode::Session(w) = prev_mode {
                    live.parked_workspace = Some(w);
                }
                state.header = resume_screen.header;
            }
            if settings_from_start && matches!(&state.mode, Mode::Session(w) if w.overlay.is_none()) {
                settings_from_start = false;
                state = live.startup();
            }
        }
    })();
    let _ = execute!(std::io::stdout(), DisableMouseCapture, DisableBracketedPaste);
    ratatui::restore();
    result
}

/// In `auto` mode, whether to ask the terminal about graphics at all. ratatui-image 11's query
/// leaves a thread reading stdin after its timeout (it eats the next key and later turns raw
/// mode off), so only terminals whose environment says they have graphics are asked; the config
/// (`multitool setup --graphics`) or MULTITOOL_GRAPHICS decide for the rest.
fn graphics_terminal() -> bool {
    let env = |k: &str| std::env::var(k).unwrap_or_default();
    let term = env("TERM");
    let program = env("TERM_PROGRAM");
    !env("KITTY_WINDOW_ID").is_empty()
        || !env("WEZTERM_EXECUTABLE").is_empty()
        || !env("KONSOLE_VERSION").is_empty()
        || !env("WT_SESSION").is_empty()
        || term.contains("kitty")
        || term.starts_with("foot")
        || term.contains("ghostty")
        // GNOME Terminal and other VTE terminals answer the query (sixel when enabled).
        || !env("VTE_VERSION").is_empty()
        || ["WezTerm", "ghostty", "iTerm.app", "rio"].contains(&program.as_str())
}

fn post_reload_callback(callback_url: Option<&str>, label: &str, text: &str) {
    use std::io::{Read, Write};
    use std::net::{TcpStream, ToSocketAddrs};
    let Some(url) = callback_url.map(str::trim).filter(|u| !u.is_empty()) else {
        return;
    };
    let Some(rest) = url.strip_prefix("http://") else {
        return;
    };
    let (authority, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    let Ok(mut addrs) = authority.to_socket_addrs() else {
        return;
    };
    let Some(addr) = addrs.next() else {
        return;
    };
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64);
    let payload = serde_json::json!({
        "uuid": format!("ultimatool-reload-cli-{ts}-{}", std::process::id()),
        "type": "notification",
        "label": label,
        "text": text,
    })
    .to_string();
    let req = format!(
        "POST {path} HTTP/1.1\r\nHost: {authority}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
        payload.len()
    );
    if let Ok(mut stream) = TcpStream::connect_timeout(&addr, std::time::Duration::from_secs(2)) {
        let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(2)));
        let _ = stream.set_write_timeout(Some(std::time::Duration::from_secs(2)));
        let _ = stream.write_all(req.as_bytes());
        let mut sink = [0u8; 512];
        let _ = stream.read(&mut sink);
    }
}

fn run_desktop_reload(
    project: Option<PathBuf>,
    session: Option<String>,
    tab: Option<String>,
    theme: Option<String>,
    callback_url: Option<String>,
    no_build: bool,
    install_deb: bool,
) -> Result<()> {
    let cwd = std::env::current_dir()?;
    let project_root = match project {
        Some(p) if p.is_absolute() => p,
        Some(p) => cwd.join(p),
        None => cwd.clone(),
    };
    let repo_root = git_toplevel(&project_root).unwrap_or_else(|| project_root.clone());
    let app_dir = repo_root.join("apps/ultimatool");
    let data_dir = config::data_dir()?;

    if !no_build {
        if !app_dir.join("package.json").is_file() {
            let msg = format!("Harness Ultimatool source not found at {}", app_dir.display());
            post_reload_callback(callback_url.as_deref(), "ultimatool-reload", &format!("BUILD FAILED: {msg}"));
            bail!("{msg}");
        }
        let npm_bin = if cfg!(windows) { "npm.cmd" } else { "npm" };
        let web_out = std::process::Command::new(npm_bin)
            .current_dir(&app_dir)
            .args(["run", "build"])
            .output()
            .with_context(|| "failed to run npm run build")?;
        if !web_out.status.success() {
            let stderr = String::from_utf8_lossy(&web_out.stderr);
            let snippet: String = stderr.chars().take(600).collect();
            let msg = format!("npm run build failed ({}): {}", web_out.status, snippet.trim());
            post_reload_callback(callback_url.as_deref(), "ultimatool-reload", &format!("BUILD FAILED (current window kept alive): {msg}"));
            bail!("{msg}");
        }

        if install_deb {
            let npx_bin = if cfg!(windows) { "npx.cmd" } else { "npx" };
            let deb_out = std::process::Command::new(npx_bin)
                .current_dir(&app_dir)
                .args(["tauri", "build", "--bundles", "deb"])
                .output()
                .with_context(|| "failed to run npx tauri build --bundles deb")?;
            if !deb_out.status.success() {
                let stderr = String::from_utf8_lossy(&deb_out.stderr);
                let snippet: String = stderr.chars().take(600).collect();
                let msg = format!("tauri deb build failed ({}): {}", deb_out.status, snippet.trim());
                post_reload_callback(callback_url.as_deref(), "ultimatool-reload", &format!("BUILD FAILED (current window kept alive): {msg}"));
                bail!("{msg}");
            }
            let deb_dir = app_dir.join("src-tauri/target/release/bundle/deb");
            let mut debs: Vec<PathBuf> = std::fs::read_dir(&deb_dir)
                .with_context(|| format!("read {}", deb_dir.display()))?
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("deb"))
                .collect();
            debs.sort_by_key(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok());
            let Some(newest_deb) = debs.pop() else {
                let msg = format!("no .deb produced in {}", deb_dir.display());
                post_reload_callback(callback_url.as_deref(), "ultimatool-reload", &format!("BUILD FAILED: {msg}"));
                bail!("{msg}");
            };
            let inst = std::process::Command::new("sudo")
                .args(["-n", "dpkg", "-i"])
                .arg(&newest_deb)
                .output()
                .with_context(|| "failed to run sudo -n dpkg -i")?;
            if !inst.status.success() {
                let stderr = String::from_utf8_lossy(&inst.stderr);
                let msg = format!("dpkg -i failed ({}): {}", inst.status, stderr.trim());
                post_reload_callback(callback_url.as_deref(), "ultimatool-reload", &format!("INSTALL FAILED (current window kept alive): {msg}"));
                bail!("{msg}");
            }
        } else {
            let manifest = app_dir.join("src-tauri/Cargo.toml");
            let cargo_out = std::process::Command::new("cargo")
                .args(["build", "--manifest-path"])
                .arg(&manifest)
                .args(["--release", "--features", "custom-protocol"])
                .output()
                .with_context(|| "failed to run cargo build --release for Ultimatool")?;
            if !cargo_out.status.success() {
                let stderr = String::from_utf8_lossy(&cargo_out.stderr);
                let hint = if stderr.contains("glib-2.0") || stderr.contains("webkit2gtk") {
                    " (hint: install Linux Tauri dev deps: sudo apt-get install -y libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev patchelf)"
                } else {
                    ""
                };
                let snippet: String = stderr.chars().take(600).collect();
                let msg = format!("cargo build --release failed ({}): {}{hint}", cargo_out.status, snippet.trim());
                post_reload_callback(callback_url.as_deref(), "ultimatool-reload", &format!("BUILD FAILED (current window kept alive): {msg}"));
                bail!("{msg}");
            }
        }
    }

    // Write one-shot relaunch handoff atomically (CON-251).
    std::fs::create_dir_all(&data_dir)?;
    let created_at_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64);
    let handoff = serde_json::json!({
        "project_root": project_root.to_string_lossy(),
        "session_id": session,
        "active_tab": tab,
        "theme": theme,
        "callback_url": callback_url,
        "created_at_ms": created_at_ms,
    });
    let handoff_path = data_dir.join("ultimatool-relaunch.json");
    let handoff_tmp = data_dir.join("ultimatool-relaunch.json.tmp");
    std::fs::write(&handoff_tmp, serde_json::to_vec_pretty(&handoff)?)?;
    std::fs::rename(&handoff_tmp, &handoff_path)?;

    // Resolve target binary: installed /usr/bin/harness-ultimatool when --install-deb,
    // otherwise prefer freshly built local release binary, falling back to system binary.
    let local_bin_name = if cfg!(windows) { "harness-ultimatool.exe" } else { "harness-ultimatool" };
    let local_release_bin = app_dir.join("src-tauri/target/release").join(local_bin_name);
    let system_bin = PathBuf::from("/usr/bin/harness-ultimatool");
    let bin = if install_deb && system_bin.is_file() {
        system_bin
    } else if local_release_bin.is_file() {
        local_release_bin
    } else if system_bin.is_file() {
        system_bin
    } else {
        PathBuf::from(local_bin_name)
    };

    // Stop ONLY harness-ultimatool (never multitool-daemon or other sessions).
    #[cfg(unix)]
    {
        let _ = std::process::Command::new("pkill")
            .args(["-f", "/harness-ultimatool$"])
            .status();
        for _ in 0..15 {
            let still = std::process::Command::new("pgrep")
                .args(["-f", "/harness-ultimatool$"])
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            if !still {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("taskkill")
            .args(["/IM", "harness-ultimatool.exe", "/F"])
            .status();
        std::thread::sleep(std::time::Duration::from_millis(300));
    }

    let child = std::process::Command::new(&bin)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .with_context(|| format!("failed to launch {}", bin.display()))?;
    println!(
        "Harness Ultimatool relaunched (pid={}, bin={}, handoff={})",
        child.id(),
        bin.display(),
        handoff_path.display()
    );
    Ok(())
}

#[cfg(test)]
mod withdraw_tests {
    use super::*;
    use frontend_tui::model::{Overlay, PermissionView};

    fn card(tab: u64, call_id: &str) -> PermissionView {
        PermissionView { tab: Some(tab), call_id: call_id.to_string(), ..frontend_tui::overlay::sample_permission() }
    }

    /// CON-163: a card answered elsewhere goes, shown or queued; the next shows; others stay.
    #[test]
    fn a_withdrawn_card_goes_and_no_other() {
        let mut overlay = Some(Overlay::Permission(card(1, "plan-ask-7")));
        let mut asks: std::collections::VecDeque<PermissionView> = [card(2, "c9"), card(1, "plan-ask-8")].into_iter().collect();
        withdraw_ask(&mut overlay, &mut asks, 1, "plan-ask-8");
        assert!(matches!(&overlay, Some(Overlay::Permission(v)) if v.call_id == "plan-ask-7"), "the shown one is another call");
        assert_eq!(asks.iter().map(|v| v.call_id.as_str()).collect::<Vec<_>>(), ["c9"], "the queued one went");
        withdraw_ask(&mut overlay, &mut asks, 1, "plan-ask-7");
        assert!(matches!(&overlay, Some(Overlay::Permission(v)) if v.call_id == "c9"), "the next queued shows");
        assert!(asks.is_empty());
        withdraw_ask(&mut overlay, &mut asks, 3, "c9");
        assert!(overlay.is_some(), "another tab's call id withdraws nothing");
    }

    /// journal#1188: the toast says the answer given on Telegram.
    #[test]
    fn the_toast_says_the_answer() {
        assert_eq!(withdrawn_toast("mode__plan_exit", true), Some("✅ План одобрен в Telegram"));
        assert_eq!(withdrawn_toast("mode__plan_exit", false), Some("✏️ План не одобрен в Telegram"));
        assert_eq!(withdrawn_toast("mode__protocol", true), Some("✅ Протокол взят в работу в Telegram"));
        assert_eq!(withdrawn_toast("mode__protocol_done", true), Some("✅ Результат протокола принят в Telegram"));
    }

    /// journal#2590: Chrome passes the caller origin (and --parent-window on Windows) to native-host.
    #[test]
    fn chrome_native_host_accepts_browser_trailing_args() {
        let parsed = Cli::try_parse_from([
            "multitool",
            "chrome",
            "native-host",
            "chrome-extension://pabakhomgkfabbgchmpkgjcheeaenjak/",
            "--parent-window=12345",
        ])
        .expect("chrome native-host accepts Chrome's caller origin and --parent-window");
        assert!(matches!(parsed.command, Some(Command::Chrome { action: ChromeAction::NativeHost { .. } })));
    }

    /// CON-248: `multitool desktop screenshot` & `multitool desktop state` CLI parsing.
    #[test]
    fn desktop_subcommand_parses_screenshot_and_state() {
        let shot = Cli::try_parse_from([
            "multitool",
            "desktop",
            "screenshot",
            "--view",
            "inline-maps",
            "--theme",
            "dark",
            "--out",
            "/tmp/v2-qa",
            "--state",
            r#"{"activeTab":"chat"}"#,
        ])
        .expect("desktop screenshot parses all flags");
        assert!(matches!(
            shot.command,
            Some(Command::Desktop {
                action: DesktopAction::Screenshot { ref view, ref theme, .. }
            }) if view == "inline-maps" && theme == "dark"
        ));

        let st = Cli::try_parse_from([
            "multitool",
            "desktop",
            "state",
            "--port",
            "40729",
            "--set",
            r#"{"action":"switch_tab","tab":"flowcharts"}"#,
        ])
        .expect("desktop state parses --port and --set");
        assert!(matches!(
            st.command,
            Some(Command::Desktop {
                action: DesktopAction::State { port: 40729, set: Some(_), .. }
            })
        ));
    }

    #[test]
    fn desktop_reload_parses_flags() {
        let rel = Cli::try_parse_from([
            "multitool",
            "desktop",
            "reload",
            "--project",
            "/workspace/demo",
            "--session",
            "sess-123",
            "--tab",
            "flowcharts",
            "--theme",
            "light",
            "--callback-url",
            "http://127.0.0.1:40725/callback/abc",
            "--no-build",
            "--install-deb",
        ])
        .expect("desktop reload parses all flags");
        assert!(matches!(
            rel.command,
            Some(Command::Desktop {
                action: DesktopAction::Reload {
                    project: Some(ref p),
                    session: Some(ref s),
                    tab: Some(ref t),
                    theme: Some(ref th),
                    callback_url: Some(ref cb),
                    no_build: true,
                    install_deb: true,
                }
            }) if p == std::path::Path::new("/workspace/demo")
                && s == "sess-123"
                && t == "flowcharts"
                && th == "light"
                && cb == "http://127.0.0.1:40725/callback/abc"
        ));
    }

    #[test]
    fn computer_subcommand_parses_all_actions() {
        let s = Cli::try_parse_from(["multitool", "computer", "status"]).unwrap();
        assert!(matches!(s.command, Some(Command::Computer { action: ComputerAction::Status })));
        let st = Cli::try_parse_from(["multitool", "computer", "stop"]).unwrap();
        assert!(matches!(st.command, Some(Command::Computer { action: ComputerAction::Stop })));
        let r = Cli::try_parse_from(["multitool", "computer", "resume"]).unwrap();
        assert!(matches!(r.command, Some(Command::Computer { action: ComputerAction::Resume })));
        let sh = Cli::try_parse_from(["multitool", "computer", "screenshot"]).unwrap();
        assert!(matches!(sh.command, Some(Command::Computer { action: ComputerAction::Screenshot { grid: true, som: true, .. } })));
    }

    /// CON-143 amended: CLI configures ClickUp/Asana/Jira settings, stores token 0600 locally,
    /// and queues explicit SetStatus actions without leaking the secret into settings.json.
    #[test]
    fn journal_issues_cli_configures_clickup_jira_and_set_status() {
        let data = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        let data_s = data.path().to_string_lossy().into_owned();
        let root_s = root.path().to_string_lossy().into_owned();

        journal_issues(&data_s, &root_s, IssuesAction::Tracker { name: "jira".into() }).unwrap();
        journal_issues(&data_s, &root_s, IssuesAction::Place { value: "PROJ".into() }).unwrap();
        journal_issues(&data_s, &root_s, IssuesAction::Url { site_url: "https://acme.atlassian.net".into() }).unwrap();
        journal_issues(&data_s, &root_s, IssuesAction::Email { addr: "dev@acme.com".into() }).unwrap();
        journal_issues(&data_s, &root_s, IssuesAction::Token { env: None, value: Some("super_secret_jira_tok".into()) }).unwrap();
        journal_issues(&data_s, &root_s, IssuesAction::SetStatus { id: 12, status: "blocked".into(), note: Some("waiting on API".into()) }).unwrap();

        let folder = harness_session::tracker_folder(&data_s, &root_s);
        let settings_text = std::fs::read_to_string(folder.join("settings.json")).unwrap();
        assert!(!settings_text.contains("super_secret_jira_tok"), "secret must never be written to settings.json");
        let settings = harness_daemon::trackers::read_settings(&folder);
        assert_eq!(settings.tracker.as_deref(), Some("jira"));
        assert_eq!(settings.place.as_deref(), Some("PROJ"));
        assert_eq!(settings.site_url.as_deref(), Some("https://acme.atlassian.net"));
        assert_eq!(settings.email.as_deref(), Some("dev@acme.com"));
        assert_eq!(harness_daemon::trackers::token_source(&folder, &settings).as_deref(), Some("file"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(folder.join("token")).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "token file must have 0600 permissions");
        }
        let queued = std::fs::read_to_string(folder.join("queue.jsonl")).unwrap();
        assert!(queued.contains(r#""do":"set_status""#) && queued.contains(r#""status":"blocked""#), "{queued}");
    }
}
