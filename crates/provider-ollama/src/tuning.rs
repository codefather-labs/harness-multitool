//! Automatic local Ollama quantization & environment provisioning (CON-190 amended, journal#3023).
//!
//! Ollama's VRAM-saving KV cache quantization (`OLLAMA_KV_CACHE_TYPE=q8_0`), Flash Attention
//! (`OLLAMA_FLASH_ATTENTION=1`), and concurrency cap (`OLLAMA_NUM_PARALLEL=1`, matching the daemon's
//! FIFO GPU queue) are server-level environment variables read by `ollama serve` on startup.
//!
//! When the adapter targets a **local** Ollama server (`is_local(base_url)` is true) and
//! `auto_tune` is enabled (the default), this module ensures those variables are configured
//! automatically, idempotently (once per `(base_url, fingerprint)` per process), and safely across
//! Linux, macOS, and Windows — without ever touching remote servers or blocking a chat turn if
//! system-service elevation is required on Linux.

use std::collections::{BTreeMap, HashMap};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::is_local;

pub const DEFAULT_KV_CACHE_TYPE: &str = "q8_0";
pub const DEFAULT_NUM_PARALLEL: u32 = 1;
pub const DEFAULT_MAX_LOADED_MODELS: u32 = 2;
pub const SYSTEMD_DROPIN_PATH: &str = "/etc/systemd/system/ollama.service.d/multitool-tuning.conf";

/// Normalized local Ollama environment tuning configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OllamaTuningConfig {
    pub auto_tune: bool,
    pub flash_attention: bool,
    pub kv_cache_type: String,
    pub num_parallel: u32,
    pub max_loaded_models: u32,
    pub keep_alive: Option<String>,
    pub extra_env: BTreeMap<String, String>,
}

impl Default for OllamaTuningConfig {
    fn default() -> Self {
        Self {
            auto_tune: true,
            flash_attention: true,
            kv_cache_type: DEFAULT_KV_CACHE_TYPE.to_string(),
            num_parallel: DEFAULT_NUM_PARALLEL,
            max_loaded_models: DEFAULT_MAX_LOADED_MODELS,
            keep_alive: Some("-1".to_string()),
            extra_env: BTreeMap::new(),
        }
    }
}

impl OllamaTuningConfig {
    /// Parses tuning parameters from `[providers.ollama]` JSON settings with zero-config defaults.
    pub fn from_settings(settings: &Value) -> Self {
        let mut cfg = Self::default();
        if let Some(auto) = settings.get("auto_tune").and_then(Value::as_bool) {
            cfg.auto_tune = auto;
        }
        if let Some(fa) = settings.get("flash_attention").and_then(Value::as_bool) {
            cfg.flash_attention = fa;
        }
        if let Some(kv) = settings.get("kv_cache_type").and_then(Value::as_str) {
            cfg.kv_cache_type = sanitize_kv_cache_type(kv);
        }
        if let Some(np) = settings.get("num_parallel").and_then(Value::as_u64) {
            cfg.num_parallel = (np as u32).max(1);
        }
        if let Some(mlm) = settings.get("max_loaded_models").and_then(Value::as_u64) {
            cfg.max_loaded_models = (mlm as u32).max(1);
        }
        if let Some(ka) = settings.get("keep_alive").filter(|v| !v.is_null()) {
            cfg.keep_alive = match ka {
                Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
                Value::Number(n) => Some(n.to_string()),
                _ => cfg.keep_alive,
            };
        }
        if let Some(env_obj) = settings.get("env").and_then(Value::as_object) {
            for (k, v) in env_obj {
                let key = k.trim();
                if !key.is_empty()
                    && let Some(val) = v.as_str().map(str::trim)
                {
                    cfg.extra_env.insert(key.to_string(), val.to_string());
                }
            }
        }
        cfg
    }

    /// Returns the deterministic `OLLAMA_*` environment variable map to apply.
    pub fn env_map(&self) -> BTreeMap<String, String> {
        let mut env = BTreeMap::new();
        env.insert(
            "OLLAMA_FLASH_ATTENTION".to_string(),
            if self.flash_attention { "1" } else { "0" }.to_string(),
        );
        env.insert("OLLAMA_KV_CACHE_TYPE".to_string(), sanitize_kv_cache_type(&self.kv_cache_type));
        env.insert("OLLAMA_NUM_PARALLEL".to_string(), self.num_parallel.max(1).to_string());
        env.insert("OLLAMA_MAX_LOADED_MODELS".to_string(), self.max_loaded_models.max(1).to_string());
        if let Some(ka) = &self.keep_alive {
            env.insert("OLLAMA_KEEP_ALIVE".to_string(), ka.clone());
        }
        for (k, v) in &self.extra_env {
            env.insert(k.clone(), v.clone());
        }
        env
    }

    /// Stable fingerprint used to avoid repeating checks within a process lifetime.
    pub fn fingerprint(&self) -> String {
        self.env_map()
            .into_iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join(";")
    }

    /// Renders a Linux systemd drop-in unit file with all configured `Environment=` directives.
    pub fn render_systemd_dropin(&self) -> String {
        let mut out = String::from(
            "# Managed by harness-multitool (CON-190). Edit [providers.ollama] or re-run `multitool ollama tune`.\n[Service]\n",
        );
        for (k, v) in self.env_map() {
            let escaped = v.replace('\\', "\\\\").replace('"', "\\\"");
            out.push_str(&format!("Environment=\"{k}={escaped}\"\n"));
        }
        out
    }

    /// JSON summary suitable for desktop settings / CLI status output.
    pub fn to_json(&self) -> Value {
        json!({
            "auto_tune": self.auto_tune,
            "flash_attention": self.flash_attention,
            "kv_cache_type": self.kv_cache_type,
            "num_parallel": self.num_parallel,
            "max_loaded_models": self.max_loaded_models,
            "keep_alive": self.keep_alive,
            "env": self.env_map(),
        })
    }
}

/// Normalizes KV cache quantization type to one of Ollama's supported values (`q8_0`, `q4_0`, `f16`).
pub fn sanitize_kv_cache_type(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "q4_0" => "q4_0".to_string(),
        "f16" => "f16".to_string(),
        _ => DEFAULT_KV_CACHE_TYPE.to_string(),
    }
}

/// Outcome of inspecting or applying local Ollama tuning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TuneOutcome {
    Skipped {
        reason: String,
    },
    AlreadyTuned {
        env: BTreeMap<String, String>,
    },
    AutoStarted {
        env: BTreeMap<String, String>,
    },
    Applied {
        method: String,
        env: BTreeMap<String, String>,
    },
    NeedsElevation {
        dropin_path: String,
        dropin_content: String,
        command: String,
        env: BTreeMap<String, String>,
    },
    Error(String),
}

impl TuneOutcome {
    pub fn to_json(&self) -> Value {
        match self {
            Self::Skipped { reason } => json!({"status": "skipped", "reason": reason}),
            Self::AlreadyTuned { env } => json!({"status": "already_tuned", "env": env}),
            Self::AutoStarted { env } => json!({"status": "auto_started", "env": env}),
            Self::Applied { method, env } => json!({"status": "applied", "method": method, "env": env}),
            Self::NeedsElevation { dropin_path, command, env, .. } => json!({
                "status": "needs_elevation",
                "dropin_path": dropin_path,
                "command": command,
                "env": env,
            }),
            Self::Error(msg) => json!({"status": "error", "error": msg}),
        }
    }
}

/// Platform operations abstracted for deterministic unit/integration testing.
pub trait SystemOps {
    fn os_kind(&self) -> &'static str;
    fn is_listening(&self, base_url: &str) -> bool;
    fn spawn_ollama_serve(&self, env: &BTreeMap<String, String>) -> Result<(), String>;
    fn read_systemd_dropin(&self, path: &str) -> Option<String>;
    fn is_systemd_service_active(&self) -> bool;
    fn write_systemd_dropin_and_restart(&self, path: &str, content: &str, interactive_sudo: bool) -> Result<(), String>;
    fn read_user_env(&self, keys: &[String]) -> BTreeMap<String, String>;
    fn persist_user_env_and_restart(&self, env: &BTreeMap<String, String>) -> Result<String, String>;
}

/// Core cross-platform tuning routine (pure logic delegated to `ops`).
pub fn tune_with_ops(
    base_url: &str,
    cfg: &OllamaTuningConfig,
    ops: &dyn SystemOps,
    interactive_sudo: bool,
) -> TuneOutcome {
    if !cfg.auto_tune {
        return TuneOutcome::Skipped { reason: "auto_tune is disabled".to_string() };
    }
    if !is_local(base_url) {
        return TuneOutcome::Skipped { reason: format!("{base_url} is a remote Ollama server") };
    }

    let desired = cfg.env_map();
    let keys: Vec<String> = desired.keys().cloned().collect();

    // 1. If local Ollama is not running yet, persist user env (where applicable) and auto-start it.
    if !ops.is_listening(base_url) {
        if matches!(ops.os_kind(), "windows" | "macos") {
            let _ = ops.persist_user_env_and_restart(&desired);
        }
        return match ops.spawn_ollama_serve(&desired) {
            Ok(()) => TuneOutcome::AutoStarted { env: desired },
            Err(e) => TuneOutcome::Error(format!("failed to auto-start local ollama serve: {e}")),
        };
    }

    // 2. Local Ollama is already running — check whether desired env is already active.
    match ops.os_kind() {
        "linux" => {
            if ops.is_systemd_service_active() {
                let dropin = cfg.render_systemd_dropin();
                if ops.read_systemd_dropin(SYSTEMD_DROPIN_PATH).as_deref() == Some(dropin.as_str()) {
                    return TuneOutcome::AlreadyTuned { env: desired };
                }
                match ops.write_systemd_dropin_and_restart(SYSTEMD_DROPIN_PATH, &dropin, interactive_sudo) {
                    Ok(()) => TuneOutcome::Applied {
                        method: "linux-systemd-dropin".to_string(),
                        env: desired,
                    },
                    Err(_) => TuneOutcome::NeedsElevation {
                        dropin_path: SYSTEMD_DROPIN_PATH.to_string(),
                        dropin_content: dropin,
                        command: "multitool ollama tune".to_string(),
                        env: desired,
                    },
                }
            } else {
                let current = ops.read_user_env(&keys);
                if env_matches(&current, &desired) {
                    return TuneOutcome::AlreadyTuned { env: desired };
                }
                match ops.persist_user_env_and_restart(&desired) {
                    Ok(method) => TuneOutcome::Applied { method, env: desired },
                    Err(e) => TuneOutcome::Error(e),
                }
            }
        }
        "windows" | "macos" => {
            let current = ops.read_user_env(&keys);
            if env_matches(&current, &desired) {
                return TuneOutcome::AlreadyTuned { env: desired };
            }
            match ops.persist_user_env_and_restart(&desired) {
                Ok(method) => TuneOutcome::Applied { method, env: desired },
                Err(e) => TuneOutcome::Error(e),
            }
        }
        other => TuneOutcome::Skipped { reason: format!("unsupported OS for auto-tuning: {other}") },
    }
}

fn env_matches(current: &BTreeMap<String, String>, desired: &BTreeMap<String, String>) -> bool {
    desired.iter().all(|(k, v)| current.get(k).map(String::as_str) == Some(v.as_str()))
}

/// Process-wide cache so `Ollama::turn()` runs the check at most once per `(base_url, fingerprint)`.
fn tuning_cache() -> &'static Mutex<HashMap<(String, String), TuneOutcome>> {
    static CACHE: OnceLock<Mutex<HashMap<(String, String), TuneOutcome>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Ensures local Ollama is tuned at most once per `(base_url, fingerprint)` in this process.
/// Never fails a chat turn; returns the cached or freshly computed [`TuneOutcome`].
pub fn ensure_local_ollama_tuned(base_url: &str, cfg: &OllamaTuningConfig) -> TuneOutcome {
    let key = (base_url.trim().trim_end_matches('/').to_string(), cfg.fingerprint());
    if let Some(cached) = tuning_cache().lock().unwrap_or_else(|e| e.into_inner()).get(&key).cloned() {
        return cached;
    }
    let outcome = tune_with_ops(base_url, cfg, &NativeSystemOps, false);
    tuning_cache().lock().unwrap_or_else(|e| e.into_inner()).insert(key, outcome.clone());
    outcome
}

/// Explicitly runs local Ollama tuning (for `multitool ollama tune`), bypassing the process cache
/// and optionally allowing interactive `sudo` on Linux systemd.
pub fn apply_local_ollama_tuning(base_url: &str, cfg: &OllamaTuningConfig, interactive_sudo: bool) -> TuneOutcome {
    let outcome = tune_with_ops(base_url, cfg, &NativeSystemOps, interactive_sudo);
    let key = (base_url.trim().trim_end_matches('/').to_string(), cfg.fingerprint());
    tuning_cache().lock().unwrap_or_else(|e| e.into_inner()).insert(key, outcome.clone());
    outcome
}

/// Inspects current tuning status without restarting or mutating anything.
pub fn inspect_local_ollama_tuning(base_url: &str, cfg: &OllamaTuningConfig) -> Value {
    let ops = NativeSystemOps;
    let listening = ops.is_listening(base_url);
    let desired = cfg.env_map();
    let keys: Vec<String> = desired.keys().cloned().collect();
    let already_tuned = if !is_local(base_url) {
        false
    } else if ops.os_kind() == "linux" && ops.is_systemd_service_active() {
        ops.read_systemd_dropin(SYSTEMD_DROPIN_PATH).as_deref() == Some(cfg.render_systemd_dropin().as_str())
    } else {
        env_matches(&ops.read_user_env(&keys), &desired)
    };
    json!({
        "base_url": base_url,
        "is_local": is_local(base_url),
        "listening": listening,
        "already_tuned": already_tuned,
        "config": cfg.to_json(),
    })
}

/// Real OS implementation for Linux, macOS, and Windows.
pub struct NativeSystemOps;

fn host_port_from_url(base_url: &str) -> Option<(String, u16)> {
    let rest = base_url.split_once("://").map(|(_, r)| r).unwrap_or(base_url);
    let authority = rest.split('/').next().unwrap_or(rest);
    if let Some(bracketed) = authority.strip_prefix('[') {
        let (host, after) = bracketed.split_once(']')?;
        let port = after.strip_prefix(':').and_then(|p| p.parse::<u16>().ok()).unwrap_or(11434);
        return Some((format!("[{host}]"), port));
    }
    match authority.rsplit_once(':') {
        Some((h, p)) if p.parse::<u16>().is_ok() => Some((h.to_string(), p.parse().unwrap_or(11434))),
        _ => Some((authority.to_string(), if base_url.starts_with("https://") { 443 } else { 11434 })),
    }
}

fn tcp_reachable(base_url: &str, timeout: Duration) -> bool {
    let Some((host, port)) = host_port_from_url(base_url) else { return false };
    let Ok(addrs) = format!("{host}:{port}").to_socket_addrs() else { return false };
    for addr in addrs.collect::<Vec<SocketAddr>>() {
        if TcpStream::connect_timeout(&addr, timeout).is_ok() {
            return true;
        }
    }
    false
}

fn wait_until_listening(base_url: &str, max_wait: Duration) -> bool {
    let start = Instant::now();
    while start.elapsed() < max_wait {
        if tcp_reachable(base_url, Duration::from_millis(150)) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    false
}

fn find_ollama_binary() -> String {
    #[cfg(target_os = "windows")]
    {
        if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
            let candidate = Path::new(&local_app_data).join("Programs").join("Ollama").join("ollama.exe");
            if candidate.exists() {
                return candidate.to_string_lossy().into_owned();
            }
        }
        "ollama.exe".to_string()
    }
    #[cfg(not(target_os = "windows"))]
    {
        for path in ["/usr/local/bin/ollama", "/opt/homebrew/bin/ollama", "/usr/bin/ollama"] {
            if Path::new(path).exists() {
                return path.to_string();
            }
        }
        "ollama".to_string()
    }
}

impl SystemOps for NativeSystemOps {
    fn os_kind(&self) -> &'static str {
        std::env::consts::OS
    }

    fn is_listening(&self, base_url: &str) -> bool {
        tcp_reachable(base_url, Duration::from_millis(250))
    }

    fn spawn_ollama_serve(&self, env: &BTreeMap<String, String>) -> Result<(), String> {
        let bin = find_ollama_binary();
        let mut cmd = Command::new(&bin);
        cmd.arg("serve")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        for (k, v) in env {
            cmd.env(k, v);
        }
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            const DETACHED_PROCESS: u32 = 0x0000_0008;
            cmd.creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS);
        }
        cmd.spawn().map_err(|e| format!("spawn `{bin} serve`: {e}"))?;
        let _ = wait_until_listening(crate::DEFAULT_BASE_URL, Duration::from_secs(5));
        Ok(())
    }

    fn read_systemd_dropin(&self, path: &str) -> Option<String> {
        std::fs::read_to_string(path).ok()
    }

    fn is_systemd_service_active(&self) -> bool {
        #[cfg(target_os = "linux")]
        {
            Command::new("systemctl")
                .args(["is-active", "--quiet", "ollama"])
                .status()
                .is_ok_and(|s| s.success())
        }
        #[cfg(not(target_os = "linux"))]
        {
            false
        }
    }

    fn write_systemd_dropin_and_restart(&self, path: &str, content: &str, interactive_sudo: bool) -> Result<(), String> {
        let dropin_path = Path::new(path);
        // 1. Direct write if running as root or directory is writable.
        if let Some(parent) = dropin_path.parent()
            && std::fs::create_dir_all(parent).is_ok()
            && std::fs::write(dropin_path, content).is_ok()
        {
            let status = Command::new("systemctl")
                .args(["daemon-reload"])
                .status()
                .map_err(|e| e.to_string())?;
            if status.success()
                && Command::new("systemctl")
                    .args(["restart", "ollama"])
                    .status()
                    .is_ok_and(|s| s.success())
            {
                return Ok(());
            }
        }

        // 2. Otherwise try sudo (-n non-interactive during automatic turns, interactive for CLI).
        let mut cmd = Command::new("sudo");
        if !interactive_sudo {
            cmd.arg("-n");
        }
        let parent_str = dropin_path.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
        let script = format!(
            "mkdir -p '{parent_str}' && cat > '{path}' && systemctl daemon-reload && systemctl restart ollama"
        );
        cmd.args(["sh", "-c", &script])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        let mut child = cmd.spawn().map_err(|e| format!("sudo spawn failed: {e}"))?;
        if let Some(mut stdin) = child.stdin.take() {
            use std::io::Write;
            let _ = stdin.write_all(content.as_bytes());
        }
        let output = child.wait_with_output().map_err(|e| format!("sudo wait failed: {e}"))?;
        if output.status.success() {
            Ok(())
        } else {
            Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
        }
    }

    fn read_user_env(&self, keys: &[String]) -> BTreeMap<String, String> {
        let mut out = BTreeMap::new();
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            for k in keys {
                let ps = format!("[Environment]::GetEnvironmentVariable('{k}', 'User')");
                if let Ok(res) = Command::new("powershell")
                    .args(["-NoProfile", "-Command", &ps])
                    .creation_flags(CREATE_NO_WINDOW)
                    .output()
                    && res.status.success()
                {
                    let val = String::from_utf8_lossy(&res.stdout).trim().to_string();
                    if !val.is_empty() {
                        out.insert(k.clone(), val);
                    }
                }
            }
        }
        #[cfg(target_os = "macos")]
        {
            for k in keys {
                if let Ok(res) = Command::new("launchctl").args(["getenv", k]).output()
                    && res.status.success()
                {
                    let val = String::from_utf8_lossy(&res.stdout).trim().to_string();
                    if !val.is_empty() {
                        out.insert(k.clone(), val);
                    }
                }
            }
        }
        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        {
            for k in keys {
                if let Ok(val) = std::env::var(k) {
                    out.insert(k.clone(), val);
                }
            }
        }
        out
    }

    fn persist_user_env_and_restart(&self, env: &BTreeMap<String, String>) -> Result<String, String> {
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            let mut ps_lines = Vec::new();
            for (k, v) in env {
                let safe_v = v.replace('\'', "''");
                ps_lines.push(format!("[Environment]::SetEnvironmentVariable('{k}', '{safe_v}', 'User')"));
            }
            let ps_script = ps_lines.join("; ");
            let status = Command::new("powershell")
                .args(["-NoProfile", "-Command", &ps_script])
                .creation_flags(CREATE_NO_WINDOW)
                .status()
                .map_err(|e| format!("powershell SetEnvironmentVariable: {e}"))?;
            if !status.success() {
                return Err("failed to persist Windows user OLLAMA_* environment variables".to_string());
            }
            // Restart user-owned ollama.exe cleanly so the new env vars take effect immediately.
            let _ = Command::new("taskkill").args(["/F", "/IM", "ollama.exe"]).creation_flags(CREATE_NO_WINDOW).status();
            let _ = Command::new("taskkill").args(["/F", "/IM", "ollama app.exe"]).creation_flags(CREATE_NO_WINDOW).status();
            std::thread::sleep(Duration::from_millis(500));
            self.spawn_ollama_serve(env)?;
            Ok("windows-hkcu-env".to_string())
        }
        #[cfg(target_os = "macos")]
        {
            for (k, v) in env {
                let _ = Command::new("launchctl").args(["setenv", k, v]).status();
            }
            let _ = Command::new("pkill").args(["-x", "ollama"]).status();
            std::thread::sleep(Duration::from_millis(400));
            self.spawn_ollama_serve(env)?;
            Ok("macos-launchctl-env".to_string())
        }
        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        {
            let _ = Command::new("pkill").args(["-u", &std::env::var("USER").unwrap_or_default(), "-x", "ollama"]).status();
            std::thread::sleep(Duration::from_millis(400));
            self.spawn_ollama_serve(env)?;
            Ok("linux-user-process".to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    struct MockOps {
        os: &'static str,
        listening: Cell<bool>,
        systemd_active: bool,
        dropin: RefCell<Option<String>>,
        sudo_ok: bool,
        user_env: RefCell<BTreeMap<String, String>>,
        spawns: Cell<usize>,
        restarts: Cell<usize>,
    }

    impl MockOps {
        fn new(os: &'static str) -> Self {
            Self {
                os,
                listening: Cell::new(true),
                systemd_active: false,
                dropin: RefCell::new(None),
                sudo_ok: true,
                user_env: RefCell::new(BTreeMap::new()),
                spawns: Cell::new(0),
                restarts: Cell::new(0),
            }
        }
    }

    impl SystemOps for MockOps {
        fn os_kind(&self) -> &'static str {
            self.os
        }
        fn is_listening(&self, _base_url: &str) -> bool {
            self.listening.get()
        }
        fn spawn_ollama_serve(&self, _env: &BTreeMap<String, String>) -> Result<(), String> {
            self.spawns.set(self.spawns.get() + 1);
            self.listening.set(true);
            Ok(())
        }
        fn read_systemd_dropin(&self, _path: &str) -> Option<String> {
            self.dropin.borrow().clone()
        }
        fn is_systemd_service_active(&self) -> bool {
            self.systemd_active
        }
        fn write_systemd_dropin_and_restart(&self, _path: &str, content: &str, _interactive: bool) -> Result<(), String> {
            if !self.sudo_ok {
                return Err("sudo password required".into());
            }
            *self.dropin.borrow_mut() = Some(content.to_string());
            self.restarts.set(self.restarts.get() + 1);
            Ok(())
        }
        fn read_user_env(&self, keys: &[String]) -> BTreeMap<String, String> {
            let map = self.user_env.borrow();
            keys.iter().filter_map(|k| map.get(k).map(|v| (k.clone(), v.clone()))).collect()
        }
        fn persist_user_env_and_restart(&self, env: &BTreeMap<String, String>) -> Result<String, String> {
            *self.user_env.borrow_mut() = env.clone();
            self.restarts.set(self.restarts.get() + 1);
            Ok(format!("{}-env", self.os))
        }
    }

    #[test]
    fn default_config_includes_flash_attention_q8_kv_cache_and_serial_parallelism() {
        let cfg = OllamaTuningConfig::from_settings(&json!({}));
        let env = cfg.env_map();
        assert_eq!(env.get("OLLAMA_FLASH_ATTENTION").map(String::as_str), Some("1"));
        assert_eq!(env.get("OLLAMA_KV_CACHE_TYPE").map(String::as_str), Some("q8_0"));
        assert_eq!(env.get("OLLAMA_NUM_PARALLEL").map(String::as_str), Some("1"));
        assert_eq!(env.get("OLLAMA_MAX_LOADED_MODELS").map(String::as_str), Some("2"));
        assert_eq!(env.get("OLLAMA_KEEP_ALIVE").map(String::as_str), Some("-1"));

        let custom = OllamaTuningConfig::from_settings(&json!({
            "kv_cache_type": "q4_0",
            "max_loaded_models": 1,
            "env": {"OLLAMA_GPU_OVERHEAD": "536870912"}
        }));
        let cenv = custom.env_map();
        assert_eq!(cenv.get("OLLAMA_KV_CACHE_TYPE").map(String::as_str), Some("q4_0"));
        assert_eq!(cenv.get("OLLAMA_MAX_LOADED_MODELS").map(String::as_str), Some("1"));
        assert_eq!(cenv.get("OLLAMA_GPU_OVERHEAD").map(String::as_str), Some("536870912"));
    }

    #[test]
    fn skips_remote_servers_and_when_auto_tune_disabled() {
        let ops = MockOps::new("windows");
        let cfg = OllamaTuningConfig::default();
        assert!(matches!(
            tune_with_ops("http://192.168.0.106:11434", &cfg, &ops, false),
            TuneOutcome::Skipped { .. }
        ));
        assert_eq!(ops.restarts.get(), 0);

        let disabled = OllamaTuningConfig::from_settings(&json!({"auto_tune": false}));
        assert!(matches!(
            tune_with_ops("http://127.0.0.1:11434", &disabled, &ops, false),
            TuneOutcome::Skipped { .. }
        ));
    }

    #[test]
    fn windows_persists_env_once_and_is_idempotent_thereafter() {
        let ops = MockOps::new("windows");
        let cfg = OllamaTuningConfig::default();
        let first = tune_with_ops("http://127.0.0.1:11434", &cfg, &ops, false);
        assert!(matches!(first, TuneOutcome::Applied { .. }), "{first:?}");
        assert_eq!(ops.restarts.get(), 1);

        let second = tune_with_ops("http://127.0.0.1:11434", &cfg, &ops, false);
        assert!(matches!(second, TuneOutcome::AlreadyTuned { .. }), "{second:?}");
        assert_eq!(ops.restarts.get(), 1, "already-tuned server must not restart again");
    }

    #[test]
    fn linux_systemd_writes_dropin_or_returns_non_blocking_needs_elevation() {
        let mut ops = MockOps::new("linux");
        ops.systemd_active = true;
        ops.sudo_ok = false;
        let cfg = OllamaTuningConfig::default();
        let outcome = tune_with_ops("http://127.0.0.1:11434", &cfg, &ops, false);
        match outcome {
            TuneOutcome::NeedsElevation { dropin_content, command, .. } => {
                assert!(dropin_content.contains("Environment=\"OLLAMA_FLASH_ATTENTION=1\""));
                assert!(dropin_content.contains("Environment=\"OLLAMA_KV_CACHE_TYPE=q8_0\""));
                assert_eq!(command, "multitool ollama tune");
            }
            other => panic!("expected NeedsElevation, got {other:?}"),
        }

        ops.sudo_ok = true;
        let applied = tune_with_ops("http://127.0.0.1:11434", &cfg, &ops, true);
        assert!(matches!(applied, TuneOutcome::Applied { .. }), "{applied:?}");
        let again = tune_with_ops("http://127.0.0.1:11434", &cfg, &ops, false);
        assert!(matches!(again, TuneOutcome::AlreadyTuned { .. }), "{again:?}");
    }

    #[test]
    fn auto_starts_local_ollama_when_not_listening() {
        let ops = MockOps::new("linux");
        ops.listening.set(false);
        let cfg = OllamaTuningConfig::default();
        let outcome = tune_with_ops("http://127.0.0.1:11434", &cfg, &ops, false);
        assert!(matches!(outcome, TuneOutcome::AutoStarted { .. }), "{outcome:?}");
        assert_eq!(ops.spawns.get(), 1);
    }
}
