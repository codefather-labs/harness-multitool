//! The user's configuration, by profile (CON-120, ADR 0026): `~/.harness/profiles/<name>/profile.toml`
//! holds a profile's settings, `~/.harness/shared.toml` the cross-profile ones, Telegram and voice
//! (CON-124). This process runs on one profile, chosen once at its start with [`select`]; every
//! function here reads and writes that one. `default` always exists. The configuration of before
//! profiles, `<config dir>/harness-multitool/config.toml`, is copied into `default` once and left
//! where it is, for older builds still running (journal#754).

use std::path::PathBuf;

use anyhow::{Context, Result, anyhow};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Graphics {
    /// Ask the terminal when its environment suggests graphics (the default).
    #[default]
    Auto,
    Sixel,
    Kitty,
    Iterm2,
    /// Never draw pictures; text fallbacks only.
    Off,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Terminal {
    #[serde(default)]
    pub graphics: Graphics,
}

/// What a window's conversations do when it leaves (CON-181), as Settings > Behaviour sets it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Behaviour {
    /// On /exit and the Ctrl+C quit: none asks every time; else stop, finish-command,
    /// finish-work or keep.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_exit: Option<String>,
    /// On an accidental loss of the window: one of the four, finish-work when none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_loss: Option<String>,
}

impl Behaviour {
    /// The leave to do on exit without asking, if one is set; an unknown value is said and asks.
    pub fn exit(&self) -> (Option<harness_session::remote::Leave>, Option<String>) {
        match self.on_exit.as_deref() {
            None | Some("ask") => (None, None),
            Some(text) => match harness_session::remote::Leave::parse(text) {
                Some(leave) => (Some(leave), None),
                None => (None, Some(format!("[behaviour] on_exit = {text:?} is none of ask, stop, finish-command, finish-work, keep: the window asks"))),
            },
        }
    }

    /// The leave on an accidental loss; an unknown value is said and finish-work is used.
    pub fn loss(&self) -> (harness_session::remote::Leave, Option<String>) {
        match self.on_loss.as_deref() {
            None => (harness_session::remote::Leave::default(), None),
            Some(text) => match harness_session::remote::Leave::parse(text) {
                Some(leave) => (leave, None),
                None => (harness_session::remote::Leave::default(), Some(format!("[behaviour] on_loss = {text:?} is none of stop, finish-command, finish-work, keep: finish-work is used"))),
            },
        }
    }
}

/// Speech to text: what the settings' page chose. What is downloaded is in the data directory.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Voice {
    /// `whisper` or `parakeet`, none for off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backend: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The input device for the page's test, none for the system's default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_name: Option<String>,
}

impl Voice {
    /// The chosen model, or the engine's first when none of its own is named.
    pub fn chosen(&self) -> Option<harness_speech::Model> {
        let engine = harness_speech::Engine::from_id(self.backend.as_deref()?)?;
        let named = self.model.as_deref().and_then(harness_speech::model).filter(|m| m.engine == engine);
        named.or_else(|| harness_speech::MODELS.into_iter().find(|m| m.engine == engine))
    }
}

/// The Telegram channel: off with no token. The token is the harness's own bot's, better kept in
/// MULTITOOL_TELEGRAM_TOKEN than here. `allowed_users` is who may reach an agent.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Telegram {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    #[serde(default)]
    pub allowed_users: Vec<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    /// The command that opens a terminal window, the multitool command put after it (CON-167);
    /// none: the first of xdg-terminal-exec, ptyxis, gnome-terminal, x-terminal-emulator.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal: Option<String>,
    /// The owner's api_id and api_hash from my.telegram.org, for a local Bot API server
    /// (CON-207). Kept in this file, readable only by its user; never printed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_hash: Option<String>,
    /// Multi-daemon shared-bot mode (CON-238): short-poll `getUpdates(timeout=0)` with delayed
    /// `offset` ACK and strict non-target filtering so several daemons share one bot token.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shared_bot: bool,
    /// Node label shown in discovery menus and encoded in inline button prefixes in `shared_bot`
    /// mode (default: machine hostname).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    /// Short-poll interval in seconds when `shared_bot = true` (default: 10).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poll_interval_secs: Option<u64>,
    /// Seconds an update stays unconfirmed before advancing `offset` in `shared_bot` mode
    /// (default: 60).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ack_delay_secs: Option<u64>,
    /// Master Hub WebSocket listen address (CON-239, e.g. `"0.0.0.0:40726"`): instant long-poll
    /// with fan-out to connected Slave peer daemons.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hub_listen: Option<String>,
    /// Slave Peer WebSocket URL (CON-239, e.g. `"ws://192.168.0.102:40726/telegram/hub"`):
    /// receives Telegram updates from the Master Hub instead of calling `getUpdates`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hub_url: Option<String>,
    /// Optional LAN-reachable WebSocket URL advertised to peers for failover (CON-241).
    /// Auto-detected from local LAN IP + hub port when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hub_advertise: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub terminal: Terminal,
    #[serde(default)]
    pub voice: Voice,
    #[serde(default)]
    pub telegram: Telegram,
    #[serde(default)]
    pub behaviour: Behaviour,
    /// The model and plugins a session runs on: provider, model, budgets, keys (never required
    /// here: keys normally come from the environment).
    #[serde(default)]
    pub session: harness_session::Settings,
}

/// What a profile's file holds: every setting but the cross-profile ones.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct ProfileFile {
    #[serde(default)]
    terminal: Terminal,
    #[serde(default)]
    session: harness_session::Settings,
}

/// What `shared.toml` holds: the same in every profile (CON-124).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct SharedFile {
    /// The profile a bare `multitool` starts on: the one last chosen with Use (CON-127). First, since
    /// TOML puts plain values before tables.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    profile: Option<String>,
    #[serde(default)]
    voice: Voice,
    #[serde(default)]
    telegram: Telegram,
    #[serde(default)]
    behaviour: Behaviour,
}

pub const DEFAULT_PROFILE: &str = "default";
const MAX_NAME: usize = 32;

/// The profile this window runs on; Use in the Profiles tab changes it (CON-121).
static CURRENT: std::sync::RwLock<Option<String>> = std::sync::RwLock::new(None);

/// The user's own Claude Code directory, as the environment named it before this process set its
/// profile's: noted once, at the start (CON-126).
static USERS_CLAUDE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// `CLAUDE_CONFIG_DIR` as the environment had it at the start, if it had it.
static USERS_CLAUDE_VAR: std::sync::OnceLock<Option<std::ffi::OsString>> = std::sync::OnceLock::new();
/// `CODEX_HOME` as this process found it, the user's own Codex folder when set (journal#913).
static USERS_CODEX_VAR: std::sync::OnceLock<Option<std::ffi::OsString>> = std::sync::OnceLock::new();
/// `MULTITOOL_AGY_GEMINI_DIR` as this process found it, the user's own Gemini folder when set.
static USERS_AGY_VAR: std::sync::OnceLock<Option<std::ffi::OsString>> = std::sync::OnceLock::new();
/// `MULTITOOL_OPENCODE_DIR` as this process found it, the user's own OpenCode folder when set.
static USERS_OPENCODE_VAR: std::sync::OnceLock<Option<std::ffi::OsString>> = std::sync::OnceLock::new();

/// The user's own `CLAUDE_CONFIG_DIR`, `CODEX_HOME`, `MULTITOOL_AGY_GEMINI_DIR` and
/// `MULTITOOL_OPENCODE_DIR`, as the first multitool of a chain found them, empty when unset (journal#1025).
pub const OWN_CLAUDE_VAR: &str = "MULTITOOL_OWN_CLAUDE_CONFIG_DIR";
pub const OWN_CODEX_VAR: &str = "MULTITOOL_OWN_CODEX_HOME";
pub const OWN_AGY_VAR: &str = "MULTITOOL_OWN_AGY_GEMINI_DIR";
pub const OWN_OPENCODE_VAR: &str = "MULTITOOL_OWN_OPENCODE_DIR";

/// The user's own value: the marker when there is one (empty: none), else the plain variable.
/// A folder inside the harness's own profiles (`profiles`) is a profile's, never the user's: a
/// multitool from before the markers set it, and its children inherited it.
pub fn own_value(marker: Option<std::ffi::OsString>, plain: Option<std::ffi::OsString>, profiles: &std::path::Path) -> Option<std::ffi::OsString> {
    let own = match marker {
        Some(m) => Some(m),
        None => plain,
    };
    let a_profiles = |v: &std::ffi::OsString| !profiles.as_os_str().is_empty() && std::path::Path::new(v).starts_with(profiles);
    own.filter(|v| !v.is_empty() && !a_profiles(v))
}

fn profiles_root() -> PathBuf {
    root().map(|r| r.join("profiles")).unwrap_or_default()
}

fn own_var(marker: &str, plain: &str) -> Option<std::ffi::OsString> {
    own_value(std::env::var_os(marker), std::env::var_os(plain), &profiles_root())
}

/// The markers to set before this process sets its profile's variables: the ones not set yet,
/// with the value the environment has now (journal#1025).
pub fn own_markers() -> Vec<(&'static str, std::ffi::OsString)> {
    [
        (OWN_CLAUDE_VAR, "CLAUDE_CONFIG_DIR"),
        (OWN_CODEX_VAR, "CODEX_HOME"),
        (OWN_AGY_VAR, harness_backend_agy::GEMINI_DIR_VAR),
        (OWN_OPENCODE_VAR, harness_backend_opencode::OPENCODE_DIR_VAR),
    ]
        .into_iter()
        .filter(|(marker, _)| std::env::var_os(marker).is_none())
        .map(|(marker, plain)| (marker, own_value(None, std::env::var_os(plain), &profiles_root()).unwrap_or_default()))
        .collect()
}

/// Whether the profiles' root is the user's own, not one set apart by MULTITOOL_HOME.
fn root_is_users() -> bool {
    std::env::var_os("MULTITOOL_HOME").is_none_or(|d| d.is_empty())
}

/// Where every profile and the shared settings live: `~/.harness`, or `MULTITOOL_HOME` when it is
/// set, which tests use so they never touch the user's own (journal#751).
pub fn root() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os("MULTITOOL_HOME").filter(|d| !d.is_empty()) {
        return Ok(PathBuf::from(dir));
    }
    Ok(dirs::home_dir().ok_or_else(|| anyhow!("this OS reports no home directory"))?.join(".harness"))
}

/// The configuration file of before profiles, read only to move it into `default`.
fn old_path() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("harness-multitool").join("config.toml"))
}

/// A profile's name, if it may be one: lowercase letters, digits and `-`, at most 32 (CON-120).
pub fn check_name(name: &str) -> Result<()> {
    let fits = !name.is_empty() && name.len() <= MAX_NAME && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    if fits { Ok(()) } else { Err(anyhow!("a profile's name is lowercase letters, digits and -, at most {MAX_NAME}: {name:?} is not")) }
}

/// The profile this window runs on.
pub fn current() -> String {
    CURRENT.read().ok().and_then(|c| c.clone()).unwrap_or_else(|| DEFAULT_PROFILE.to_string())
}

/// Moves this window onto another profile (CON-121): what it saves and loads from now on is that
/// profile's. Its sessions are moved by the caller, tabs already started staying where they are.
pub fn switch(name: &str) -> Result<()> {
    check_name(name)?;
    if !list()?.iter().any(|n| n == name) {
        return Err(anyhow!("no profile {name:?}"));
    }
    *CURRENT.write().map_err(|_| anyhow!("the profile lock is poisoned"))? = Some(name.to_string());
    Ok(())
}

/// Runs this process on `name`, once, at its start. An unknown name is refused with the names
/// there are (CON-121).
pub fn select(name: &str) -> Result<()> {
    let root = root()?;
    ensure(&root, old_path().as_deref())?;
    // The ChatGPT credential of before profiles becomes default's, by the owner's word (journal#762),
    // only on the user's own root: one set apart by MULTITOOL_HOME has no "before" (journal#771).
    if root_is_users()
        && let Ok(data) = data_dir()
    {
        move_chatgpt(&data.join("auth").join("chatgpt"), &root.join("profiles").join(DEFAULT_PROFILE).join("chatgpt"), |a, b| std::fs::rename(a, b))?;
    }
    check_name(name)?;
    let names = list_in(&root)?;
    if !names.iter().any(|n| n == name) {
        return Err(anyhow!("no profile {name:?}; the profiles are: {}", names.join(", ")));
    }
    let _ = USERS_CLAUDE.set(users_claude_dir()?);
    let _ = USERS_CLAUDE_VAR.set(own_var(OWN_CLAUDE_VAR, "CLAUDE_CONFIG_DIR"));
    let _ = USERS_CODEX_VAR.set(own_var(OWN_CODEX_VAR, "CODEX_HOME"));
    let _ = USERS_AGY_VAR.set(own_var(OWN_AGY_VAR, harness_backend_agy::GEMINI_DIR_VAR));
    let _ = USERS_OPENCODE_VAR.set(own_var(OWN_OPENCODE_VAR, harness_backend_opencode::OPENCODE_DIR_VAR));
    *CURRENT.write().map_err(|_| anyhow!("the profile lock is poisoned"))? = Some(name.to_string());
    Ok(())
}

/// The profiles there are, `default` first, then by name.
pub fn list() -> Result<Vec<String>> {
    let root = root()?;
    ensure(&root, old_path().as_deref())?;
    list_in(&root)
}

fn list_in(root: &std::path::Path) -> Result<Vec<String>> {
    let dir = root.join("profiles");
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .with_context(|| format!("reading {}", dir.display()))?
        .filter_map(|e| e.ok())
        .filter(|e| e.path().join("profile.toml").is_file())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| check_name(n).is_ok())
        .collect();
    names.sort_by_key(|n| (n != DEFAULT_PROFILE, n.clone()));
    Ok(names)
}

/// Where this process's profile keeps its ChatGPT credential (CON-122), `default`'s included.
pub fn chatgpt_dir() -> Result<PathBuf> {
    Ok(profile_dir(&current())?.join("chatgpt"))
}

/// A profile's Claude Code configuration directory: its own login, and through its `projects`
/// link the user's transcripts (CON-126).
pub fn claude_dir(name: &str) -> Result<PathBuf> {
    Ok(profile_dir(name)?.join("claude"))
}

/// The user's own Claude Code directory, where plain `claude` keeps its transcripts: the
/// environment's `CLAUDE_CONFIG_DIR` as this process found it, else `~/.claude`.
pub fn users_claude_dir() -> Result<PathBuf> {
    if let Some(dir) = USERS_CLAUDE.get() {
        return Ok(dir.clone());
    }
    if let Some(dir) = own_var(OWN_CLAUDE_VAR, "CLAUDE_CONFIG_DIR") {
        return Ok(PathBuf::from(dir));
    }
    Ok(dirs::home_dir().ok_or_else(|| anyhow!("this OS reports no home directory"))?.join(".claude"))
}

/// A profile's Codex folder (its CODEX_HOME): its own sign-in, and through its `sessions` link the
/// user's Codex sessions, so a conversation is the same under every profile (journal#913, CON-126).
pub fn codex_dir(name: &str) -> Result<PathBuf> {
    Ok(profile_dir(name)?.join("codex"))
}

/// The user's own Codex folder: `CODEX_HOME` as this process found it, else `~/.codex`.
pub fn users_codex_dir() -> Result<PathBuf> {
    // Noted at the start: the user had one, or none (then not the profile's, set since).
    if let Some(noted) = USERS_CODEX_VAR.get() {
        return match noted {
            Some(dir) => Ok(PathBuf::from(dir)),
            None => Ok(dirs::home_dir().ok_or_else(|| anyhow!("this OS reports no home directory"))?.join(".codex")),
        };
    }
    if let Some(dir) = own_var(OWN_CODEX_VAR, "CODEX_HOME") {
        return Ok(PathBuf::from(dir));
    }
    Ok(dirs::home_dir().ok_or_else(|| anyhow!("this OS reports no home directory"))?.join(".codex"))
}

/// A profile's Antigravity Gemini folder: its own settings, and through links in `antigravity-cli`
/// and `config` the user's conversations and customizations (ADR 0033, CON-126, CON-145).
#[allow(dead_code)]
pub fn agy_dir(name: &str) -> Result<PathBuf> {
    Ok(profile_dir(name)?.join("agy"))
}

/// The user's own Antigravity Gemini folder: `MULTITOOL_AGY_GEMINI_DIR` as this process found it,
/// else `~/.gemini`.
#[allow(dead_code)]
pub fn users_agy_dir() -> Result<PathBuf> {
    if let Some(noted) = USERS_AGY_VAR.get() {
        return match noted {
            Some(dir) => Ok(PathBuf::from(dir)),
            None => Ok(dirs::home_dir().ok_or_else(|| anyhow!("this OS reports no home directory"))?.join(".gemini")),
        };
    }
    if let Some(dir) = own_var(OWN_AGY_VAR, harness_backend_agy::GEMINI_DIR_VAR) {
        return Ok(PathBuf::from(dir));
    }
    Ok(dirs::home_dir().ok_or_else(|| anyhow!("this OS reports no home directory"))?.join(".gemini"))
}

/// Makes a profile's Antigravity Gemini folder, sharing `conversations` (and existing `annotations`,
/// `brain`, `presence`) under `antigravity-cli/` and customizations under `config/`.
#[allow(dead_code)]
pub fn prepare_agy(dir: &std::path::Path, users: &std::path::Path) -> Result<()> {
    private_dir(dir)?;
    let (app_dir, users_app) = (dir.join("antigravity-cli"), users.join("antigravity-cli"));
    let (cfg_dir, users_cfg) = (dir.join("config"), users.join("config"));
    private_dir(&app_dir)?;
    private_dir(&cfg_dir)?;
    let conv_link = app_dir.join("conversations");
    if std::fs::symlink_metadata(&conv_link).is_err() {
        let target = users_app.join("conversations");
        std::fs::create_dir_all(&target).with_context(|| format!("making {}", target.display()))?;
        #[cfg(unix)]
        let made = std::os::unix::fs::symlink(&target, &conv_link);
        #[cfg(windows)]
        let made = std::os::windows::fs::symlink_dir(&target, &conv_link);
        made.with_context(|| format!("linking {} to {}", conv_link.display(), target.display()))?;
    }
    share(&app_dir, &users_app, AGY_APP_SHARED)?;
    share(&cfg_dir, &users_cfg, AGY_CONFIG_SHARED)?;
    share_settings(&app_dir, &users_app)
}

/// A profile's OpenCode folder for isolated XDG state when requested (CON-145, CON-236).
#[allow(dead_code)]
pub fn opencode_dir(name: &str) -> Result<PathBuf> {
    Ok(profile_dir(name)?.join("opencode"))
}

/// The OpenCode (`opencode`) program a profile runs: its `opencode` row's `binary`, else `opencode`.
pub fn opencode_binary(c: &Config) -> String {
    c.session
        .providers
        .values()
        .find(|row| row["kind"] == harness_backend_opencode::NAME)
        .and_then(|row| row["binary"].as_str())
        .unwrap_or("opencode")
        .to_string()
}

/// Whether `opencode` is installed and runnable on PATH (or at the configured path).
#[allow(dead_code)]
pub fn opencode_installed(binary: &str) -> bool {
    let mut command = std::process::Command::new(harness_platform_native::scope::program_path(binary));
    harness_platform_native::no_window(&mut command);
    command
        .arg("--version")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    command.status().is_ok_and(|s| s.success())
}

/// The Antigravity (`agy`) program a profile runs: its `agy` row's `binary`, else `agy`.
pub fn agy_binary(c: &Config) -> String {
    c.session
        .providers
        .values()
        .find(|row| row["kind"] == harness_backend_agy::NAME)
        .and_then(|row| row["binary"].as_str())
        .unwrap_or("agy")
        .to_string()
}

/// Whether Antigravity (`agy`) is installed and signed in, from `<binary> login --status`, with its
/// account summary (`email (Google OAuth)`): `None` when `agy` cannot be run.
pub fn agy_account(binary: &str) -> Option<(bool, Option<String>)> {
    let mut command = std::process::Command::new(harness_platform_native::scope::program_path(binary));
    harness_platform_native::no_window(&mut command);
    command.args(["login", "--status"]).stdin(std::process::Stdio::null());
    let out = command.output().ok()?;
    let combined = format!("{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    Some(harness_backend_agy::parse_login_status(out.status.success(), &combined))
}

/// Whether Antigravity (`agy`) is signed in: the yes or no of [`agy_account`].
#[cfg(test)]
pub fn agy_signed_in(binary: &str) -> Option<bool> {
    agy_account(binary).map(|(signed, _)| signed)
}

/// Makes a profile's Codex folder, with `sessions` a link to the user's Codex sessions when it has
/// none; the user's `sessions` is made if it is not there yet. A `sessions` already in the profile,
/// link or folder, is left as it is.
pub fn prepare_codex(dir: &std::path::Path, users: &std::path::Path) -> Result<()> {
    private_dir(dir)?;
    let link = dir.join("sessions");
    if std::fs::symlink_metadata(&link).is_err() {
        let target = users.join("sessions");
        std::fs::create_dir_all(&target).with_context(|| format!("making {}", target.display()))?;
        #[cfg(unix)]
        let made = std::os::unix::fs::symlink(&target, &link);
        #[cfg(windows)]
        let made = std::os::windows::fs::symlink_dir(&target, &link);
        made.with_context(|| format!("linking {} to {}", link.display(), target.display()))?;
    }
    // The user's Codex setup in every profile; its auth.json stays the profile's own (CON-145).
    share(dir, users, CODEX_SHARED)
}

/// Whether a Codex folder is signed in, by the unmodified `codex login status` (exit 0 when it is);
/// None when the program cannot be run. Nothing of its answer but that is kept.
pub fn codex_signed_in(binary: &str, dir: &std::path::Path) -> Option<bool> {
    let mut command = std::process::Command::new(harness_platform_native::scope::program_path(binary));
    harness_platform_native::no_window(&mut command);
    command.args(["login", "status"]).env("CODEX_HOME", dir).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    command.status().ok().map(|s| s.success())
}

/// The Codex program a profile runs: its codex row's `binary`, else `codex`.
pub fn codex_binary(c: &Config) -> String {
    c.session.providers.values().find(|row| row["kind"] == "codex").and_then(|row| row["binary"].as_str()).unwrap_or("codex").to_string()
}

/// Makes a profile's Claude Code directory, with `projects` a link to the user's transcripts when
/// it has none. A `projects` already there, link or folder, is left as it is; nothing is made in
/// the user's own directory (CON-126).
pub fn prepare_claude(dir: &std::path::Path, users: &std::path::Path) -> Result<()> {
    private_dir(dir)?;
    let link = dir.join("projects");
    if std::fs::symlink_metadata(&link).is_err() {
        let target = users.join("projects");
        #[cfg(unix)]
        let made = std::os::unix::fs::symlink(&target, &link);
        #[cfg(windows)]
        let made = std::os::windows::fs::symlink_dir(&target, &link);
        made.with_context(|| format!("linking {} to {}", link.display(), target.display()))?;
    }
    // What the user set up in Claude Code works in every profile; its login does not cross (CON-145).
    share(dir, users, CLAUDE_SHARED)?;
    share_settings(dir, users)
}

/// What of the user's own Claude Code folder a profile's links to (CON-145).
pub const CLAUDE_SHARED: &[&str] = &["plugins", "skills", "agents", "commands", "hooks", "rules", "CLAUDE.md"];
/// What of the user's own Codex folder a profile's links to (CON-145). Its auth.json never.
pub const CODEX_SHARED: &[&str] = &["config.toml", "plugins", "skills", "prompts", "AGENTS.md"];
/// What of the user's own `~/.gemini/antigravity-cli` a profile's links to (CON-126, CON-145).
#[allow(dead_code)]
pub const AGY_APP_SHARED: &[&str] = &["conversations", "annotations", "brain", "presence"];
/// What of the user's own `~/.gemini/config` a profile's links to (CON-145).
#[allow(dead_code)]
pub const AGY_CONFIG_SHARED: &[&str] = &["mcp_config.json", "plugins", "skills", "GEMINI.md", "AGENTS.md", "config.json"];
/// The keys of Claude Code's settings.json that can carry a login or credentials: a profile keeps
/// its own (CON-145, CON-56).
pub const LOGIN_KEYS: &[&str] = &["env", "apiKeyHelper", "awsAuthRefresh", "awsCredentialExport", "otelHeadersHelper", "forceLoginMethod", "forceLoginOrgUUID"];
/// The variable that tells a window's daemon where the user's own `.claude.json` is.
pub const USERS_CLAUDE_JSON_VAR: &str = "MULTITOOL_USERS_CLAUDE_JSON";

/// The user's own `.claude.json`, where Claude Code keeps their MCP servers: in their
/// CLAUDE_CONFIG_DIR when they set one, else in the home folder.
pub fn users_claude_json() -> Result<PathBuf> {
    let own = USERS_CLAUDE_VAR.get().cloned().unwrap_or_else(|| own_var(OWN_CLAUDE_VAR, "CLAUDE_CONFIG_DIR"));
    match own {
        Some(dir) => Ok(PathBuf::from(dir).join(".claude.json")),
        None => Ok(dirs::home_dir().ok_or_else(|| anyhow!("this OS reports no home directory"))?.join(".claude.json")),
    }
}

/// Links each of `names` that the user has in `users` from `dir`. What `dir` had there of its own
/// is moved aside, never deleted; a link already right is left (CON-145).
pub fn share(dir: &std::path::Path, users: &std::path::Path, names: &[&str]) -> Result<()> {
    if dir.canonicalize().ok().is_some_and(|d| users.canonicalize().ok().is_some_and(|u| u == d)) {
        return Ok(());
    }
    for name in names {
        let target = users.join(name);
        let Ok(meta) = std::fs::metadata(&target) else { continue };
        let link = dir.join(name);
        match std::fs::symlink_metadata(&link) {
            Ok(m) if m.file_type().is_symlink() && std::fs::read_link(&link).is_ok_and(|to| to == target) => continue,
            Ok(_) => {
                let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
                let aside = dir.join(format!("{name}.before-link-{secs}"));
                std::fs::rename(&link, &aside).with_context(|| format!("moving {} aside to {}", link.display(), aside.display()))?;
            }
            Err(_) => {}
        }
        #[cfg(unix)]
        let made = std::os::unix::fs::symlink(&target, &link);
        #[cfg(windows)]
        let made = if meta.is_dir() { std::os::windows::fs::symlink_dir(&target, &link) } else { std::os::windows::fs::symlink_file(&target, &link) };
        let _ = &meta;
        made.with_context(|| format!("linking {} to {}", link.display(), target.display()))?;
    }
    Ok(())
}

/// The user's settings.json in a profile's folder, without the keys that can carry a login. A copy,
/// not a link: the profile's own login settings stay its own. While the profile's file is what was
/// last written here it follows the user's; once changed in the profile it keeps its own and only
/// gains the keys it lacks (CON-145).
pub fn share_settings(dir: &std::path::Path, users: &std::path::Path) -> Result<()> {
    if dir.canonicalize().ok().is_some_and(|d| users.canonicalize().ok().is_some_and(|u| u == d)) {
        return Ok(());
    }
    let Some(serde_json::Value::Object(mut user)) = std::fs::read_to_string(users.join("settings.json")).ok().and_then(|t| serde_json::from_str(&t).ok()) else { return Ok(()) };
    user.retain(|key, _| !LOGIN_KEYS.contains(&key.as_str()));
    let (path, record) = (dir.join("settings.json"), dir.join(".harness-settings.json"));
    let current = std::fs::read_to_string(&path).ok();
    let last = std::fs::read_to_string(&record).ok();
    let fresh = serde_json::to_string_pretty(&serde_json::Value::Object(user.clone()))?;
    match current {
        Some(current) if Some(&current) != last.as_ref() => {
            // Changed in the profile: its own stays, the user's keys it lacks are added.
            let Ok(serde_json::Value::Object(mut own)) = serde_json::from_str::<serde_json::Value>(&current) else { return Ok(()) };
            let before = own.len();
            for (key, value) in user {
                own.entry(key).or_insert(value);
            }
            if own.len() != before {
                write_private(&path, &serde_json::to_string_pretty(&serde_json::Value::Object(own))?)?;
            }
        }
        _ => {
            write_private(&path, &fresh)?;
            write_private(&record, &fresh)?;
        }
    }
    Ok(())
}

/// The Claude Code program a profile runs: its delegate row's `binary`, else `claude`.
pub fn claude_binary(c: &Config) -> String {
    c.session.providers.values().find(|row| row["kind"] == "claude-code").and_then(|row| row["binary"].as_str()).unwrap_or("claude").to_string()
}

/// Who a Claude Code directory is signed in as: the account's email and plan, to show which it is
/// (CON-123, journal#808). Nothing else of `claude auth status` is kept.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ClaudeAccount {
    pub signed_in: bool,
    pub email: Option<String>,
    pub plan: Option<String>,
}

/// The account of a Claude Code directory, from `claude auth status --json`; None when the program
/// cannot be run or answers nothing readable.
pub fn claude_account(binary: &str, dir: &std::path::Path) -> Option<ClaudeAccount> {
    let mut command = std::process::Command::new(harness_platform_native::scope::program_path(binary));
    harness_platform_native::no_window(&mut command);
    command.args(["auth", "status", "--json"]).stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("CLAUDE") {
            command.env_remove(name);
        }
    }
    let out = command.env("CLAUDE_CONFIG_DIR", dir).output().ok()?;
    let answer: serde_json::Value = serde_json::from_slice(&out.stdout).ok()?;
    let text = |key: &str| answer[key].as_str().filter(|v| !v.is_empty()).map(str::to_string);
    Some(ClaudeAccount { signed_in: answer["loggedIn"].as_bool()?, email: text("email"), plan: text("subscriptionType") })
}

/// Whether a Claude Code directory is signed in: the yes or no of [`claude_account`].
pub fn claude_signed_in(binary: &str, dir: &std::path::Path) -> Option<bool> {
    claude_account(binary, dir).map(|a| a.signed_in)
}

/// The account in words, for the screen: `email (plan)`, or none when not signed in.
pub fn claude_account_words(account: &ClaudeAccount) -> Option<String> {
    account.signed_in.then(|| match (&account.email, &account.plan) {
        (Some(email), Some(plan)) => format!("{email} ({plan})"),
        (Some(email), None) => email.clone(),
        _ => "signed in".to_string(),
    })
}

static CLAUDE_NOTE: std::sync::RwLock<Option<String>> = std::sync::RwLock::new(None);

/// What the status line says of this window's Claude Code login, if anything.
pub fn claude_note() -> Option<String> {
    CLAUDE_NOTE.read().ok().and_then(|n| n.clone())
}

/// A profile's sign-in folders, by the variable each is read from.
pub type SignInVars = Vec<(&'static str, PathBuf)>;

/// What this window's sessions must see of its profile: the folders of its sign-ins, by the
/// variables the delegate and the auth plugin read (CON-122). Paths only, never a credential.
/// `default` runs on the user's own Claude Code directory until its own is signed in (CON-120);
/// every other profile always runs on its own. The note says where Claude Code runs when that is
/// not the profile's own.
pub fn sign_in_vars(name: &str) -> Result<(SignInVars, Option<String>)> {
    let mut vars = vec![(harness_session::CHATGPT_DIR_VAR, profile_dir(name)?.join("chatgpt"))];
    // Where the user's own MCP servers are, for a delegate on a profile's own folder (CON-145).
    if let Ok(json) = users_claude_json() {
        vars.push((USERS_CLAUDE_JSON_VAR, json));
    }
    // Codex as Claude Code (journal#913): every profile on its own folder, default on the user's own
    // until default's is signed in.
    // Nothing is made for a user who has no Codex and no profile using it.
    let codex = codex_dir(name)?;
    let users_codex = users_codex_dir()?;
    let uses_codex = load_profile(name).is_ok_and(|c| c.session.providers.values().any(|row| row["kind"] == "codex"));
    if (uses_codex || users_codex.is_dir()) && prepare_codex(&codex, &users_codex).is_ok() {
        let own = name != DEFAULT_PROFILE || uses_codex && load_profile(name).is_ok_and(|c| codex_signed_in(&codex_binary(&c), &codex) == Some(true));
        if own {
            vars.push(("CODEX_HOME", codex));
        }
    }
    // Antigravity (`agy`) authenticates via the OS keyring rather than a credential file inside
    // `~/.gemini`, so every profile shares the user's own `~/.gemini/antigravity-cli` directly
    // unless `MULTITOOL_AGY_GEMINI_DIR` / `MULTITOOL_AGY_DIR` was explicitly set by the caller.
    let dir = claude_dir(name)?;
    let users = users_claude_dir()?;
    if let Err(e) = prepare_claude(&dir, &users) {
        return Ok((vars, Some(format!("Claude on {} ({e:#})", users.display()))));
    }
    if name == DEFAULT_PROFILE {
        let c = load_profile(name)?;
        let uses_claude = c.session.providers.values().any(|row| row["kind"] == "claude-code");
        if !(uses_claude && claude_signed_in(&claude_binary(&c), &dir) == Some(true)) {
            return Ok((vars, Some(format!("Claude on {} until default signs in", users.display()))));
        }
    }
    vars.push(("CLAUDE_CONFIG_DIR", dir));
    Ok((vars, None))
}

/// The same for this window's profile, its note kept for the status line.
pub fn sign_in_environment() -> Result<Vec<(&'static str, PathBuf)>> {
    let (vars, note) = sign_in_vars(&current())?;
    if let Ok(mut held) = CLAUDE_NOTE.write() {
        *held = note;
    }
    Ok(vars)
}

/// A window's environment on another profile: this process's, with the user's own Claude Code
/// directory as it was found at the start and that profile's sign-in folders over it.
pub fn environment_for(base: std::collections::BTreeMap<String, String>, name: &str) -> Result<std::collections::BTreeMap<String, String>> {
    let mut env = base;
    env.remove("CLAUDE_CONFIG_DIR");
    env.remove(harness_session::CHATGPT_DIR_VAR);
    // The start may have set it for the profile it began on; the user's own value goes back.
    env.remove("CODEX_HOME");
    env.remove(harness_backend_agy::GEMINI_DIR_VAR);
    env.remove(harness_backend_agy::conversations::AGY_DIR_VAR);
    env.remove(harness_backend_opencode::OPENCODE_DIR_VAR);
    if let Some(Some(own)) = USERS_CODEX_VAR.get() {
        env.insert("CODEX_HOME".to_string(), own.to_string_lossy().into_owned());
    }
    if let Some(Some(own)) = USERS_AGY_VAR.get() {
        let own_path = PathBuf::from(own);
        env.insert(harness_backend_agy::GEMINI_DIR_VAR.to_string(), own_path.to_string_lossy().into_owned());
        env.insert(harness_backend_agy::conversations::AGY_DIR_VAR.to_string(), own_path.join("antigravity-cli").to_string_lossy().into_owned());
    }
    if let Some(Some(own)) = USERS_OPENCODE_VAR.get() {
        env.insert(harness_backend_opencode::OPENCODE_DIR_VAR.to_string(), own.to_string_lossy().into_owned());
    }
    if let Some(Some(own)) = USERS_CLAUDE_VAR.get() {
        env.insert("CLAUDE_CONFIG_DIR".to_string(), own.to_string_lossy().into_owned());
    }
    for (var, dir) in sign_in_environment_named(name)? {
        env.insert(var.to_string(), dir.to_string_lossy().into_owned());
    }
    Ok(env)
}

fn sign_in_environment_named(name: &str) -> Result<Vec<(&'static str, PathBuf)>> {
    let (vars, note) = sign_in_vars(name)?;
    if let Ok(mut held) = CLAUDE_NOTE.write() {
        *held = note;
    }
    Ok(vars)
}

/// Deletes a profile (CON-125): not `default`, not the one this window runs on. Its Claude Code is
/// signed out by its own `claude auth logout` first, then its folder goes; the user's own Claude
/// Code store is not in it, only a link to it.
pub fn delete(name: &str) -> Result<()> {
    check_name(name)?;
    if name == DEFAULT_PROFILE {
        return Err(anyhow!("default is always there and cannot be deleted"));
    }
    if name == current() {
        return Err(anyhow!("this window runs on {name}: Use another first"));
    }
    let dir = profile_dir(name)?;
    if !dir.join("profile.toml").is_file() {
        return Err(anyhow!("no profile {name:?}"));
    }
    let claude = dir.join("claude");
    let binary = load_profile(name).map(|c| claude_binary(&c)).unwrap_or_else(|_| "claude".to_string());
    if claude_signed_in(&binary, &claude) == Some(true) {
        let mut command = std::process::Command::new(harness_platform_native::scope::program_path(&binary));
        harness_platform_native::no_window(&mut command);
        command.args(["auth", "logout"]).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        for (var, _) in std::env::vars_os() {
            if var.to_string_lossy().starts_with("CLAUDE") {
                command.env_remove(var);
            }
        }
        let _ = command.env("CLAUDE_CONFIG_DIR", &claude).status();
    }
    // The link is removed as a link: what it points at, the user's transcripts, stays.
    let _ = std::fs::remove_file(claude.join("projects"));
    std::fs::remove_dir_all(&dir).with_context(|| format!("removing {}", dir.display()))
}

/// A line of the Profiles tab.
pub struct ProfileLine {
    pub name: String,
    /// What its adapter signs in to: `claude-code`, `agy`, `chatgpt` (a plan), or `key`.
    pub kind: String,
    /// The Claude account it is signed in as, in words (journal#808).
    pub claude_account: Option<String>,
    pub provider: String,
    pub model: String,
    pub claude: Option<bool>,
    pub chatgpt: bool,
    pub agy: Option<bool>,
    pub agy_account: Option<String>,
}

/// What a profile's chosen adapter signs in to.
pub fn sign_in_kind(session: &harness_session::Settings) -> String {
    let id = session.provider.as_str();
    if session.providers.get(id).is_some_and(|row| row["kind"] == "claude-code") {
        "claude-code".to_string()
    } else if session.providers.get(id).is_some_and(|row| row["kind"] == harness_backend_agy::NAME) {
        "agy".to_string()
    } else if session.providers.get(id).is_some_and(|row| row["kind"] == harness_backend_opencode::NAME) {
        "opencode".to_string()
    } else if id == "chatgpt" || session.auth.get(id).is_some_and(|a| a["oauth"] == "chatgpt") {
        "chatgpt".to_string()
    } else {
        "key".to_string()
    }
}

/// Every profile, for the Profiles tab and `profile list`.
pub fn overview() -> Result<Vec<ProfileLine>> {
    let mut lines = Vec::new();
    for name in list()? {
        let c = load_profile(&name)?;
        let account = claude_account(&claude_binary(&c), &claude_dir(&name)?);
        let claude = account.as_ref().map(|a| a.signed_in);
        let claude_account = account.as_ref().and_then(claude_account_words);
        let chatgpt = harness_auth_chatgpt::status(&harness_auth_chatgpt::Store::at(&profile_dir(&name)?.join("chatgpt"))).0;
        let (agy, agy_account) = match agy_account(&agy_binary(&c)) {
            Some((signed, acc)) => (Some(signed), acc),
            None => (None, None),
        };
        let kind = sign_in_kind(&c.session);
        lines.push(ProfileLine { name, kind, claude_account, provider: c.session.provider, model: c.session.model, claude, chatgpt, agy, agy_account });
    }
    Ok(lines)
}

/// A profile's folder.
pub fn profile_dir(name: &str) -> Result<PathBuf> {
    check_name(name)?;
    Ok(root()?.join("profiles").join(name))
}

/// Makes a new profile, entirely clean (CON-125): the built-in defaults, no key, no sign-in, and an
/// empty Claude Code directory of its own.
pub fn create(name: &str) -> Result<PathBuf> {
    let root = root()?;
    ensure(&root, old_path().as_deref())?;
    let dir = create_in(&root, name)?;
    // Its Claude Code sees the user's transcripts from the start (CON-126); if the link cannot be
    // made now, the profile's first start says so.
    let _ = prepare_claude(&dir.join("claude"), &users_claude_dir()?);
    if users_codex_dir()?.is_dir() {
        let _ = prepare_codex(&dir.join("codex"), &users_codex_dir()?);
    }
    Ok(dir)
}

fn create_in(root: &std::path::Path, name: &str) -> Result<PathBuf> {
    check_name(name)?;
    let dir = root.join("profiles").join(name);
    if dir.exists() {
        return Err(anyhow!("a profile {name:?} is there already"));
    }
    private_dir(&dir)?;
    private_dir(&dir.join("claude"))?;
    write_private(&dir.join("profile.toml"), &toml::to_string_pretty(&ProfileFile::default())?)?;
    Ok(dir)
}

/// The first start with profiles: `default` and `shared.toml` from the configuration of before, if
/// there was one. That file is left as it is: an older build still running reads it, and this one
/// never does again, since `default` exists (journal#754). Later starts change nothing.
fn ensure(root: &std::path::Path, old: Option<&std::path::Path>) -> Result<()> {
    let default = root.join("profiles").join(DEFAULT_PROFILE);
    if default.join("profile.toml").is_file() {
        return Ok(());
    }
    let before = match old.map(|p| (p, std::fs::read_to_string(p))) {
        Some((p, Ok(text))) => Some((p, parse(p, &text)?)),
        Some((p, Err(e))) if e.kind() != std::io::ErrorKind::NotFound => return Err(e).with_context(|| format!("reading {}", p.display())),
        _ => None,
    };
    let c = before.as_ref().map(|(_, c)| c.clone()).unwrap_or_default();
    private_dir(root)?;
    private_dir(&root.join("profiles"))?;
    private_dir(&default)?;
    if !root.join("shared.toml").is_file() {
        write_private(&root.join("shared.toml"), &toml::to_string_pretty(&SharedFile { profile: None, voice: c.voice.clone(), telegram: c.telegram.clone(), behaviour: c.behaviour.clone() })?)?;
    }
    write_private(&default.join("profile.toml"), &toml::to_string_pretty(&ProfileFile { terminal: c.terminal, session: c.session })?)?;
    Ok(())
}

/// Moves the ChatGPT credential folder of before profiles into `default`'s, once: only when it is
/// there and `default` has none. Renamed, never copied: two copies of a rotating refresh token would
/// each be refreshed on their own, and the stale one used can get both revoked.
///
/// Across filesystems a rename cannot be done: the folder is then copied whole beside its new place,
/// put there by a rename on that filesystem, and only then the old one removed, so at no moment are
/// there two copies that would both be used.
fn move_chatgpt(old: &std::path::Path, new: &std::path::Path, rename: impl Fn(&std::path::Path, &std::path::Path) -> std::io::Result<()>) -> Result<()> {
    if !old.is_dir() || new.exists() {
        return Ok(());
    }
    match rename(old, new) {
        Ok(()) => Ok(()),
        Err(e) if e.raw_os_error() == Some(18) || e.kind() == std::io::ErrorKind::CrossesDevices => {
            let temp = new.with_extension(format!("moving{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&temp);
            copy_dir(old, &temp).with_context(|| format!("copying {}", old.display()))?;
            std::fs::rename(&temp, new).with_context(|| format!("placing {}", new.display()))?;
            std::fs::remove_dir_all(old).with_context(|| format!("removing {} after moving it", old.display()))
        }
        Err(e) => Err(e).with_context(|| format!("moving {} to {}", old.display(), new.display())),
    }
}

/// A folder of plain files, copied with their permissions.
fn copy_dir(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    std::fs::set_permissions(to, std::fs::metadata(from)?.permissions())?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

fn private_dir(dir: &std::path::Path) -> Result<()> {
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).with_context(|| format!("securing {}", dir.display()))?;
    }
    Ok(())
}

/// Written whole, owner-only: these files can hold keys and a bot token.
fn write_private(p: &std::path::Path, text: &str) -> Result<()> {
    let temp = p.with_extension(format!("tmp{}", std::process::id()));
    std::fs::write(&temp, text).with_context(|| format!("writing {}", temp.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&temp, std::fs::Permissions::from_mode(0o600)).with_context(|| format!("securing {}", temp.display()))?;
    }
    std::fs::rename(&temp, p).with_context(|| format!("writing {}", p.display()))
}

/// This process's profile's file.
pub fn path() -> Result<PathBuf> {
    Ok(profile_dir(&current())?.join("profile.toml"))
}

/// The configuration of this process's profile, with the shared settings.
pub fn load() -> Result<Config> {
    let root = root()?;
    ensure(&root, old_path().as_deref())?;
    load_in(&root, &current())
}

/// Another profile's configuration, to list it.
pub fn load_profile(name: &str) -> Result<Config> {
    check_name(name)?;
    load_in(&root()?, name)
}

fn load_in(root: &std::path::Path, name: &str) -> Result<Config> {
    let p = root.join("profiles").join(name).join("profile.toml");
    let profile: ProfileFile = read(&p)?;
    let shared: SharedFile = read(&root.join("shared.toml"))?;
    Ok(Config { terminal: profile.terminal, voice: shared.voice, telegram: shared.telegram, behaviour: shared.behaviour, session: profile.session })
}

/// A file's settings, the defaults when it is not there.
fn read<T: Default + serde::de::DeserializeOwned>(p: &std::path::Path) -> Result<T> {
    match std::fs::read_to_string(p) {
        Ok(text) => toml::from_str(&text).map_err(|e| anyhow!("{} is not valid TOML{}", p.display(), line_of(&e, &text))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
        Err(e) => Err(e).with_context(|| format!("reading {}", p.display())),
    }
}

/// The file's text as a configuration. An error names the path and the line and nothing of the text:
/// a parse error quotes the line, and this file holds tokens (INV-6, journal#696).
fn parse(p: &std::path::Path, text: &str) -> Result<Config> {
    toml::from_str(text).map_err(|e| anyhow::anyhow!("{} is not valid TOML{}", p.display(), line_of(&e, text)))
}

/// Where a parse error is, as words to follow a sentence.
fn line_of(e: &toml::de::Error, text: &str) -> String {
    e.span().map(|s| format!(" (line {})", text[..s.start.min(text.len())].matches('\n').count() + 1)).unwrap_or_default()
}

/// The `map_max_nodes` setting, and a sentence when the file could not be read so the default is used instead
/// (journal#631). The sentence holds the path and a line number only: a parse error quotes the line, and the
/// file holds tokens (INV-6).
pub fn map_limit() -> (u64, Option<String>) {
    let default = harness_session::Settings::default().map_max_nodes;
    if let Err(e) = root().and_then(|root| ensure(&root, old_path().as_deref())) {
        return (default, Some(format!("{e}; the default map node limit {default} is used.")));
    }
    let Ok(p) = path() else { return (default, None) };
    match std::fs::read_to_string(&p) {
        Ok(text) => map_limit_from_text(&p, &text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (default, None),
        Err(_) => (default, Some(format!("{} cannot be read; the default map node limit {default} is used.", p.display()))),
    }
}

/// The `search_max_linked` setting; the default when the file cannot be read, which `map_limit` tells (CON-118).
pub fn search_page() -> u64 {
    load().map_or(harness_session::Settings::default().search_max_linked, |c| c.session.search_max_linked)
}

/// The `prompt_load` tier (`strong` / `medium` / `weak`, CON-234); defaults to `Medium`.
pub fn prompt_load() -> harness_api::PromptLoad {
    load().map_or(harness_api::PromptLoad::default(), |c| c.session.prompt_load)
}

fn map_limit_from_text(p: &std::path::Path, text: &str) -> (u64, Option<String>) {
    match toml::from_str::<Config>(text) {
        Ok(c) => (c.session.map_max_nodes, None),
        Err(e) => {
            let default = harness_session::Settings::default().map_max_nodes;
            (default, Some(format!("{} is not valid TOML{}; the default map node limit {default} is used.", p.display(), line_of(&e, text))))
        }
    }
}

/// Where sessions keep their logs: the OS's data directory.
pub fn data_dir() -> Result<PathBuf> {
    let dir = dirs::data_dir().ok_or_else(|| anyhow!("this OS reports no data directory"))?;
    Ok(dir.join("harness-multitool"))
}

/// Saves the settings to this process's profile, and the shared ones to `shared.toml` (CON-121, CON-124).
pub fn save(c: &Config) -> Result<PathBuf> {
    let root = root()?;
    ensure(&root, old_path().as_deref())?;
    save_in(&root, &current(), c)
}

fn save_in(root: &std::path::Path, name: &str, c: &Config) -> Result<PathBuf> {
    let dir = root.join("profiles").join(name);
    private_dir(&dir)?;
    let p = dir.join("profile.toml");
    write_private(&p, &toml::to_string_pretty(&ProfileFile { terminal: c.terminal.clone(), session: c.session.clone() })?)?;
    // The kept profile is not a setting of the Config: it stays as it was (CON-127).
    let profile = read::<SharedFile>(&root.join("shared.toml")).ok().and_then(|f| f.profile);
    write_private(&root.join("shared.toml"), &toml::to_string_pretty(&SharedFile { profile, voice: c.voice.clone(), telegram: c.telegram.clone(), behaviour: c.behaviour.clone() })?)?;
    Ok(p)
}

/// The profile a bare `multitool` starts on (CON-127): the one kept by Use if it is still a
/// profile, else `default`.
pub fn starting() -> Result<String> {
    let root = root()?;
    ensure(&root, old_path().as_deref())?;
    starting_in(&root)
}

fn starting_in(root: &std::path::Path) -> Result<String> {
    let kept = read::<SharedFile>(&root.join("shared.toml"))?.profile;
    let names = list_in(root)?;
    Ok(kept.filter(|k| names.contains(k)).unwrap_or_else(|| DEFAULT_PROFILE.to_string()))
}

/// Keeps `name` as the profile the next bare `multitool` starts on (CON-127); the rest of
/// `shared.toml` stays as it is.
pub fn keep(name: &str) -> Result<()> {
    check_name(name)?;
    keep_in(&root()?, name)
}

fn keep_in(root: &std::path::Path, name: &str) -> Result<()> {
    let path = root.join("shared.toml");
    let mut file: SharedFile = read(&path)?;
    file.profile = Some(name.to_string());
    write_private(&path, &toml::to_string_pretty(&file)?)
}

/// What turns a voice note into words, if one is chosen and downloaded.
fn transcriber() -> Option<harness_daemon::telegram::Transcriber> {
    let chosen = load().map(|c| c.voice).unwrap_or_default().chosen()?;
    let data = data_dir().ok()?;
    harness_speech::ready(&data, chosen).then(|| -> harness_daemon::telegram::Transcriber { std::sync::Arc::new(move |note: &[u8]| harness_speech::transcribe(&data, chosen, note)) })
}

/// Normalizes a user-supplied Master Hub target (`<ip>`, `<ip>:<port>`, or `ws://...`) into a
/// canonical `/telegram/hub` WebSocket URL using default port `40726` (CON-241).
pub fn normalize_hub_url(input: &str) -> String {
    let trimmed = input.trim();
    if trimmed.starts_with("ws://") || trimmed.starts_with("wss://") {
        let scheme_end = trimmed.find("://").map(|i| i + 3).unwrap_or(0);
        let rest = &trimmed[scheme_end..];
        return if rest.contains('/') {
            trimmed.to_string()
        } else {
            format!("{trimmed}{}", harness_daemon::telegram_hub::PATH)
        };
    }
    let stripped = trimmed
        .strip_prefix("http://")
        .or_else(|| trimmed.strip_prefix("https://"))
        .unwrap_or(trimmed)
        .trim_end_matches('/');
    let (host_port, path) = match stripped.find('/') {
        Some(idx) => (&stripped[..idx], &stripped[idx..]),
        None => (stripped, harness_daemon::telegram_hub::PATH),
    };
    let has_port = if host_port.starts_with('[') {
        host_port.contains("]:")
    } else {
        host_port.contains(':')
    };
    let hp = if has_port {
        host_port.to_string()
    } else {
        format!("{host_port}:{}", harness_daemon::telegram_hub::DEFAULT_PORT)
    };
    format!("ws://{hp}{path}")
}

/// Pure update helper for `Telegram` mesh settings (CON-241).
pub fn apply_telegram_mesh(
    tg: &mut Telegram,
    master: bool,
    slave: Option<&str>,
    listen: Option<&str>,
    advertise: Option<&str>,
    node: Option<&str>,
) {
    if master {
        let l = listen
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| tg.hub_listen.clone().filter(|s| !s.trim().is_empty()))
            .unwrap_or_else(|| harness_daemon::telegram_hub::DEFAULT_LISTEN.to_string());
        tg.hub_listen = Some(l);
        tg.hub_url = None;
    } else if let Some(target) = slave.map(str::trim).filter(|s| !s.is_empty()) {
        tg.hub_url = Some(normalize_hub_url(target));
        let l = listen
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| tg.hub_listen.clone().filter(|s| !s.trim().is_empty()))
            .unwrap_or_else(|| harness_daemon::telegram_hub::DEFAULT_LISTEN.to_string());
        tg.hub_listen = Some(l);
    } else if let Some(l) = listen.map(str::trim).filter(|s| !s.is_empty()) {
        tg.hub_listen = Some(l.to_string());
    }
    if let Some(adv) = advertise.map(str::trim).filter(|s| !s.is_empty()) {
        tg.hub_advertise = Some(normalize_hub_url(adv));
    }
    if let Some(n) = node.map(str::trim).filter(|s| !s.is_empty()) {
        tg.node = Some(n.to_string());
    }
}

/// Persists Master/Slave failover mesh settings to `shared.toml` and (when `master` is true)
/// writes a one-shot `force_master` marker so the restarted daemon triggers graceful `step_down`
/// on any existing Master (CON-241).
pub fn save_telegram_mesh(
    master: bool,
    slave: Option<&str>,
    listen: Option<&str>,
    advertise: Option<&str>,
    node: Option<&str>,
) -> Result<Telegram> {
    let mut cfg = load().unwrap_or_default();
    apply_telegram_mesh(&mut cfg.telegram, master, slave, listen, advertise, node);
    save(&cfg)?;
    if let Ok(dir) = data_dir() {
        let marker = dir.join("daemon").join("force_master");
        if master {
            let _ = std::fs::create_dir_all(dir.join("daemon"));
            let _ = std::fs::write(&marker, "1");
        } else {
            let _ = std::fs::remove_file(&marker);
        }
    }
    Ok(cfg.telegram)
}

/// The Telegram channel's settings, if it has a token: the environment wins over the file.
pub fn telegram() -> Option<harness_daemon::telegram::Config> {
    let file = load().map(|c| c.telegram).unwrap_or_default();
    let token = std::env::var("MULTITOOL_TELEGRAM_TOKEN").ok().filter(|t| !t.is_empty()).or(file.token.clone())?;
    let local_server = local_server(&file);
    let node_name = || file.node.clone().filter(|n| !n.trim().is_empty()).unwrap_or_else(harness_daemon::telegram::default_node_name);
    let advertise_url = file.hub_advertise.clone().filter(|u| !u.trim().is_empty());
    let force_master = data_dir()
        .ok()
        .map(|d| d.join("daemon").join("force_master"))
        .is_some_and(|p| p.exists() && std::fs::remove_file(&p).is_ok());
    let shared = if let Some(url) = file.hub_url.clone().filter(|u| !u.trim().is_empty()) {
        Some(harness_daemon::telegram::SharedBot {
            node: node_name(),
            role: harness_daemon::telegram::HubRole::Peer { url },
            failover_listen: file.hub_listen.clone().filter(|l| !l.trim().is_empty()),
            advertise_url,
            force_master: false,
        })
    } else if let Some(listen) = file.hub_listen.clone().filter(|l| !l.trim().is_empty()) {
        Some(harness_daemon::telegram::SharedBot {
            node: node_name(),
            role: harness_daemon::telegram::HubRole::Hub { listen },
            failover_listen: None,
            advertise_url,
            force_master,
        })
    } else if file.shared_bot {
        Some(harness_daemon::telegram::SharedBot {
            node: node_name(),
            role: harness_daemon::telegram::HubRole::ShortPoll {
                poll_interval_ms: file.poll_interval_secs.unwrap_or(10).max(1) * 1000,
                ack_delay_s: file.ack_delay_secs.unwrap_or(60),
            },
            failover_listen: None,
            advertise_url: None,
            force_master: false,
        })
    } else {
        None
    };
    Some(harness_daemon::telegram::Config {
        base_url: file.base_url.unwrap_or_else(|| "https://api.telegram.org".to_string()),
        token: harness_api::Secret::new(token),
        allowed_users: file.allowed_users.clone(),
        chat: file.chat,
        poll_timeout_s: 25,
        transcriber: transcriber(),
        terminal: file.terminal.clone(),
        local_server,
        shared,
    })
}

/// The local Bot API server to run (CON-207): when it is built and the owner's api_id and
/// api_hash are set, from the environment or the file.
pub fn local_server(file: &Telegram) -> Option<harness_daemon::bot_server::LocalServer> {
    let data = data_dir().ok()?;
    let binary = harness_daemon::bot_server::binary(&data);
    let from_env = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    let api_id = from_env("MULTITOOL_TELEGRAM_API_ID").or_else(|| file.api_id.clone())?;
    let api_hash = from_env("MULTITOOL_TELEGRAM_API_HASH").or_else(|| file.api_hash.clone())?;
    binary.is_file().then(|| harness_daemon::bot_server::LocalServer { binary, api_id, api_hash: harness_api::Secret::new(api_hash), dir: harness_daemon::bot_server::home(&data) })
}

/// The graphics mode in effect: MULTITOOL_GRAPHICS (sixel|kitty|iterm2|auto|off, also 1=auto
/// and 0=off) overrides the config file.
pub fn graphics() -> Graphics {
    let from_env = match std::env::var("MULTITOOL_GRAPHICS").unwrap_or_default().as_str() {
        "sixel" => Some(Graphics::Sixel),
        "kitty" => Some(Graphics::Kitty),
        "iterm2" => Some(Graphics::Iterm2),
        "auto" | "1" => Some(Graphics::Auto),
        "off" | "0" => Some(Graphics::Off),
        _ => None,
    };
    from_env.unwrap_or_else(|| load().map(|c| c.terminal.graphics).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// journal#1025: the user's own folder survives a multitool started by a multitool, and a
    /// profile's folder is never taken for it.
    #[test]
    fn the_users_own_folder_is_the_markers_and_never_a_profiles() {
        use std::ffi::OsString;
        let profiles = std::path::Path::new("/h/.harness/profiles");
        let profile = || Some(OsString::from("/h/.harness/profiles/work/claude"));
        // The bug: a child inherits the profile's CLAUDE_CONFIG_DIR. The marker says the user had none.
        assert_eq!(own_value(Some(OsString::new()), profile(), profiles), None);
        // The marker says the user's own folder.
        assert_eq!(own_value(Some("/h/mine".into()), profile(), profiles), Some("/h/mine".into()));
        // No marker: the plain variable, as the user set it.
        assert_eq!(own_value(None, Some("/h/mine".into()), profiles), Some("/h/mine".into()));
        // No marker and a profile's folder (a chain from before the markers): not the user's.
        assert_eq!(own_value(None, profile(), profiles), None);
        assert_eq!(own_value(None, None, profiles), None);
        // Where no profiles folder is known, nothing is filtered.
        assert_eq!(own_value(None, Some("/h/mine".into()), std::path::Path::new("")), Some("/h/mine".into()));
    }

    /// CON-181: the Behaviour settings: their defaults, a round trip through shared.toml, and an
    /// unknown value said and replaced by the default.
    #[test]
    fn the_behaviour_settings_default_round_trip_and_fall_back() {
        use harness_session::remote::Leave;
        let b = Behaviour::default();
        assert_eq!(b.exit(), (None, None), "asks by default");
        assert_eq!(b.loss(), (Leave::FinishWork, None), "finishes the work by default");
        let t = Temp::new("behaviour");
        let c = Config { behaviour: Behaviour { on_exit: Some("keep".into()), on_loss: Some("stop".into()) }, ..Default::default() };
        save_in(&t.0, DEFAULT_PROFILE, &c).unwrap();
        let back = load_in(&t.0, DEFAULT_PROFILE).unwrap();
        assert_eq!(back.behaviour.exit().0, Some(Leave::Keep));
        assert_eq!(back.behaviour.loss().0, Leave::Stop);
        assert!(std::fs::read_to_string(t.0.join("shared.toml")).unwrap().contains("[behaviour]"), "kept with the machine's settings");
        let odd = Behaviour { on_exit: Some("later".into()), on_loss: Some("never".into()) };
        assert!(odd.exit().0.is_none() && odd.exit().1.unwrap().contains("on_exit"));
        assert_eq!(odd.loss().0, Leave::FinishWork);
        assert!(odd.loss().1.unwrap().contains("on_loss"));
    }

    /// A fresh folder of its own for a test.
    struct Temp(std::path::PathBuf);
    impl Temp {
        fn new(name: &str) -> Temp {
            let dir = std::env::temp_dir().join(format!("mt-cfg-{name}-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
            std::fs::create_dir_all(&dir).unwrap();
            Temp(dir)
        }
        fn path(&self) -> &std::path::Path {
            &self.0
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// CON-145: a profile's folder links what the user set up, moves its own aside, keeps its login;
    /// settings follow the user's until changed in the profile, then only gain what they lack.
    #[test]
    fn a_profile_shares_the_users_setup_and_keeps_its_login() {
        let (users, dir) = (Temp::new("users"), Temp::new("profile"));
        std::fs::create_dir_all(users.path().join("plugins")).unwrap();
        std::fs::write(users.path().join("CLAUDE.md"), "mine").unwrap();
        std::fs::create_dir_all(dir.path().join("plugins")).unwrap();
        std::fs::write(dir.path().join("plugins/own"), "profile's").unwrap();
        std::fs::write(dir.path().join(".credentials.json"), "{}").unwrap();
        std::fs::write(users.path().join("settings.json"), r#"{"enabledPlugins":{"p":true},"apiKeyHelper":"x","env":{"K":"v"}}"#).unwrap();
        share(dir.path(), users.path(), CLAUDE_SHARED).unwrap();
        share_settings(dir.path(), users.path()).unwrap();
        assert_eq!(std::fs::read_link(dir.path().join("plugins")).unwrap(), users.path().join("plugins"));
        assert_eq!(std::fs::read_link(dir.path().join("CLAUDE.md")).unwrap(), users.path().join("CLAUDE.md"));
        let aside: Vec<_> = std::fs::read_dir(dir.path()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with("plugins.before-link-")).collect();
        assert_eq!(aside.len(), 1, "the profile's own moved aside");
        assert_eq!(std::fs::read_to_string(dir.path().join(&aside[0]).join("own")).unwrap(), "profile's", "never deleted");
        assert!(!dir.path().join("agents").exists(), "nothing linked that the user has not");
        assert_eq!(std::fs::read_to_string(dir.path().join(".credentials.json")).unwrap(), "{}", "the login untouched");
        let settings = |p: &std::path::Path| serde_json::from_str::<serde_json::Value>(&std::fs::read_to_string(p.join("settings.json")).unwrap()).unwrap();
        assert_eq!(settings(dir.path()), serde_json::json!({"enabledPlugins": {"p": true}}), "no login keys");
        // Again: a link already right stays; nothing more moved aside.
        share(dir.path(), users.path(), CLAUDE_SHARED).unwrap();
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().contains("before-link")).count(), 1);
        // The user's change follows while the profile's file is as written...
        std::fs::write(users.path().join("settings.json"), r#"{"enabledPlugins":{"p":true,"q":true}}"#).unwrap();
        share_settings(dir.path(), users.path()).unwrap();
        assert_eq!(settings(dir.path())["enabledPlugins"]["q"], true);
        // ...and once changed in the profile, its own stays, gaining only what it lacks.
        std::fs::write(dir.path().join("settings.json"), r#"{"enabledPlugins":{"own":true}}"#).unwrap();
        std::fs::write(users.path().join("settings.json"), r#"{"enabledPlugins":{"p":true},"hooks":{"h":1}}"#).unwrap();
        share_settings(dir.path(), users.path()).unwrap();
        assert_eq!(settings(dir.path()), serde_json::json!({"enabledPlugins": {"own": true}, "hooks": {"h": 1}}));
        // The user's own folder shares nothing with itself.
        share(users.path(), users.path(), CLAUDE_SHARED).unwrap();
        assert!(!std::fs::symlink_metadata(users.path().join("plugins")).unwrap().file_type().is_symlink());
    }

    /// CON-145: a profile's Codex folder links the user's config and plugins, never its auth.json.
    #[test]
    fn a_profiles_codex_links_the_users_config_not_its_login() {
        let (users, dir) = (Temp::new("codex-users"), Temp::new("codex-profile"));
        std::fs::write(users.path().join("config.toml"), "[mcp_servers.x]\ncommand = \"y\"\n").unwrap();
        std::fs::write(users.path().join("auth.json"), "secret").unwrap();
        std::fs::create_dir_all(users.path().join("skills")).unwrap();
        prepare_codex(dir.path(), users.path()).unwrap();
        assert_eq!(std::fs::read_link(dir.path().join("config.toml")).unwrap(), users.path().join("config.toml"));
        assert_eq!(std::fs::read_link(dir.path().join("skills")).unwrap(), users.path().join("skills"));
        assert!(std::fs::read_link(dir.path().join("sessions")).is_ok());
        assert!(!dir.path().join("auth.json").exists(), "its login is its own");
    }

    #[test]
    fn config_round_trips_and_defaults_to_auto() {
        assert_eq!(toml::from_str::<Config>("").unwrap().terminal.graphics, Graphics::Auto);
        let c = Config { terminal: Terminal { graphics: Graphics::Sixel }, ..Default::default() };
        let text = toml::to_string_pretty(&c).unwrap();
        assert!(text.contains("graphics = \"sixel\""), "{text}");
        assert_eq!(toml::from_str::<Config>(&text).unwrap().terminal.graphics, Graphics::Sixel);
    }

    /// journal#631, INV-6: a broken file is told by its path and line, never by the error text, which quotes the
    /// line and so a token in it; the default limit is used.
    #[test]
    fn a_broken_config_is_told_without_quoting_its_text() {
        let path = std::path::Path::new("/x/config.toml");
        let text = "[telegram]\ntoken = \"CANARY-SECRET-123\" oops\n";
        let (limit, message) = map_limit_from_text(path, text);
        let message = message.expect("a message");
        assert_eq!(limit, 200);
        assert!(!message.contains("CANARY") && !message.contains("oops"), "{message}");
        assert!(message.contains("/x/config.toml") && message.contains("line 2"), "{message}");
        assert_eq!(map_limit_from_text(path, "[session]\nmap_max_nodes = 42\n"), (42, None));
        assert_eq!(map_limit_from_text(path, ""), (200, None));
        // journal#696: so for every command that reads the file, cause chain included.
        let error = format!("{:?}", parse(path, text).expect_err("an error"));
        assert!(!error.contains("CANARY") && !error.contains("oops"), "{error}");
        assert!(error.contains("/x/config.toml") && error.contains("line 2"), "{error}");
    }

    /// CON-127: a bare start runs on the profile Use kept, else default; a kept profile that is gone
    /// starts default; keeping and saving settings leave each other's part of shared.toml alone.
    #[test]
    fn a_bare_start_runs_on_the_kept_profile() {
        let root = temp_root("kept");
        ensure(&root, None).unwrap();
        assert_eq!(starting_in(&root).unwrap(), DEFAULT_PROFILE);
        private_dir(&root.join("profiles").join("max")).unwrap();
        write_private(&root.join("profiles").join("max").join("profile.toml"), "").unwrap();
        let mut c = load_in(&root, DEFAULT_PROFILE).unwrap();
        c.telegram.allowed_users = vec![42];
        save_in(&root, DEFAULT_PROFILE, &c).unwrap();
        keep_in(&root, "max").unwrap();
        assert_eq!(starting_in(&root).unwrap(), "max");
        assert_eq!(load_in(&root, "max").unwrap().telegram.allowed_users, vec![42], "keeping leaves Telegram as it was");
        save_in(&root, "max", &c).unwrap();
        assert_eq!(starting_in(&root).unwrap(), "max", "saving settings leaves the kept profile");
        std::fs::remove_dir_all(root.join("profiles").join("max")).unwrap();
        assert_eq!(starting_in(&root).unwrap(), DEFAULT_PROFILE, "a kept profile that is gone starts default");
        let _ = std::fs::remove_dir_all(&root);
    }

    fn temp_root(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("multitool-profiles-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[cfg(unix)]
    fn mode(p: &std::path::Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(p).unwrap().permissions().mode() & 0o777
    }

    /// CON-120, CON-124: the configuration of before is copied into `default` once, Telegram and
    /// voice into `shared.toml`; the old file stays, and a second start changes nothing.
    #[test]
    fn the_old_config_moves_into_default_once() {
        let root = temp_root("migrate");
        let old_dir = root.join("old");
        std::fs::create_dir_all(&old_dir).unwrap();
        let old = old_dir.join("config.toml");
        std::fs::write(&old, "[terminal]\ngraphics = \"sixel\"\n[telegram]\ntoken = \"CANARY-T\"\nallowed_users = [7]\n[voice]\nbackend = \"whisper\"\n[session]\nmap_max_nodes = 42\n").unwrap();
        let home = root.join("home");
        let before = std::fs::read(&old).unwrap();
        ensure(&home, Some(&old)).unwrap();
        assert_eq!(std::fs::read(&old).unwrap(), before, "the old file stays as it was, for older builds (journal#754)");
        let c = load_in(&home, DEFAULT_PROFILE).unwrap();
        assert_eq!((c.terminal.graphics, c.session.map_max_nodes, c.telegram.allowed_users.clone(), c.voice.backend.as_deref()), (Graphics::Sixel, 42, vec![7], Some("whisper")));
        let profile = std::fs::read_to_string(home.join("profiles/default/profile.toml")).unwrap();
        assert!(!profile.contains("CANARY") && !profile.contains("telegram"), "{profile}");
        assert!(std::fs::read_to_string(home.join("shared.toml")).unwrap().contains("CANARY-T"));
        #[cfg(unix)]
        {
            assert_eq!(mode(&home.join("shared.toml")), 0o600);
            assert_eq!(mode(&home.join("profiles/default/profile.toml")), 0o600);
            assert_eq!(mode(&home.join("profiles/default")), 0o700);
        }
        // A second start: the old file is not read again, even when an older build changed it.
        std::fs::write(&old, "[session]\nmap_max_nodes = 9\n").unwrap();
        ensure(&home, Some(&old)).unwrap();
        assert_eq!(load_in(&home, DEFAULT_PROFILE).unwrap().session.map_max_nodes, 42);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// CON-120: a fresh install has `default` with the built-in settings and no old file is needed.
    #[test]
    fn a_fresh_install_starts_with_default() {
        let root = temp_root("fresh");
        ensure(&root, Some(&root.join("absent.toml"))).unwrap();
        assert_eq!(list_in(&root).unwrap(), vec![DEFAULT_PROFILE.to_string()]);
        assert_eq!(load_in(&root, DEFAULT_PROFILE).unwrap().session.map_max_nodes, 200);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// CON-125: a new profile is clean, has its own empty Claude Code directory, and its settings are
    /// its own; the shared ones are the same in every profile.
    #[test]
    fn a_new_profile_is_clean_and_its_settings_its_own() {
        let root = temp_root("create");
        ensure(&root, None).unwrap();
        let mut c = load_in(&root, DEFAULT_PROFILE).unwrap();
        c.session.map_max_nodes = 7;
        c.telegram.allowed_users = vec![5];
        save_in(&root, DEFAULT_PROFILE, &c).unwrap();
        let dir = create_in(&root, "work").unwrap();
        assert!(dir.join("claude").is_dir() && std::fs::read_dir(dir.join("claude")).unwrap().next().is_none());
        let work = load_in(&root, "work").unwrap();
        assert_eq!(work.session.map_max_nodes, 200, "nothing copied from default");
        assert_eq!(work.telegram.allowed_users, vec![5], "Telegram is cross-profile");
        assert_eq!(list_in(&root).unwrap(), vec!["default".to_string(), "work".to_string()]);
        assert!(create_in(&root, "work").is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// CON-122 (journal#762): the ChatGPT credential of before moves into `default` once, never copied,
    /// and `default`'s own is never overwritten.
    #[test]
    fn the_chatgpt_credential_moves_into_default_once() {
        let root = temp_root("chatgpt");
        let old = root.join("data/auth/chatgpt");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("credentials.json"), "{}").unwrap();
        let new = root.join("home/profiles/default/chatgpt");
        std::fs::create_dir_all(new.parent().unwrap()).unwrap();
        move_chatgpt(&old, &new, |a, b| std::fs::rename(a, b)).unwrap();
        assert!(!old.exists() && new.join("credentials.json").is_file());
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("credentials.json"), "{\"later\": 1}").unwrap();
        move_chatgpt(&old, &new, |a, b| std::fs::rename(a, b)).unwrap();
        assert_eq!(std::fs::read_to_string(new.join("credentials.json")).unwrap(), "{}", "default's own is kept");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// journal#771: across filesystems the folder is copied whole, placed, and the old one removed,
    /// leaving exactly one copy with its contents and modes.
    #[test]
    fn a_cross_device_move_leaves_one_copy() {
        let root = temp_root("xdev");
        let old = root.join("data/auth/chatgpt");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("credentials.json"), "{\"a\": 1}").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(old.join("credentials.json"), std::fs::Permissions::from_mode(0o600)).unwrap();
        }
        let new = root.join("home/profiles/default/chatgpt");
        std::fs::create_dir_all(new.parent().unwrap()).unwrap();
        let cross = |_: &std::path::Path, _: &std::path::Path| Err(std::io::Error::from_raw_os_error(18));
        move_chatgpt(&old, &new, cross).unwrap();
        assert!(!old.exists(), "the old one is gone");
        assert_eq!(std::fs::read_to_string(new.join("credentials.json")).unwrap(), "{\"a\": 1}");
        #[cfg(unix)]
        assert_eq!(mode(&new.join("credentials.json")), 0o600);
        assert_eq!(std::fs::read_dir(new.parent().unwrap()).unwrap().count(), 1, "no copy left beside it");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// CON-126: a profile's Claude Code directory gets `projects` as a link to the user's
    /// transcripts, once; one already there is kept; the user's directory gets nothing new.
    #[cfg(unix)]
    #[test]
    fn a_profile_sees_the_users_transcripts_through_a_link() {
        let root = temp_root("link");
        let users = root.join("dot-claude");
        std::fs::create_dir_all(users.join("projects/-work-app")).unwrap();
        std::fs::write(users.join("projects/-work-app/abc.jsonl"), "{}\n").unwrap();
        let before: Vec<_> = std::fs::read_dir(&users).unwrap().map(|e| e.unwrap().file_name()).collect();
        let dir = root.join("home/profiles/work/claude");
        prepare_claude(&dir, &users).unwrap();
        assert_eq!(std::fs::read_link(dir.join("projects")).unwrap(), users.join("projects"));
        assert!(dir.join("projects/-work-app/abc.jsonl").is_file(), "the transcript is seen through the link");
        prepare_claude(&dir, &users).unwrap();
        let after: Vec<_> = std::fs::read_dir(&users).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(before, after, "nothing made in the user's directory");
        let own = root.join("home/profiles/old/claude");
        std::fs::create_dir_all(own.join("projects")).unwrap();
        prepare_claude(&own, &users).unwrap();
        assert!(std::fs::symlink_metadata(own.join("projects")).unwrap().is_dir(), "a folder already there is kept");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// CON-123: only the yes or no of `claude auth status` is read; a program that cannot run is None.
    #[cfg(unix)]
    #[test]
    fn signed_in_is_read_from_claude_auth_status() {
        use std::os::unix::fs::PermissionsExt;
        let root = temp_root("status");
        std::fs::create_dir_all(&root).unwrap();
        let fake = root.join("claude");
        std::fs::write(&fake, "#!/bin/sh\ncase \"$CLAUDE_CONFIG_DIR\" in *yes*) echo '{\"loggedIn\": true, \"email\": \"x@y\"}';; *) echo '{\"loggedIn\": false}'; exit 1;; esac\n").unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(claude_signed_in(fake.to_str().unwrap(), &root.join("yes")), Some(true));
        assert_eq!(claude_signed_in(fake.to_str().unwrap(), &root.join("no")), Some(false));
        assert_eq!(claude_signed_in(root.join("missing").to_str().unwrap(), &root), None);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn profile_names_are_checked() {
        for good in ["default", "work", "a-1", &"x".repeat(32)] {
            assert!(check_name(good).is_ok(), "{good}");
        }
        for bad in ["", "Work", "a/b", "..", "a b", &"x".repeat(33), "café"] {
            assert!(check_name(bad).is_err(), "{bad}");
        }
    }

    /// journal#696 holds for a profile's file: its error names the path and the line, no text.
    #[test]
    fn a_broken_profile_is_told_without_quoting_its_text() {
        let root = temp_root("broken");
        ensure(&root, None).unwrap();
        std::fs::write(root.join("profiles/default/profile.toml"), "[session]\nmodel = \"CANARY-K\" oops\n").unwrap();
        let error = format!("{:?}", load_in(&root, DEFAULT_PROFILE).expect_err("an error"));
        assert!(!error.contains("CANARY") && !error.contains("oops") && error.contains("line 2"), "{error}");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// CON-114: the node limit is saved in `[session]`, read back, and 200 when the file says nothing.
    #[test]
    fn the_map_node_limit_round_trips_and_defaults_to_200() {
        assert_eq!(toml::from_str::<Config>("").unwrap().session.map_max_nodes, 200);
        let mut c = Config::default();
        c.session.map_max_nodes = 0;
        let text = toml::to_string_pretty(&c).unwrap();
        assert!(text.contains("map_max_nodes = 0"), "{text}");
        assert_eq!(toml::from_str::<Config>(&text).unwrap().session.map_max_nodes, 0);
        assert_eq!(toml::from_str::<Config>("[session]\nmap_max_nodes = 42\n").unwrap().session.map_max_nodes, 42);
    }

    #[test]
    fn prompt_load_round_trips_and_defaults_to_medium() {
        use harness_api::PromptLoad;
        assert_eq!(toml::from_str::<Config>("").unwrap().session.prompt_load, PromptLoad::Medium);
        for tier in PromptLoad::ALL {
            let mut c = Config::default();
            c.session.prompt_load = tier;
            let text = toml::to_string_pretty(&c).unwrap();
            assert!(text.contains(&format!("prompt_load = \"{}\"", tier.as_str())), "{text}");
            assert_eq!(toml::from_str::<Config>(&text).unwrap().session.prompt_load, tier);
        }
    }

    #[test]
    fn normalize_hub_url_and_apply_telegram_mesh_handle_master_and_slave() {
        assert_eq!(normalize_hub_url("192.168.0.102"), "ws://192.168.0.102:40726/telegram/hub");
        assert_eq!(normalize_hub_url("192.168.0.102:40799"), "ws://192.168.0.102:40799/telegram/hub");
        assert_eq!(normalize_hub_url("ws://192.168.0.102:40726"), "ws://192.168.0.102:40726/telegram/hub");
        assert_eq!(normalize_hub_url("ws://192.168.0.102:40726/telegram/hub"), "ws://192.168.0.102:40726/telegram/hub");

        let mut tg = Telegram::default();
        apply_telegram_mesh(&mut tg, false, Some("192.168.0.102"), None, Some("192.168.0.105"), Some("windows"));
        assert_eq!(tg.hub_url.as_deref(), Some("ws://192.168.0.102:40726/telegram/hub"));
        assert_eq!(tg.hub_listen.as_deref(), Some("0.0.0.0:40726"));
        assert_eq!(tg.hub_advertise.as_deref(), Some("ws://192.168.0.105:40726/telegram/hub"));
        assert_eq!(tg.node.as_deref(), Some("windows"));

        apply_telegram_mesh(&mut tg, true, None, Some("0.0.0.0:40800"), None, None);
        assert_eq!(tg.hub_url, None);
        assert_eq!(tg.hub_listen.as_deref(), Some("0.0.0.0:40800"));
        assert_eq!(tg.node.as_deref(), Some("windows"));
    }

    #[cfg(unix)]
    #[test]
    fn a_profiles_agy_shares_conversations_and_customizations() {
        use std::os::unix::fs::PermissionsExt;
        let root = temp_root("agy-prof");
        let users = root.join("dot-gemini");
        std::fs::create_dir_all(users.join("antigravity-cli/conversations")).unwrap();
        std::fs::write(users.join("antigravity-cli/conversations/c1.db"), "db").unwrap();
        std::fs::write(users.join("antigravity-cli/settings.json"), r#"{"theme":"dark","env":{"SECRET":"x"}}"#).unwrap();
        std::fs::create_dir_all(users.join("config")).unwrap();
        std::fs::write(users.join("config/mcp_config.json"), r#"{"mcpServers":{}}"#).unwrap();

        let dir = root.join("home/profiles/work/agy");
        prepare_agy(&dir, &users).unwrap();
        assert!(dir.join("antigravity-cli/conversations/c1.db").is_file());
        assert!(dir.join("config/mcp_config.json").is_file());
        let shared_settings = std::fs::read_to_string(dir.join("antigravity-cli/settings.json")).unwrap();
        assert!(shared_settings.contains("theme") && !shared_settings.contains("SECRET"), "{shared_settings}");

        let fake = root.join("agy");
        std::fs::write(&fake, "#!/bin/sh\necho 'Signed in as dev@example.com (Google OAuth).'\n").unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(agy_signed_in(fake.to_str().unwrap()), Some(true));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn opencode_config_helpers_resolve_binary_kind_and_install_status() {
        use std::os::unix::fs::PermissionsExt;
        let mut c = Config::default();
        assert_eq!(opencode_binary(&c), "opencode");
        c.session.provider = "opencode".into();
        c.session.providers.insert("opencode".into(), serde_json::json!({"kind": "opencode", "binary": "/custom/opencode"}));
        assert_eq!(opencode_binary(&c), "/custom/opencode");
        assert_eq!(sign_in_kind(&c.session), "opencode");

        let root = temp_root("opencode-prof");
        std::fs::create_dir_all(&root).unwrap();
        let fake = root.join("opencode");
        std::fs::write(&fake, "#!/bin/sh\necho '2.5.1'\n").unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(opencode_installed(fake.to_str().unwrap()));
        assert!(!opencode_installed(root.join("missing-opencode").to_str().unwrap()));
        let _ = std::fs::remove_dir_all(&root);
    }
}
