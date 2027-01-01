//! The Telegram channel of Transport (IF-12): long polling and sending over the Bot API.
//! Who may speak, what a message may do and where the token may appear are specified under the
//! feature `telegram`. A message is data: it reaches an agent as a marked notification (INV-12).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use harness_api::{Secret, TELEGRAM_LABEL, MISSING_SPEECH_BACKEND, TELEGRAM_VOICE_LABEL};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{Daemon, OpenSession, WindowEvent};

/// `sendMessage` takes at most this many characters.
const MAX_TEXT: usize = 4096;
/// The longest flood-control wait a send sits through; more than this is an error for the agent.
const MAX_SEND_WAIT_S: u64 = 30;
const ERROR_WAIT: Duration = Duration::from_secs(5);
/// Interval at which a configured Peer that temporarily promoted to Master (with no attached slaves)
/// probes its configured `hub_url` to fail back cleanly once the primary Master returns (CON-241 amended).
const SPLIT_BRAIN_PROBE_INTERVAL: Duration = Duration::from_secs(30);
/// Number of cold-start `probe_hub` attempts a configured Peer makes before auto-promoting to Master.
const COLD_START_PROBE_RETRIES: u32 = 2;
/// Pause between cold-start `probe_hub` attempts so a transient LAN hiccup does not cause split-brain.
const COLD_START_PROBE_PAUSE: Duration = Duration::from_millis(500);

/// Resolves a split-brain target when a node in `ActiveRole::Master` encounters HTTP 409 Conflict
/// (another poller on the same bot token) or runs a periodic configured-hub recovery probe (CON-241 amended).
///
/// A configured Peer (`is_configured_peer && !force_master`) yields to the first reachable Master Hub
/// in `known_urls` (configured `hub_url` is first). A configured Hub or forced Master returns `None`.
pub(crate) fn resolve_split_brain_target(
    is_configured_peer: bool,
    force_master: bool,
    known_urls: &[String],
    mut probe: impl FnMut(&str) -> bool,
) -> Option<String> {
    if !is_configured_peer || force_master {
        return None;
    }
    known_urls.iter().find(|u| probe(u)).cloned()
}
/// Messages kept for one chat with no session to go to; the oldest makes way, and it is said.
const MAX_HELD: usize = 20;
/// The Bot API gives bots files up to this size.
const MAX_FILE: u64 = 20 * 1024 * 1024;
/// What an agent may send (CON-159, journal#1128): the Bot API's limits.
pub const MAX_PHOTO: u64 = 10 * 1024 * 1024;
pub const MAX_DOCUMENT: u64 = 50 * 1024 * 1024;
pub const MAX_FILES: usize = 10;
const MAX_CAPTION: usize = 1024;
/// How long a file the user sent is kept (CON-160).
const KEEP_RECEIVED: Duration = Duration::from_secs(30 * 24 * 3600);

/// Multi-daemon coordination transport (CON-238 / CON-239).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HubRole {
    /// CON-238: independent short-polling with delayed `offset` ACK.
    ShortPoll { poll_interval_ms: u64, ack_delay_s: u64 },
    /// CON-239: Master Hub — instant long-poll (`getUpdates`) + WebSocket fan-out to Slave peers.
    Hub { listen: String },
    /// CON-239: Slave Peer — receives raw Telegram updates over WebSocket from Master Hub,
    /// never calls `getUpdates`.
    Peer { url: String },
}

/// Multi-daemon shared-bot settings (CON-238 / CON-239 / CON-241).
#[derive(Clone, Debug)]
pub struct SharedBot {
    /// Human-readable machine/daemon label shown in discovery menus and encoded in button prefixes.
    pub node: String,
    /// Coordination role (`ShortPoll`, `Hub`, or `Peer`).
    pub role: HubRole,
    /// Listen address used when promoting to Master Hub (default: `"0.0.0.0:40726"`, CON-241).
    pub failover_listen: Option<String>,
    /// Explicit LAN WebSocket URL advertised to peers (auto-detected if `None`, CON-241).
    pub advertise_url: Option<String>,
    /// If true (explicit `--master`), send `step_down` to any live Master instead of joining as Peer.
    pub force_master: bool,
}

/// Default node name for `shared_bot` mode when `[telegram] node` is unset.
pub fn default_node_name() -> String {
    std::env::var("HOSTNAME")
        .or_else(|_| std::env::var("COMPUTERNAME"))
        .ok()
        .or_else(|| std::fs::read_to_string("/etc/hostname").ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "node".to_string())
}

/// Short safe tag derived from a node name for Telegram's 64-byte `callback_data` budget.
pub fn node_tag(node: &str) -> String {
    let clean: String = node.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')).take(12).collect::<String>().to_lowercase();
    if clean.is_empty() { "node".to_string() } else { clean }
}

/// Prefixes `callback_data` with `@<node_tag>:` in `shared_bot` mode; unchanged in single-daemon mode.
pub fn scope_callback(shared: Option<&SharedBot>, data: &str) -> String {
    match shared {
        Some(s) => format!("@{}:{data}", node_tag(&s.node)),
        None => data.to_string(),
    }
}

/// Result of inspecting a `callback_query`'s `data` field in `shared_bot` mode.
#[derive(Debug, PartialEq, Eq)]
pub enum CallbackTarget<'a> {
    Mine(&'a str),
    Other { payload: &'a str },
}

/// Splits a node-scoped `callback_data` (`@<tag>:<payload>`) against this daemon's `SharedBot`.
pub fn unscope_callback<'a>(shared: Option<&SharedBot>, data: &'a str) -> CallbackTarget<'a> {
    let Some(s) = shared else { return CallbackTarget::Mine(data) };
    if let Some(rest) = data.strip_prefix('@')
        && let Some((tag, payload)) = rest.split_once(':')
    {
        if tag == node_tag(&s.node) {
            return CallbackTarget::Mine(payload);
        }
        return CallbackTarget::Other { payload };
    }
    CallbackTarget::Mine(data)
}

/// Computes the next confirmed Telegram `offset` for `shared_bot` mode (CON-238):
/// advances past the highest contiguous prefix of `seen` whose entries are all at least `delay_ms`
/// old, or past the oldest half when `batch_len >= 80` (burst protection against Telegram's
/// 100-update unconfirmed cap). Prunes entries `< new_offset`.
pub fn advance_delayed_ack(current_offset: i64, seen: &mut Vec<(i64, u64)>, now_ms: u64, delay_ms: u64, batch_len: usize) -> i64 {
    seen.sort_by_key(|&(id, _)| id);
    seen.dedup_by_key(|(id, _)| *id);
    let mut next_offset = current_offset;
    for &(id, seen_at) in seen.iter() {
        if now_ms.saturating_sub(seen_at) >= delay_ms {
            next_offset = next_offset.max(id + 1);
        } else {
            break;
        }
    }
    if batch_len >= 80 && seen.len() >= 2 {
        let half_idx = (seen.len() / 2).saturating_sub(1);
        next_offset = next_offset.max(seen[half_idx].0 + 1);
    }
    seen.retain(|(id, _)| *id >= next_offset);
    next_offset
}

/// Deterministic-ish ±10% jitter around `base_ms` so multiple daemons stay out of phase.
fn jittered_ms(base_ms: u64) -> u64 {
    let span = (base_ms / 10).max(1);
    let mix = now_ms() ^ (std::process::id() as u64).wrapping_mul(2654435761);
    let offset = (mix % (span * 2 + 1)) as i64 - span as i64;
    (base_ms as i64 + offset).max(10) as u64
}

pub struct Config {
    pub base_url: String,
    pub token: Secret,
    pub allowed_users: Vec<i64>,
    /// Where a reply goes before anyone allowed has written.
    pub chat: Option<i64>,
    pub poll_timeout_s: u64,
    /// What turns a voice note into words; none when speech is off.
    pub transcriber: Option<Transcriber>,
    /// The command that opens a terminal window for /open and /new (CON-167); none: the first
    /// one found.
    pub terminal: Option<String>,
    /// A local Bot API server to run and poll instead of the cloud one (CON-207); none: the cloud.
    pub local_server: Option<crate::bot_server::LocalServer>,
    /// Multi-daemon shared-bot mode (CON-238); none: standard single-daemon long polling.
    pub shared: Option<SharedBot>,
}

/// A voice note's bytes to its words.
pub type Transcriber = Arc<dyn Fn(&[u8]) -> Result<String, String> + Send + Sync>;

/// A chat, and a forum topic in it.
type Key = (i64, Option<i64>);

/// What the channel keeps across restarts.
#[derive(Default, Serialize, Deserialize)]
struct Kept {
    #[serde(default)]
    bot: Option<String>,
    #[serde(default)]
    offset: i64,
    #[serde(default)]
    bindings: Vec<Binding>,
    #[serde(default)]
    held: Vec<Held>,
    /// The chats that have the Service button (CON-169).
    #[serde(default)]
    shown_keyboard: Vec<Key>,
    /// "local" once the bot was logged out of the cloud server to run on a local one (CON-207).
    #[serde(default)]
    server: Option<String>,
    /// The Direct Link Mini Apps made in BotFather for the dashboard (CON-215): their short names,
    /// by project, and under "site" the one for every site tunnel.
    #[serde(default)]
    mini_apps: std::collections::BTreeMap<String, String>,
    /// The bot's username, from getMe, for its t.me links.
    #[serde(default)]
    username: Option<String>,
    /// Updates already observed in `shared_bot` mode: `(update_id, first_seen_ms)` (CON-238).
    #[serde(default)]
    seen_ids: Vec<(i64, u64)>,
}

/// The persistent button's text, and what pressing it sends (CON-169).
pub const SERVICE: &str = "🛠 Service";

/// What the Service button opens: each a command the channel already has.
const SERVICE_MENU: &[&[(&str, &str)]] = &[&[("📊 Dashboard", "dashboard")], &[("📂 Open", "open"), ("➕ New", "new")], &[("🔄 Reload windows", "reload"), ("♻️ Restart daemon", "restart")], &[("💬 Sessions", "agents"), ("❓ Which session", "whoami")], &[("🚪 Exit", "exit")]];

/// How long a window asked to leave from Telegram is waited for (CON-192).
const EXIT_WAIT: Duration = Duration::from_secs(30);

#[derive(Serialize, Deserialize, Clone)]
struct Binding {
    chat: i64,
    #[serde(default)]
    topic: Option<i64>,
    session: String,
}

/// A message from someone allowed, waiting until its chat has a session open to go to.
#[derive(Serialize, Deserialize, Clone)]
struct Held {
    chat: i64,
    #[serde(default)]
    topic: Option<i64>,
    text: String,
    /// When it came; 0 for one kept before the time was (journal#1245).
    #[serde(default)]
    at_ms: u64,
}

/// A held message older than this is not delivered: it is dropped, and the chat is told.
const HELD_LIVE_MS: u64 = 24 * 3600 * 1000;

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// A time as the user reads it, in this machine's zone.
fn local(at_ms: u64) -> String {
    chrono::DateTime::from_timestamp_millis(at_ms as i64).map(|t| t.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M").to_string()).unwrap_or_else(|| "?".to_string())
}

/// What the channel knows while it runs.
pub(crate) struct Channel {
    config: Config,
    agent: ureq::Agent,
    /// Dedicated HTTP client for file downloads & uploads: longer global timeout (10 min) so
    /// 10-20 MB Telegram videos or multi-hundred-MB local/Hub proxy transfers never hit the 35 s
    /// `getUpdates` poll timeout.
    transfer_agent: ureq::Agent,
    kept: Kept,
    reply_to: Option<Key>,
    delivered: u64,
    ignored: u64,
    /// What polling last met; gone with the next poll that works.
    last_error: Option<String>,
    /// What the channel's own last word met; gone with the next that goes through.
    say_error: Option<String>,
    /// Plans waiting for approval, by session: their message, to edit when answered (CON-163).
    /// Not kept on disk: a restarted daemon has no pending plan, as it has no run.
    plans: std::collections::HashMap<String, PlanMessage>,
    /// What a chat's last /open or /new listed, for its buttons' short numbers (CON-167): a
    /// session id or a root may not fit Telegram's 64 bytes of a button.
    picks: std::collections::HashMap<Key, (std::time::Instant, Vec<Pick>)>,
    /// A /reload waiting to be said done: the chat, when, the windows asked (journal#1243).
    reloading: Option<(Key, std::time::Instant, Vec<String>)>,
    /// Windows asked to leave from Telegram (CON-192): the chat, when, the window, its label.
    exiting: Vec<(Key, std::time::Instant, String, String)>,
    /// A chat where /miniapp came with no name: its next message is the name (journal#1889).
    naming_mini_app: Option<Key>,
    /// The local Bot API server it runs and polls (CON-207); stopped with the channel.
    server: Option<crate::bot_server::Running>,
    /// Master Hub WebSocket server (CON-239/CON-240), active only in `HubRole::Hub`.
    hub: Option<Arc<crate::telegram_hub::HubServer>>,
    /// Slave Peer mesh state (CON-240), active only in `HubRole::Peer`.
    peer_mesh: Option<Arc<crate::telegram_hub::PeerMesh>>,
    /// Whether the Slave Peer WebSocket is currently connected to Master Hub (CON-239).
    hub_connected: Arc<std::sync::atomic::AtomicBool>,
}

/// One thing a button of /open or /new stands for.
#[derive(Clone)]
enum Pick {
    /// A known conversation: its id, root and title.
    Conversation { session: String, root: String, title: String },
    /// A closed conversation on a remote Slave peer (CON-240).
    RemoteConversation { node: String, root: String, title: String },
    /// A project to start a new session in.
    Project(String),
    /// An open window to close (CON-192): its id, and its agents and project as said.
    Window { id: String, label: String },
}

/// How long a list's buttons stay good.
const PICKS_LIVE: Duration = Duration::from_secs(600);

/// A plan's message on Telegram: where it is and what it said.
#[derive(Clone)]
struct PlanMessage {
    chat: i64,
    message_id: i64,
    text: String,
}

pub enum Answer {
    Result(Value),
    Wait(u64),
    /// HTTP 409: another `getUpdates` poller overlapped on the same bot token.
    Conflict,
    Failed(String),
}

impl Channel {
    /// The allowed Telegram user a Mini App's launch data was signed for by this bot (CON-215).
    pub(crate) fn check_web_app(&self, init: &str, now_s: u64) -> Result<i64, String> {
        crate::webapp::check_init_data(init, self.config.token.expose(), &self.config.allowed_users, now_s)
    }

    pub(crate) fn new(config: Config) -> Channel {
        let timeout = Duration::from_secs(config.poll_timeout_s + 10);
        // Prefer IPv4 + bounded connect timeout so broken/blackholed IPv6 routes to
        // api.telegram.org never hang voice/file downloads for the entire global timeout.
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .ip_family(ureq::config::IpFamily::Ipv4Only)
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_global(Some(timeout))
            .build()
            .into();
        let transfer_agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .ip_family(ureq::config::IpFamily::Ipv4Only)
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_recv_response(Some(Duration::from_secs(60)))
            .timeout_global(Some(Duration::from_secs(600)))
            .build()
            .into();
        Channel {
            config,
            agent,
            transfer_agent,
            kept: Kept::default(),
            reply_to: None,
            delivered: 0,
            ignored: 0,
            last_error: None,
            say_error: None,
            plans: Default::default(),
            picks: Default::default(),
            reloading: None,
            exiting: Vec::new(),
            naming_mini_app: None,
            server: None,
            hub: None,
            peer_mesh: None,
            hub_connected: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        }
    }

    pub(crate) fn local_node(&self) -> Option<String> {
        self.config.shared.as_ref().map(|s| s.node.clone())
    }

    pub(crate) fn hub_handle(&self) -> Option<Arc<crate::telegram_hub::HubServer>> {
        self.hub.clone()
    }

    pub(crate) fn peer_mesh_handle(&self) -> Option<Arc<crate::telegram_hub::PeerMesh>> {
        self.peer_mesh.clone()
    }

    pub(crate) fn remote_agents(&self) -> Vec<Value> {
        if let Some(h) = &self.hub {
            h.remote_agents()
        } else if let Some(p) = &self.peer_mesh {
            p.remote_agents()
        } else {
            Vec::new()
        }
    }

    pub(crate) fn remote_known(&self) -> Vec<(String, crate::known::Known)> {
        self.hub.as_ref().map_or_else(Vec::new, |h| h.remote_known())
    }

    pub(crate) fn status(&self) -> Value {
        let role = match self.config.shared.as_ref().map(|s| &s.role) {
            None => "single",
            Some(HubRole::ShortPoll { .. }) => "short_poll",
            Some(HubRole::Hub { .. }) => "hub",
            Some(HubRole::Peer { .. }) => "peer",
        };
        let topology = self
            .hub
            .as_ref()
            .map(|h| h.topology())
            .or_else(|| self.peer_mesh.as_ref().map(|p| p.topology()));
        let master_url = match self.config.shared.as_ref().map(|s| &s.role) {
            Some(HubRole::Hub { .. }) => self.hub.as_ref().map(|h| h.advertise_url()),
            Some(HubRole::Peer { url }) => Some(url.clone()),
            _ => None,
        };
        json!({
            "on": true,
            "server": if self.server.is_some() { "local" } else { "cloud" },
            "role": role,
            "shared_bot": self.config.shared.is_some(),
            "node": self.config.shared.as_ref().map(|s| s.node.as_str()),
            "hub_port": self.hub.as_ref().map(|h| h.port()),
            "master_url": master_url,
            "peers": self.hub.as_ref().map(|h| h.peer_count()),
            "failover_peers": topology.as_ref().map(|t| &t.peers),
            "epoch": topology.as_ref().map(|t| t.epoch),
            "hub_connected": matches!(self.config.shared.as_ref().map(|s| &s.role), Some(HubRole::Peer { .. })).then(|| self.hub_connected.load(Ordering::SeqCst)),
            "delivered": self.delivered,
            "ignored": self.ignored,
            "can_reply": self.reply_target().is_some(),
            "bound": self.kept.bindings.len(),
            "held": self.kept.held.len(),
            "last_error": self.last_error.as_ref().or(self.say_error.as_ref())
        })
    }

    fn reply_target(&self) -> Option<Key> {
        self.reply_to.or(self.config.chat.map(|chat| (chat, None)))
    }

    fn bound_session(&self, key: Key) -> Option<String> {
        self.kept.bindings.iter().find(|b| (b.chat, b.topic) == key).map(|b| b.session.clone())
    }

    fn key_of(&self, session: &str) -> Option<Key> {
        self.kept.bindings.iter().find(|b| b.session == session).map(|b| (b.chat, b.topic))
    }

    /// One session holds one key, and one key one session: a new bind moves both.
    fn bind(&mut self, key: Key, session: &str) {
        self.kept.bindings.retain(|b| (b.chat, b.topic) != key && b.session != session);
        self.kept.bindings.push(Binding { chat: key.0, topic: key.1, session: session.to_string() });
    }

    /// Releases any session bound to `key`; returns true if a binding existed.
    fn unbind(&mut self, key: Key) -> bool {
        let before = self.kept.bindings.len();
        self.kept.bindings.retain(|b| (b.chat, b.topic) != key);
        self.kept.bindings.len() != before
    }

    fn hold(&mut self, key: Key, text: &str) -> bool {
        let of_key = self.kept.held.iter().filter(|h| (h.chat, h.topic) == key).count();
        let dropped = of_key >= MAX_HELD;
        if dropped && let Some(at) = self.kept.held.iter().position(|h| (h.chat, h.topic) == key) {
            self.kept.held.remove(at);
        }
        self.kept.held.push(Held { chat: key.0, topic: key.1, text: text.to_string(), at_ms: now_ms() });
        dropped
    }

    fn take_held(&mut self, key: Key) -> Vec<Held> {
        let (taken, kept): (Vec<Held>, Vec<Held>) = std::mem::take(&mut self.kept.held).into_iter().partition(|h| (h.chat, h.topic) == key);
        self.kept.held = kept;
        taken
    }

    fn request(&self) -> Requester {
        if let Some(server) = &self.server {
            return Requester {
                agent: self.agent.clone(),
                transfer_agent: self.transfer_agent.clone(),
                base_url: server.base_url.clone(),
                token: self.config.token.clone(),
                local: true,
                hub_proxy_bearer: None,
            };
        }
        if let Some(proxy_url) = self.peer_mesh.as_ref().and_then(|m| m.bot_api_proxy_url()) {
            return Requester {
                agent: self.agent.clone(),
                transfer_agent: self.transfer_agent.clone(),
                base_url: proxy_url,
                token: self.config.token.clone(),
                local: true,
                hub_proxy_bearer: Some(crate::telegram_hub::hub_auth_token(self.config.token.expose())),
            };
        }
        Requester {
            agent: self.agent.clone(),
            transfer_agent: self.transfer_agent.clone(),
            base_url: self.config.base_url.trim_end_matches('/').to_string(),
            token: self.config.token.clone(),
            local: false,
            hub_proxy_bearer: None,
        }
    }

    /// Stops the local Bot API server, if one runs (CON-207).
    pub(crate) fn stop_server(&mut self) {
        if let Some(hub) = self.hub.take() {
            hub.stop();
        }
        self.server = None;
    }

    /// The cloud server's address, whichever server is polled.
    fn cloud(&self) -> Requester {
        Requester {
            agent: self.agent.clone(),
            transfer_agent: self.transfer_agent.clone(),
            base_url: self.config.base_url.trim_end_matches('/').to_string(),
            token: self.config.token.clone(),
            local: false,
            hub_proxy_bearer: None,
        }
    }
}

#[derive(Clone)]
struct Requester {
    agent: ureq::Agent,
    transfer_agent: ureq::Agent,
    base_url: String,
    token: Secret,
    /// A local Bot API server in its local mode (CON-207): files are paths on this machine, or
    /// streamed via Master Hub's `/bot-api/...` proxy when `hub_proxy_bearer` is set.
    local: bool,
    /// Authenticated Master Hub Bot API proxy bearer token (CON-207 + CON-239).
    hub_proxy_bearer: Option<String>,
}

fn percent_encode_query(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 2);
    for b in input.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

impl Requester {
    /// INV-6: an error may quote the URL, and the URL holds the token.
    fn clean(&self, text: &str) -> String {
        text.replace(self.token.expose(), "<token>")
    }

    fn method_url(&self, method: &str) -> String {
        if self.hub_proxy_bearer.is_some() {
            format!("{}/{method}", self.base_url.trim_end_matches('/'))
        } else {
            format!("{}/bot{}/{method}", self.base_url, self.token.expose())
        }
    }

    fn call(&self, method: &str, body: &Value) -> Answer {
        let url = self.method_url(method);
        // Without this the real Bot API does not read the body at all.
        let mut req = self.agent.post(&url).header("content-type", "application/json");
        if let Some(bearer) = &self.hub_proxy_bearer {
            req = req.header("authorization", &format!("Bearer {bearer}"));
        }
        let response = req.send(body.to_string());
        self.answer(response)
    }

    /// One file with its fields, as multipart/form-data (CON-159). Built here: the bytes go as they
    /// are, the fields as text, under a boundary the file cannot hold by chance.
    fn upload(&self, method: &str, fields: &[(&str, String)], field: &str, path: &Path) -> Answer {
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(e) => return Answer::Failed(format!("reading {}: {e}", path.display())),
        };
        let name = path.file_name().map_or("file".to_string(), |n| n.to_string_lossy().replace(['"', '\r', '\n'], "_"));
        let (boundary, body) = multipart(fields, field, &name, &bytes);
        let url = self.method_url(method);
        let mut req = self.transfer_agent.post(&url).header("content-type", &format!("multipart/form-data; boundary={boundary}"));
        if let Some(bearer) = &self.hub_proxy_bearer {
            req = req.header("authorization", &format!("Bearer {bearer}"));
        }
        let response = req.send(&body[..]);
        self.answer(response)
    }

    fn answer(&self, response: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Answer {
        let mut response = match response {
            Ok(response) => response,
            Err(e) => return Answer::Failed(self.clean(&format!("reaching Telegram: {e}"))),
        };
        let parsed: Value = match response.body_mut().read_json() {
            Ok(parsed) => parsed,
            Err(e) => return Answer::Failed(self.clean(&format!("Telegram's answer: {e}"))),
        };
        if parsed["ok"] == true {
            return Answer::Result(parsed["result"].clone());
        }
        if let Some(wait) = parsed["parameters"]["retry_after"].as_u64() {
            return Answer::Wait(wait);
        }
        if parsed["error_code"] == 409 {
            return Answer::Conflict;
        }
        Answer::Failed(self.clean(&format!("Telegram refused: {}", parsed["description"].as_str().unwrap_or("no reason given"))))
    }
}

const CONFLICT_MESSAGE: &str = "another program is polling this bot's token: stop it, since two cannot share one";

impl Requester {
    /// Where a message's file is, by its id: a path on this machine from a local server, else a
    /// path on the cloud server's file address.
    fn file_path(&self, id: &str) -> Result<String, String> {
        match self.call("getFile", &json!({"file_id": id})) {
            Answer::Result(file) => file["file_path"].as_str().map(str::to_string).ok_or("Telegram gave no file path".to_string()),
            Answer::Wait(seconds) => Err(format!("Telegram asks to wait {seconds} s")),
            Answer::Conflict => Err(CONFLICT_MESSAGE.to_string()),
            Answer::Failed(message) => Err(message),
        }
    }

    /// A file a message has, by its id, in memory: for a voice note. The address holds the token:
    /// errors are cleaned. Retries transient network/connect timeouts up to 3 times.
    fn fetch_file(&self, id: &str) -> Result<Vec<u8>, String> {
        let mut last_err = String::new();
        for attempt in 0..3u32 {
            match self.fetch_file_once(id) {
                Ok(bytes) => return Ok(bytes),
                Err(err) => {
                    let transient = err.contains("reaching Telegram:")
                        || err.contains("fetching the file:")
                        || err.contains("timeout");
                    last_err = err;
                    if !transient || attempt == 2 {
                        return Err(last_err);
                    }
                    std::thread::sleep(Duration::from_millis(300 * u64::from(attempt + 1)));
                }
            }
        }
        Err(last_err)
    }

    fn fetch_file_once(&self, id: &str) -> Result<Vec<u8>, String> {
        let path = self.file_path(id)?;
        if let Some(bearer) = &self.hub_proxy_bearer {
            let url = format!("{}/file?path={}", self.base_url.trim_end_matches('/'), percent_encode_query(&path));
            let mut response = self
                .transfer_agent
                .get(&url)
                .header("authorization", &format!("Bearer {bearer}"))
                .call()
                .map_err(|e| self.clean(&format!("fetching the file: {e}")))?;
            if !response.status().is_success() {
                return Err(format!("fetching the file: Telegram hub answered {}", response.status().as_u16()));
            }
            return response
                .body_mut()
                .with_config()
                .limit(crate::bot_server::MAX_LOCAL_DOCUMENT)
                .read_to_vec()
                .map_err(|e| self.clean(&format!("fetching the file: {e}")));
        }
        if self.local {
            let bytes = std::fs::read(&path).map_err(|e| format!("reading the file the server got: {e}"))?;
            let _ = std::fs::remove_file(&path);
            return Ok(bytes);
        }
        let url = format!("{}/file/bot{}/{path}", self.base_url, self.token.expose());
        let mut response = self.transfer_agent.get(&url).call().map_err(|e| self.clean(&format!("fetching the file: {e}")))?;
        if !response.status().is_success() {
            return Err(format!("fetching the file: Telegram answered {}", response.status().as_u16()));
        }
        response.body_mut().with_config().limit(MAX_FILE).read_to_vec().map_err(|e| self.clean(&format!("fetching the file: {e}")))
    }

    /// A file a message has, by its id, put at `to` without being held in memory (CON-207): moved
    /// from a local server's folder, streamed from Master Hub's `/bot-api/file` proxy, or streamed
    /// from the cloud server. Retries transient timeouts/network errors up to 3 times. Answers its size.
    fn fetch_to(&self, id: &str, to: &Path) -> Result<u64, String> {
        let mut last_err = String::new();
        for attempt in 0..3u32 {
            match self.fetch_to_once(id, to) {
                Ok(size) => return Ok(size),
                Err(err) => {
                    let transient = err.contains("reaching Telegram:")
                        || err.contains("fetching the file:")
                        || err.contains("timeout");
                    last_err = err;
                    if !transient || attempt == 2 {
                        return Err(last_err);
                    }
                    std::thread::sleep(Duration::from_millis(500 * u64::from(attempt + 1)));
                }
            }
        }
        Err(last_err)
    }

    fn fetch_to_once(&self, id: &str, to: &Path) -> Result<u64, String> {
        let path = self.file_path(id)?;
        if let Some(bearer) = &self.hub_proxy_bearer {
            let url = format!("{}/file?path={}", self.base_url.trim_end_matches('/'), percent_encode_query(&path));
            let mut response = self
                .transfer_agent
                .get(&url)
                .header("authorization", &format!("Bearer {bearer}"))
                .call()
                .map_err(|e| self.clean(&format!("fetching the file: {e}")))?;
            if !response.status().is_success() {
                return Err(format!("fetching the file: Telegram hub answered {}", response.status().as_u16()));
            }
            let mut file = std::fs::File::create(to).map_err(|e| format!("creating {}: {e}", to.display()))?;
            let mut reader = response.body_mut().with_config().limit(crate::bot_server::MAX_LOCAL_DOCUMENT).reader();
            return std::io::copy(&mut reader, &mut file).map_err(|e| {
                let _ = std::fs::remove_file(to);
                self.clean(&format!("fetching the file: {e}"))
            });
        }
        if self.local {
            if std::fs::rename(&path, to).is_err() {
                // Another file system: copied, then the server's copy goes.
                std::fs::copy(&path, to).map_err(|e| format!("taking the file the server got: {e}"))?;
                let _ = std::fs::remove_file(&path);
            }
            return std::fs::metadata(to).map(|m| m.len()).map_err(|e| e.to_string());
        }
        let url = format!("{}/file/bot{}/{path}", self.base_url, self.token.expose());
        let mut response = self.transfer_agent.get(&url).call().map_err(|e| self.clean(&format!("fetching the file: {e}")))?;
        if !response.status().is_success() {
            return Err(format!("fetching the file: Telegram answered {}", response.status().as_u16()));
        }
        let mut file = std::fs::File::create(to).map_err(|e| format!("creating {}: {e}", to.display()))?;
        let mut reader = response.body_mut().with_config().limit(MAX_FILE).reader();
        std::io::copy(&mut reader, &mut file).map_err(|e| {
            let _ = std::fs::remove_file(to);
            self.clean(&format!("fetching the file: {e}"))
        })
    }
}

/// A multipart/form-data body: the text fields, then one file. Answers the boundary and the body.
pub fn multipart(fields: &[(&str, String)], field: &str, name: &str, bytes: &[u8]) -> (String, Vec<u8>) {
    let mut boundary = format!("harness-{:016x}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64));
    while bytes.windows(boundary.len()).any(|w| w == boundary.as_bytes()) {
        boundary.push('x');
    }
    let mut body = Vec::with_capacity(bytes.len() + 512);
    for (key, value) in fields {
        body.extend(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{key}\"\r\n\r\n{value}\r\n").as_bytes());
    }
    body.extend(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{field}\"; filename=\"{name}\"\r\nContent-Type: application/octet-stream\r\n\r\n").as_bytes());
    body.extend_from_slice(bytes);
    body.extend(format!("\r\n--{boundary}--\r\n").as_bytes());
    (boundary, body)
}

/// Whether a file goes as a photo: a picture Telegram shows as one, within its size (CON-159).
pub fn as_photo(path: &Path, size: u64) -> bool {
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp") && size <= MAX_PHOTO
}

/// The files an agent asked to send, checked before anything goes: none missing, no folder, none
/// too big, not too many (CON-159).
pub fn check_files(files: &[PathBuf]) -> Result<Vec<(PathBuf, u64)>, String> {
    if files.len() > MAX_FILES {
        return Err(format!("at most {MAX_FILES} files at once, not {}", files.len()));
    }
    files
        .iter()
        .map(|path| {
            let meta = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
            if !meta.is_file() {
                return Err(format!("{} is not a file", path.display()));
            }
            // The cloud server's 50 MB is checked by the daemon, which knows which server it uses.
            if meta.len() > crate::bot_server::MAX_LOCAL_DOCUMENT {
                return Err(format!("{} is {} MB: Telegram takes at most {} MB", path.display(), meta.len() / (1024 * 1024), crate::bot_server::MAX_LOCAL_DOCUMENT / (1024 * 1024)));
            }
            Ok((path.clone(), meta.len()))
        })
        .collect()
}

/// A size as a person reads it: KB up to a megabyte, then MB.
fn human_size(bytes: u64) -> String {
    if bytes < 1024 * 1024 { format!("{} KB", bytes.div_ceil(1024)) } else { format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0)) }
}

/// Where the files the user sends are kept (CON-160).
fn received_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("telegram").join("files")
}

/// Files the user sent longer ago than KEEP_RECEIVED go.
fn sweep_received(data_dir: &Path) {
    let Ok(entries) = std::fs::read_dir(received_dir(data_dir)) else { return };
    for entry in entries.flatten() {
        let old = entry.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age > KEEP_RECEIVED);
        if old {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// A file the user sent, fetched and kept: the line the agent reads for it.
fn receive(daemon: &Daemon, requester: &Requester, id: i64, file_id: &str, name: &str, kind: &str) -> String {
    let fetched = (|| {
        let dir = received_dir(&daemon.data_dir);
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let safe: String = name.chars().map(|c| if c.is_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '_' }).collect();
        let path = dir.join(format!("{id}-{safe}"));
        let size = requester.fetch_to(file_id, &path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
        }
        Ok::<_, String>((path, size))
    })();
    match fetched {
        Ok((path, size)) => format!("attached: {} ({kind}, {})", path.display(), human_size(size)),
        Err(reason) => format!("attached: {name} could not be fetched: {reason}"),
    }
}

fn kept_path(data_dir: &Path) -> PathBuf {
    data_dir.join("daemon").join("telegram.json")
}

fn load_kept(data_dir: &Path) -> Kept {
    let text = std::fs::read_to_string(kept_path(data_dir)).unwrap_or_default();
    serde_json::from_str(&text).unwrap_or_default()
}

/// Whole or not at all, readable by this user only: it holds what people wrote.
fn save_kept(daemon: &Daemon) {
    let text = daemon.telegram.lock().expect("telegram").as_ref().and_then(|c| serde_json::to_string(&c.kept).ok());
    let Some(text) = text else { return };
    let path = kept_path(&daemon.data_dir);
    let partial = path.with_extension("partial");
    let written = std::fs::write(&partial, text);
    #[cfg(unix)]
    let written = {
        use std::os::unix::fs::PermissionsExt;
        written.and_then(|()| std::fs::set_permissions(&partial, std::fs::Permissions::from_mode(0o600)))
    };
    if written.is_ok() {
        let _ = std::fs::rename(&partial, &path);
    }
}

pub(crate) fn run(daemon: Arc<Daemon>, generation: u64) {
    let current = || daemon.telegram_generation.load(Ordering::SeqCst) == generation;
    let Some((cloud, local_server)) = daemon.telegram.lock().expect("telegram").as_ref().map(|c| (c.cloud(), c.config.local_server.clone())) else { return };
    sweep_received(&daemon.data_dir);
    let mut kept = load_kept(&daemon.data_dir);
    // A local Bot API server, when one is set up (CON-207): started here, polled from now on.
    if let Some(server) = local_server {
        match crate::bot_server::start(&server, &cloud.token, Duration::from_secs(30)) {
            Ok(running) => {
                // Telegram asks it: 'You must log out the bot before running it locally'. Once.
                if kept.server.as_deref() != Some("local") {
                    match cloud.call("logOut", &json!({})) {
                        Answer::Result(_) => kept.server = Some("local".to_string()),
                        // Already logged out (an earlier start that did not save it): go on.
                        Answer::Failed(why) if why.to_lowercase().contains("logged out") => kept.server = Some("local".to_string()),
                        Answer::Conflict => daemon.with_channel(|c| c.last_error = Some(CONFLICT_MESSAGE.to_string())),
                        Answer::Failed(why) => daemon.with_channel(|c| c.last_error = Some(format!("logging the bot out of the cloud Bot API server: {why}"))),
                        Answer::Wait(seconds) => daemon.with_channel(|c| c.last_error = Some(format!("the cloud Bot API server asks to wait {seconds} s before the log-out"))),
                    }
                }
                if !current() {
                    return; // Replaced meanwhile: the server stops with `running`.
                }
                daemon.with_channel(|c| c.server = Some(running));
            }
            Err(why) => daemon.with_channel(|c| c.last_error = Some(format!("the local Bot API server: {why}; polling the cloud server"))),
        }
    } else if kept.server.as_deref() == Some("local") {
        // Back on the cloud server: it takes the bot again 10 minutes after the log-out.
        kept.server = None;
    }
    let Some(requester) = daemon.telegram.lock().expect("telegram").as_ref().map(Channel::request) else { return };
    // Update numbers are a bot's own: another bot starts from its beginning. The id is public.
    let bot = requester.token.expose().split(':').next().unwrap_or_default().to_string();
    if kept.bot.as_deref().is_some_and(|known| known != bot) {
        kept.offset = 0;
    }
    kept.bot = Some(bot);
    let mut offset = kept.offset;
    let (timeout, allowed, shared, hub_connected) = {
        let mut channel = daemon.telegram.lock().expect("telegram");
        let channel = channel.as_mut().expect("just seen");
        channel.kept = kept;
        (channel.config.poll_timeout_s, channel.config.allowed_users.clone(), channel.config.shared.clone(), channel.hub_connected.clone())
    };
    let is_peer = matches!(shared.as_ref().map(|s| &s.role), Some(HubRole::Peer { .. }));
    if !is_peer {
        let _ = requester.call(
            "setMyCommands",
            &json!({"commands": [
                {"command": "agents", "description": "The open sessions"},
                {"command": "switch", "description": "Send this chat to another session"},
                {"command": "unbind", "description": "Unbind this chat from its session"},
                {"command": "whoami", "description": "The session this chat goes to"},
                {"command": "nick", "description": "Name the session of this chat"},
                {"command": "id", "description": "Your Telegram user id"},
                {"command": "open", "description": "Known conversations: switch, or open a closed one"},
                {"command": "new", "description": "A new session in a project, in a new window"},
                {"command": "reload", "description": "Reload every open window"},
                {"command": "exit", "description": "Close a multitool window, as /exit in it does"},
                {"command": "restart", "description": "Restart the daemon"},
                {"command": "service", "description": "The harness's controls, as buttons"},
            ]}),
        );
    }
    let started = std::time::Instant::now();

    // Shared callbacks for CON-240 cross-machine agent mesh (list local agents + deliver remote agent_send).
    let list_agents: crate::telegram_hub::ListAgentsFn = {
        let daemon = daemon.clone();
        Arc::new(move || daemon.conversations().map_or_else(Vec::new, |h| h.list_agents()))
    };
    let list_known: crate::telegram_hub::ListKnownFn = {
        let daemon = daemon.clone();
        Arc::new(move || {
            daemon.note_known();
            crate::known::load(&daemon.data_dir.join("daemon")).into_iter().take(20).collect()
        })
    };
    let deliver_agent: crate::telegram_hub::DeliverFn = {
        let daemon = daemon.clone();
        Arc::new(move |to, from, text| {
            let host = daemon.conversations().ok_or_else(|| "no conversations are hosted here".to_string())?;
            host.deliver_agent_message(to, from, text)
        })
    };

    // CON-239/CON-240/CON-241 Master-Slave Failover Mesh state machine (dynamic Master <-> Peer).
    if let Some(SharedBot {
        node,
        role: initial_role @ (HubRole::Peer { .. } | HubRole::Hub { .. }),
        failover_listen,
        advertise_url,
        force_master,
    }) = shared.clone()
    {
        let mesh_dir = daemon.data_dir.join("daemon");
        let saved_topo = crate::telegram_hub::load_topology(&mesh_dir);
        let listen = match &initial_role {
            HubRole::Hub { listen } => listen.clone(),
            _ => failover_listen.unwrap_or_else(|| crate::telegram_hub::DEFAULT_LISTEN.to_string()),
        };
        let my_advertise = advertise_url
            .filter(|u| !u.trim().is_empty())
            .unwrap_or_else(|| crate::telegram_hub::detect_local_advertise_url(&listen));
        let started_at_ms = now_ms();
        let my_peer = crate::telegram_hub::MeshPeer {
            node: node.clone(),
            url: my_advertise.clone(),
            started_at_ms,
        };

        // Gather candidate peer URLs from config + saved mesh_peers.json (excluding self).
        let mut known_urls: Vec<String> = Vec::new();
        let mut push_url = |u: &str| {
            let trimmed = u.trim();
            if !trimmed.is_empty() && trimmed != my_advertise && !known_urls.iter().any(|x| x == trimmed) {
                known_urls.push(trimmed.to_string());
            }
        };
        if let HubRole::Peer { url } = &initial_role {
            push_url(url);
        }
        if let Some(m) = &saved_topo.master
            && !m.node.eq_ignore_ascii_case(&node)
        {
            push_url(&m.url);
        }
        for p in &saved_topo.peers {
            if !p.node.eq_ignore_ascii_case(&node) {
                push_url(&p.url);
            }
        }

        enum ActiveRole {
            Master { epoch: u64 },
            Peer { target_url: String },
        }

        let is_configured_peer = matches!(initial_role, HubRole::Peer { .. });
        let probe_timeout = Duration::from_secs(2);
        let mut active = if force_master {
            for u in &known_urls {
                if crate::telegram_hub::send_step_down(u, &requester.token, &my_peer, probe_timeout) {
                    std::thread::sleep(Duration::from_millis(300));
                }
            }
            ActiveRole::Master { epoch: saved_topo.epoch.saturating_add(1) }
        } else {
            // Sticky Master (CON-241): probe configured hub_url & known peers first. Configured
            // Peers try twice with a brief pause so a single LAN hiccup does not cause split-brain.
            let attempts = if is_configured_peer && !known_urls.is_empty() { COLD_START_PROBE_RETRIES } else { 1 };
            let mut live = None;
            for attempt in 0..attempts {
                if let Some(url) = known_urls.iter().find(|u| crate::telegram_hub::probe_hub(u, &requester.token, probe_timeout)) {
                    live = Some(url.clone());
                    break;
                }
                if attempt + 1 < attempts && current() && !daemon.channels_stopped.load(Ordering::Relaxed) {
                    std::thread::sleep(COLD_START_PROBE_PAUSE);
                }
            }
            match live {
                Some(live_url) => ActiveRole::Peer { target_url: live_url },
                None => ActiveRole::Master { epoch: saved_topo.epoch.saturating_add(1) },
            }
        };

        while current() && !daemon.channels_stopped.load(Ordering::Relaxed) {
            match active {
                ActiveRole::Peer { target_url } => {
                    let mesh = Arc::new(crate::telegram_hub::PeerMesh::new(node.clone()));
                    mesh.set_topology(crate::telegram_hub::load_topology(&mesh_dir));
                    daemon.with_channel(|c| {
                        c.hub = None;
                        c.peer_mesh = Some(mesh.clone());
                        if let Some(s) = &mut c.config.shared {
                            s.role = HubRole::Peer { url: target_url.clone() };
                        }
                    });
                    let failover_cfg = crate::telegram_hub::FailoverConfig::production(
                        my_advertise.clone(),
                        started_at_ms,
                        Some(mesh_dir.clone()),
                    );
                    let daemon_idle = daemon.clone();
                    let req_idle = requester.clone();
                    let daemon_upd = daemon.clone();
                    let req_upd = requester.clone();
                    let allowed_upd = allowed.clone();
                    let daemon_err = daemon.clone();
                    let outcome = crate::telegram_hub::run_peer_loop_with_failover(
                        &target_url,
                        &requester.token,
                        &hub_connected,
                        &mesh,
                        &failover_cfg,
                        list_agents.clone(),
                        list_known.clone(),
                        deliver_agent.clone(),
                        || current() && !daemon.channels_stopped.load(Ordering::Relaxed),
                        move || {
                            let req = daemon_idle.telegram.lock().expect("telegram").as_ref().map(Channel::request).unwrap_or_else(|| req_idle.clone());
                            say_done(&daemon_idle, &req, started);
                            release_held(&daemon_idle, &req);
                        },
                        move |update| {
                            if let Some(id) = update["update_id"].as_i64() {
                                let req = daemon_upd.telegram.lock().expect("telegram").as_ref().map(Channel::request).unwrap_or_else(|| req_upd.clone());
                                let _ = take(&daemon_upd, &req, &update, id, &allowed_upd);
                            }
                        },
                        move |err| {
                            daemon_err.with_channel(|c| c.last_error = err);
                        },
                    );
                    match outcome {
                        crate::telegram_hub::PeerOutcome::Stopped => return,
                        crate::telegram_hub::PeerOutcome::SwitchMaster { url, .. } => {
                            active = ActiveRole::Peer { target_url: url };
                        }
                        crate::telegram_hub::PeerOutcome::PromoteToMaster { epoch } => {
                            active = ActiveRole::Master { epoch };
                        }
                    }
                }
                ActiveRole::Master { epoch } => {
                    daemon.with_channel(|c| {
                        c.peer_mesh = None;
                        c.hub_connected.store(false, Ordering::SeqCst);
                        if let Some(s) = &mut c.config.shared {
                            s.role = HubRole::Hub { listen: listen.clone() };
                        }
                    });
                    let hub = match crate::telegram_hub::HubServer::start_with_topology(
                        &listen,
                        &requester.token,
                        node.clone(),
                        my_advertise.clone(),
                        started_at_ms,
                        epoch,
                        Some(mesh_dir.clone()),
                        list_agents.clone(),
                        deliver_agent.clone(),
                    ) {
                        Ok(server) => {
                            let upstream = daemon.telegram.lock().expect("telegram").as_ref().and_then(|c| {
                                let running = c.server.as_ref()?;
                                let local_cfg = c.config.local_server.as_ref()?;
                                Some(crate::telegram_hub::BotApiUpstream {
                                    base_url: running.base_url.clone(),
                                    work_dir: local_cfg.dir.join("work"),
                                    bot_token: c.config.token.clone(),
                                })
                            });
                            server.set_bot_api_upstream(upstream);
                            let server = Arc::new(server);
                            daemon.with_channel(|c| {
                                c.hub = Some(server.clone());
                                c.last_error = None;
                            });
                            Some(server)
                        }
                        Err(why) => {
                            daemon.with_channel(|c| c.last_error = Some(why));
                            None
                        }
                    };
                    let mut stepped_down: Option<String> = None;
                    let mut last_split_brain_probe = std::time::Instant::now();
                    while current() && !daemon.channels_stopped.load(Ordering::Relaxed) {
                        if let Some(target) = hub.as_ref().and_then(|h| h.step_down_target()) {
                            stepped_down = Some(target.url);
                            break;
                        }
                        say_done(&daemon, &requester, started);
                        release_held(&daemon, &requester);
                        let has_peers = hub.as_ref().is_some_and(|h| h.peer_count() > 0);
                        // CON-241 amended: if a configured Peer temporarily promoted to Master and
                        // has no attached slaves, periodically check whether its configured hub_url
                        // is back online so split-brain heals automatically even while idle.
                        if is_configured_peer && !force_master && !has_peers && last_split_brain_probe.elapsed() >= SPLIT_BRAIN_PROBE_INTERVAL {
                            last_split_brain_probe = std::time::Instant::now();
                            if let Some(target_url) = resolve_split_brain_target(is_configured_peer, force_master, &known_urls, |u| crate::telegram_hub::probe_hub(u, &requester.token, probe_timeout)) {
                                stepped_down = Some(target_url);
                                break;
                            }
                        }
                        if !has_peers && daemon.listening_window().is_none() && daemon.conversations().is_none_or(|host| host.open_sessions().is_empty()) {
                            std::thread::sleep(Duration::from_millis(200));
                            continue;
                        }
                        let answer = requester.call("getUpdates", &json!({"offset": offset, "timeout": timeout, "allowed_updates": ["message", "callback_query"]}));
                        if !current() || daemon.channels_stopped.load(Ordering::Relaxed) {
                            break;
                        }
                        if let Some(target) = hub.as_ref().and_then(|h| h.step_down_target()) {
                            stepped_down = Some(target.url);
                            break;
                        }
                        let updates = match answer {
                            Answer::Result(updates) => updates,
                            Answer::Wait(seconds) => {
                                std::thread::sleep(Duration::from_secs(seconds));
                                continue;
                            }
                            Answer::Conflict => {
                                daemon.with_channel(|c| c.last_error = Some(CONFLICT_MESSAGE.to_string()));
                                // CON-241 amended: heal split-brain immediately on HTTP 409 Conflict.
                                if let Some(target_url) = resolve_split_brain_target(is_configured_peer, force_master, &known_urls, |u| crate::telegram_hub::probe_hub(u, &requester.token, probe_timeout)) {
                                    stepped_down = Some(target_url);
                                    break;
                                }
                                if !is_configured_peer && !has_peers {
                                    for u in &known_urls {
                                        let _ = crate::telegram_hub::send_step_down(u, &requester.token, &my_peer, probe_timeout);
                                    }
                                }
                                std::thread::sleep(ERROR_WAIT);
                                continue;
                            }
                            Answer::Failed(message) => {
                                daemon.with_channel(|c| c.last_error = Some(message));
                                std::thread::sleep(ERROR_WAIT);
                                continue;
                            }
                        };
                        daemon.with_channel(|c| c.last_error = None);
                        let list = updates.as_array().cloned().unwrap_or_default();
                        if list.is_empty() && timeout == 0 {
                            std::thread::sleep(Duration::from_millis(50));
                        }
                        for update in list {
                            let Some(id) = update["update_id"].as_i64() else { continue };
                            if let Some(h) = &hub {
                                h.broadcast(&update);
                            }
                            let _ = take(&daemon, &requester, &update, id, &allowed);
                            offset = id + 1;
                            daemon.with_channel(|c| c.kept.offset = offset);
                            save_kept(&daemon);
                        }
                    }
                    if let Some(h) = &hub {
                        h.stop();
                    }
                    daemon.with_channel(|c| c.hub = None);
                    if let Some(new_url) = stepped_down {
                        active = ActiveRole::Peer { target_url: new_url };
                    } else {
                        return;
                    }
                }
            }
        }
        return;
    }

    let is_short_poll = matches!(shared.as_ref().map(|s| &s.role), Some(HubRole::ShortPoll { .. }));
    let mut consecutive_conflicts: u32 = 0;
    while current() && !daemon.channels_stopped.load(Ordering::Relaxed) {
        say_done(&daemon, &requester, started);
        release_held(&daemon, &requester);
        // With nothing to deliver to, nothing is taken, so nothing is confirmed and lost.
        if daemon.listening_window().is_none() && daemon.conversations().is_none_or(|host| host.open_sessions().is_empty()) {
            std::thread::sleep(Duration::from_millis(200));
            continue;
        }
        let poll_timeout = if is_short_poll { 0 } else { timeout };
        let answer = requester.call("getUpdates", &json!({"offset": offset, "timeout": poll_timeout, "allowed_updates": ["message", "callback_query"]}));
        // Replaced while it waited: what came is the new one's to take.
        if !current() {
            return;
        }
        let updates = match answer {
            Answer::Result(updates) => {
                consecutive_conflicts = 0;
                updates
            }
            Answer::Wait(seconds) => {
                std::thread::sleep(Duration::from_secs(seconds));
                continue;
            }
            Answer::Conflict => {
                if is_short_poll {
                    consecutive_conflicts = consecutive_conflicts.saturating_add(1);
                    if consecutive_conflicts > 5 {
                        daemon.with_channel(|c| c.last_error = Some(CONFLICT_MESSAGE.to_string()));
                    }
                    let wait = 250 + (now_ms() ^ (std::process::id() as u64)) % 350;
                    std::thread::sleep(Duration::from_millis(wait));
                } else {
                    daemon.with_channel(|c| c.last_error = Some(CONFLICT_MESSAGE.to_string()));
                    std::thread::sleep(ERROR_WAIT);
                }
                continue;
            }
            Answer::Failed(message) => {
                daemon.with_channel(|c| c.last_error = Some(message));
                std::thread::sleep(ERROR_WAIT);
                continue;
            }
        };
        daemon.with_channel(|c| c.last_error = None);
        let list = updates.as_array().cloned().unwrap_or_default();
        if let Some(SharedBot { role: HubRole::ShortPoll { poll_interval_ms, ack_delay_s }, .. }) = &shared {
            let batch_len = list.len();
            let now = now_ms();
            let mut changed = false;
            for update in list {
                let Some(id) = update["update_id"].as_i64() else { continue };
                let already_seen = daemon.telegram.lock().expect("telegram").as_ref().is_some_and(|c| c.kept.seen_ids.iter().any(|&(seen_id, _)| seen_id == id));
                if already_seen {
                    continue;
                }
                daemon.with_channel(|c| c.kept.seen_ids.push((id, now)));
                changed = true;
                let _ = take(&daemon, &requester, &update, id, &allowed);
            }
            let delay_ms = ack_delay_s.saturating_mul(1000);
            let mut next_offset = offset;
            daemon.with_channel(|c| {
                next_offset = advance_delayed_ack(offset, &mut c.kept.seen_ids, now, delay_ms, batch_len);
                c.kept.offset = next_offset;
            });
            if next_offset != offset {
                offset = next_offset;
                changed = true;
            }
            if changed {
                save_kept(&daemon);
            }
            // Sleep in small slices so reload/shutdown stays responsive even at 10 s intervals.
            let target = std::time::Instant::now() + Duration::from_millis(jittered_ms(*poll_interval_ms));
            while current() && !daemon.channels_stopped.load(Ordering::Relaxed) && std::time::Instant::now() < target {
                let rem = target.saturating_duration_since(std::time::Instant::now());
                std::thread::sleep(rem.min(Duration::from_millis(100)));
            }
            continue;
        }
        if list.is_empty() && timeout == 0 {
            std::thread::sleep(Duration::from_millis(50));
        }
        for update in list {
            let Some(id) = update["update_id"].as_i64() else { continue };
            if !take(&daemon, &requester, &update, id, &allowed) {
                break; // Nothing to deliver to: this one stays unconfirmed.
            }
            offset = id + 1;
            daemon.with_channel(|c| c.kept.offset = offset);
            save_kept(&daemon);
        }
    }
}

fn shared_cfg(daemon: &Daemon) -> Option<SharedBot> {
    daemon.telegram.lock().expect("telegram").as_ref().and_then(|c| c.config.shared.clone())
}

fn node_prefix(shared: Option<&SharedBot>) -> String {
    match shared {
        Some(s) => format!("[{}] ", s.node),
        None => String::new(),
    }
}

/// One update. False if it has to wait for a window.
fn take(daemon: &Arc<Daemon>, requester: &Requester, update: &Value, id: i64, allowed: &[i64]) -> bool {
    if update["callback_query"].is_object() {
        button(daemon, requester, &update["callback_query"], allowed);
        return true;
    }
    let shared = shared_cfg(daemon);
    let message = &update["message"];
    // Anyone may ask who they are, to be put on the list: it tells them only their own id, keeps
    // nothing, and reaches no session (CON-87).
    if let (Some(text), Some(user), Some(chat)) = (message["text"].as_str(), message["from"]["id"].as_i64(), message["chat"]["id"].as_i64())
        && text.split_whitespace().next().and_then(|word| word.split('@').next()) == Some("/id")
    {
        // Anyone may learn their id, and nothing else: no Service button here (CON-169).
        send_word(daemon, requester, (chat, message["message_thread_id"].as_i64()), &format!("{}Your user id: {user}", node_prefix(shared.as_ref())), None);
        return true;
    }
    let from_allowed = message["from"]["id"].as_i64().is_some_and(|user| allowed.contains(&user));
    if !from_allowed {
        // A stranger's message is not kept anywhere, not even in the log, nor a voice note fetched.
        daemon.with_channel(|c| c.ignored += 1);
        daemon.trigger_log(&format!("telegram-{id}"), TELEGRAM_LABEL, "", "ignored", "");
        return true;
    }
    let Some(chat) = message["chat"]["id"].as_i64() else { return true };
    let key: Key = (chat, message["message_thread_id"].as_i64());
    let is_bound = daemon.telegram.lock().expect("telegram").as_ref().is_some_and(|c| c.bound_session(key).is_some());
    // In single-daemon mode every allowed message sets reply_to; in shared_bot mode only chats
    // bound to this daemon do, so another daemon's topic never hijacks reply_to (CON-238).
    if shared.is_none() || is_bound {
        daemon.with_channel(|c| c.reply_to = Some(key));
    }
    // A picture, video, audio or file, with its caption: fetched and kept, the agent told where (CON-160).
    let photo = message["photo"].as_array().and_then(|sizes| sizes.last()).and_then(|p| p["file_id"].as_str());
    let media_specs: [(&str, &str, &str); 5] = [
        ("video", "video.mp4", "video/mp4"),
        ("video_note", "video_note.mp4", "video/mp4"),
        ("animation", "animation.mp4", "video/mp4"),
        ("audio", "audio.mp3", "audio/mpeg"),
        ("document", "file", "document"),
    ];
    let mut media_files: Vec<(&str, &str, &str, Option<u64>)> = Vec::new();
    for (field, default_name, default_kind) in media_specs {
        let item = &message[field];
        if let Some(file_id) = item["file_id"].as_str() {
            // Telegram mirrors `animation` into `document` on the same message; avoid fetching twice.
            if media_files.iter().any(|(seen_id, _, _, _)| *seen_id == file_id) {
                continue;
            }
            let name = item["file_name"].as_str().unwrap_or(default_name);
            let kind = item["mime_type"].as_str().unwrap_or(default_kind);
            let size = item["file_size"].as_u64();
            media_files.push((file_id, name, kind, size));
        }
    }
    if photo.is_some() || !media_files.is_empty() {
        if shared.is_some() && !is_bound {
            daemon.with_channel(|c| c.ignored += 1);
            return true;
        }
        let mut lines = vec![message["caption"].as_str().unwrap_or_default().to_string()];
        if let Some(file) = photo {
            lines.push(receive(daemon, requester, id, file, "photo.jpg", "photo"));
        }
        for (file, name, kind, file_size) in media_files {
            // Telegram's cloud server gives a bot 20 MB at most; a local one has no limit (CON-207).
            if !requester.local && file_size.is_some_and(|size| size > MAX_FILE) {
                say(daemon, requester, key, &format!("{name} is over {} MB: Telegram's cloud Bot API gives a bot no bigger file. A local Bot API server lifts the limit: `multitool telegram server setup` (docs/telegram.md, 'Big files').", MAX_FILE / (1024 * 1024)), None);
                lines.push(format!("attached: {name} could not be fetched: over Telegram's cloud limit of {} MB", MAX_FILE / (1024 * 1024)));
            } else {
                lines.push(receive(daemon, requester, id, file, name, kind));
            }
        }
        let text = lines.join("\n").trim().to_string();
        return route(daemon, requester, key, &format!("telegram-{id}"), TELEGRAM_LABEL, &text);
    }
    let Some(text) = message["text"].as_str() else {
        if shared.is_some() && !is_bound {
            daemon.with_channel(|c| c.ignored += 1);
            return true;
        }
        match message["voice"]["file_id"].as_str() {
            Some(file) => voice(daemon, requester, key, id, file),
            None => say(daemon, requester, key, "Only text, voice, pictures, videos and files reach an agent here.", None),
        }
        return true;
    };
    // The name /miniapp asked for: one word, taken as `/miniapp <word>` (journal#1889).
    let naming = daemon.telegram.lock().expect("telegram").as_mut().is_some_and(|c| c.naming_mini_app.take() == Some(key));
    if naming && !text.trim().is_empty() && !text.trim().contains(char::is_whitespace) && !text.trim().starts_with('/') {
        return command(daemon, requester, key, &format!("/miniapp {}", text.trim()));
    }
    if command(daemon, requester, key, text) {
        return true;
    }
    if shared.is_some() && !is_bound {
        daemon.with_channel(|c| c.ignored += 1);
        return true;
    }
    route(daemon, requester, key, &format!("telegram-{id}"), TELEGRAM_LABEL, text)
}

/// A voice note, off this thread: other chats wait for nobody's transcribing.
fn voice(daemon: &Arc<Daemon>, requester: &Requester, key: Key, id: i64, file: &str) {
    let transcriber = daemon.telegram.lock().expect("telegram").as_ref().and_then(|c| c.config.transcriber.clone());
    let Some(transcriber) = transcriber else {
        no_speech_backend(daemon, requester, key, id);
        return;
    };
    let daemon = daemon.clone();
    let (requester, file) = (requester.clone(), file.to_string());
    std::thread::spawn(move || {
        let uuid = format!("telegram-{id}");
        let words = requester.fetch_file(&file).and_then(|note| transcriber(&note));
        match words {
            Ok(words) if words.trim().is_empty() => say(&daemon, &requester, key, "I heard no words in that voice note.", None),
            Ok(words) => {
                if !route(&daemon, &requester, key, &uuid, TELEGRAM_VOICE_LABEL, &words) {
                    hold(&daemon, &requester, key, &words, &[], false);
                }
            }
            // Set up when the channel started, and gone since.
            Err(why) if why == MISSING_SPEECH_BACKEND => no_speech_backend(&daemon, &requester, key, id),
            Err(why) => {
                say(&daemon, &requester, key, &format!("I could not transcribe that voice note: {why}"), None);
                daemon.trigger_log(&uuid, TELEGRAM_VOICE_LABEL, "", "failed", &why);
            }
        }
    });
}

/// No engine to hear a note with. The user is told, in the chat and in the conversation it goes
/// to; the agent is not, since setting one up is the user's own choice (CON-89).
fn no_speech_backend(daemon: &Daemon, requester: &Requester, key: Key, id: i64) {
    say(daemon, requester, key, MISSING_SPEECH_BACKEND, None);
    if let Some(host) = daemon.conversations() {
        let open = host.open_sessions();
        let bound = daemon.telegram.lock().expect("telegram").as_ref().and_then(|c| c.bound_session(key));
        let only = (open.len() == 1).then(|| open[0].id.clone());
        if let Some(session) = bound.or(only) {
            host.notify(&session, TELEGRAM_VOICE_LABEL, MISSING_SPEECH_BACKEND);
        }
    }
    daemon.trigger_log(&format!("telegram-{id}"), TELEGRAM_VOICE_LABEL, "", "no_backend", "");
}

/// A message for whichever session this chat goes to. False if it has to wait for a window.
fn route(daemon: &Daemon, requester: &Requester, key: Key, uuid: &str, label: &str, text: &str) -> bool {
    let host = daemon.conversations();
    let open = host.as_ref().map_or_else(Vec::new, |h| h.open_sessions());
    let bound = daemon.telegram.lock().expect("telegram").as_ref().and_then(|c| c.bound_session(key));
    // Bound, or the only one there is to bind to.
    let only = (bound.is_none() && open.len() == 1).then(|| open[0].clone());
    if let Some(only) = &only {
        daemon.with_channel(|c| c.bind(key, &only.id));
        save_kept(daemon);
        say(daemon, requester, key, &format!("This chat now goes to {}.", only.title), None);
    }
    let target = only.map(|o| o.id).or(bound.clone());
    if let (Some(host), Some(session)) = (&host, &target)
        && host.deliver_to(session, label, text)
    {
        delivered(daemon, uuid, session);
        return true;
    }
    if !open.is_empty() || bound.is_some() {
        hold(daemon, requester, key, text, &open, bound.is_some());
        daemon.trigger_log(uuid, label, "", "held", "");
        return true;
    }
    // No session yet: the window that is there starts one with it.
    let Some(window) = daemon.listening_window() else { return false };
    daemon.deliver(&window, WindowEvent::Notification { uuid: uuid.to_string(), label: label.to_string(), text: text.to_string() });
    delivered(daemon, uuid, &window);
    true
}

fn delivered(daemon: &Daemon, uuid: &str, to: &str) {
    daemon.trigger_log(uuid, TELEGRAM_LABEL, to, "handled", "");
    daemon.with_channel(|c| c.delivered += 1);
}

fn hold(daemon: &Daemon, requester: &Requester, key: Key, text: &str, open: &[OpenSession], was_bound: bool) {
    let shared = shared_cfg(daemon);
    let mut dropped = false;
    daemon.with_channel(|c| dropped = c.hold(key, text));
    save_kept(daemon);
    let why = if was_bound { "The session of this chat is not open." } else { "This chat goes to no session yet." };
    let keep = if dropped { format!(" At most {MAX_HELD} messages wait: the oldest was dropped.") } else { String::new() };
    let what = if open.is_empty() { format!("{why} Your message waits until one is chosen, and none is open now.{keep}") } else { format!("{why} Choose one and your message goes to it.{keep}") };
    say(daemon, requester, key, &what, keyboard(open, shared.as_ref()));
}

/// A bot command: never for a session. False if this is not one.
fn command(daemon: &Daemon, requester: &Requester, key: Key, text: &str) -> bool {
    let shared = shared_cfg(daemon);
    let prefix = node_prefix(shared.as_ref());
    let bound = daemon.telegram.lock().expect("telegram").as_ref().and_then(|c| c.bound_session(key));
    let is_bound = bound.is_some();
    // The Service button's own text: never for a session (CON-169, CON-239).
    // In Hub+Peer mode, the Master Hub answers once in every topic (bound or unbound) with
    // universal unscoped svc:* buttons, while Peers stay silent so there is never a duplicate menu.
    if text.trim() == SERVICE {
        let should_answer = match shared.as_ref().map(|s| &s.role) {
            None => true,
            Some(HubRole::Hub { .. }) => true,
            Some(HubRole::Peer { .. }) => false,
            Some(HubRole::ShortPoll { .. }) => is_bound,
        };
        if should_answer {
            service_menu(daemon, requester, key);
        }
        return true;
    }
    let mut words = text.split_whitespace();
    let Some(first) = words.next().filter(|w| w.starts_with('/')) else { return false };
    let name = first.split('@').next().unwrap_or(first);
    let rest = words.collect::<Vec<_>>().join(" ");
    let open = daemon.conversations().map_or_else(Vec::new, |h| h.open_sessions());
    let is_hub = matches!(shared.as_ref().map(|s| &s.role), Some(HubRole::Hub { .. }));
    let is_peer = matches!(shared.as_ref().map(|s| &s.role), Some(HubRole::Peer { .. }));
    let remote_agents = if is_hub {
        daemon.telegram.lock().expect("telegram").as_ref().map_or_else(Vec::new, |c| c.remote_agents())
    } else {
        Vec::new()
    };
    let list = || {
        if is_hub {
            let mut lines = Vec::new();
            let mut n = 0usize;
            let local_tag = shared.as_ref().map(|s| s.node.as_str()).unwrap_or("hub");
            for s in &open {
                n += 1;
                let cur = if bound.as_deref() == Some(s.id.as_str()) { " (current)" } else { "" };
                lines.push(format!("{n}. [{local_tag}] {}{cur}", s.title));
            }
            for a in &remote_agents {
                let Some(id) = a["id"].as_str() else { continue };
                let node = a["node"].as_str().unwrap_or("peer");
                let title = a["nick"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .or_else(|| a["title"].as_str().filter(|s| !s.is_empty()))
                    .or_else(|| a["folder"].as_str().and_then(|f| Path::new(f).file_name().and_then(|n| n.to_str())))
                    .unwrap_or(id);
                n += 1;
                lines.push(format!("{n}. [{node}] {title}"));
            }
            if lines.is_empty() {
                return "No session is open.".to_string();
            }
            return format!("Open sessions:\n{}", lines.join("\n"));
        }
        if open.is_empty() {
            return format!("{prefix}No session is open.");
        }
        let lines: Vec<String> = open.iter().enumerate().map(|(i, s)| format!("{}. {}{}", i + 1, s.title, if bound.as_deref() == Some(s.id.as_str()) { " (current)" } else { "" })).collect();
        format!("{prefix}Open sessions:\n{}", lines.join("\n"))
    };
    let kb = || {
        if is_hub {
            return unified_keyboard(&open, shared.as_ref(), &remote_agents);
        }
        keyboard(&open, shared.as_ref())
    };
    // Topic-scoped commands: in multi-daemon mode, only the daemon owning this chat/topic answers
    // (except /service, where Master Hub answers once in any topic per CON-239).
    if name == "/service" {
        let should_answer = match shared.as_ref().map(|s| &s.role) {
            None => true,
            Some(HubRole::Hub { .. }) => true,
            Some(HubRole::Peer { .. }) => false,
            Some(HubRole::ShortPoll { .. }) => is_bound,
        };
        if should_answer {
            service_button(daemon, requester, key);
            service_menu(daemon, requester, key);
        }
        return true;
    }
    if shared.is_some() && !is_bound && matches!(name, "/dashboard" | "/miniapp" | "/whoami" | "/nick" | "/reload" | "/restart" | "/exit" | "/unbind" | "/plans") {
        return true;
    }
    match name {
        "/start" => {
            if !is_peer {
                say(daemon, requester, key, &list(), kb());
                if shared.is_none() {
                    service_button(daemon, requester, key);
                }
            }
        }
        "/agents" => {
            if !is_peer {
                say(daemon, requester, key, &list(), kb());
            }
        }
        "/plans" => {
            let sub = rest.trim().to_ascii_lowercase();
            if sub == "off" || sub == "reset" {
                let cleared = daemon.conversations().map_or(0, |h| {
                    if let Some(id) = bound.as_deref() {
                        usize::from(h.plan_always_clear(id))
                    } else {
                        h.plan_always_list().into_iter().filter(|(id, _)| h.plan_always_clear(id)).count()
                    }
                });
                let msg = if cleared > 0 {
                    format!("{prefix}🔄 Авто-одобрение планов (Always) отключено ({cleared}).")
                } else {
                    format!("{prefix}Авто-одобрение планов (Always) не было включено.")
                };
                say(daemon, requester, key, &msg, None);
            } else {
                let active = daemon.conversations().map_or_else(Vec::new, |h| h.plan_always_list());
                if active.is_empty() {
                    say(daemon, requester, key, &format!("{prefix}Нет сессий с авто-одобрением планов (Always)."), None);
                } else {
                    let lines: Vec<String> = active.iter().enumerate().map(|(i, (_, title))| format!("{}. {title}", i + 1)).collect();
                    let buttons: Vec<Value> = active
                        .iter()
                        .filter(|(id, _)| format!("plan:r:{id}").len() <= 64)
                        .map(|(id, title)| json!([{"text": format!("🔄 Сбросить {title}"), "callback_data": format!("plan:r:{id}")}]))
                        .collect();
                    let markup = (!buttons.is_empty()).then(|| json!({"inline_keyboard": buttons}));
                    say(daemon, requester, key, &format!("{prefix}Авто-одобрение планов (Always) включено для:\n{}", lines.join("\n")), markup);
                }
            }
        }
        "/unbind" => {
            let removed = daemon.telegram.lock().expect("telegram").as_mut().is_some_and(|c| c.unbind(key));
            if removed {
                save_kept(daemon);
                say(daemon, requester, key, &format!("{prefix}Unbound this chat."), None);
            } else if shared.is_none() {
                say(daemon, requester, key, "This chat goes to no session.", None);
            }
        }
        "/dashboard" => dashboard(daemon, requester, key, bound.as_deref(), &open),
        "/miniapp" => {
            let what = match project_of(daemon, bound.as_deref(), &open) {
                None => "This chat goes to no session: /switch to one first.".to_string(),
                Some(_) if rest.is_empty() => {
                    daemon.with_channel(|c| c.naming_mini_app = Some(key));
                    "Send the Mini App's short name now, as you gave it to BotFather (such as dashboard).".to_string()
                }
                Some(_) if rest.contains(' ') || rest.contains('/') => "A short name is one word, as you gave it to BotFather: /miniapp dashboard".to_string(),
                Some(project) => {
                    let site = daemon.tunnel_of(&project).is_some_and(|t| t.kind == "site");
                    daemon.with_channel(|c| {
                        c.kept.mini_apps.insert(project.clone(), rest.clone());
                        if site {
                            c.kept.mini_apps.insert("site".into(), rest.clone());
                        }
                    });
                    save_kept(daemon);
                    format!("The dashboard's Mini App is {rest} now: 📊 Dashboard opens it here.")
                }
            };
            say(daemon, requester, key, &what, None);
        }
        "/whoami" => {
            let what = match bound.as_deref().map(|id| open.iter().find(|s| s.id == id).map_or(format!("{id}, not open now"), |s| s.title.clone())) {
                Some(title) => format!("{prefix}This chat goes to {title}."),
                None => "This chat goes to no session.".to_string(),
            };
            say(daemon, requester, key, &what, None);
        }
        "/nick" => {
            let what = match (bound.as_deref(), rest.is_empty()) {
                (None, _) => "This chat goes to no session: /switch to one first.".to_string(),
                (Some(_), true) => "Say the name: /nick name".to_string(),
                (Some(id), false) if daemon.conversations().is_some_and(|host| host.rename(id, &rest)) => format!("{prefix}This session goes by {rest} now."),
                (Some(_), false) => "The session of this chat is not open.".to_string(),
            };
            say(daemon, requester, key, &what, None);
        }
        "/reload" => {
            let asked = daemon.conversations().map_or_else(Vec::new, |host| host.reload_all());
            let what = if asked.is_empty() { format!("{prefix}No window is open.") } else { format!("{prefix}Reloading {} window(s): each swaps when its run is at a safe point.", asked.len()) };
            say(daemon, requester, key, &what, None);
            if !asked.is_empty() {
                daemon.with_channel(|c| c.reloading = Some((key, std::time::Instant::now(), asked)));
            }
        }
        "/restart" => {
            let buttons = json!({"inline_keyboard": [[{"text": "✅ Restart", "callback_data": scope_callback(shared.as_ref(), "restart:y")}, {"text": "✖ No", "callback_data": scope_callback(shared.as_ref(), "restart:n")}]]});
            say(daemon, requester, key, &format!("{prefix}Restart the daemon? The runs going on now stop; the windows reopen their conversations."), Some(buttons));
        }
        "/open" => open_list(daemon, requester, key),
        "/exit" => exit_list(daemon, requester, key),
        "/service" => {
            service_button(daemon, requester, key);
            service_menu(daemon, requester, key);
        }
        "/new" => new_list(daemon, requester, key),
        "/switch" if rest.is_empty() => {
            if !is_peer {
                say(daemon, requester, key, &list(), kb());
            }
        }
        "/switch" => {
            // In shared_bot mode, allow optional `<node> <query>` prefix and silently ignore
            // non-matching queries (which likely target another daemon).
            let query = if let Some(s) = &shared {
                let mut parts = rest.splitn(2, char::is_whitespace);
                let first_word = parts.next().unwrap_or_default();
                let tail = parts.next().map(str::trim).unwrap_or_default();
                if !tail.is_empty() && (first_word.eq_ignore_ascii_case(&s.node) || first_word.eq_ignore_ascii_case(&node_tag(&s.node))) {
                    tail
                } else {
                    rest.as_str()
                }
            } else {
                rest.as_str()
            };
            match choose(&open, query) {
                Ok(session) => switch(daemon, requester, key, &session),
                Err(_) if shared.is_some() => {}
                Err(why) => say(daemon, requester, key, &why, kb()),
            }
        }
        // Anything else is for the agent, as written.
        _ => return false,
    }
    true
}

/// A session by its number in the list, or by words of its title or id.
fn choose(open: &[OpenSession], asked: &str) -> Result<OpenSession, String> {
    if let Some(found) = asked.parse::<usize>().ok().and_then(|n| n.checked_sub(1)).and_then(|i| open.get(i)) {
        return Ok(found.clone());
    }
    let wanted = asked.to_lowercase();
    let named: Vec<&OpenSession> = open.iter().filter(|s| s.nick.as_deref().is_some_and(|nick| nick.to_lowercase() == wanted)).collect();
    if let [one] = named.as_slice() {
        return Ok((*one).clone());
    }
    let found: Vec<&OpenSession> = open.iter().filter(|s| s.title.to_lowercase().contains(&wanted) || s.id.to_lowercase().contains(&wanted)).collect();
    match found.as_slice() {
        [one] => Ok((*one).clone()),
        [] => Err(format!("No open session matches \"{asked}\".")),
        many => Err(format!("{} sessions match \"{asked}\": choose one.", many.len())),
    }
}

fn switch(daemon: &Daemon, requester: &Requester, key: Key, session: &OpenSession) {
    let shared = shared_cfg(daemon);
    let prefix = node_prefix(shared.as_ref());
    let mut held = Vec::new();
    daemon.with_channel(|c| {
        c.bind(key, &session.id);
        c.reply_to = Some(key);
        held = c.take_held(key);
    });
    save_kept(daemon);
    // What waited goes with its time, so the agent knows it is not new (journal#1245); what
    // waited more than a day is dropped, and the chat says so.
    let now = now_ms();
    let (old, fresh): (Vec<Held>, Vec<Held>) = held.into_iter().partition(|h| h.at_ms != 0 && now.saturating_sub(h.at_ms) > HELD_LIVE_MS);
    let first_words = |h: &Held| short(&h.text, 40);
    let mut told = format!("{prefix}This chat now goes to {}.", session.title);
    if !fresh.is_empty() {
        told.push_str(&format!("\n{} waiting message(s) went to it:", fresh.len()));
        for h in &fresh {
            told.push_str(&format!("\n• {} «{}»", if h.at_ms == 0 { "?".to_string() } else { local(h.at_ms) }, first_words(h)));
        }
    }
    if !old.is_empty() {
        told.push_str(&format!("\n{} message(s) waited more than a day and were dropped:", old.len()));
        for h in &old {
            told.push_str(&format!("\n• {} «{}»", local(h.at_ms), first_words(h)));
        }
    }
    say(daemon, requester, key, &told, None);
    if let Some(host) = daemon.conversations() {
        for h in fresh {
            let when = if h.at_ms == 0 { "sent earlier, time unknown".to_string() } else { format!("sent {}", local(h.at_ms)) };
            let text = format!("({when}, held until now) {}", h.text);
            if host.deliver_to(&session.id, TELEGRAM_LABEL, &text) {
                daemon.with_channel(|c| c.delivered += 1);
                daemon.trigger_log(&format!("held-{}", h.at_ms), TELEGRAM_LABEL, &session.id, "released", &when);
            }
        }
    }
    for h in old {
        daemon.trigger_log(&format!("held-{}", h.at_ms), TELEGRAM_LABEL, &session.id, "dropped", "held more than a day");
    }
}

/// A tap on a button. A stranger's does nothing.
fn button(daemon: &Arc<Daemon>, requester: &Requester, query: &Value, allowed: &[i64]) {
    if !query["from"]["id"].as_i64().is_some_and(|user| allowed.contains(&user)) {
        daemon.with_channel(|c| c.ignored += 1);
        return;
    }
    let (Some(raw_data), Some(chat)) = (query["data"].as_str(), query["message"]["chat"]["id"].as_i64()) else { return };
    let key: Key = (chat, query["message"]["message_thread_id"].as_i64());
    let shared = shared_cfg(daemon);
    let data = match unscope_callback(shared.as_ref(), raw_data) {
        CallbackTarget::Mine(payload) => payload,
        CallbackTarget::Other { payload } => {
            // Cross-daemon topic handoff (CON-238): when the user binds this topic to a session
            // on another daemon, release our local binding for `key` silently.
            if (payload.starts_with("switch:") || payload.starts_with("o:"))
                && daemon.telegram.lock().expect("telegram").as_mut().is_some_and(|c| c.unbind(key))
            {
                save_kept(daemon);
            }
            return;
        }
    };
    // A plan's buttons (CON-161, journal#1240): 'plan:y:<session>' approves once, 'plan:a:<session>'
    // approves & enables Always for this session, 'plan:n:<session>' rejects, 'plan:r:<session>'
    // resets Always; a protocol's ('proto:', 'protodone:', CON-223) uses y/n;
    // a tool permission prompt ('perm:', CON-163 amended) uses y/a/n.
    if let Some((kind, rest)) = data.split_once(':').filter(|(kind, _)| ASK_KINDS.contains(kind)) {
        let (action, session) = match rest.split_once(':') {
            Some((a @ ("y" | "n" | "a" | "r" | "p" | "f"), session))
                if (kind == "plan" && matches!(a, "y" | "n" | "a" | "r"))
                    || (kind == "research" && matches!(a, "p" | "f" | "n"))
                    || (kind == "perm" && matches!(a, "y" | "n" | "a"))
                    || matches!(a, "y" | "n") =>
            {
                (a, session)
            }
            _ => return,
        };
        if shared.is_some() {
            let owned = daemon.telegram.lock().expect("telegram").as_ref().is_some_and(|c| c.plans.contains_key(&ask_key(kind, session)))
                || daemon.conversations().is_some_and(|h| h.open_sessions().iter().any(|s| s.id == session));
            if !owned {
                return;
            }
        }
        let _ = requester.call("answerCallbackQuery", &json!({"callback_query_id": query["id"]}));
        if kind == "plan" && action == "r" {
            let cleared = daemon.conversations().is_some_and(|host| host.plan_always_clear(session));
            let _ = requester.call("editMessageReplyMarkup", &json!({"chat_id": chat, "message_id": query["message"]["message_id"], "reply_markup": {"inline_keyboard": []}}));
            let msg = if cleared {
                "🔄 Авто-одобрение планов (Always) отключено для этой сессии."
            } else {
                "Авто-одобрение планов (Always) уже отключено для этой сессии."
            };
            say(daemon, requester, key, msg, None);
            return;
        }
        let outcome = daemon.conversations().ok_or("no conversations are hosted here".to_string()).and_then(|host| match (kind, action) {
            ("plan", "a") => host.approve_plan_always(session),
            ("plan", _) => host.approve_plan(session, action == "y"),
            ("research", a) => host.approve_research(session, a),
            ("perm", a) => host.approve_permission(session, a),
            _ => host.approve_protocol(session, kind == "protodone", action == "y"),
        });
        // The message says how it was decided and loses its buttons: decided now, or before.
        let kept = daemon.telegram.lock().expect("telegram").as_mut().and_then(|c| c.plans.remove(&ask_key(kind, session)));
        let plan = kept.unwrap_or(PlanMessage { chat, message_id: query["message"]["message_id"].as_i64().unwrap_or_default(), text: query["message"]["text"].as_str().unwrap_or_default().to_string() });
        match outcome {
            Ok(_) => close_plan(
                requester,
                &plan,
                match (kind, action) {
                    ("research", "p") => "📋 Переход к планированию (Telegram)",
                    ("research", "f") => "✅ Исследование завершено (Telegram)",
                    ("research", _) => "✏️ Отправлено на доработку (Telegram)",
                    ("perm", "a") => "🔓 Разрешено всегда в Telegram",
                    ("perm", "y") => "✅ Разрешено в Telegram",
                    ("perm", _) => "✖️ Отклонено в Telegram",
                    (_, "a") => "✅ Одобрено в Telegram (Always для этой сессии)",
                    (_, "y") => "✅ Одобрено в Telegram",
                    _ => "✏️ Не одобрено в Telegram",
                },
            ),
            Err(why) => {
                let _ = requester.call("editMessageReplyMarkup", &json!({"chat_id": chat, "message_id": query["message"]["message_id"], "reply_markup": {"inline_keyboard": []}}));
                say(daemon, requester, key, &format!("Ничего не изменилось: {why}"), None);
            }
        }
        return;
    }
    let _ = requester.call("answerCallbackQuery", &json!({"callback_query_id": query["id"]}));
    // A Service menu button: its command, as if typed (CON-169).
    if let Some(name) = data.strip_prefix("svc:")
        && SERVICE_MENU.iter().flat_map(|row| row.iter()).any(|(_, n)| *n == name)
    {
        command(daemon, requester, key, &format!("/{name}"));
        return;
    }
    // A tunnel chosen under 📊 Dashboard (journal#1888).
    if let Some(choice) = data.strip_prefix("tun:") {
        let _ = requester.call("editMessageReplyMarkup", &json!({"chat_id": chat, "message_id": query["message"]["message_id"], "reply_markup": {"inline_keyboard": []}}));
        tunnel_choice(daemon, requester, key, choice);
        return;
    }
    if let Some(answer) = data.strip_prefix("restart:") {
        let _ = requester.call("editMessageReplyMarkup", &json!({"chat_id": chat, "message_id": query["message"]["message_id"], "reply_markup": {"inline_keyboard": []}}));
        if answer != "y" {
            say(daemon, requester, key, "Not restarted.", None);
            return;
        }
        restart(daemon, requester, key);
        return;
    }
    // Exit (CON-192): 'x:<n>' picks a window, 'xm:<n>:<mode>' says how it leaves.
    if let Some(n) = data.strip_prefix("x:").and_then(|n| n.parse::<usize>().ok()) {
        exit_ask(daemon, requester, key, n);
        return;
    }
    if let Some(rest) = data.strip_prefix("xm:") {
        let _ = requester.call("editMessageReplyMarkup", &json!({"chat_id": chat, "message_id": query["message"]["message_id"], "reply_markup": {"inline_keyboard": []}}));
        if let Some((n, mode)) = rest.split_once(':')
            && let Ok(n) = n.parse::<usize>()
        {
            exit_do(daemon, requester, key, n, mode);
        }
        return;
    }
    if let Some((kind, n)) = data.split_once(':').filter(|(k, _)| matches!(*k, "o" | "n"))
        && let Ok(n) = n.parse::<usize>()
    {
        picked(daemon, requester, key, kind, n);
        return;
    }
    let Some(id) = data.strip_prefix("switch:") else { return };
    let open = daemon.conversations().map_or_else(Vec::new, |h| h.open_sessions());
    match open.iter().find(|s| s.id == id) {
        Some(session) => switch(daemon, requester, key, session),
        None => say(daemon, requester, key, "That session is not open any more.", keyboard(&open, shared.as_ref())),
    }
}

/// The daemon restarts through its service, after saying so (CON-167).
fn restart(daemon: &Daemon, requester: &Requester, key: Key) {
    let Some(kind) = crate::service::installed_for(&daemon.data_dir) else {
        say(daemon, requester, key, "The daemon does not run as a service here, so it cannot restart itself: run `multitool daemon restart`.", None);
        return;
    };
    say(daemon, requester, key, "Restarting the daemon. The windows reconnect by themselves.", None);
    // The next daemon says it is done (journal#1243).
    let asked = json!({"chat": key.0, "topic": key.1, "old_pid": std::process::id(), "asked_ms": now_ms()});
    let _ = crate::write_private(&restart_marker(&daemon.data_dir), &asked.to_string());
    std::thread::spawn(move || {
        // The answer goes out first.
        std::thread::sleep(Duration::from_millis(800));
        if let Err(e) = crate::service::restart_detached(kind) {
            eprintln!("restart from Telegram: {e}");
        }
    });
}

fn restart_marker(data_dir: &Path) -> PathBuf {
    data_dir.join("daemon").join("restart-asked.json")
}

/// How long a new daemon waits before it says it restarted: the windows reconnect meanwhile.
const RESTART_SAY_AFTER: Duration = Duration::from_secs(8);
/// How long a /reload waits for its windows to come back.
const RELOAD_WAIT: Duration = Duration::from_secs(60);

/// Which asked windows came back: a window that reloads is the same process under a new id
/// (conv-<pid>-<ms>). Answers (back, not back).
pub fn reloaded(asked: &[String], now: &[String]) -> (Vec<String>, Vec<String>) {
    let pid = |id: &str| id.split('-').nth(1).map(str::to_string);
    asked.iter().cloned().partition(|old| now.iter().any(|new| new != old && pid(new).is_some() && pid(new) == pid(old)))
}

/// What a restart or a reload asked from this chat is said done (journal#1243). Run from the
/// channel's loop.
fn say_done(daemon: &Daemon, requester: &Requester, started: std::time::Instant) {
    let marker = restart_marker(&daemon.data_dir);
    if started.elapsed() >= RESTART_SAY_AFTER
        && let Ok(text) = std::fs::read_to_string(&marker)
    {
        let _ = std::fs::remove_file(&marker);
        let asked: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        let took = now_ms().saturating_sub(asked["asked_ms"].as_u64().unwrap_or(0));
        if let Some(chat) = asked["chat"].as_i64().filter(|_| took < 600_000) {
            let windows = daemon.conversations().map_or(0, |h| h.windows().len());
            let old = asked["old_pid"].as_u64().map_or("?".to_string(), |p| p.to_string());
            let what = format!("✅ Демон перезапущен: pid {old} → {}, за {} с. Окон подключено: {windows}.", std::process::id(), took / 1000);
            say(daemon, requester, (chat, asked["topic"].as_i64()), &what, None);
        }
    }
    // Windows asked to leave from Telegram (CON-192).
    let exiting = daemon.telegram.lock().expect("telegram").as_ref().map(|c| c.exiting.clone()).unwrap_or_default();
    if !exiting.is_empty() {
        let open = daemon.conversations().map_or_else(Vec::new, |h| h.windows());
        let (gone, late) = exits_settled(&exiting, &open, EXIT_WAIT);
        for &i in &gone {
            let (key, _, _, label) = &exiting[i];
            say(daemon, requester, *key, &format!("✅ Окно закрыто: {label}."), None);
        }
        for &i in &late {
            let (key, _, _, label) = &exiting[i];
            say(daemon, requester, *key, &format!("⚠️ Окно не закрылось за {} с: {label}. Возможно, оно старой сборки: закройте его в терминале.", EXIT_WAIT.as_secs()), None);
        }
        let done: Vec<String> = gone.iter().chain(&late).map(|&i| exiting[i].2.clone()).collect();
        daemon.with_channel(|c| c.exiting.retain(|(_, _, id, _)| !done.contains(id)));
    }
    let reloading = daemon.telegram.lock().expect("telegram").as_ref().and_then(|c| c.reloading.clone());
    if let Some((key, at, asked)) = reloading {
        let now = daemon.conversations().map_or_else(Vec::new, |h| h.windows());
        let (back, missing) = reloaded(&asked, &now);
        if missing.is_empty() || at.elapsed() >= RELOAD_WAIT {
            daemon.with_channel(|c| c.reloading = None);
            let mut what = format!("✅ Окна перезагружены: {} из {}.", back.len(), asked.len());
            if !missing.is_empty() {
                what.push_str(&format!(" Не вернулись за {} с: {}.", RELOAD_WAIT.as_secs(), missing.join(", ")));
            }
            say(daemon, requester, key, &what, None);
        }
    }
}

/// What waits for a session goes as soon as there is one for it (journal#1245): its chat's bound
/// session, open again, or the only one open for a chat bound to none. Nothing waits for the
/// user to write again or to switch.
fn release_held(daemon: &Daemon, requester: &Requester) {
    let keys: Vec<Key> = {
        let channel = daemon.telegram.lock().expect("telegram");
        let Some(c) = channel.as_ref() else { return };
        let mut keys: Vec<Key> = c.kept.held.iter().map(|h| (h.chat, h.topic)).collect();
        keys.sort();
        keys.dedup();
        keys
    };
    if keys.is_empty() {
        return;
    }
    let shared = shared_cfg(daemon);
    let open = daemon.conversations().map_or_else(Vec::new, |h| h.open_sessions());
    for key in keys {
        let bound = daemon.telegram.lock().expect("telegram").as_ref().and_then(|c| c.bound_session(key));
        let target = match bound {
            Some(id) => open.iter().find(|s| s.id == id).cloned(),
            None if shared.is_none() && open.len() == 1 => Some(open[0].clone()),
            None => None,
        };
        if let Some(session) = target {
            switch(daemon, requester, key, &session);
        }
    }
}

/// Keeps what a chat's list shows, for its buttons.
fn keep_picks(daemon: &Daemon, key: Key, picks: Vec<Pick>) {
    daemon.with_channel(|c| {
        c.picks.retain(|_, (at, _)| at.elapsed() < PICKS_LIVE);
        c.picks.insert(key, (std::time::Instant::now(), picks));
    });
}

/// What a window is called in Exit's list: its agents' names, and its project (CON-192).
pub fn window_label(w: &crate::OpenWindow) -> String {
    let project = project_name(&w.root);
    // A title starts with its folder ('shop: fix the cart'); the project is said once, at the end.
    let names: Vec<String> = w.sessions.iter().map(|s| s.nick.clone().unwrap_or_else(|| short(s.title.strip_prefix(&format!("{project}: ")).unwrap_or(&s.title), 32))).collect();
    let who = if names.is_empty() { "an empty window".to_string() } else { names.join(", ") };
    format!("{who} · {project}")
}

/// /exit: the open windows, one button each, to close as /exit in it would (CON-192).
fn exit_list(daemon: &Daemon, requester: &Requester, key: Key) {
    let shared = shared_cfg(daemon);
    let prefix = node_prefix(shared.as_ref());
    let windows = daemon.conversations().map_or_else(Vec::new, |h| h.open_windows());
    if windows.is_empty() {
        say(daemon, requester, key, &format!("{prefix}Открытых окон нет."), None);
        return;
    }
    let picks: Vec<Pick> = windows.iter().map(|w| Pick::Window { id: w.id.clone(), label: window_label(w) }).collect();
    let rows: Vec<Value> = picks.iter().enumerate().filter_map(|(n, p)| if let Pick::Window { label, .. } = p { Some(json!([{"text": format!("🚪 {}", short(label, 56)), "callback_data": scope_callback(shared.as_ref(), &format!("x:{n}"))}])) } else { None }).collect();
    keep_picks(daemon, key, picks);
    say(daemon, requester, key, &format!("{prefix}Какое окно закрыть? Оно закроется целиком, как по /exit в нём."), Some(json!({"inline_keyboard": rows})));
}

/// A window picked to close: how it leaves, as the window's exit dialog asks (CON-181).
fn exit_ask(daemon: &Daemon, requester: &Requester, key: Key, n: usize) {
    let shared = shared_cfg(daemon);
    let pick = daemon.telegram.lock().expect("telegram").as_ref().and_then(|c| c.picks.get(&key).filter(|(at, _)| at.elapsed() < PICKS_LIVE).and_then(|(_, picks)| picks.get(n).cloned()));
    let Some(Pick::Window { label, .. }) = pick else {
        say(daemon, requester, key, "That list is old: ask again with /exit.", None);
        return;
    };
    let buttons = json!({"inline_keyboard": [
        [{"text": "⛔ Закрыть сразу", "callback_data": scope_callback(shared.as_ref(), &format!("xm:{n}:stop"))}],
        [{"text": "⏳ Дать закончить работу", "callback_data": scope_callback(shared.as_ref(), &format!("xm:{n}:finish-work"))}],
        [{"text": "✖ Отмена", "callback_data": scope_callback(shared.as_ref(), &format!("xm:{n}:cancel"))}],
    ]});
    say(daemon, requester, key, &format!("Закрыть окно: {label}?\n⛔ сразу: работа останавливается, процесс делегата завершается.\n⏳ дать закончить: текущая работа доходит до конца в демоне, окно закрывается сейчас."), Some(buttons));
}

/// The window leaves with `mode`, or nothing happens on cancel; the chat hears when it has gone.
fn exit_do(daemon: &Daemon, requester: &Requester, key: Key, n: usize, mode: &str) {
    let pick = daemon.telegram.lock().expect("telegram").as_ref().and_then(|c| c.picks.get(&key).filter(|(at, _)| at.elapsed() < PICKS_LIVE).and_then(|(_, picks)| picks.get(n).cloned()));
    let Some(Pick::Window { id, label }) = pick else {
        say(daemon, requester, key, "That list is old: ask again with /exit.", None);
        return;
    };
    if !matches!(mode, "stop" | "finish-work") {
        say(daemon, requester, key, &format!("Отменено: окно {label} остаётся."), None);
        return;
    }
    if !daemon.conversations().is_some_and(|h| h.exit_window(&id, mode)) {
        say(daemon, requester, key, &format!("Окно {label} уже закрыто."), None);
        return;
    }
    say(daemon, requester, key, &format!("Закрываю окно: {label}…"), None);
    daemon.with_channel(|c| c.exiting.push((key, std::time::Instant::now(), id, label)));
}

/// Which windows asked to leave have gone, and which are late (CON-192). Answers (gone, late).
pub fn exits_settled(asked: &[(Key, std::time::Instant, String, String)], open: &[String], wait: Duration) -> (Vec<usize>, Vec<usize>) {
    let mut gone = Vec::new();
    let mut late = Vec::new();
    for (i, (_, at, id, _)) in asked.iter().enumerate() {
        if !open.contains(id) {
            gone.push(i);
        } else if at.elapsed() >= wait {
            late.push(i);
        }
    }
    (gone, late)
}

/// /open: the known conversations by project, the one open most lately first (CON-167).
/// In Hub+Peer mode (CON-240), Master merges local and connected Slave histories into ONE message
/// while Peers stay silent so Telegram never gets separate lists per machine.
fn open_list(daemon: &Daemon, requester: &Requester, key: Key) {
    let shared = shared_cfg(daemon);
    if matches!(shared.as_ref().map(|s| &s.role), Some(HubRole::Peer { .. })) {
        return;
    }
    let is_hub = matches!(shared.as_ref().map(|s| &s.role), Some(HubRole::Hub { .. }));
    let open = daemon.note_known();
    let known = crate::known::load(&daemon.data_dir.join("daemon"));
    if is_hub {
        let local_node = shared.as_ref().map(|s| s.node.clone()).unwrap_or_else(|| "hub".into());
        let (remote_agents, remote_known) = daemon.telegram.lock().expect("telegram").as_ref().map_or_else(|| (Vec::new(), Vec::new()), |c| (c.remote_agents(), c.remote_known()));
        let mut combined: Vec<(String, bool, crate::known::Known)> = Vec::new();
        for k in known {
            let is_open = open.iter().any(|s| s.id == k.session);
            combined.push((local_node.clone(), is_open, k));
        }
        for (node, k) in remote_known {
            let is_open = remote_agents.iter().any(|a| a["node"].as_str() == Some(node.as_str()) && a["id"].as_str() == Some(k.session.as_str()));
            combined.push((node, is_open, k));
        }
        combined.sort_by_key(|(_, is_open, k)| (std::cmp::Reverse(*is_open), std::cmp::Reverse(k.last_open_ms)));
        combined.truncate(20);
        if combined.is_empty() {
            say(daemon, requester, key, "No conversation is known yet: one is, once it has been open in a window.", None);
            return;
        }
        let mut lines = vec!["Conversations (newest first):".to_string()];
        let mut rows = Vec::new();
        let mut picks = Vec::new();
        for (n, (node, is_open, k)) in combined.into_iter().enumerate() {
            let mark = if is_open { "open" } else { "closed" };
            let is_local = node == local_node;
            lines.push(format!("{}. [{node}] {} · {} · {mark}", n + 1, k.project(), k.title));
            let verb = if is_open { "Switch" } else { "Open" };
            let label = format!("{verb} {}. [{node}] {}", n + 1, short(&k.title, 22));
            let cb = if !is_local && is_open {
                let direct = format!("@{}:switch:{}", node_tag(&node), k.session);
                if direct.len() <= 64 { direct } else { scope_callback(shared.as_ref(), &format!("o:{n}")) }
            } else {
                scope_callback(shared.as_ref(), &format!("o:{n}"))
            };
            rows.push(json!([{"text": label, "callback_data": cb}]));
            if is_local {
                picks.push(Pick::Conversation { session: k.session, root: k.root, title: k.title });
            } else {
                picks.push(Pick::RemoteConversation { node, root: k.root, title: k.title });
            }
        }
        keep_picks(daemon, key, picks);
        say(daemon, requester, key, &lines.join("\n"), Some(json!({"inline_keyboard": rows})));
        return;
    }
    let prefix = node_prefix(shared.as_ref());
    if known.is_empty() {
        say(daemon, requester, key, &format!("{prefix}No conversation is known yet: one is, once it has been open in a window."), None);
        return;
    }
    let shown: Vec<&crate::known::Known> = known.iter().take(20).collect();
    let mut lines = vec![format!("{prefix}Conversations (newest first):")];
    let mut rows = Vec::new();
    let mut picks = Vec::new();
    for (n, k) in shown.iter().enumerate() {
        let is_open = open.iter().any(|s| s.id == k.session);
        let mark = if is_open { "open" } else { "closed" };
        lines.push(format!("{}. {} · {} · {mark}", n + 1, k.project(), k.title));
        let verb = if is_open { "Switch here" } else { "Open" };
        rows.push(json!([{"text": format!("{} {}. {}", verb, n + 1, short(&k.title, 28)), "callback_data": scope_callback(shared.as_ref(), &format!("o:{n}"))}]));
        picks.push(Pick::Conversation { session: k.session.clone(), root: k.root.clone(), title: k.title.clone() });
    }
    keep_picks(daemon, key, picks);
    say(daemon, requester, key, &lines.join("\n"), Some(json!({"inline_keyboard": rows})));
}

/// /new: the known projects, for a new session in a new window (CON-167).
fn new_list(daemon: &Daemon, requester: &Requester, key: Key) {
    let shared = shared_cfg(daemon);
    if matches!(shared.as_ref().map(|s| &s.role), Some(HubRole::Peer { .. })) {
        return;
    }
    let prefix = if matches!(shared.as_ref().map(|s| &s.role), Some(HubRole::Hub { .. })) {
        String::new()
    } else {
        node_prefix(shared.as_ref())
    };
    daemon.note_known();
    let mut roots: Vec<String> = Vec::new();
    for k in crate::known::load(&daemon.data_dir.join("daemon")) {
        if !roots.contains(&k.root) {
            roots.push(k.root);
        }
    }
    if roots.is_empty() {
        say(daemon, requester, key, &format!("{prefix}No project is known yet: one is, once a conversation has been open in it."), None);
        return;
    }
    roots.truncate(20);
    let rows: Vec<Value> = roots.iter().enumerate().map(|(n, root)| json!([{"text": short(&project_name(root), 40), "callback_data": scope_callback(shared.as_ref(), &format!("n:{n}"))}])).collect();
    keep_picks(daemon, key, roots.into_iter().map(Pick::Project).collect());
    say(daemon, requester, key, &format!("{prefix}A new session in which project?"), Some(json!({"inline_keyboard": rows})));
}

fn project_name(root: &str) -> String {
    Path::new(root).file_name().and_then(|n| n.to_str()).unwrap_or(root).to_string()
}

fn short(text: &str, most: usize) -> String {
    if text.chars().count() <= most { text.to_string() } else { format!("{}…", text.chars().take(most - 1).collect::<String>()) }
}

/// A button of /open or /new pressed: switch to an open conversation, or open a window.
fn picked(daemon: &Daemon, requester: &Requester, key: Key, kind: &str, n: usize) {
    let pick = daemon.telegram.lock().expect("telegram").as_ref().and_then(|c| c.picks.get(&key).filter(|(at, _)| at.elapsed() < PICKS_LIVE).and_then(|(_, picks)| picks.get(n).cloned()));
    let terminal = daemon.telegram.lock().expect("telegram").as_ref().and_then(|c| c.config.terminal.clone());
    let Some(pick) = pick else {
        say(daemon, requester, key, "That list is old: ask again with /open or /new.", None);
        return;
    };
    match (kind, pick) {
        ("o", Pick::Conversation { session, root, title }) => {
            let open = daemon.conversations().map_or_else(Vec::new, |h| h.open_sessions());
            if let Some(found) = open.iter().find(|s| s.id == session) {
                switch(daemon, requester, key, found);
                return;
            }
            let what = match crate::terminal::open(terminal.as_deref(), &root, &["--resume", &session]) {
                Ok(how) => {
                    let bound = daemon.telegram.lock().expect("telegram").as_ref().and_then(|c| c.key_of(&session)).is_some();
                    let topic = if bound { " Its chat goes to it again once it is open." } else { "" };
                    format!("Opening {title} in a new window ({how}).{topic}")
                }
                Err(why) => format!("Could not open {title}: {why}"),
            };
            say(daemon, requester, key, &what, None);
        }
        ("o", Pick::RemoteConversation { node, root, title }) => {
            say(daemon, requester, key, &format!("[{node}] {title} is closed: open multitool in {root} on {node}."), None);
        }
        ("n", Pick::Project(root)) => {
            let what = match crate::terminal::open(terminal.as_deref(), &root, &["--new"]) {
                Ok(how) => format!("Opening a new session in {} ({how}).", project_name(&root)),
                Err(why) => format!("Could not open a window in {}: {why}", project_name(&root)),
            };
            say(daemon, requester, key, &what, None);
        }
        _ => say(daemon, requester, key, "That list is old: ask again with /open or /new.", None),
    }
}

/// A button for each session. A session whose id is too long for Telegram's 64 bytes has none.
fn keyboard(open: &[OpenSession], shared: Option<&SharedBot>) -> Option<Value> {
    let rows: Vec<Value> = open
        .iter()
        .filter_map(|s| {
            let cb = scope_callback(shared, &format!("switch:{}", s.id));
            (cb.len() <= 64).then(|| json!([{"text": s.title, "callback_data": cb}]))
        })
        .collect();
    (!rows.is_empty()).then(|| json!({"inline_keyboard": rows}))
}

/// Unified Master Hub keyboard (CON-240): combines Master's own open sessions and all connected
/// Slave peers' sessions into ONE inline keyboard with `@<node_tag>:switch:<id>` callbacks so
/// `/agents` and `💬 Sessions` never duplicate messages.
fn unified_keyboard(open: &[OpenSession], shared: Option<&SharedBot>, remote_agents: &[Value]) -> Option<Value> {
    let local_node = shared.map(|s| s.node.as_str()).unwrap_or("hub");
    let mut rows: Vec<Value> = Vec::new();
    for s in open {
        let cb = scope_callback(shared, &format!("switch:{}", s.id));
        if cb.len() <= 64 {
            rows.push(json!([{"text": format!("[{local_node}] {}", s.title), "callback_data": cb}]));
        }
    }
    for a in remote_agents {
        let Some(id) = a["id"].as_str() else { continue };
        let node = a["node"].as_str().unwrap_or("peer");
        let title = a["nick"]
            .as_str()
            .filter(|s| !s.is_empty())
            .or_else(|| a["title"].as_str().filter(|s| !s.is_empty()))
            .or_else(|| a["folder"].as_str().and_then(|f| Path::new(f).file_name().and_then(|n| n.to_str())))
            .unwrap_or(id);
        let cb = format!("@{}:switch:{id}", node_tag(node));
        if cb.len() <= 64 {
            rows.push(json!([{"text": format!("[{node}] {title}"), "callback_data": cb}]));
        }
    }
    (!rows.is_empty()).then(|| json!({"inline_keyboard": rows}))
}

/// The channel's own word to a chat. A failure loses no message of the user's; it shows in the status.
fn say(daemon: &Daemon, requester: &Requester, key: Key, text: &str, keyboard: Option<Value>) {
    send_word(daemon, requester, key, text, keyboard);
    // In Slave Peer mode, only the Master Hub manages the persistent Service button (CON-239/240).
    let is_peer = matches!(shared_cfg(daemon).as_ref().map(|s| &s.role), Some(HubRole::Peer { .. }));
    if is_peer {
        return;
    }
    // A chat's first word from the bot brings the Service button (CON-169).
    let first = daemon.telegram.lock().expect("telegram").as_mut().is_some_and(|c| {
        let first = !c.kept.shown_keyboard.contains(&key);
        if first {
            c.kept.shown_keyboard.push(key);
        }
        first
    });
    if first {
        save_kept(daemon);
        service_button(daemon, requester, key);
    }
}

/// The project of the session this chat goes to (CON-215): its dashboard id.
fn project_of(daemon: &Daemon, bound: Option<&str>, open: &[crate::OpenSession]) -> Option<String> {
    let id = bound?;
    let root = open.iter().find(|s| s.id == id).map(|s| s.root.clone()).or_else(|| crate::known::load(&daemon.data_dir.join("daemon")).into_iter().find(|k| k.session == id).map(|k| k.root))?;
    Some(crate::project_dash::id_of_folder(&daemon.data_dir, &root))
}

/// The folder of the session this chat goes to.
fn root_of(daemon: &Daemon, bound: Option<&str>, open: &[crate::OpenSession]) -> Option<String> {
    let id = bound?;
    open.iter().find(|s| s.id == id).map(|s| s.root.clone()).or_else(|| crate::known::load(&daemon.data_dir.join("daemon")).into_iter().find(|k| k.session == id).map(|k| k.root))
}

/// A tunnel chosen by its button (journal#1888). The site's the daemon opens itself, then answers
/// as 📊 Dashboard does; ngrok's goes to the chat's agent as the user's word, since it needs the
/// user's token and domain; Cancel sets up nothing.
fn tunnel_choice(daemon: &Arc<Daemon>, requester: &Requester, key: Key, choice: &str) {
    let host = daemon.conversations();
    let open = host.as_ref().map_or_else(Vec::new, |h| h.open_sessions());
    let bound = daemon.telegram.lock().expect("telegram").as_ref().and_then(|c| c.bound_session(key));
    match choice {
        "site" => {
            let Some(root) = root_of(daemon, bound.as_deref(), &open) else {
                return say(daemon, requester, key, "This chat goes to no session: /switch to one first.", None);
            };
            say(daemon, requester, key, "🌐 Setting up the tunnel through harness-multitool.dev…", None);
            // The site answers within seconds: not on the channel's own loop.
            let daemon = daemon.clone();
            std::thread::spawn(move || {
                let (status, answer) = daemon.tunnel_op("dashboard_tunnel_open", &root, &json!({"kind": "site"}));
                let Some(requester) = daemon.telegram.lock().expect("telegram").as_ref().map(|c| c.request()) else { return };
                let problem = answer["problem"].as_str().or(answer["error"].as_str()).map(str::to_string);
                match (status, problem, answer["url"].as_str().unwrap_or_default().is_empty()) {
                    (200, None, false) => {
                        let open = daemon.conversations().map_or_else(Vec::new, |h| h.open_sessions());
                        let bound = daemon.telegram.lock().expect("telegram").as_ref().and_then(|c| c.bound_session(key));
                        say(&daemon, &requester, key, "🌐 The tunnel is open.", None);
                        dashboard(&daemon, &requester, key, bound.as_deref(), &open);
                    }
                    (_, Some(why), _) => say(&daemon, &requester, key, &format!("🌐 The tunnel did not open: {why}"), None),
                    _ => say(&daemon, &requester, key, "🌐 The site has not answered yet: press 📊 Dashboard again in a moment.", None),
                }
            });
        }
        "ngrok" => {
            let text = "📊 (chosen in Telegram: Dashboard → 🔌 My own ngrok) Set up this project's dashboard tunnel through my own ngrok.";
            match (&host, &bound) {
                (Some(host), Some(session)) if host.deliver_to(session, TELEGRAM_LABEL, text) => {
                    delivered(daemon, &format!("tun-ngrok-{}", now_ms()), session);
                    say(daemon, requester, key, "🔌 Your agent sets it up: it will ask you for your ngrok authtoken and domain.", None);
                }
                _ => {
                    route(daemon, requester, key, &format!("tun-ngrok-{}", now_ms()), TELEGRAM_LABEL, text);
                }
            }
        }
        _ => say(daemon, requester, key, "No tunnel set up.", None),
    }
}

/// 📊 Dashboard (CON-215): the project's dashboard in Telegram, through its tunnel; with none, how
/// to get one. In the private chat a web_app button; in a group or topic, where Telegram allows
/// none, a link to the bot's Direct Link Mini App, or the one-time BotFather steps to make it.
fn dashboard(daemon: &Daemon, requester: &Requester, key: Key, bound: Option<&str>, open: &[crate::OpenSession]) {
    let Some(project) = project_of(daemon, bound, open) else {
        return say(daemon, requester, key, "This chat goes to no session: /switch to one first, and 📊 Dashboard opens its project's dashboard.", None);
    };
    let Some(tunnel) = daemon.tunnel_of(&project) else {
        let shared = shared_cfg(daemon);
        // The choice by a button (journal#1888): the site at once, ngrok through the agent.
        let choices = json!({"inline_keyboard": [
            [{"text": "🌐 Through the site", "callback_data": scope_callback(shared.as_ref(), "tun:site")}, {"text": "🔌 My own ngrok", "callback_data": scope_callback(shared.as_ref(), "tun:ngrok")}],
            [{"text": "✖ Cancel", "callback_data": scope_callback(shared.as_ref(), "tun:cancel")}]
        ]});
        return say(
            daemon,
            requester,
            key,
            "📊 This project's dashboard has no tunnel yet, so it cannot open in Telegram. Which should it have?\n🌐 Through harness-multitool.dev: nothing to install, set up at once.\n🔌 Your own ngrok: your agent sets it up, and asks you for your ngrok token and domain.",
            Some(choices),
        );
    };
    if let Some(problem) = &tunnel.problem {
        return say(daemon, requester, key, &format!("📊 The dashboard's tunnel ({}) has a problem: {problem}\nAsk your agent to look at it (dashboard_tunnel_status).", tunnel.kind), None);
    }
    if tunnel.url.is_empty() {
        return say(daemon, requester, key, "📊 The dashboard's tunnel is still being set up: try again in a moment.", None);
    }
    // A private chat with the bot: a web_app button, which Telegram allows only there.
    if key.0 > 0 {
        let keyboard = json!({"inline_keyboard": [[{"text": "📊 Open the dashboard", "web_app": {"url": tunnel.url}}]]});
        return say(daemon, requester, key, "📊 The project's dashboard, here in Telegram:", Some(keyboard));
    }
    // A group or a topic: the bot's Direct Link Mini App.
    let username = daemon.telegram.lock().expect("telegram").as_ref().and_then(|c| c.kept.username.clone()).or_else(|| match requester.call("getMe", &json!({})) {
        Answer::Result(me) => me["username"].as_str().map(str::to_string),
        _ => None,
    });
    if let Some(name) = &username {
        daemon.with_channel(|c| c.kept.username = Some(name.clone()));
    }
    let site = tunnel.kind == "site";
    let app = daemon.telegram.lock().expect("telegram").as_ref().and_then(|c| c.kept.mini_apps.get(&project).or_else(|| if site { c.kept.mini_apps.get("site") } else { None }).cloned());
    let named = username.as_deref().map(|b| format!(", @{b}")).unwrap_or_default();
    match (username, app) {
        (Some(bot), Some(app)) => {
            let link = if site { format!("https://t.me/{bot}/{app}?startapp={}", tunnel.id) } else { format!("https://t.me/{bot}/{app}") };
            say(daemon, requester, key, "📊 The project's dashboard, as a Mini App:", Some(json!({"inline_keyboard": [[{"text": "📊 Open the dashboard", "url": link}]]})));
        }
        _ => {
            let app_url = if site { "https://harness-multitool.dev/tg".to_string() } else { tunnel.url.clone() };
            say(
                daemon,
                requester,
                key,
                &format!(
                    "📊 The dashboard's tunnel works. One step is left, and only you can do it: in a group or a topic Telegram opens a page only as the bot's own Mini App, which its owner registers once in @BotFather (a bot cannot do it itself). About two minutes:\n\n1. Open @BotFather and send /newapp\n2. Choose this bot{}\n3. Title: Multitool Dashboard\n4. Description: anything, such as Project dashboard\n5. Photo: any picture (640×360 is asked)\n6. GIF: send /empty\n7. Web App URL: {app_url}\n8. Short name: dashboard\n\nThen send here: /miniapp dashboard (or /miniapp and the short name you gave)\nand press 📊 Dashboard again.\n\nWith no setup: in the private chat with the bot 📊 Dashboard opens the page at once.",
                    named
                ),
                None,
            );
            send_mini_app_picture(daemon, requester, key);
        }
    }
}

/// The picture @BotFather asks for a Mini App (640×360): the site's logo, made by
/// tools/miniapp/card.html.
pub const MINI_APP_PICTURE: &[u8] = include_bytes!("../assets/miniapp-640x360.png");

/// The Mini App's picture, sent with its setup steps, to forward to @BotFather at its Photo step.
fn send_mini_app_picture(daemon: &Daemon, requester: &Requester, key: Key) {
    let path = daemon.data_dir.join("telegram").join("miniapp-640x360.png");
    if std::fs::read(&path).ok().as_deref() != Some(MINI_APP_PICTURE) {
        let _ = std::fs::create_dir_all(path.parent().expect("a folder"));
        if std::fs::write(&path, MINI_APP_PICTURE).is_err() {
            return;
        }
    }
    let mut fields = vec![("chat_id", key.0.to_string()), ("caption", "🖼 The Mini App's picture, 640×360: forward it to @BotFather when it asks for a photo.".to_string())];
    if let Some(thread) = key.1 {
        fields.push(("message_thread_id", thread.to_string()));
    }
    let _ = requester.upload("sendPhoto", &fields, "photo", &path);
}

/// The persistent reply keyboard with the one Service button.
fn service_button(daemon: &Daemon, requester: &Requester, key: Key) {
    let keyboard = json!({"keyboard": [[{"text": SERVICE}]], "is_persistent": true, "resize_keyboard": true});
    send_word(daemon, requester, key, "🛠 The harness's controls are under the Service button below.", Some(keyboard));
}

/// The Service button's menu.
/// In Hub mode (CON-239), all `svc:*` callbacks are unscoped so `svc:agents`/`svc:open`/`svc:new`
/// reach every connected daemon and topic-scoped actions (`dashboard`, `whoami`, `reload`,
/// `restart`, `exit`) are handled automatically by whichever daemon owns the topic.
/// In ShortPoll mode, discovery actions (`agents`, `open`, `new`) are also unscoped.
fn service_menu(daemon: &Daemon, requester: &Requester, key: Key) {
    let shared = shared_cfg(daemon);
    let is_hub = matches!(shared.as_ref().map(|s| &s.role), Some(HubRole::Hub { .. }));
    let header = if is_hub {
        "What should the harness do?".to_string()
    } else {
        format!("{}What should the harness do?", node_prefix(shared.as_ref()))
    };
    let rows: Vec<Value> = SERVICE_MENU
        .iter()
        .map(|row| {
            json!(row
                .iter()
                .map(|(text, name)| {
                    let raw = format!("svc:{name}");
                    let cb = if is_hub || matches!(*name, "agents" | "open" | "new") {
                        raw
                    } else {
                        scope_callback(shared.as_ref(), &raw)
                    };
                    json!({"text": text, "callback_data": cb})
                })
                .collect::<Vec<_>>())
        })
        .collect();
    send_word(daemon, requester, key, &header, Some(json!({"inline_keyboard": rows})));
}

fn send_word(daemon: &Daemon, requester: &Requester, key: Key, text: &str, keyboard: Option<Value>) {
    let mut body = json!({"chat_id": key.0, "text": text});
    if let Some(topic) = key.1 {
        body["message_thread_id"] = json!(topic);
    }
    if let Some(keyboard) = keyboard {
        body["reply_markup"] = keyboard;
    }
    let answer = requester.call("sendMessage", &body);
    daemon.with_channel(|c| c.say_error = if let Answer::Failed(message) = answer { Some(message) } else { None });
}

/// What a press decides, by the prefix of its buttons: a plan (CON-161), a protocol to take into
/// work or its result to accept (CON-223), or a tool permission prompt (CON-163 amended).
const ASK_KINDS: [&str; 5] = ["plan", "research", "proto", "protodone", "perm"];

/// Where a kind's message is kept: a plan by its session, as before; the others by kind too.
fn ask_key(kind: &str, session: &str) -> String {
    if kind == "plan" { session.to_string() } else { format!("{kind}:{session}") }
}

/// A question with buttons for the user (`kind` one of [`ASK_KINDS`]): a delegate's plan to
/// approve (CON-161), a protocol (CON-223), or a tool permission request (CON-163 amended), into
/// its session's chat. `title` is the caller's: this runs while the host may hold its windows, so
/// it asks it nothing.
pub(crate) fn ask(daemon: &Daemon, kind: &str, session: &str, title: &str, plan: &str) -> Result<(), String> {
    if !ASK_KINDS.contains(&kind) {
        return Err(format!("no question of kind {kind}"));
    }
    let (requester, target) = {
        let channel = daemon.telegram.lock().expect("telegram");
        let channel = channel.as_ref().ok_or("the Telegram channel is off")?;
        (channel.request(), channel.key_of(session).or(channel.reply_target()))
    };
    let key = target.ok_or("no chat to send the plan to yet")?;
    let plan: String = plan.chars().take(3500).collect();
    let (text, yes_label, no_label) = match kind {
        "research" => (format!("🔬 Исследование агента {title} завершено:\n\n{plan}"), "📋 Перейти к планированию", "✏️ Доработать"),
        "proto" => (format!("📜 Протокол для агента {title} ждёт одобрения:\n\n{plan}"), "✅ Взять в работу", "✖️ Не надо"),
        "protodone" => (format!("📜 Результат протокола у агента {title}:\n\n{plan}"), "✅ Принять", "✏️ Не всё"),
        "perm" => (format!("🔐 Агент {title} запрашивает разрешение:\n\n{plan}"), "✅ Разрешить", "✖️ Отклонить"),
        _ => (format!("📋 План агента {title} ждёт одобрения:\n\n{plan}"), "✅ Одобрить", "✏️ Изменить"),
    };
    let (yes, no) = if kind == "research" {
        (format!("research:p:{session}"), format!("research:n:{session}"))
    } else {
        (format!("{kind}:y:{session}"), format!("{kind}:n:{session}"))
    };
    if yes.len() > 64 {
        say(daemon, &requester, key, &format!("{text}\n\n(Кнопок нет: у этой сессии слишком длинный id. Ответь словами.)"), None);
        return Ok(());
    }
    let keyboard = if kind == "research" {
        let finish = format!("research:f:{session}");
        json!({"inline_keyboard": [[{"text": yes_label, "callback_data": yes}], [{"text": "✅ Завершить исследование", "callback_data": finish}, {"text": no_label, "callback_data": no}]]})
    } else if kind == "plan" {
        let always = format!("plan:a:{session}");
        json!({"inline_keyboard": [[{"text": yes_label, "callback_data": yes}, {"text": "✅ Always", "callback_data": always}, {"text": no_label, "callback_data": no}]]})
    } else if kind == "perm" {
        let always = format!("perm:a:{session}");
        json!({"inline_keyboard": [[{"text": yes_label, "callback_data": yes}, {"text": "🔓 Всегда", "callback_data": always}, {"text": no_label, "callback_data": no}]]})
    } else {
        json!({"inline_keyboard": [[{"text": yes_label, "callback_data": yes}, {"text": no_label, "callback_data": no}]]})
    };
    let mut body = json!({"chat_id": key.0, "text": text, "reply_markup": keyboard});
    if let Some(topic) = key.1 {
        body["message_thread_id"] = json!(topic);
    }
    let sent = waited(|| requester.call("sendMessage", &body))?;
    // Kept, so an answer in the window can say so here (CON-163).
    if let Some(message_id) = sent["message_id"].as_i64() {
        daemon.with_channel(|c| {
            c.plans.insert(ask_key(kind, session), PlanMessage { chat: key.0, message_id, text: text.clone() });
        });
    }
    Ok(())
}

/// A plan's message, once the plan is decided: it says where and how, and has no buttons.
fn close_plan(requester: &Requester, plan: &PlanMessage, outcome: &str) {
    let _ = requester.call("editMessageText", &json!({"chat_id": plan.chat, "message_id": plan.message_id, "text": format!("{}\n\n{outcome}", plan.text), "reply_markup": {"inline_keyboard": []}}));
}

/// A question of `kind` answered in the window (a plan, CON-163; a protocol): its Telegram message
/// follows.
pub(crate) fn ask_done(daemon: &Daemon, kind: &str, session: &str, approved: bool) -> Result<(), String> {
    let (requester, plan) = {
        let mut channel = daemon.telegram.lock().expect("telegram");
        let channel = channel.as_mut().ok_or("the Telegram channel is off")?;
        (channel.request(), channel.plans.remove(&ask_key(kind, session)))
    };
    let Some(plan) = plan else { return Ok(()) };
    let label = match (kind, approved) {
        ("research", true) => "✅ Исследование подтверждено в терминале",
        ("research", false) => "✏️ Исследование отправлено на доработку в терминале",
        ("perm", true) => "✅ Разрешено в терминале",
        ("perm", false) => "✖️ Отклонено в терминале",
        (_, true) => "✅ Одобрено в терминале",
        (_, false) => "✏️ Не одобрено в терминале",
    };
    close_plan(&requester, &plan, label);
    Ok(())
}

/// Notifies Telegram that a plan was auto-approved by per-session Always, with a Reset button (journal#1240).
pub(crate) fn notify_plan_auto(daemon: &Daemon, session: &str, title: &str, plan: &str) -> Result<(), String> {
    let (requester, target) = {
        let channel = daemon.telegram.lock().expect("telegram");
        let channel = channel.as_ref().ok_or("the Telegram channel is off")?;
        (channel.request(), channel.key_of(session).or(channel.reply_target()))
    };
    let key = target.ok_or("no chat to send the plan notice to yet")?;
    let plan: String = plan.chars().take(3500).collect();
    let text = format!("✅ План агента {title} одобрен автоматически (Always для этой сессии):\n\n{plan}");
    let reset_cb = format!("plan:r:{session}");
    let markup = (reset_cb.len() <= 64).then(|| json!({"inline_keyboard": [[{"text": "🔄 Сбросить Always", "callback_data": reset_cb}]]}));
    say(daemon, &requester, key, &text, markup);
    Ok(())
}

/// The agent's reply: to the chat its session is bound to, else that of the last allowed message,
/// else the configured one.
pub(crate) fn send(daemon: &Daemon, text: &str, files: &[PathBuf], session: Option<&str>) -> Result<usize, String> {
    let (requester, target) = {
        let channel = daemon.telegram.lock().expect("telegram");
        let channel = channel.as_ref().ok_or("the Telegram channel is off")?;
        (channel.request(), session.and_then(|id| channel.key_of(id)).or(channel.reply_target()))
    };
    let (chat, thread) = target.ok_or("no chat to reply to yet: nobody allowed has written and no chat is configured")?;
    // Every file is checked before anything goes (CON-159), against the server in use (CON-207).
    let files = check_files(files)?;
    if !requester.local
        && let Some((path, size)) = files.iter().find(|(_, size)| *size > MAX_DOCUMENT)
    {
        return Err(format!(
            "{} is {} MB: Telegram's cloud Bot API takes at most {} MB from a bot; a local Bot API server takes up to {} MB (`multitool telegram server setup`)",
            path.display(),
            size / (1024 * 1024),
            MAX_DOCUMENT / (1024 * 1024),
            crate::bot_server::MAX_LOCAL_DOCUMENT / (1024 * 1024)
        ));
    }
    let chars: Vec<char> = text.chars().collect();
    if chars.is_empty() && files.is_empty() {
        return Err("nothing to send".to_string());
    }
    // A text that fits rides on the first file as its caption; otherwise it goes first, alone.
    let caption = (!files.is_empty() && !chars.is_empty() && chars.len() <= MAX_CAPTION).then(|| text.to_string());
    let mut sent = 0;
    if caption.is_none() {
        for part in chars.chunks(MAX_TEXT) {
            let mut body = json!({"chat_id": chat, "text": part.iter().collect::<String>()});
            if let Some(thread) = thread {
                body["message_thread_id"] = json!(thread);
            }
            waited(|| requester.call("sendMessage", &body))?;
            sent += 1;
        }
    }
    for (i, (path, size)) in files.iter().enumerate() {
        let (method, field) = if as_photo(path, *size) { ("sendPhoto", "photo") } else { ("sendDocument", "document") };
        let mut fields = vec![("chat_id", chat.to_string())];
        if let Some(thread) = thread {
            fields.push(("message_thread_id", thread.to_string()));
        }
        if i == 0
            && let Some(caption) = &caption
        {
            fields.push(("caption", caption.clone()));
        }
        if requester.local && requester.hub_proxy_bearer.is_none() {
            // A local server on this machine reads the file itself, by its path: nothing is held in memory.
            let mut body: serde_json::Map<String, Value> = fields.iter().map(|(k, v)| (k.to_string(), json!(v))).collect();
            let absolute = std::fs::canonicalize(path).map_err(|e| format!("{}: {e}", path.display()))?;
            body.insert(field.to_string(), json!(format!("file://{}", absolute.display())));
            waited(|| requester.call(method, &Value::Object(body.clone())))?;
        } else {
            waited(|| requester.upload(method, &fields, field, path))?;
        }
        sent += 1;
    }
    Ok(sent)
}

/// One call, waiting once if Telegram asks to and the wait is short.
fn waited(mut call: impl FnMut() -> Answer) -> Result<Value, String> {
    let mut answer = call();
    if let Answer::Wait(seconds) = answer {
        if seconds > MAX_SEND_WAIT_S {
            return Err(format!("Telegram asks to wait {seconds} s before sending"));
        }
        std::thread::sleep(Duration::from_secs(seconds));
        answer = call();
    }
    match answer {
        Answer::Result(value) => Ok(value),
        Answer::Wait(seconds) => Err(format!("Telegram asks to wait {seconds} s before sending")),
        Answer::Conflict => Err(CONFLICT_MESSAGE.to_string()),
        Answer::Failed(message) => Err(message),
    }
}

#[cfg(test)]
mod done_tests {
    use super::*;

    /// A window back under a new id of the same process is back; one gone is not.
    #[test]
    fn a_window_back_is_the_same_process_under_a_new_id() {
        let asked = ["conv-100-1".to_string(), "conv-200-1".to_string()];
        let (back, missing) = reloaded(&asked, &["conv-100-9".to_string(), "conv-200-1".to_string()]);
        assert_eq!((back, missing), (vec!["conv-100-1".to_string()], vec!["conv-200-1".to_string()]), "the same id is not back yet");
        assert_eq!(reloaded(&asked, &[]).1.len(), 2);
    }

    #[test]
    fn delayed_ack_watermark_waits_advances_contiguously_and_protects_bursts() {
        let mut seen = vec![(10, 1_000), (11, 25_000), (12, 50_000)];
        // At t=35_000 with delay=30_000: only 10 is aged (>=30s), 11 is 10s old -> offset advances to 11.
        let off = advance_delayed_ack(10, &mut seen, 35_000, 30_000, 3);
        assert_eq!(off, 11);
        assert_eq!(seen, vec![(11, 25_000), (12, 50_000)]);

        // At t=60_000: 11 is 35s old, 12 is 10s old -> offset advances to 12.
        let off = advance_delayed_ack(off, &mut seen, 60_000, 30_000, 2);
        assert_eq!(off, 12);
        assert_eq!(seen, vec![(12, 50_000)]);

        // Burst protection: 80 updates all young -> advances past oldest half so queue never stalls.
        let mut burst: Vec<(i64, u64)> = (100..180).map(|id| (id, 99_000)).collect();
        let off = advance_delayed_ack(100, &mut burst, 100_000, 60_000, 80);
        assert_eq!(off, 140);
        assert_eq!(burst.len(), 40);
        assert_eq!(burst[0].0, 140);
    }

    #[test]
    fn node_scoped_callbacks_route_to_owner_and_detect_other_nodes() {
        let linux = SharedBot {
            node: "codefather-server".into(),
            role: HubRole::ShortPoll { poll_interval_ms: 10_000, ack_delay_s: 60 },
            failover_listen: None,
            advertise_url: None,
            force_master: false,
        };
        let win = SharedBot {
            node: "vlad".into(),
            role: HubRole::ShortPoll { poll_interval_ms: 10_000, ack_delay_s: 60 },
            failover_listen: None,
            advertise_url: None,
            force_master: false,
        };
        let cb = scope_callback(Some(&win), "switch:sess-w");
        assert_eq!(cb, "@vlad:switch:sess-w");
        assert_eq!(unscope_callback(Some(&win), &cb), CallbackTarget::Mine("switch:sess-w"));
        assert_eq!(unscope_callback(Some(&linux), &cb), CallbackTarget::Other { payload: "switch:sess-w" });
        // Single-daemon mode leaves callbacks unscoped.
        assert_eq!(scope_callback(None, "switch:sess-w"), "switch:sess-w");
        assert_eq!(unscope_callback(None, "switch:sess-w"), CallbackTarget::Mine("switch:sess-w"));
    }

    #[test]
    fn resolve_split_brain_target_yields_configured_peer_only() {
        let urls = vec!["ws://192.168.0.102:40726/telegram/hub".to_string(), "ws://192.168.0.105:40726/telegram/hub".to_string()];
        // Configured Peer yields to the first reachable Master Hub.
        assert_eq!(
            resolve_split_brain_target(true, false, &urls, |u| u.contains("192.168.0.102")),
            Some("ws://192.168.0.102:40726/telegram/hub".to_string())
        );
        // Falls through to the second URL when the first is unreachable.
        assert_eq!(
            resolve_split_brain_target(true, false, &urls, |u| u.contains("192.168.0.105")),
            Some("ws://192.168.0.105:40726/telegram/hub".to_string())
        );
        // Returns None when no peer answers.
        assert_eq!(resolve_split_brain_target(true, false, &urls, |_| false), None);
        // Configured Hub and forced Master never yield via this helper.
        assert_eq!(resolve_split_brain_target(false, false, &urls, |_| true), None);
        assert_eq!(resolve_split_brain_target(true, true, &urls, |_| true), None);
    }
}
