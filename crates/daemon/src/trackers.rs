//! Journal todos as issues in a tracker (ADR 0028, CON-139 to CON-143, journal#939, journal#2713).
//! The daemon, which owns the journals, queues what concerns a tracker as journal writes happen,
//! and a worker sends it in order, retrying, without a write ever waiting on a tracker. Per project
//! (CON-142): `<data dir>/journal-trackers/<project>/` holds `settings.json`, `issues.json` (a
//! todo's issue id), `queue.jsonl`, and (for token-based adapters) `token` (`0600` on Unix).
//! GitHub is reached through the unmodified gh CLI with GH_CONFIG_DIR always named (CON-141);
//! ClickUp (v2), Asana (1.0), and Atlassian Jira Cloud (v3) use HTTPS REST APIs; GitLab answers
//! that it is not implemented yet (CON-143).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use base64::Engine as _;
use harness_api::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// How often the worker looks at the queues, and the least wait after a failure.
pub const TICK: Duration = Duration::from_secs(2);
/// The longest wait between two tries after failures.
pub const BACKOFF_MAX: Duration = Duration::from_secs(300);
/// The trackers there are, in the order the settings offer them.
pub const TRACKERS: [&str; 5] = ["github", "clickup", "asana", "jira", "gitlab"];

/// Whether a tracker adapter is implemented (CON-143).
pub fn is_implemented(name: &str) -> bool {
    matches!(name, "github" | "clickup" | "asana" | "jira")
}

/// Lifecycle status of a journal todo mirrored to an external tracker (CON-140 amended).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IssueStatus {
    Pending,
    InProgress,
    Blocked,
    Done,
    Failed,
}

impl IssueStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::InProgress => "in_progress",
            Self::Blocked => "blocked",
            Self::Done => "done",
            Self::Failed => "failed",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "pending" | "open" | "todo" | "to_do" | "to-do" => Some(Self::Pending),
            "in_progress" | "in-progress" | "in progress" | "wip" => Some(Self::InProgress),
            "blocked" => Some(Self::Blocked),
            "done" | "closed" | "complete" | "completed" => Some(Self::Done),
            "failed" | "cancelled" | "canceled" | "abandoned" => Some(Self::Failed),
            _ => None,
        }
    }
}

/// A project's tracker settings (CON-142): the daemon's, never in the repository.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    /// 'Send journal todos to issues'. Off until the user turns it on.
    #[serde(default)]
    pub enabled: bool,
    /// One of TRACKERS; github when not said.
    #[serde(default)]
    pub tracker: Option<String>,
    /// The gh configuration folder to run gh with. When not given, the project's own, made by the
    /// harness; it may name one the user already has, such as one per account.
    #[serde(default)]
    pub gh_config_dir: Option<PathBuf>,
    /// The gh program; `gh` on the PATH when not given.
    #[serde(default)]
    pub gh_binary: Option<String>,
    /// Sending to a public repository was confirmed (CON-141).
    #[serde(default)]
    pub public_ok: bool,
    /// Tracker destination: GitHub `owner/repo` (overrides git origin), ClickUp `list_id`,
    /// Asana `project_gid`, or Jira `project_key`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
    /// Jira Cloud site base URL (e.g. `https://acme.atlassian.net`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub site_url: Option<String>,
    /// Jira Cloud account email for Basic auth.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    /// Jira issue type name (defaults to `"Task"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue_type: Option<String>,
    /// Optional environment variable name holding the API token (fallback when no token file exists).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_env: Option<String>,
    /// Optional API base URL override (primarily for tests or self-hosted endpoints).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_base: Option<String>,
    /// Optional tracker-specific status name overrides.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_open: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_in_progress: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_blocked: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_done: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_failed: Option<String>,
}

impl Settings {
    pub fn status_name(&self, status: IssueStatus, defaults: (&str, &str, &str, &str, &str)) -> String {
        let custom = match status {
            IssueStatus::Pending => self.status_open.as_deref(),
            IssueStatus::InProgress => self.status_in_progress.as_deref(),
            IssueStatus::Blocked => self.status_blocked.as_deref(),
            IssueStatus::Done => self.status_done.as_deref(),
            IssueStatus::Failed => self.status_failed.as_deref(),
        };
        custom
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(match status {
                IssueStatus::Pending => defaults.0,
                IssueStatus::InProgress => defaults.1,
                IssueStatus::Blocked => defaults.2,
                IssueStatus::Done => defaults.3,
                IssueStatus::Failed => defaults.4,
            })
            .to_string()
    }
}

/// What to do on a tracker, queued in order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Action {
    /// A todo was added: its issue is opened.
    Open { id: u64 },
    /// An entry was added or linked: it is a comment on the issue of each todo it concerns, given
    /// or found from its references and its branch.
    Comment { entry: u64, todo: Option<u64> },
    /// A todo was closed, or abandoned (`not_planned`).
    Close { id: u64, resolution: String, not_planned: bool },
    /// A todo was reopened.
    Reopen { id: u64 },
    /// A todo's status changed (`pending` / `in_progress` / `blocked` / `done` / `failed`).
    SetStatus {
        id: u64,
        status: IssueStatus,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub root: String,
    #[serde(flatten)]
    pub action: Action,
}

/// Where a project's tracker files are.
pub fn folder(data_dir: &Path, key: &Path) -> PathBuf {
    let name: String = key.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' { c } else { '_' }).collect();
    data_dir.join("journal-trackers").join(name)
}

pub fn read_settings(folder: &Path) -> Settings {
    std::fs::read_to_string(folder.join("settings.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

pub fn write_settings(folder: &Path, settings: &Settings) -> std::io::Result<()> {
    std::fs::create_dir_all(folder)?;
    write_whole(&folder.join("settings.json"), &serde_json::to_string_pretty(settings).expect("settings serialise"))
}

/// Reads the API token for a token-based tracker: `<folder>/token` first, then `settings.token_env`.
pub fn read_token(folder: &Path, settings: &Settings) -> Option<String> {
    if let Ok(text) = std::fs::read_to_string(folder.join("token")) {
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    if let Some(var) = settings.token_env.as_deref().map(str::trim).filter(|s| !s.is_empty())
        && let Ok(val) = std::env::var(var)
    {
        let trimmed = val.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    None
}

/// Writes (or removes when blank) `<folder>/token` with `0600` permissions on Unix (CON-142).
pub fn write_token(folder: &Path, token: &str) -> std::io::Result<()> {
    let path = folder.join("token");
    let trimmed = token.trim();
    if trimmed.is_empty() {
        return match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        };
    }
    std::fs::create_dir_all(folder)?;
    let staging = path.with_extension("partial");
    #[cfg(unix)]
    {
        use std::io::Write as _;
        use std::os::unix::fs::OpenOptionsExt as _;
        let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&staging)?;
        f.write_all(trimmed.as_bytes())?;
    }
    #[cfg(not(unix))]
    {
        std::fs::write(&staging, trimmed)?;
    }
    std::fs::rename(&staging, &path)
}

/// Describes where the token comes from (`"file"` or `"env:VAR"`), never exposing the secret.
pub fn token_source(folder: &Path, settings: &Settings) -> Option<String> {
    if std::fs::read_to_string(folder.join("token")).ok().is_some_and(|t| !t.trim().is_empty()) {
        return Some("file".to_string());
    }
    if let Some(var) = settings.token_env.as_deref().map(str::trim).filter(|s| !s.is_empty())
        && std::env::var(var).ok().is_some_and(|v| !v.trim().is_empty())
    {
        return Some(format!("env:{var}"));
    }
    None
}

/// The gh configuration folder a project's GitHub runs with.
pub fn gh_dir(folder: &Path, settings: &Settings) -> PathBuf {
    settings.gh_config_dir.clone().unwrap_or_else(|| folder.join("gh"))
}

/// Effective tracker destination for a project.
pub fn effective_place(root: &str, settings: &Settings) -> Option<String> {
    if let Some(place) = settings.place.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        return Some(place.to_string());
    }
    if settings.tracker.as_deref().unwrap_or("github") == "github" {
        return crate::git_origin(root).as_deref().and_then(github_place);
    }
    None
}

fn write_whole(path: &Path, text: &str) -> std::io::Result<()> {
    let staging = path.with_extension("partial");
    std::fs::write(&staging, text)?;
    std::fs::rename(&staging, path)
}

/// Adds an item to a project's queue.
pub fn enqueue(folder: &Path, item: &Item) -> std::io::Result<()> {
    std::fs::create_dir_all(folder)?;
    let mut file = std::fs::OpenOptions::new().create(true).append(true).open(folder.join("queue.jsonl"))?;
    std::io::Write::write_all(&mut file, format!("{}\n", serde_json::to_string(item).expect("an item serialises")).as_bytes())
}

fn queue(folder: &Path) -> Vec<Item> {
    std::fs::read_to_string(folder.join("queue.jsonl")).unwrap_or_default().lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
}

fn set_queue(folder: &Path, items: &[Item]) -> std::io::Result<()> {
    let text: String = items.iter().map(|i| format!("{}\n", serde_json::to_string(i).expect("an item serialises"))).collect();
    write_whole(&folder.join("queue.jsonl"), &text)
}

/// Reads `<folder>/issues.json`, accepting both legacy numeric values (`{"1": 7}`) and string IDs (`{"1": "PROJ-123"}`).
pub fn issues(folder: &Path) -> BTreeMap<u64, String> {
    let Ok(text) = std::fs::read_to_string(folder.join("issues.json")) else {
        return BTreeMap::new();
    };
    let Ok(raw) = serde_json::from_str::<BTreeMap<u64, Value>>(&text) else {
        return BTreeMap::new();
    };
    raw.into_iter()
        .filter_map(|(k, v)| match v {
            Value::String(s) if !s.is_empty() => Some((k, s)),
            Value::Number(n) => Some((k, n.to_string())),
            _ => None,
        })
        .collect()
}

fn set_issues(folder: &Path, map: &BTreeMap<u64, String>) -> std::io::Result<()> {
    write_whole(&folder.join("issues.json"), &serde_json::to_string_pretty(map).expect("a map serialises"))
}

/// What a journal write means for a tracker, or nothing (the hook's part, in the daemon).
pub fn action_of(call: &crate::memory::Call, result: &Value) -> Option<Action> {
    use crate::memory::Call;
    match call {
        Call::JournalAdd { .. } => {
            let id = result["id"].as_u64()?;
            let flags: Vec<&str> = result["flags"].as_array()?.iter().filter_map(Value::as_str).collect();
            if flags.iter().any(|f| *f == "todo" || *f == "bugreport") {
                Some(Action::Open { id })
            } else {
                Some(Action::Comment { entry: id, todo: None })
            }
        }
        Call::JournalClose { id, resolution } => Some(Action::Close { id: *id, resolution: resolution.clone(), not_planned: false }),
        Call::More { more } => match more {
            MemoryOp::JournalReopen { id, .. } => Some(Action::Reopen { id: *id }),
            MemoryOp::JournalAbandon { id, resolution } => Some(Action::Close { id: *id, resolution: resolution.clone(), not_planned: true }),
            MemoryOp::JournalLink { from, to, .. } => Some(Action::Comment { entry: *from, todo: Some(*to) }),
            MemoryOp::JournalMark { id, flags } => {
                if flags.iter().any(|f| f == "problem" || f == "disputed") {
                    Some(Action::SetStatus { id: *id, status: IssueStatus::Blocked, note: Some(format!("Marked in the journal: {}", flags.join(", "))) })
                } else {
                    None
                }
            }
            MemoryOp::JournalBlock { id, by } => Some(Action::SetStatus { id: *id, status: IssueStatus::Blocked, note: Some(format!("Blocked by journal#{by}")) }),
            _ => None,
        },
        _ => None,
    }
}

/// owner/repo of a GitHub remote, in any of its forms.
pub fn github_place(remote: &str) -> Option<String> {
    let rest = remote.trim().trim_end_matches('/').trim_end_matches(".git");
    let path = rest
        .strip_prefix("git@github.com:")
        .or_else(|| rest.strip_prefix("ssh://git@github.com/"))
        .or_else(|| rest.strip_prefix("https://github.com/"))
        .or_else(|| rest.strip_prefix("http://github.com/"))
        .or_else(|| rest.strip_prefix("github.com:"))?;
    let mut parts = path.split('/');
    let (owner, repo) = (parts.next()?, parts.next()?);
    (!owner.is_empty() && !repo.is_empty() && parts.next().is_none()).then(|| format!("{owner}/{repo}"))
}

/// A tracker (CON-143). `place` is its own address of the project: `owner/repo` on GitHub,
/// `list_id` on ClickUp, `project_gid` on Asana, or `project_key` on Jira.
pub trait IssueTracker {
    fn name(&self) -> &str;
    /// As whom it is connected.
    fn connected(&self) -> Result<String, String>;
    /// Whether the place takes issues from this account, and whether it is public.
    fn visibility(&self, place: &str) -> Result<String, String>;
    fn open(&self, place: &str, title: &str, body: &str) -> Result<String, String>;
    fn comment(&self, place: &str, issue: &str, body: &str) -> Result<(), String>;
    fn close(&self, place: &str, issue: &str, not_planned: bool, note: &str) -> Result<(), String>;
    fn reopen(&self, place: &str, issue: &str) -> Result<(), String>;
    fn set_status(&self, place: &str, issue: &str, status: IssueStatus, note: Option<&str>) -> Result<(), String>;
}

/// GitHub through the unmodified gh CLI (CON-141): GH_CONFIG_DIR always named, no token read, no
/// `gh auth switch`.
pub struct GitHub {
    pub binary: String,
    pub config_dir: PathBuf,
}

impl GitHub {
    fn run(&self, args: &[&str], input: Option<&str>) -> Result<String, String> {
        let mut command = Command::new(&self.binary);
        harness_platform_native::no_window(&mut command);
        command.args(args).env("GH_CONFIG_DIR", &self.config_dir).env("GH_PROMPT_DISABLED", "1").env_remove("GH_TOKEN").env_remove("GITHUB_TOKEN");
        command.stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = command.spawn().map_err(|e| format!("could not run {}: {e}", self.binary))?;
        if let (Some(text), Some(mut stdin)) = (input, child.stdin.take()) {
            std::io::Write::write_all(&mut stdin, text.as_bytes()).map_err(|e| e.to_string())?;
        }
        let out = child.wait_with_output().map_err(|e| e.to_string())?;
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
        } else {
            let said = String::from_utf8_lossy(&out.stderr);
            Err(format!("gh {}: {}", args.first().copied().unwrap_or_default(), said.lines().last().unwrap_or("failed").trim()))
        }
    }
}

impl IssueTracker for GitHub {
    fn name(&self) -> &str {
        "github"
    }

    fn connected(&self) -> Result<String, String> {
        self.run(&["api", "user", "--jq", ".login"], None)
    }

    fn visibility(&self, place: &str) -> Result<String, String> {
        self.run(&["repo", "view", place, "--json", "visibility,viewerPermission", "--jq", r#".visibility + " " + .viewerPermission"#], None)
    }

    fn open(&self, place: &str, title: &str, body: &str) -> Result<String, String> {
        let url = self.run(&["issue", "create", "--repo", place, "--title", title, "--body-file", "-"], Some(body))?;
        url.lines()
            .last()
            .and_then(|u| u.rsplit('/').next())
            .and_then(|n| n.trim().parse::<u64>().ok())
            .map(|n| n.to_string())
            .ok_or_else(|| format!("gh issue create answered no issue: {url}"))
    }

    fn comment(&self, place: &str, issue: &str, body: &str) -> Result<(), String> {
        self.run(&["issue", "comment", issue, "--repo", place, "--body-file", "-"], Some(body)).map(|_| ())
    }

    fn close(&self, place: &str, issue: &str, not_planned: bool, note: &str) -> Result<(), String> {
        let reason = if not_planned { "not planned" } else { "completed" };
        self.run(&["issue", "close", issue, "--repo", place, "--reason", reason, "--comment", note], None).map(|_| ())
    }

    fn reopen(&self, place: &str, issue: &str) -> Result<(), String> {
        self.run(&["issue", "reopen", issue, "--repo", place], None).map(|_| ())
    }

    fn set_status(&self, place: &str, issue: &str, status: IssueStatus, note: Option<&str>) -> Result<(), String> {
        match status {
            IssueStatus::Done => self.close(place, issue, false, note.unwrap_or("Status set to done in the journal")),
            IssueStatus::Failed => self.close(place, issue, true, note.unwrap_or("Status set to failed in the journal")),
            IssueStatus::Pending => {
                self.reopen(place, issue)?;
                if let Some(n) = note.map(str::trim).filter(|s| !s.is_empty()) {
                    self.comment(place, issue, n)?;
                }
                Ok(())
            }
            IssueStatus::InProgress | IssueStatus::Blocked => {
                if let Some(n) = note.map(str::trim).filter(|s| !s.is_empty()) {
                    self.comment(place, issue, &format!("Status: {} — {n}", status.as_str()))?;
                }
                Ok(())
            }
        }
    }
}

fn http_agent() -> ureq::Agent {
    ureq::Agent::config_builder().http_status_as_error(false).timeout_global(Some(Duration::from_secs(15))).build().into()
}

fn redact(text: &str, secret: Option<&str>) -> String {
    match secret.filter(|s| !s.is_empty()) {
        Some(s) => text.replace(s, "[redacted]"),
        None => text.to_string(),
    }
}

fn json_request(
    agent: &ureq::Agent,
    method: &str,
    url: &str,
    auth: &str,
    secret_to_redact: Option<&str>,
    body: Option<&Value>,
) -> Result<Value, String> {
    let response = match method {
        "GET" => agent.get(url).header("Authorization", auth).header("Accept", "application/json").call(),
        "POST" => {
            let payload = body.cloned().unwrap_or_else(|| json!({}));
            agent.post(url).header("Authorization", auth).header("Accept", "application/json").send_json(&payload)
        }
        "PUT" => {
            let payload = body.cloned().unwrap_or_else(|| json!({}));
            agent.put(url).header("Authorization", auth).header("Accept", "application/json").send_json(&payload)
        }
        other => return Err(format!("unsupported HTTP method {other}")),
    };
    let mut response = response.map_err(|e| redact(&format!("HTTP {method} failed: {e}"), secret_to_redact))?;
    let status = response.status().as_u16();
    let text = response.body_mut().read_to_string().unwrap_or_default();
    if (200..300).contains(&status) {
        if text.trim().is_empty() {
            Ok(Value::Null)
        } else {
            serde_json::from_str(&text).map_err(|e| redact(&format!("invalid JSON response: {e}"), secret_to_redact))
        }
    } else {
        let snippet: String = text.trim().chars().take(240).collect();
        Err(redact(&format!("HTTP {status}: {snippet}"), secret_to_redact))
    }
}

/// ClickUp REST API v2 adapter (CON-143).
pub struct ClickUp {
    pub api_base: String,
    pub token: Option<String>,
    pub settings: Settings,
}

impl ClickUp {
    const DEFAULTS: (&'static str, &'static str, &'static str, &'static str, &'static str) = ("to do", "in progress", "blocked", "complete", "cancelled");

    fn auth(&self) -> Result<&str, String> {
        self.token.as_deref().filter(|s| !s.is_empty()).ok_or_else(|| "no ClickUp token configured (set with `multitool journal issues token`)".to_string())
    }

    fn call(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Value, String> {
        let token = self.auth()?;
        let url = format!("{}{path}", self.api_base.trim_end_matches('/'));
        json_request(&http_agent(), method, &url, token, Some(token), body)
    }
}

impl IssueTracker for ClickUp {
    fn name(&self) -> &str {
        "clickup"
    }

    fn connected(&self) -> Result<String, String> {
        let v = self.call("GET", "/user", None)?;
        let user = &v["user"];
        user["username"]
            .as_str()
            .or_else(|| user["email"].as_str())
            .map(str::to_string)
            .or_else(|| user["id"].as_u64().map(|id| id.to_string()))
            .ok_or_else(|| "ClickUp /user returned no user".to_string())
    }

    fn visibility(&self, place: &str) -> Result<String, String> {
        let v = self.call("GET", &format!("/list/{place}"), None)?;
        let name = v["name"].as_str().unwrap_or(place);
        Ok(format!("LIST {name}"))
    }

    fn open(&self, place: &str, title: &str, body: &str) -> Result<String, String> {
        let mut payload = json!({
            "name": title,
            "markdown_description": body,
        });
        if let Some(status) = self.settings.status_open.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            payload["status"] = json!(status);
        }
        let v = self.call("POST", &format!("/list/{place}/task"), Some(&payload))?;
        v["id"].as_str().map(str::to_string).ok_or_else(|| "ClickUp create task returned no id".to_string())
    }

    fn comment(&self, _place: &str, issue: &str, body: &str) -> Result<(), String> {
        self.call("POST", &format!("/task/{issue}/comment"), Some(&json!({ "comment_text": body }))).map(|_| ())
    }

    fn close(&self, place: &str, issue: &str, not_planned: bool, note: &str) -> Result<(), String> {
        if !note.trim().is_empty() {
            self.comment(place, issue, note)?;
        }
        let status = if not_planned { IssueStatus::Failed } else { IssueStatus::Done };
        self.set_status(place, issue, status, None)
    }

    fn reopen(&self, place: &str, issue: &str) -> Result<(), String> {
        self.set_status(place, issue, IssueStatus::Pending, None)
    }

    fn set_status(&self, place: &str, issue: &str, status: IssueStatus, note: Option<&str>) -> Result<(), String> {
        let target = self.settings.status_name(status, Self::DEFAULTS);
        self.call("PUT", &format!("/task/{issue}"), Some(&json!({ "status": target })))?;
        if let Some(n) = note.map(str::trim).filter(|s| !s.is_empty()) {
            self.comment(place, issue, n)?;
        }
        Ok(())
    }
}

/// Asana REST API 1.0 adapter (CON-143).
pub struct Asana {
    pub api_base: String,
    pub token: Option<String>,
}

impl Asana {
    fn auth(&self) -> Result<(String, &str), String> {
        let token = self.token.as_deref().filter(|s| !s.is_empty()).ok_or_else(|| "no Asana token configured (set with `multitool journal issues token`)".to_string())?;
        Ok((format!("Bearer {token}"), token))
    }

    fn call(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Value, String> {
        let (auth, token) = self.auth()?;
        let url = format!("{}{path}", self.api_base.trim_end_matches('/'));
        json_request(&http_agent(), method, &url, &auth, Some(token), body)
    }
}

impl IssueTracker for Asana {
    fn name(&self) -> &str {
        "asana"
    }

    fn connected(&self) -> Result<String, String> {
        let v = self.call("GET", "/users/me", None)?;
        let data = &v["data"];
        data["name"]
            .as_str()
            .or_else(|| data["email"].as_str())
            .or_else(|| data["gid"].as_str())
            .map(str::to_string)
            .ok_or_else(|| "Asana /users/me returned no user".to_string())
    }

    fn visibility(&self, place: &str) -> Result<String, String> {
        let v = self.call("GET", &format!("/projects/{place}"), None)?;
        let name = v["data"]["name"].as_str().unwrap_or(place);
        Ok(format!("PROJECT {name}"))
    }

    fn open(&self, place: &str, title: &str, body: &str) -> Result<String, String> {
        let payload = json!({
            "data": {
                "name": title,
                "notes": body,
                "projects": [place],
            }
        });
        let v = self.call("POST", "/tasks", Some(&payload))?;
        v["data"]["gid"].as_str().map(str::to_string).ok_or_else(|| "Asana POST /tasks returned no gid".to_string())
    }

    fn comment(&self, _place: &str, issue: &str, body: &str) -> Result<(), String> {
        self.call("POST", &format!("/tasks/{issue}/stories"), Some(&json!({ "data": { "text": body } }))).map(|_| ())
    }

    fn close(&self, place: &str, issue: &str, not_planned: bool, note: &str) -> Result<(), String> {
        if !note.trim().is_empty() {
            let text = if not_planned { format!("[cancelled] {note}") } else { note.to_string() };
            self.comment(place, issue, &text)?;
        }
        self.call("PUT", &format!("/tasks/{issue}"), Some(&json!({ "data": { "completed": true } }))).map(|_| ())
    }

    fn reopen(&self, _place: &str, issue: &str) -> Result<(), String> {
        self.call("PUT", &format!("/tasks/{issue}"), Some(&json!({ "data": { "completed": false } }))).map(|_| ())
    }

    fn set_status(&self, place: &str, issue: &str, status: IssueStatus, note: Option<&str>) -> Result<(), String> {
        let completed = matches!(status, IssueStatus::Done | IssueStatus::Failed);
        self.call("PUT", &format!("/tasks/{issue}"), Some(&json!({ "data": { "completed": completed } })))?;
        if let Some(n) = note.map(str::trim).filter(|s| !s.is_empty()) {
            self.comment(place, issue, &format!("[{}] {n}", status.as_str()))?;
        } else if status == IssueStatus::Failed {
            self.comment(place, issue, "[failed] Marked failed in the journal")?;
        }
        Ok(())
    }
}

/// Converts plain text to Atlassian Document Format (ADF v1) for Jira Cloud REST API v3.
fn adf_doc(text: &str) -> Value {
    let mut paragraphs = Vec::new();
    for line in text.lines() {
        if line.is_empty() {
            continue;
        }
        paragraphs.push(json!({
            "type": "paragraph",
            "content": [{ "type": "text", "text": line }]
        }));
    }
    if paragraphs.is_empty() {
        paragraphs.push(json!({
            "type": "paragraph",
            "content": [{ "type": "text", "text": " " }]
        }));
    }
    json!({
        "type": "doc",
        "version": 1,
        "content": paragraphs,
    })
}

/// Atlassian Jira Cloud REST API v3 adapter (CON-143).
pub struct Jira {
    pub api_base: Option<String>,
    pub email: Option<String>,
    pub token: Option<String>,
    pub issue_type: String,
    pub settings: Settings,
}

impl Jira {
    const DEFAULTS: (&'static str, &'static str, &'static str, &'static str, &'static str) = ("To Do", "In Progress", "Blocked", "Done", "Cancelled");

    fn base(&self) -> Result<&str, String> {
        self.api_base.as_deref().filter(|s| !s.is_empty()).ok_or_else(|| "no Jira site_url configured (set with `multitool journal issues url <https://...atlassian.net>`)".to_string())
    }

    fn auth(&self) -> Result<(String, &str), String> {
        let email = self.email.as_deref().map(str::trim).filter(|s| !s.is_empty()).ok_or_else(|| "no Jira email configured (set with `multitool journal issues email <you@example.com>`)".to_string())?;
        let token = self.token.as_deref().filter(|s| !s.is_empty()).ok_or_else(|| "no Jira API token configured (set with `multitool journal issues token`)".to_string())?;
        let encoded = base64::engine::general_purpose::STANDARD.encode(format!("{email}:{token}"));
        Ok((format!("Basic {encoded}"), token))
    }

    fn call(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Value, String> {
        let base = self.base()?;
        let (auth, token) = self.auth()?;
        let url = format!("{}{path}", base.trim_end_matches('/'));
        json_request(&http_agent(), method, &url, &auth, Some(token), body)
    }
}

impl IssueTracker for Jira {
    fn name(&self) -> &str {
        "jira"
    }

    fn connected(&self) -> Result<String, String> {
        let v = self.call("GET", "/myself", None)?;
        v["displayName"]
            .as_str()
            .or_else(|| v["emailAddress"].as_str())
            .or_else(|| v["accountId"].as_str())
            .map(str::to_string)
            .ok_or_else(|| "Jira /myself returned no user".to_string())
    }

    fn visibility(&self, place: &str) -> Result<String, String> {
        let v = self.call("GET", &format!("/project/{place}"), None)?;
        let name = v["name"].as_str().unwrap_or(place);
        Ok(format!("PROJECT {name}"))
    }

    fn open(&self, place: &str, title: &str, body: &str) -> Result<String, String> {
        let payload = json!({
            "fields": {
                "project": { "key": place },
                "summary": title,
                "description": adf_doc(body),
                "issuetype": { "name": self.issue_type },
            }
        });
        let v = self.call("POST", "/issue", Some(&payload))?;
        v["key"].as_str().or_else(|| v["id"].as_str()).map(str::to_string).ok_or_else(|| "Jira POST /issue returned no key".to_string())
    }

    fn comment(&self, _place: &str, issue: &str, body: &str) -> Result<(), String> {
        self.call("POST", &format!("/issue/{issue}/comment"), Some(&json!({ "body": adf_doc(body) }))).map(|_| ())
    }

    fn close(&self, place: &str, issue: &str, not_planned: bool, note: &str) -> Result<(), String> {
        if !note.trim().is_empty() {
            self.comment(place, issue, note)?;
        }
        let status = if not_planned { IssueStatus::Failed } else { IssueStatus::Done };
        self.set_status(place, issue, status, None)
    }

    fn reopen(&self, place: &str, issue: &str) -> Result<(), String> {
        self.set_status(place, issue, IssueStatus::Pending, None)
    }

    fn set_status(&self, place: &str, issue: &str, status: IssueStatus, note: Option<&str>) -> Result<(), String> {
        let target = self.settings.status_name(status, Self::DEFAULTS);
        let transitions = self.call("GET", &format!("/issue/{issue}/transitions"), None)?;
        if let Some(tid) = transitions["transitions"].as_array().and_then(|list| {
            list.iter()
                .find(|t| {
                    t["to"]["name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(&target))
                        || t["name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(&target))
                })
                .and_then(|t| t["id"].as_str())
        }) {
            self.call("POST", &format!("/issue/{issue}/transitions"), Some(&json!({ "transition": { "id": tid } })))?;
        }
        if let Some(n) = note.map(str::trim).filter(|s| !s.is_empty()) {
            self.comment(place, issue, n)?;
        }
        Ok(())
    }
}

/// A tracker planned and not built yet (CON-143): every call says so.
pub struct NotYet(pub &'static str);

impl IssueTracker for NotYet {
    fn name(&self) -> &str {
        self.0
    }
    fn connected(&self) -> Result<String, String> {
        Err(format!("{} is not implemented yet", self.0))
    }
    fn visibility(&self, _place: &str) -> Result<String, String> {
        self.connected()
    }
    fn open(&self, _place: &str, _title: &str, _body: &str) -> Result<String, String> {
        self.connected()
    }
    fn comment(&self, _place: &str, _issue: &str, _body: &str) -> Result<(), String> {
        self.connected().map(|_| ())
    }
    fn close(&self, _place: &str, _issue: &str, _not_planned: bool, _note: &str) -> Result<(), String> {
        self.connected().map(|_| ())
    }
    fn reopen(&self, _place: &str, _issue: &str) -> Result<(), String> {
        self.connected().map(|_| ())
    }
    fn set_status(&self, _place: &str, _issue: &str, _status: IssueStatus, _note: Option<&str>) -> Result<(), String> {
        self.connected().map(|_| ())
    }
}

/// The tracker a project's settings choose.
pub fn tracker(folder: &Path, settings: &Settings) -> Box<dyn IssueTracker> {
    match settings.tracker.as_deref().unwrap_or("github") {
        "gitlab" => Box::new(NotYet("gitlab")),
        "clickup" => Box::new(ClickUp {
            api_base: settings.api_base.clone().unwrap_or_else(|| "https://api.clickup.com/api/v2".to_string()),
            token: read_token(folder, settings),
            settings: settings.clone(),
        }),
        "asana" => Box::new(Asana {
            api_base: settings.api_base.clone().unwrap_or_else(|| "https://app.asana.com/api/1.0".to_string()),
            token: read_token(folder, settings),
        }),
        "jira" => {
            let api_base = settings
                .api_base
                .clone()
                .or_else(|| settings.site_url.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(|u| format!("{}/rest/api/3", u.trim_end_matches('/'))));
            Box::new(Jira {
                api_base,
                email: settings.email.clone(),
                token: read_token(folder, settings),
                issue_type: settings.issue_type.clone().filter(|s| !s.trim().is_empty()).unwrap_or_else(|| "Task".to_string()),
                settings: settings.clone(),
            })
        }
        _ => Box::new(GitHub { binary: settings.gh_binary.clone().unwrap_or_else(|| "gh".to_string()), config_dir: gh_dir(folder, settings) }),
    }
}

/// An issue's title: the entry's first line, cut to fit.
pub fn title_of(record: &JournalRecord) -> String {
    let first = record.body.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("journal todo");
    let mut title: String = first.chars().take(120).collect();
    if first.chars().count() > 120 {
        title.push('…');
    }
    format!("journal#{}: {title}", record.id)
}

/// An issue's body or a comment: the entry whole, its flags, tags and id.
pub fn text_of(record: &JournalRecord) -> String {
    let flags = if record.flags.is_empty() { String::new() } else { format!(" · flags: {}", record.flags.join(", ")) };
    let tags = if record.tags.is_empty() { String::new() } else { format!(" · tags: {}", record.tags.join(", ")) };
    format!("**journal#{}** · {}{flags}{tags}\n\n{}", record.id, record.category, record.body)
}

/// The `journal#N` an entry's text names.
pub fn references(text: &str) -> Vec<u64> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find("journal#") {
        rest = &rest[at + "journal#".len()..];
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        if let Ok(n) = digits.parse()
            && !out.contains(&n)
        {
            out.push(n);
        }
    }
    out
}

/// What the worker reads of a project's journal.
pub trait Journal {
    fn get(&self, id: u64) -> Option<JournalRecord>;
    /// The todo at the root of an entry's branch.
    fn branch_root(&self, id: u64) -> Option<u64>;
}

/// Sends one item. Ok(()) when it is done or has nothing to do; Err to try again later.
pub fn send(item: &Item, folder: &Path, place: &str, tracker: &dyn IssueTracker, journal: &dyn Journal) -> Result<(), String> {
    let mut map = issues(folder);
    match &item.action {
        Action::Open { id } => {
            if map.contains_key(id) {
                return Ok(());
            }
            let Some(record) = journal.get(*id) else { return Ok(()) };
            let issue = tracker.open(place, &title_of(&record), &text_of(&record))?;
            map.insert(*id, issue);
            set_issues(folder, &map).map_err(|e| e.to_string())
        }
        Action::Comment { entry, todo } => {
            let Some(record) = journal.get(*entry) else { return Ok(()) };
            let mut todos: Vec<u64> = todo.iter().copied().collect();
            if todo.is_none() {
                todos.extend(references(&record.body));
                todos.extend(journal.branch_root(*entry).filter(|root| root != entry));
            }
            todos.dedup();
            let starts_work = record.body.trim_start().starts_with("Implements ") || record.flags.iter().any(|f| f == "unverified");
            let mut done = Vec::new();
            for todo in todos {
                if let Some(issue) = map.get(&todo).cloned().filter(|issue| !done.contains(issue)) {
                    tracker.comment(place, &issue, &text_of(&record))?;
                    if starts_work {
                        tracker.set_status(place, &issue, IssueStatus::InProgress, None)?;
                    }
                    done.push(issue);
                }
            }
            Ok(())
        }
        Action::Close { id, resolution, not_planned } => match map.get(id) {
            Some(issue) => tracker.close(place, issue, *not_planned, &format!("Closed in the journal: {resolution}")),
            None => Ok(()),
        },
        Action::Reopen { id } => match map.get(id) {
            Some(issue) => tracker.reopen(place, issue),
            None => Ok(()),
        },
        Action::SetStatus { id, status, note } => match map.get(id) {
            Some(issue) => tracker.set_status(place, issue, *status, note.as_deref()),
            None => Ok(()),
        },
    }
}

/// Why a project's queue is not being sent, in words for the settings and the status, or None.
pub fn why_not(settings: &Settings, place: Option<&str>, tracker: &dyn IssueTracker) -> Option<String> {
    if !settings.enabled {
        return Some("off: 'Send journal todos to issues' is not turned on".to_string());
    }
    let Some(place) = place else {
        return Some(match tracker.name() {
            "github" => "the project has no GitHub remote (git remote get-url origin) and no place configured".to_string(),
            "clickup" => "no ClickUp list_id configured (set with `multitool journal issues place <list_id>`)".to_string(),
            "asana" => "no Asana project_gid configured (set with `multitool journal issues place <project_gid>`)".to_string(),
            "jira" => "no Jira project key configured (set with `multitool journal issues place <PROJECT_KEY>`)".to_string(),
            other => format!("no destination configured for {other}"),
        });
    };
    if let Err(e) = tracker.connected() {
        return Some(format!("not connected: {e}"));
    }
    match tracker.visibility(place) {
        Err(e) => Some(format!("{place}: {e}")),
        Ok(v) if tracker.name() == "github" && v.starts_with("PUBLIC") && !settings.public_ok => {
            Some(format!("{place} is public: confirm with `multitool journal issues on --public` to send its todos there"))
        }
        Ok(v) if tracker.name() == "github" && v.split_whitespace().nth(1).is_some_and(|p| matches!(p, "READ" | "NONE" | "")) => {
            Some(format!("{place}: this account cannot write issues there ({v})"))
        }
        Ok(_) => None,
    }
}

/// The worker: every tick, each project's queue that has items is sent in order while the tracker
/// takes them; a failure waits, doubling up to BACKOFF_MAX, and is tried again. Runs until `stop`.
pub fn run(data_dir: PathBuf, journal_of: impl Fn(&str) -> Option<Box<dyn Journal>>, stop: impl Fn() -> bool) {
    let mut wait: BTreeMap<PathBuf, (Instant, Duration)> = BTreeMap::new();
    while !stop() {
        std::thread::sleep(TICK);
        let Ok(projects) = std::fs::read_dir(data_dir.join("journal-trackers")) else { continue };
        for project in projects.flatten() {
            let folder = project.path();
            let items = queue(&folder);
            if items.is_empty() || wait.get(&folder).is_some_and(|(at, _)| Instant::now() < *at) {
                continue;
            }
            let settings = read_settings(&folder);
            if !settings.enabled {
                // Off: what was queued goes, nothing is sent (CON-139).
                let _ = set_queue(&folder, &[]);
                continue;
            }
            let root = items[0].root.clone();
            let place = effective_place(&root, &settings);
            let tracker = tracker(&folder, &settings);
            let failed = match (why_not(&settings, place.as_deref(), tracker.as_ref()), journal_of(&root)) {
                (Some(why), _) => Some(why),
                (None, None) => Some("the project's journal cannot be read".to_string()),
                (None, Some(journal)) => {
                    let mut left = items.clone();
                    let mut failed = None;
                    while let Some(item) = left.first().cloned() {
                        match send(&item, &folder, place.as_deref().unwrap_or_default(), tracker.as_ref(), journal.as_ref()) {
                            Ok(()) => {
                                left.remove(0);
                                let _ = set_queue(&folder, &left);
                            }
                            Err(e) => {
                                failed = Some(e);
                                break;
                            }
                        }
                    }
                    failed
                }
            };
            match failed {
                None => {
                    wait.remove(&folder);
                }
                Some(why) => {
                    let next = wait.get(&folder).map_or(TICK, |(_, d)| (*d * 2).min(BACKOFF_MAX));
                    wait.insert(folder.clone(), (Instant::now() + next, next));
                    let _ = std::fs::write(folder.join("last-error.txt"), &why);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_github_remote_in_every_form_is_one_place() {
        for url in ["git@github.com:Foo/bar.git", "https://github.com/Foo/bar", "ssh://git@github.com/Foo/bar.git", "https://github.com/Foo/bar/"] {
            assert_eq!(github_place(url).as_deref(), Some("Foo/bar"), "{url}");
        }
        assert_eq!(github_place("git@gitlab.com:a/b.git"), None);
        assert_eq!(github_place("/local/path"), None);
    }

    #[test]
    fn references_and_titles() {
        assert_eq!(references("Implements journal#12, cites journal#7 and journal#12."), [12, 7]);
        let record = JournalRecord { id: 5, body: format!("  \n{}", "x".repeat(200)), ..Default::default() };
        let title = title_of(&record);
        assert!(title.starts_with("journal#5: ") && title.ends_with('…') && title.chars().count() < 140, "{title}");
    }

    #[test]
    fn legacy_numeric_issues_json_reads_as_strings() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("issues.json"), r#"{"1": 7, "2": "PROJ-42"}"#).unwrap();
        let map = issues(dir.path());
        assert_eq!(map.get(&1).map(String::as_str), Some("7"));
        assert_eq!(map.get(&2).map(String::as_str), Some("PROJ-42"));
    }

    #[test]
    fn status_parsing_and_adf_generation() {
        assert_eq!(IssueStatus::parse("pending"), Some(IssueStatus::Pending));
        assert_eq!(IssueStatus::parse("in_progress"), Some(IssueStatus::InProgress));
        assert_eq!(IssueStatus::parse("blocked"), Some(IssueStatus::Blocked));
        assert_eq!(IssueStatus::parse("done"), Some(IssueStatus::Done));
        assert_eq!(IssueStatus::parse("failed"), Some(IssueStatus::Failed));
        assert_eq!(IssueStatus::parse("unknown"), None);

        let doc = adf_doc("Line 1\n\nLine 2");
        assert_eq!(doc["type"], "doc");
        assert_eq!(doc["version"], 1);
        assert_eq!(doc["content"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn token_file_roundtrip_and_redaction() {
        let dir = tempfile::tempdir().unwrap();
        let settings = Settings::default();
        assert_eq!(read_token(dir.path(), &settings), None);
        write_token(dir.path(), "pk_secret_123").unwrap();
        assert_eq!(read_token(dir.path(), &settings).as_deref(), Some("pk_secret_123"));
        assert_eq!(token_source(dir.path(), &settings).as_deref(), Some("file"));
        assert_eq!(redact("failed with pk_secret_123 here", Some("pk_secret_123")), "failed with [redacted] here");
        write_token(dir.path(), "").unwrap();
        assert_eq!(read_token(dir.path(), &settings), None);
    }
}
