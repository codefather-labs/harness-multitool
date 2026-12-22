//! Pluggable storage backends for the project journal, mind maps and flowcharts (CON-231, IF-28).
//!
//! - Built-in SQLite (`crates/memory-journal`) is the zero-setup default when neither
//!   `MULTITOOL_JOURNAL_ADAPTER` nor `.harness/journal.toml` selects another adapter.
//! - Compiled external adapters live globally in `$MULTITOOL_HOME/journal-adapters/<name>/`
//!   (`~/.harness/journal-adapters/<name>/` by default), built on `harness-journal`
//!   (`<data_dir>/sdk/harness-journal`). Scripts (`#!`) are refused; only binaries pinned by
//!   SHA-256 in `<data_dir>/daemon/journal_adapters.json` run.
//! - `.harness/journal.toml` holds `adapter` and non-secret connection parameters (`url`,
//!   `database`, `user`, `dsn_env`, `password_env`); raw secrets or `user:password@` URLs in
//!   `.harness/journal.toml` are refused. Secrets entered in `Settings > Journal` live in `0600`
//!   `<data_dir>/daemon/journal_secrets.json`.
//! - Startup `MULTITOOL_JOURNAL_ADAPTER` (and `MULTITOOL_JOURNAL_*`) env vars are forwarded on
//!   window `/register` to an already-running daemon and honored directly by CLI commands.

use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use harness_api::*;
use harness_journal::{
    AdapterConfig, DashboardData, Op, Request as WireRequest, Response as WireResponse,
    WireImportReport, WireJournalEntry, WireJournalFilter, WireJournalRecord, WireMapData,
    WireNewMapNode, WireRelatedCandidate,
};
use harness_memory_journal::{journal, mindmap, plugin::JournalMemory, project, transfer};
use rusqlite::OptionalExtension;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::project_callbacks::{Standing, sha256};

pub const ADAPTER_ENV: &str = "MULTITOOL_JOURNAL_ADAPTER";
pub const URL_ENV: &str = "MULTITOOL_JOURNAL_URL";
pub const DATABASE_ENV: &str = "MULTITOOL_JOURNAL_DATABASE";
pub const USER_ENV: &str = "MULTITOOL_JOURNAL_USER";
pub const PASSWORD_ENV: &str = "MULTITOOL_JOURNAL_PASSWORD";

pub const SCRIPT_REFUSED: &str = "a journal adapter is a compiled Rust program (CON-231), not a script: build it with multitool journal adapter build";

const FORBIDDEN_SECRET_KEYS: [&str; 6] = ["password", "passwd", "secret", "token", "api_key", "apikey"];

/// Global folder holding compiled journal adapters (`~/.harness/journal-adapters` by default, or
/// `$MULTITOOL_HOME/journal-adapters`; `<data_dir>/home/journal-adapters` in isolated tests).
pub fn adapters_dir(data_dir: &Path) -> PathBuf {
    project::home_for(data_dir).join("journal-adapters")
}

/// Canonical project key string (`git:host/owner/repo` or folder path) and SQLite file place.
pub fn project_place(data_dir: &Path, root: &str) -> (String, project::Place) {
    let place = project::place(data_dir, Path::new(root), crate::git_origin(root).as_deref());
    let key = place.key.to_string_lossy().into_owned();
    (key, place)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FoundAdapter {
    pub name: String,
    pub description: String,
    pub template: String,
    pub default_url: String,
    pub default_database: String,
    pub default_user: String,
    pub handler: PathBuf,
    pub folder: PathBuf,
    pub problem: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct AdapterManifest {
    #[serde(default)]
    description: String,
    #[serde(default)]
    template: String,
    #[serde(default)]
    handler: Option<String>,
    #[serde(default)]
    default_url: String,
    #[serde(default)]
    default_database: String,
    #[serde(default)]
    default_user: String,
}

fn default_binary_rel(name: &str) -> String {
    if cfg!(windows) {
        format!("target/release/{name}.exe")
    } else {
        format!("target/release/{name}")
    }
}

fn is_script(path: &Path) -> bool {
    use std::io::Read;
    let mut head = [0u8; 2];
    std::fs::File::open(path).and_then(|mut f| f.read_exact(&mut head)).is_ok() && &head == b"#!"
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    path.is_file()
}

pub fn found_adapters(data_dir: &Path) -> Vec<FoundAdapter> {
    let base = adapters_dir(data_dir);
    let Ok(dirs) = std::fs::read_dir(&base) else { return Vec::new() };
    let mut out: Vec<FoundAdapter> = dirs
        .flatten()
        .filter(|d| d.path().is_dir())
        .filter_map(|d| read_adapter(&d.path()))
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

pub fn find_adapter(data_dir: &Path, name: &str) -> Option<FoundAdapter> {
    let folder = adapters_dir(data_dir).join(name);
    folder.is_dir().then(|| read_adapter(&folder)).flatten()
}

fn read_adapter(folder: &Path) -> Option<FoundAdapter> {
    let name = folder.file_name()?.to_string_lossy().into_owned();
    let mut problem = None;
    let manifest = match std::fs::read_to_string(folder.join("config.toml")) {
        Ok(text) => toml::from_str::<AdapterManifest>(&text).unwrap_or_else(|e| {
            problem = Some(format!("config.toml is not valid: {}", e.message()));
            AdapterManifest::default()
        }),
        Err(_) => {
            problem = Some("no config.toml".to_string());
            AdapterManifest::default()
        }
    };
    let rel = manifest.handler.unwrap_or_else(|| default_binary_rel(&name));
    let mut handler = folder.join(&rel);
    if cfg!(windows) && !handler.is_file() && handler.extension().is_none() {
        let with_exe = handler.with_extension("exe");
        if with_exe.is_file() {
            handler = with_exe;
        }
    }
    if problem.is_none() && !is_executable(&handler) {
        problem = Some(format!("{} is not built yet (run `multitool journal adapter build {name}`)", handler.display()));
    }
    if problem.is_none() && is_script(&handler) {
        problem = Some(SCRIPT_REFUSED.to_string());
    }
    Some(FoundAdapter {
        name,
        description: manifest.description,
        template: if manifest.template.is_empty() { "custom".into() } else { manifest.template },
        default_url: manifest.default_url,
        default_database: manifest.default_database,
        default_user: manifest.default_user,
        handler,
        folder: folder.to_path_buf(),
        problem,
    })
}

// ---------------------------------------------------------------------------
// Global SHA-256 trust (<data_dir>/daemon/journal_adapters.json)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
struct Approved {
    path: String,
    sha256: String,
}

pub struct AdapterTrust {
    path: PathBuf,
    map: BTreeMap<String, Approved>,
}

impl AdapterTrust {
    pub fn load(daemon_dir: &Path) -> Self {
        let path = daemon_dir.join("journal_adapters.json");
        let map = std::fs::read_to_string(&path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        AdapterTrust { path, map }
    }

    fn save(&self) -> Result<(), String> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("creating {}: {e}", dir.display()))?;
        }
        let text = serde_json::to_string_pretty(&self.map).map_err(|e| e.to_string())?;
        super::write_private(&self.path, &text).map_err(|e| e.to_string())
    }

    pub fn standing(&self, found: &FoundAdapter) -> Standing {
        match self.map.get(&found.name) {
            None => Standing::Unapproved,
            Some(a)
                if a.path == found.handler.to_string_lossy()
                    && sha256(&found.handler).as_deref() == Some(a.sha256.as_str()) =>
            {
                Standing::Approved
            }
            Some(_) => Standing::Changed,
        }
    }

    pub fn approved_sha(&self, found: &FoundAdapter) -> Option<String> {
        let a = self.map.get(&found.name)?;
        (a.path == found.handler.to_string_lossy()
            && sha256(&found.handler).as_deref() == Some(a.sha256.as_str()))
        .then(|| a.sha256.clone())
    }

    pub fn approve(&mut self, found: &FoundAdapter) -> Result<(), String> {
        if let Some(problem) = &found.problem {
            return Err(problem.clone());
        }
        let digest = sha256(&found.handler)
            .ok_or_else(|| format!("{} cannot be read", found.handler.display()))?;
        self.map.insert(
            found.name.clone(),
            Approved { path: found.handler.to_string_lossy().into_owned(), sha256: digest },
        );
        self.save()
    }
}

// ---------------------------------------------------------------------------
// User-private 0600 secrets (<data_dir>/daemon/journal_secrets.json)
// ---------------------------------------------------------------------------

pub struct AdapterSecrets {
    path: PathBuf,
    /// project_key -> adapter_name -> password
    map: BTreeMap<String, BTreeMap<String, String>>,
}

impl AdapterSecrets {
    pub fn load(daemon_dir: &Path) -> Self {
        let path = daemon_dir.join("journal_secrets.json");
        let map = std::fs::read_to_string(&path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        AdapterSecrets { path, map }
    }

    fn save(&self) -> Result<(), String> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("creating {}: {e}", dir.display()))?;
        }
        let text = serde_json::to_string_pretty(&self.map).map_err(|e| e.to_string())?;
        super::write_private(&self.path, &text).map_err(|e| e.to_string())
    }

    pub fn get(&self, project_key: &str, adapter: &str) -> Option<String> {
        self.map.get(project_key)?.get(adapter).cloned().filter(|s| !s.is_empty())
    }

    pub fn has(&self, project_key: &str, adapter: &str) -> bool {
        self.get(project_key, adapter).is_some()
    }

    pub fn set(&mut self, project_key: &str, adapter: &str, password: &str) -> Result<(), String> {
        if password.is_empty() {
            if let Some(sub) = self.map.get_mut(project_key) {
                sub.remove(adapter);
                if sub.is_empty() {
                    self.map.remove(project_key);
                }
            }
        } else {
            self.map
                .entry(project_key.to_string())
                .or_default()
                .insert(adapter.to_string(), password.to_string());
        }
        self.save()
    }
}

// ---------------------------------------------------------------------------
// Per-project `.harness/journal.toml` (secrets forbidden) & startup env override
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectJournalConfig {
    #[serde(default = "default_sqlite")]
    pub adapter: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub database: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dsn_env: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password_env: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra: BTreeMap<String, String>,
}

fn default_sqlite() -> String {
    "sqlite".to_string()
}

impl Default for ProjectJournalConfig {
    fn default() -> Self {
        ProjectJournalConfig {
            adapter: "sqlite".to_string(),
            url: None,
            database: None,
            user: None,
            dsn_env: None,
            password_env: None,
            extra: BTreeMap::new(),
        }
    }
}

/// Checks whether a URL string embeds `scheme://user:password@host`.
pub fn url_has_embedded_password(url: &str) -> bool {
    let rest = match url.split_once("://") {
        Some((_, r)) => r,
        None => return false,
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    if let Some((userinfo, _host)) = authority.rsplit_once('@')
        && let Some((_, pw)) = userinfo.split_once(':')
    {
        return !pw.is_empty();
    }
    false
}

pub fn project_config_path(root: &str) -> PathBuf {
    Path::new(root).join(".harness").join("journal.toml")
}

pub fn validate_no_secrets_in_toml(table: &toml::Table) -> Result<(), String> {
    for key in table.keys() {
        let lower = key.to_lowercase();
        if FORBIDDEN_SECRET_KEYS.contains(&lower.as_str()) {
            return Err(format!(
                "`.harness/journal.toml` must not contain `{key}` (CON-231): enter secrets in Settings > Journal (stored 0600 locally) or use `password_env` / `{PASSWORD_ENV}`"
            ));
        }
    }
    if let Some(extra) = table.get("extra").and_then(toml::Value::as_table) {
        for key in extra.keys() {
            let lower = key.to_lowercase();
            if FORBIDDEN_SECRET_KEYS.contains(&lower.as_str()) {
                return Err(format!(
                    "`.harness/journal.toml` `[extra]` must not contain `{key}` (CON-231)"
                ));
            }
        }
    }
    if let Some(url) = table.get("url").and_then(toml::Value::as_str)
        && url_has_embedded_password(url)
    {
        return Err(
            "`.harness/journal.toml` `url` must not embed `user:password@` credentials (CON-231): put `user` in journal.toml and password in Settings > Journal or `MULTITOOL_JOURNAL_PASSWORD`"
                .to_string(),
        );
    }
    Ok(())
}

pub fn read_project_config(root: &str) -> Result<ProjectJournalConfig, String> {
    let path = project_config_path(root);
    if !path.is_file() {
        return Ok(ProjectJournalConfig::default());
    }
    let text = std::fs::read_to_string(&path)
        .map_err(|e| format!("reading {}: {e}", path.display()))?;
    let table: toml::Table = toml::from_str(&text)
        .map_err(|e| format!("{} is not valid TOML: {}", path.display(), e.message()))?;
    validate_no_secrets_in_toml(&table)?;
    let mut cfg: ProjectJournalConfig = toml::from_str(&text)
        .map_err(|e| format!("{} is not valid: {}", path.display(), e.message()))?;
    cfg.adapter = cfg.adapter.trim().to_string();
    if cfg.adapter.is_empty() {
        cfg.adapter = "sqlite".into();
    }
    Ok(cfg)
}

pub fn write_project_config(root: &str, cfg: &ProjectJournalConfig) -> Result<(), String> {
    if let Some(url) = cfg.url.as_deref()
        && url_has_embedded_password(url)
    {
        return Err(
            "`url` must not embed `user:password@` credentials (CON-231): enter the password in the Password field instead"
                .to_string(),
        );
    }
    for k in cfg.extra.keys() {
        if FORBIDDEN_SECRET_KEYS.contains(&k.to_lowercase().as_str()) {
            return Err(format!("`{k}` is a secret and cannot be saved in `.harness/journal.toml`"));
        }
    }
    let path = project_config_path(root);
    let clean = ProjectJournalConfig {
        adapter: if cfg.adapter.trim().is_empty() { "sqlite".into() } else { cfg.adapter.trim().to_string() },
        url: cfg.url.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string),
        database: cfg.database.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string),
        user: cfg.user.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string),
        dsn_env: cfg.dsn_env.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string),
        password_env: cfg.password_env.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string),
        extra: cfg.extra.clone(),
    };
    if clean.adapter == "sqlite"
        && clean.url.is_none()
        && clean.database.is_none()
        && clean.user.is_none()
        && clean.dsn_env.is_none()
        && clean.password_env.is_none()
        && clean.extra.is_empty()
        && !path.exists()
    {
        return Ok(());
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("creating {}: {e}", dir.display()))?;
    }
    let text = toml::to_string_pretty(&clean).map_err(|e| e.to_string())?;
    std::fs::write(&path, text).map_err(|e| format!("writing {}: {e}", path.display()))
}

/// Startup environment override (`MULTITOOL_JOURNAL_ADAPTER` + `MULTITOOL_JOURNAL_*`), forwarded
/// on window `/register` to an already-running daemon and honored directly by CLI commands.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeOverride {
    pub adapter: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub database: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
}

impl RuntimeOverride {
    pub fn from_env() -> Option<Self> {
        Self::from_lookup(|k| std::env::var(k).ok())
    }

    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Option<Self> {
        let adapter = get(ADAPTER_ENV).map(|s| s.trim().to_string()).filter(|s| !s.is_empty())?;
        let non_empty = |k: &str| get(k).map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        Some(RuntimeOverride {
            adapter,
            url: non_empty(URL_ENV),
            database: non_empty(DATABASE_ENV),
            user: non_empty(USER_ENV),
            password: get(PASSWORD_ENV).filter(|s| !s.is_empty()),
        })
    }
}

fn global_overrides() -> &'static Mutex<HashMap<(PathBuf, String), RuntimeOverride>> {
    static OVERRIDES: std::sync::OnceLock<Mutex<HashMap<(PathBuf, String), RuntimeOverride>>> =
        std::sync::OnceLock::new();
    OVERRIDES.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Process-wide shared worker pool for CLI commands and in-process `project_memory` / `project_dash` reads.
pub fn shared_pool() -> Arc<WorkerPool> {
    static POOL: std::sync::OnceLock<Arc<WorkerPool>> = std::sync::OnceLock::new();
    POOL.get_or_init(|| Arc::new(WorkerPool::new())).clone()
}

pub fn set_registered_override(data_dir: &Path, root: &str, ov: RuntimeOverride) {
    let (project_key, _) = project_place(data_dir, root);
    global_overrides()
        .lock()
        .expect("journal overrides")
        .insert((data_dir.to_path_buf(), project_key), ov);
}

pub fn clear_registered_override(data_dir: &Path, root: &str) {
    let (project_key, _) = project_place(data_dir, root);
    global_overrides()
        .lock()
        .expect("journal overrides")
        .remove(&(data_dir.to_path_buf(), project_key));
}

pub fn clear_all_registered_overrides(data_dir: &Path) {
    global_overrides()
        .lock()
        .expect("journal overrides")
        .retain(|(d, _), _| d != data_dir);
}

pub fn registered_override(data_dir: &Path, project_key: &str) -> Option<RuntimeOverride> {
    global_overrides()
        .lock()
        .expect("journal overrides")
        .get(&(data_dir.to_path_buf(), project_key.to_string()))
        .cloned()
}

#[derive(Debug, Clone)]
pub enum ResolvedBackend {
    Sqlite { place: project::Place },
    External {
        adapter: String,
        project_key: String,
        config: AdapterConfig,
    },
}

pub fn resolve_backend(
    data_dir: &Path,
    root: &str,
    runtime_override: Option<&RuntimeOverride>,
) -> Result<ResolvedBackend, String> {
    let (project_key, place) = project_place(data_dir, root);
    let reg_ov = registered_override(data_dir, &project_key);
    let env_ov = RuntimeOverride::from_env();
    let active_ov = runtime_override.or(reg_ov.as_ref()).or(env_ov.as_ref());

    // Even when overridden at runtime, validate `.harness/journal.toml` if present unless override explicitly picks sqlite.
    let file_cfg = match read_project_config(root) {
        Ok(c) => c,
        Err(e) if active_ov.is_some() => {
            let _ = e;
            ProjectJournalConfig::default()
        }
        Err(e) => return Err(e),
    };

    let adapter = active_ov
        .map(|o| o.adapter.as_str())
        .unwrap_or(file_cfg.adapter.as_str())
        .trim();

    if adapter.is_empty() || adapter == "sqlite" {
        return Ok(ResolvedBackend::Sqlite { place });
    }

    let found = find_adapter(data_dir, adapter);
    let secrets = AdapterSecrets::load(&data_dir.join("daemon"));

    let env_dsn = file_cfg
        .dsn_env
        .as_deref()
        .and_then(|k| std::env::var(k).ok())
        .filter(|s| !s.trim().is_empty());
    let env_pw = file_cfg
        .password_env
        .as_deref()
        .and_then(|k| std::env::var(k).ok())
        .filter(|s| !s.is_empty());

    let url = active_ov
        .and_then(|o| o.url.clone())
        .or(env_dsn)
        .or(file_cfg.url)
        .or_else(|| std::env::var(URL_ENV).ok().filter(|s| !s.trim().is_empty()))
        .or_else(|| found.as_ref().map(|f| f.default_url.clone()).filter(|s| !s.is_empty()));

    let database = active_ov
        .and_then(|o| o.database.clone())
        .or(file_cfg.database)
        .or_else(|| std::env::var(DATABASE_ENV).ok().filter(|s| !s.trim().is_empty()))
        .or_else(|| found.as_ref().map(|f| f.default_database.clone()).filter(|s| !s.is_empty()));

    let user = active_ov
        .and_then(|o| o.user.clone())
        .or(file_cfg.user)
        .or_else(|| std::env::var(USER_ENV).ok().filter(|s| !s.trim().is_empty()))
        .or_else(|| found.as_ref().map(|f| f.default_user.clone()).filter(|s| !s.is_empty()));

    let password = active_ov
        .and_then(|o| o.password.clone())
        .or(env_pw)
        .or_else(|| secrets.get(&project_key, adapter))
        .or_else(|| std::env::var(PASSWORD_ENV).ok().filter(|s| !s.is_empty()));

    Ok(ResolvedBackend::External {
        adapter: adapter.to_string(),
        project_key,
        config: AdapterConfig {
            url,
            database,
            user,
            password,
            extra: file_cfg.extra,
        },
    })
}

// ---------------------------------------------------------------------------
// Persistent JSON-lines stdio worker pool (IF-28)
// ---------------------------------------------------------------------------

struct Worker {
    sha256: String,
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[derive(Default)]
pub struct WorkerPool {
    next_id: AtomicU64,
    workers: Mutex<HashMap<String, Worker>>,
}

impl WorkerPool {
    pub fn new() -> Self {
        WorkerPool {
            next_id: AtomicU64::new(1),
            workers: Mutex::new(HashMap::new()),
        }
    }

    pub fn drop_adapter(&self, name: &str) {
        self.workers.lock().expect("worker pool").remove(name);
    }

    pub fn stop_all(&self) {
        self.workers.lock().expect("worker pool").clear();
    }

    #[allow(clippy::too_many_arguments)]
    pub fn call(
        &self,
        data_dir: &Path,
        adapter: &str,
        project: &str,
        root: &str,
        owner: &str,
        config: &AdapterConfig,
        op: Op,
    ) -> Result<Value, String> {
        let found = find_adapter(data_dir, adapter).ok_or_else(|| {
            format!(
                "journal adapter `{adapter}` is not installed in {} (create it with `multitool journal adapter new {adapter}`)",
                adapters_dir(data_dir).display()
            )
        })?;
        if let Some(problem) = &found.problem {
            self.drop_adapter(adapter);
            return Err(format!("journal adapter `{adapter}`: {problem}"));
        }
        let trust = AdapterTrust::load(&data_dir.join("daemon"));
        let Some(approved_sha) = trust.approved_sha(&found) else {
            self.drop_adapter(adapter);
            let why = match trust.standing(&found) {
                Standing::Unapproved => "not approved yet",
                Standing::Changed => "its binary changed since it was approved",
                Standing::Approved => "not approved",
            };
            return Err(format!(
                "journal adapter `{adapter}` is {why}: open Settings > Journal and press `a` to approve its SHA-256"
            ));
        };

        let req_id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let req = WireRequest {
            id: req_id,
            project: project.to_string(),
            root: root.to_string(),
            owner: owner.to_string(),
            config: config.clone(),
            op,
        };
        let encoded = serde_json::to_string(&req).map_err(|e| e.to_string())?;

        let mut guard = self.workers.lock().expect("worker pool");
        let needs_spawn = match guard.get_mut(adapter) {
            Some(w) => w.sha256 != approved_sha || w.child.try_wait().ok().flatten().is_some(),
            None => true,
        };
        if needs_spawn {
            guard.remove(adapter);
            let mut cmd = Command::new(&found.handler);
            harness_platform_native::no_window(&mut cmd);
            let mut child = cmd
                .current_dir(&found.folder)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::inherit())
                .spawn()
                .map_err(|e| format!("starting journal adapter `{adapter}` ({}): {e}", found.handler.display()))?;
            let stdin = child.stdin.take().ok_or("adapter stdin missing")?;
            let stdout = BufReader::new(child.stdout.take().ok_or("adapter stdout missing")?);
            guard.insert(adapter.to_string(), Worker { sha256: approved_sha, child, stdin, stdout });
        }

        let worker = guard.get_mut(adapter).expect("spawned above");
        if let Err(e) = writeln!(worker.stdin, "{encoded}").and_then(|()| worker.stdin.flush()) {
            guard.remove(adapter);
            return Err(format!("writing to journal adapter `{adapter}`: {e}"));
        }
        let mut line = String::new();
        match worker.stdout.read_line(&mut line) {
            Ok(0) => {
                guard.remove(adapter);
                return Err(format!("journal adapter `{adapter}` exited unexpectedly (EOF)"));
            }
            Ok(_) => {}
            Err(e) => {
                guard.remove(adapter);
                return Err(format!("reading from journal adapter `{adapter}`: {e}"));
            }
        }
        let resp: WireResponse = serde_json::from_str(line.trim())
            .map_err(|e| format!("invalid JSON from journal adapter `{adapter}`: {e}"))?;
        if let Some(err) = resp.error {
            return Err(err);
        }
        Ok(resp.ok.unwrap_or(Value::Null))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn call_typed<T: DeserializeOwned>(
        &self,
        data_dir: &Path,
        adapter: &str,
        project: &str,
        root: &str,
        owner: &str,
        config: &AdapterConfig,
        op: Op,
    ) -> Result<T, String> {
        let val = self.call(data_dir, adapter, project, root, owner, config, op)?;
        serde_json::from_value(val).map_err(|e| format!("decoding `{adapter}` reply: {e}"))
    }
}

// ---------------------------------------------------------------------------
// Unified ProjectStore (implements harness_api::Memory + dashboard / PASM / transfer)
// ---------------------------------------------------------------------------

pub enum ProjectStore {
    Sqlite {
        place: project::Place,
        memory: JournalMemory,
    },
    External {
        data_dir: PathBuf,
        adapter: String,
        project_key: String,
        root: String,
        owner: String,
        config: AdapterConfig,
        pool: Arc<WorkerPool>,
    },
}

fn ready<'a, T: 'a>(v: T) -> BoxFuture<'a, T> {
    Box::pin(std::future::ready(v))
}

fn wire_to_record(w: WireJournalRecord) -> JournalRecord {
    JournalRecord {
        id: w.id,
        created: w.created,
        category: w.category,
        tags: w.tags,
        body: w.body,
        flags: w.flags,
        blocked_by: w.blocked_by,
        blocker_dropped: w.blocker_dropped,
        open: w.open,
        proofs: w.proofs,
        member: w.member,
    }
}

fn wire_to_map(w: WireMapData) -> MapData {
    MapData {
        id: w.id,
        title: w.title,
        kind: if w.kind == "flowchart" { MapKind::Flowchart } else { MapKind::MindMap },
        direction: w.direction,
        root: w.root,
        nodes: w
            .nodes
            .into_iter()
            .map(|n| MapNode {
                id: n.id,
                parent: n.parent,
                kind: n.kind,
                text: n.text,
                state: n.state,
                refs: n.refs,
                member: n.member,
            })
            .collect(),
        edges: w
            .edges
            .into_iter()
            .map(|e| MapEdge { from: e.from, to: e.to, label: e.label, refs: e.refs })
            .collect(),
        links: w
            .links
            .into_iter()
            .map(|l| MapCrossLink {
                from_map: l.from_map,
                from_node: l.from_node,
                to_map: l.to_map,
                to_node: l.to_node,
                label: l.label,
            })
            .collect(),
    }
}

impl ProjectStore {
    pub fn open(
        data_dir: &Path,
        root: &str,
        owner: &str,
        pool: Arc<WorkerPool>,
        runtime_override: Option<&RuntimeOverride>,
    ) -> Result<Self, String> {
        match resolve_backend(data_dir, root, runtime_override)? {
            ResolvedBackend::Sqlite { place } => {
                let memory = JournalMemory::open_at(&place.file, &place.key, owner)?;
                Ok(ProjectStore::Sqlite { place, memory })
            }
            ResolvedBackend::External { adapter, project_key, config } => Ok(ProjectStore::External {
                data_dir: data_dir.to_path_buf(),
                adapter,
                project_key,
                root: root.to_string(),
                owner: owner.to_string(),
                config,
                pool,
            }),
        }
    }

    pub fn adapter_name(&self) -> &str {
        match self {
            ProjectStore::Sqlite { .. } => "sqlite",
            ProjectStore::External { adapter, .. } => adapter.as_str(),
        }
    }

    pub fn has_journal(
        data_dir: &Path,
        root: &str,
        pool: &Arc<WorkerPool>,
        runtime_override: Option<&RuntimeOverride>,
    ) -> bool {
        match resolve_backend(data_dir, root, runtime_override) {
            Ok(ResolvedBackend::Sqlite { place }) => place.file.exists(),
            Ok(ResolvedBackend::External { adapter, project_key, config }) => pool
                .call_typed::<bool>(data_dir, &adapter, &project_key, root, "dashboard", &config, Op::HasJournal)
                .unwrap_or(false),
            Err(_) => false,
        }
    }

    pub fn version_of(
        data_dir: &Path,
        root: &str,
        pool: &Arc<WorkerPool>,
        runtime_override: Option<&RuntimeOverride>,
    ) -> String {
        match resolve_backend(data_dir, root, runtime_override) {
            Ok(ResolvedBackend::Sqlite { place }) => {
                let Ok(Some(conn)) = journal::open_at(&place.file, &place.key, false) else {
                    return "none".to_string();
                };
                let entries: i64 = conn.query_row("SELECT COUNT(*) FROM entries", [], |r| r.get(0)).unwrap_or(0);
                let flags: i64 = conn
                    .query_row("SELECT COALESCE(SUM(COALESCE(closed_at, set_at)), 0) FROM entry_flags", [], |r| r.get(0))
                    .unwrap_or(0);
                let maps: i64 = conn
                    .query_row("SELECT COALESCE(SUM(updated_at), 0) FROM mindmaps", [], |r| r.get(0))
                    .unwrap_or(0);
                let nodes: i64 = conn.query_row("SELECT COUNT(*) FROM mindmap_nodes", [], |r| r.get(0)).unwrap_or(0);
                format!("{entries}:{flags}:{maps}:{nodes}")
            }
            Ok(ResolvedBackend::External { adapter, project_key, config }) => pool
                .call_typed::<String>(data_dir, &adapter, &project_key, root, "dashboard", &config, Op::Version)
                .map(|v| format!("{adapter}:{v}"))
                .unwrap_or_else(|_| "none".to_string()),
            Err(_) => "none".to_string(),
        }
    }

    fn ext_call<T: DeserializeOwned>(&self, op: Op) -> Result<T, String> {
        let ProjectStore::External { data_dir, adapter, project_key, root, owner, config, pool } = self else {
            unreachable!()
        };
        pool.call_typed(data_dir, adapter, project_key, root, owner, config, op)
    }

    pub fn set_session(&self, id: u64, session: &str) -> Result<(), String> {
        match self {
            ProjectStore::Sqlite { memory, .. } => memory.set_session(id, session),
            ProjectStore::External { .. } => self.ext_call(Op::SetSession { id, session: session.to_string() }),
        }
    }

    pub fn set_member(&self, id: u64, member: &str) -> Result<(), String> {
        match self {
            ProjectStore::Sqlite { memory, .. } => memory.set_member(id, member),
            ProjectStore::External { .. } => self.ext_call(Op::SetMember { id, member: member.to_string() }),
        }
    }

    pub fn set_node_member(&self, id: u64, member: &str) -> Result<(), String> {
        match self {
            ProjectStore::Sqlite { memory, .. } => memory.set_node_member(id, member),
            ProjectStore::External { .. } => self.ext_call(Op::SetNodeMember { id, member: member.to_string() }),
        }
    }

    pub fn session_of(&self, id: u64) -> Option<String> {
        match self {
            ProjectStore::Sqlite { memory, .. } => memory.session_of(id),
            ProjectStore::External { .. } => self.ext_call(Op::SessionOf { id }).ok().flatten(),
        }
    }

    pub fn released_by(&self, id: u64) -> Vec<u64> {
        match self {
            ProjectStore::Sqlite { memory, .. } => memory.released_by(id),
            ProjectStore::External { .. } => self.ext_call(Op::ReleasedBy { id }).unwrap_or_default(),
        }
    }

    pub fn load_full_map(&self, id: i64) -> Result<Option<mindmap::Map>, String> {
        match self {
            ProjectStore::Sqlite { place, .. } => {
                let Some(conn) = journal::open_at(&place.file, &place.key, false).map_err(|e| e.to_string())? else {
                    return Ok(None);
                };
                mindmap::load(&conn, id).map_err(|e| e.to_string())
            }
            ProjectStore::External { .. } => {
                let raw: Option<Value> = self.ext_call(Op::LoadFullMap { id: id as u64 })?;
                raw.map(|v| serde_json::from_value(v).map_err(|e| e.to_string())).transpose()
            }
        }
    }

    pub fn dashboard_data(&self) -> Result<(Vec<Value>, Vec<mindmap::Map>), String> {
        match self {
            ProjectStore::Sqlite { place, .. } => {
                let Some(conn) = journal::open_at(&place.file, &place.key, false).map_err(|e| e.to_string())? else {
                    return Ok((Vec::new(), Vec::new()));
                };
                let filter = journal::Filter::default();
                let mut entries = Vec::new();
                loop {
                    let Ok((_, page)) = journal::list(&conn, &filter, entries.len(), journal::MAX_PAGE_SIZE) else {
                        break;
                    };
                    let n = page.len();
                    entries.extend(page.into_iter().map(|e| serde_json::to_value(e).unwrap_or_default()));
                    if n < journal::MAX_PAGE_SIZE {
                        break;
                    }
                }
                let summaries = mindmap::list(&conn, None, true).unwrap_or_default();
                let maps = summaries
                    .iter()
                    .filter_map(|s| mindmap::load(&conn, s.id).ok().flatten())
                    .collect();
                Ok((entries, maps))
            }
            ProjectStore::External { .. } => {
                let data: DashboardData = self.ext_call(Op::DashboardData)?;
                let entries = data
                    .entries
                    .into_iter()
                    .map(|e| serde_json::to_value(e).unwrap_or_default())
                    .collect();
                let maps: Vec<mindmap::Map> = data
                    .maps
                    .into_iter()
                    .filter_map(|m| serde_json::to_value(m).ok().and_then(|v| serde_json::from_value(v).ok()))
                    .collect();
                Ok((entries, maps))
            }
        }
    }

    pub fn export_stream(&self) -> Result<String, String> {
        match self {
            ProjectStore::Sqlite { place, .. } => {
                if !place.file.exists() {
                    return Ok(format!("{}\n", json!({"entries": [], "total": 0})));
                }
                transfer::export_at(&place.file, &place.key).map_err(|e| format!("{e:#}"))
            }
            ProjectStore::External { .. } => self.ext_call(Op::ExportStream),
        }
    }

    pub fn import_stream(&self, text: &str, aside: bool) -> Result<transfer::Report, String> {
        match self {
            ProjectStore::Sqlite { place, .. } => {
                transfer::import_at(&place.file, &place.key, text, aside).map_err(|e| format!("{e:#}"))
            }
            ProjectStore::External { .. } => {
                let r: WireImportReport = self.ext_call(Op::ImportStream { text: text.to_string(), aside })?;
                Ok(transfer::Report { new: r.new, updated: r.updated, maps: r.maps, aside: r.aside })
            }
        }
    }

    /// Data version usable by `project_dash::Feed` to skip unchanged snapshots quickly.
    pub fn data_version_marker(&self) -> Option<String> {
        match self {
            ProjectStore::Sqlite { place, .. } => {
                let conn = journal::open_at(&place.file, &place.key, false).ok().flatten()?;
                let dv: Option<i64> = conn.query_row("PRAGMA data_version", [], |r| r.get(0)).optional().ok().flatten();
                let entries: i64 = conn.query_row("SELECT COUNT(*) FROM entries", [], |r| r.get(0)).unwrap_or(0);
                let maps: i64 = conn.query_row("SELECT COALESCE(SUM(updated_at), 0) FROM mindmaps", [], |r| r.get(0)).unwrap_or(0);
                Some(format!("sqlite:{dv:?}:{entries}:{maps}"))
            }
            ProjectStore::External { .. } => self.ext_call::<String>(Op::Version).ok(),
        }
    }
}

impl Memory for ProjectStore {
    fn journal_add(&self, entry: JournalEntry) -> BoxFuture<'_, PluginResult<JournalRecord>> {
        match self {
            ProjectStore::Sqlite { memory, .. } => memory.journal_add(entry),
            ProjectStore::External { .. } => {
                let wire = WireJournalEntry {
                    body: entry.body,
                    category: entry.category,
                    tags: entry.tags,
                    flags: entry.flags,
                    salience: entry.salience,
                    feature: entry.feature,
                    blocked_by: entry.blocked_by,
                    proofs: entry.proofs,
                };
                ready(self.ext_call::<WireJournalRecord>(Op::JournalAdd { entry: wire }).map(wire_to_record).map_err(PluginError::new))
            }
        }
    }

    fn journal_search(&self, query: &str) -> BoxFuture<'_, PluginResult<Vec<JournalRecord>>> {
        match self {
            ProjectStore::Sqlite { memory, .. } => memory.journal_search(query),
            ProjectStore::External { .. } => ready(
                self.ext_call::<Vec<WireJournalRecord>>(Op::JournalSearch {
                    query: query.to_string(),
                    also: Vec::new(),
                })
                .map(|v| v.into_iter().map(wire_to_record).collect())
                .map_err(PluginError::new),
            ),
        }
    }

    fn journal_search_also<'a>(&'a self, query: &'a str, also: &'a [String]) -> BoxFuture<'a, PluginResult<Vec<JournalRecord>>> {
        match self {
            ProjectStore::Sqlite { memory, .. } => memory.journal_search_also(query, also),
            ProjectStore::External { .. } => ready(
                self.ext_call::<Vec<WireJournalRecord>>(Op::JournalSearch {
                    query: query.to_string(),
                    also: also.to_vec(),
                })
                .map(|v| v.into_iter().map(wire_to_record).collect())
                .map_err(PluginError::new),
            ),
        }
    }

    fn journal_related<'a>(&'a self, text: &'a str, exclude: &'a [u64]) -> BoxFuture<'a, PluginResult<Vec<RelatedCandidate>>> {
        match self {
            ProjectStore::Sqlite { memory, .. } => memory.journal_related(text, exclude),
            ProjectStore::External { .. } => ready(
                self.ext_call::<Vec<WireRelatedCandidate>>(Op::JournalRelated {
                    text: text.to_string(),
                    exclude: exclude.to_vec(),
                })
                .map(|v| v.into_iter().map(|c| RelatedCandidate { id: c.id, title: c.title, why: c.why }).collect())
                .map_err(PluginError::new),
            ),
        }
    }

    fn journal_get(&self, id: u64) -> BoxFuture<'_, PluginResult<Option<JournalRecord>>> {
        match self {
            ProjectStore::Sqlite { memory, .. } => memory.journal_get(id),
            ProjectStore::External { .. } => ready(
                self.ext_call::<Option<WireJournalRecord>>(Op::JournalGet { id })
                    .map(|o| o.map(wire_to_record))
                    .map_err(PluginError::new),
            ),
        }
    }

    fn journal_close(&self, id: u64, resolution: &str) -> BoxFuture<'_, PluginResult<()>> {
        match self {
            ProjectStore::Sqlite { memory, .. } => memory.journal_close(id, resolution),
            ProjectStore::External { .. } => ready(
                self.ext_call::<()>(Op::JournalClose { id, resolution: resolution.to_string() })
                    .map_err(PluginError::new),
            ),
        }
    }

    fn journal_binding(&self, limit: usize) -> BoxFuture<'_, PluginResult<Vec<JournalRecord>>> {
        match self {
            ProjectStore::Sqlite { memory, .. } => memory.journal_binding(limit),
            ProjectStore::External { .. } => ready(
                self.ext_call::<Vec<WireJournalRecord>>(Op::JournalBinding { limit })
                    .map(|v| v.into_iter().map(wire_to_record).collect())
                    .map_err(PluginError::new),
            ),
        }
    }

    fn journal_list(&self, filter: JournalFilter) -> BoxFuture<'_, PluginResult<Vec<JournalRecord>>> {
        match self {
            ProjectStore::Sqlite { memory, .. } => memory.journal_list(filter),
            ProjectStore::External { .. } => ready(
                self.ext_call::<Vec<WireJournalRecord>>(Op::JournalList {
                    filter: WireJournalFilter {
                        category: filter.category,
                        flags: filter.flags,
                        open: filter.open,
                        limit: filter.limit,
                    },
                })
                .map(|v| v.into_iter().map(wire_to_record).collect())
                .map_err(PluginError::new),
            ),
        }
    }

    fn map_list(&self) -> BoxFuture<'_, PluginResult<Vec<(u64, String)>>> {
        match self {
            ProjectStore::Sqlite { memory, .. } => memory.map_list(),
            ProjectStore::External { .. } => ready(self.ext_call(Op::MapList).map_err(PluginError::new)),
        }
    }

    fn map_new(&self, kind: MapKind, title: &str, direction: Option<&str>) -> BoxFuture<'_, PluginResult<MapData>> {
        match self {
            ProjectStore::Sqlite { memory, .. } => memory.map_new(kind, title, direction),
            ProjectStore::External { .. } => {
                let map_kind = match kind {
                    MapKind::MindMap => "mindmap",
                    MapKind::Flowchart => "flowchart",
                };
                ready(
                    self.ext_call::<WireMapData>(Op::MapNew {
                        map_kind: map_kind.to_string(),
                        title: title.to_string(),
                        direction: direction.map(str::to_string),
                    })
                    .map(wire_to_map)
                    .map_err(PluginError::new),
                )
            }
        }
    }

    fn map_add(&self, map: u64, node: NewMapNode) -> BoxFuture<'_, PluginResult<MapData>> {
        match self {
            ProjectStore::Sqlite { memory, .. } => memory.map_add(map, node),
            ProjectStore::External { .. } => ready(
                self.ext_call::<WireMapData>(Op::MapAdd {
                    map,
                    node: WireNewMapNode {
                        text: node.text,
                        kind: node.kind,
                        parent: node.parent,
                        after: node.after,
                        label: node.label,
                        refs: node.refs,
                    },
                })
                .map(wire_to_map)
                .map_err(PluginError::new),
            ),
        }
    }

    fn map_read(&self, map: u64) -> BoxFuture<'_, PluginResult<Option<MapData>>> {
        match self {
            ProjectStore::Sqlite { memory, .. } => memory.map_read(map),
            ProjectStore::External { .. } => ready(
                self.ext_call::<Option<WireMapData>>(Op::MapRead { map })
                    .map(|o| o.map(wire_to_map))
                    .map_err(PluginError::new),
            ),
        }
    }

    fn more(&self, op: MemoryOp) -> BoxFuture<'_, PluginResult<Value>> {
        match self {
            ProjectStore::Sqlite { memory, .. } => memory.more(op),
            ProjectStore::External { .. } => {
                let raw = match serde_json::to_value(op) {
                    Ok(v) => v,
                    Err(e) => return ready(Err(PluginError::new(e.to_string()))),
                };
                ready(self.ext_call(Op::More { more: raw }).map_err(PluginError::new))
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Lossless migration & live switch (`Settings > Journal` & CLI)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MigrateReport {
    pub from_adapter: String,
    pub to_adapter: String,
    pub new_entries: usize,
    pub updated_entries: usize,
    pub maps: usize,
}

/// Streams the project's entire active journal, mind maps, flowcharts and cross-map links onto
/// `target_cfg` (`sqlite` or an approved compiled adapter), verifies the import succeeded BEFORE
/// updating `.harness/journal.toml` (and `0600` `journal_secrets.json` when `new_password` is
/// `Some`), and leaves the source store intact.
pub fn migrate_project(
    data_dir: &Path,
    root: &str,
    pool: Arc<WorkerPool>,
    current_override: Option<&RuntimeOverride>,
    target_cfg: &ProjectJournalConfig,
    new_password: Option<&str>,
    aside: bool,
) -> Result<MigrateReport, String> {
    if let Some(url) = target_cfg.url.as_deref()
        && url_has_embedded_password(url)
    {
        return Err(
            "`url` must not embed `user:password@` credentials (CON-231): put the password in the Password field or `MULTITOOL_JOURNAL_PASSWORD`"
                .to_string(),
        );
    }

    let (project_key, place) = project_place(data_dir, root);

    // Export from whatever backend is currently active (avoiding creating an empty SQLite file if none exists).
    let (from_adapter, stream) = match resolve_backend(data_dir, root, current_override)? {
        ResolvedBackend::Sqlite { place } => {
            let s = if place.file.exists() {
                transfer::export_at(&place.file, &place.key).map_err(|e| format!("{e:#}"))?
            } else {
                format!("{}\n", json!({"entries": [], "total": 0}))
            };
            ("sqlite".to_string(), s)
        }
        ResolvedBackend::External { adapter, .. } => {
            let src = ProjectStore::open(data_dir, root, "migrate", pool.clone(), current_override)?;
            let s = src.export_stream()?;
            (adapter, s)
        }
    };

    let to_adapter = if target_cfg.adapter.trim().is_empty() {
        "sqlite".to_string()
    } else {
        target_cfg.adapter.trim().to_string()
    };

    // Build target store using candidate config + candidate password BEFORE mutating `.harness/journal.toml`.
    let daemon_dir = data_dir.join("daemon");
    let existing_secret = AdapterSecrets::load(&daemon_dir).get(&project_key, &to_adapter);
    let effective_password = match new_password {
        Some(pw) if !pw.is_empty() => Some(pw.to_string()),
        _ => std::env::var(PASSWORD_ENV)
            .ok()
            .filter(|s| !s.is_empty())
            .or_else(|| {
                target_cfg
                    .password_env
                    .as_deref()
                    .and_then(|k| std::env::var(k).ok())
                    .filter(|s| !s.is_empty())
            })
            .or(existing_secret),
    };

    let target_store = if to_adapter == "sqlite" {
        let memory = JournalMemory::open_at(&place.file, &place.key, "migrate")?;
        ProjectStore::Sqlite { place, memory }
    } else {
        let found = find_adapter(data_dir, &to_adapter);
        let env_dsn = target_cfg
            .dsn_env
            .as_deref()
            .and_then(|k| std::env::var(k).ok())
            .filter(|s| !s.trim().is_empty());
        let cfg = AdapterConfig {
            url: env_dsn
                .or_else(|| target_cfg.url.clone().filter(|s| !s.trim().is_empty()))
                .or_else(|| found.as_ref().map(|f| f.default_url.clone()).filter(|s| !s.is_empty())),
            database: target_cfg
                .database
                .clone()
                .filter(|s| !s.trim().is_empty())
                .or_else(|| found.as_ref().map(|f| f.default_database.clone()).filter(|s| !s.is_empty())),
            user: target_cfg
                .user
                .clone()
                .filter(|s| !s.trim().is_empty())
                .or_else(|| found.as_ref().map(|f| f.default_user.clone()).filter(|s| !s.is_empty())),
            password: effective_password,
            extra: target_cfg.extra.clone(),
        };
        let store = ProjectStore::External {
            data_dir: data_dir.to_path_buf(),
            adapter: to_adapter.clone(),
            project_key: project_key.clone(),
            root: root.to_string(),
            owner: "migrate".into(),
            config: cfg,
            pool: pool.clone(),
        };
        // Ping/verify connection up front even if stream is empty.
        let _: Value = store.ext_call(Op::Version)?;
        store
    };

    let imported = target_store.import_stream(&stream, aside)?;

    // Target succeeded: persist `0600` secret (if provided) and `.harness/journal.toml`.
    if let Some(pw) = new_password
        && !pw.is_empty()
        && to_adapter != "sqlite"
    {
        let mut secrets = AdapterSecrets::load(&daemon_dir);
        secrets.set(&project_key, &to_adapter, pw)?;
    }
    write_project_config(root, target_cfg)?;
    clear_registered_override(data_dir, root);
    if to_adapter != "sqlite" {
        pool.drop_adapter(&to_adapter);
    }

    Ok(MigrateReport {
        from_adapter,
        to_adapter,
        new_entries: imported.new,
        updated_entries: imported.updated,
        maps: imported.maps,
    })
}

pub fn approve_adapter(data_dir: &Path, name: &str, pool: &WorkerPool) -> Result<(), String> {
    let found = find_adapter(data_dir, name).ok_or_else(|| {
        format!(
            "no journal adapter `{name}` in {}",
            adapters_dir(data_dir).display()
        )
    })?;
    let mut trust = AdapterTrust::load(&data_dir.join("daemon"));
    trust.approve(&found)?;
    pool.drop_adapter(name);
    Ok(())
}

pub fn save_project_adapter(
    data_dir: &Path,
    root: &str,
    cfg: &ProjectJournalConfig,
    new_password: Option<&str>,
    clear_password: bool,
    pool: &WorkerPool,
) -> Result<(), String> {
    let (project_key, _) = project_place(data_dir, root);
    let adapter = if cfg.adapter.trim().is_empty() {
        "sqlite".to_string()
    } else {
        cfg.adapter.trim().to_string()
    };
    if adapter != "sqlite" {
        let daemon_dir = data_dir.join("daemon");
        if clear_password {
            AdapterSecrets::load(&daemon_dir).set(&project_key, &adapter, "")?;
        } else if let Some(pw) = new_password
            && !pw.is_empty()
        {
            AdapterSecrets::load(&daemon_dir).set(&project_key, &adapter, pw)?;
        }
    }
    write_project_config(root, cfg)?;
    clear_registered_override(data_dir, root);
    if adapter != "sqlite" {
        pool.drop_adapter(&adapter);
    }
    Ok(())
}

pub fn view_for_project(data_dir: &Path, root: &str) -> Value {
    let (project_key, _) = project_place(data_dir, root);
    let daemon_dir = data_dir.join("daemon");
    let trust = AdapterTrust::load(&daemon_dir);
    let secrets = AdapterSecrets::load(&daemon_dir);
    let reg_ov = registered_override(data_dir, &project_key);
    let env_ov = RuntimeOverride::from_env();
    let active_ov = reg_ov.as_ref().or(env_ov.as_ref());

    let (file_cfg, config_error) = match read_project_config(root) {
        Ok(c) => (c, None),
        Err(e) => (ProjectJournalConfig::default(), Some(e)),
    };

    let active_adapter = active_ov
        .map(|o| o.adapter.clone())
        .unwrap_or_else(|| file_cfg.adapter.clone());

    let adapters: Vec<Value> = found_adapters(data_dir)
        .into_iter()
        .map(|f| {
            let standing = match trust.standing(&f) {
                Standing::Approved => "approved",
                Standing::Changed => "changed",
                Standing::Unapproved => "unapproved",
            };
            let has_pw = secrets.has(&project_key, &f.name);
            json!({
                "name": f.name,
                "description": f.description,
                "template": f.template,
                "default_url": f.default_url,
                "default_database": f.default_database,
                "default_user": f.default_user,
                "standing": standing,
                "problem": f.problem,
                "has_password": has_pw,
            })
        })
        .collect();

    let has_pw = secrets.has(&project_key, &file_cfg.adapter)
        || std::env::var(PASSWORD_ENV).ok().is_some_and(|s| !s.is_empty())
        || file_cfg
            .password_env
            .as_deref()
            .and_then(|k| std::env::var(k).ok())
            .is_some_and(|s| !s.is_empty());

    json!({
        "active_adapter": active_adapter,
        "configured_adapter": file_cfg.adapter,
        "env_override": active_ov.map(|o| o.adapter.clone()),
        "url": file_cfg.url.unwrap_or_default(),
        "database": file_cfg.database.unwrap_or_default(),
        "user": file_cfg.user.unwrap_or_default(),
        "dsn_env": file_cfg.dsn_env.unwrap_or_default(),
        "password_env": file_cfg.password_env.unwrap_or_default(),
        "has_password": has_pw,
        "config_error": config_error,
        "adapters_dir": adapters_dir(data_dir),
        "adapters": adapters,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn journal_toml_refuses_raw_secrets_and_embedded_url_passwords() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_string_lossy().into_owned();
        std::fs::create_dir_all(dir.path().join(".harness")).unwrap();

        std::fs::write(
            dir.path().join(".harness/journal.toml"),
            "adapter = \"postgres\"\npassword = \"hunter2\"\n",
        )
        .unwrap();
        assert!(read_project_config(&root).unwrap_err().contains("must not contain `password`"));

        std::fs::write(
            dir.path().join(".harness/journal.toml"),
            "adapter = \"postgres\"\nurl = \"postgres://postgres:secret123@127.0.0.1:5432/db\"\n",
        )
        .unwrap();
        assert!(read_project_config(&root).unwrap_err().contains("user:password@"));

        std::fs::write(
            dir.path().join(".harness/journal.toml"),
            "adapter = \"neo4j\"\nurl = \"http://127.0.0.1:7474\"\ndatabase = \"neo4j\"\nuser = \"neo4j\"\npassword_env = \"MY_NEO4J_PW\"\n",
        )
        .unwrap();
        let ok = read_project_config(&root).unwrap();
        assert_eq!(ok.adapter, "neo4j");
        assert_eq!(ok.password_env.as_deref(), Some("MY_NEO4J_PW"));
    }

    #[cfg(unix)]
    #[test]
    fn adapter_trust_refuses_scripts_unapproved_and_changed_binaries_and_secrets_are_0600() {
        use std::os::unix::fs::PermissionsExt;
        let data = tempfile::tempdir().unwrap();
        let adir = adapters_dir(data.path());

        let script_dir = adir.join("badscript");
        std::fs::create_dir_all(script_dir.join("target/release")).unwrap();
        std::fs::write(script_dir.join("config.toml"), "description = \"bad\"\n").unwrap();
        let script_bin = script_dir.join("target/release/badscript");
        std::fs::write(&script_bin, "#!/bin/sh\necho hi\n").unwrap();
        std::fs::set_permissions(&script_bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        let bad = find_adapter(data.path(), "badscript").unwrap();
        assert_eq!(bad.problem.as_deref(), Some(SCRIPT_REFUSED));

        let good_dir = adir.join("good");
        std::fs::create_dir_all(good_dir.join("target/release")).unwrap();
        std::fs::write(good_dir.join("config.toml"), "description = \"good\"\n").unwrap();
        let good_bin = good_dir.join("target/release/good");
        std::fs::write(&good_bin, "\x7fELF binary v1").unwrap();
        std::fs::set_permissions(&good_bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        let good = find_adapter(data.path(), "good").unwrap();
        assert!(good.problem.is_none());

        let daemon_dir = data.path().join("daemon");
        let mut trust = AdapterTrust::load(&daemon_dir);
        assert_eq!(trust.standing(&good), Standing::Unapproved);
        trust.approve(&good).unwrap();
        assert_eq!(AdapterTrust::load(&daemon_dir).standing(&good), Standing::Approved);
        std::fs::write(&good_bin, "\x7fELF binary v2").unwrap();
        assert_eq!(AdapterTrust::load(&daemon_dir).standing(&good), Standing::Changed);

        let mut secrets = AdapterSecrets::load(&daemon_dir);
        secrets.set("git:acme/app", "neo4j", "topsecret123").unwrap();
        let mode = std::fs::metadata(daemon_dir.join("journal_secrets.json")).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        assert_eq!(AdapterSecrets::load(&daemon_dir).get("git:acme/app", "neo4j").as_deref(), Some("topsecret123"));
    }
}
