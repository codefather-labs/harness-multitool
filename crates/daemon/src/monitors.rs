//! Harness Monitor — daemon-hosted, cross-adapter watcher (CON-235, IF-30, journal#2594).
//!
//! Spawns a watched shell command in its own process group (`process_group(0)` on Unix, process
//! tree kill on Windows, CON-182), streams stdout lines through an anti-flood coalescer to the
//! owning session via `[callback:monitor:<name>]`, and reports exit/timeout/stderr tail.
//!
//! Active monitor metadata is kept in `<data_dir>/daemon/monitors.json` while running and cleared
//! on clean exit/stop; on daemon startup, any leftover records from a prior daemon run deliver one
//! `[callback:monitor:<name>]: stopped (daemon restart)` notification to their session and clear
//! (owner's choice, option 1, CON-177).

use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Maximum concurrently running monitors per session.
pub const MAX_MONITORS_PER_SESSION: usize = 8;
/// Default timeout for non-persistent monitors.
pub const DEFAULT_TIMEOUT_SECS: u64 = 300;
/// Hard ceiling for bounded monitor timeout.
pub const MAX_TIMEOUT_SECS: u64 = 3600;
/// Coalescing window for rapid stdout bursts.
pub const COALESCE_WINDOW: Duration = Duration::from_millis(250);
/// Minimum interval between consecutive stdout notifications from one monitor.
pub const MIN_NOTIFY_INTERVAL: Duration = Duration::from_secs(1);
/// Maximum lines included in a single coalesced notification.
pub const MAX_LINES_PER_BATCH: usize = 50;
/// Maximum UTF-8 bytes included in a single coalesced notification.
pub const MAX_BYTES_PER_BATCH: usize = 8 * 1024;
/// Maximum stderr tail bytes appended on non-zero exit.
pub const MAX_STDERR_BYTES: usize = 2 * 1024;
/// Maximum recently finished monitors retained per session for `monitor_list`.
const MAX_HISTORY_PER_SESSION: usize = 20;

/// Callback invoked when a monitor emits an event: `(session, root, label, text)`.
pub type EventSink = Arc<dyn Fn(&str, &str, &str, &str) + Send + Sync>;

#[derive(Debug, Clone, Deserialize)]
pub struct StartRequest {
    pub session: String,
    pub root: String,
    pub command: String,
    pub description: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub timeout_secs: Option<u64>,
    #[serde(default)]
    pub persistent: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MonitorInfo {
    pub id: String,
    pub session: String,
    pub root: String,
    pub name: String,
    pub description: String,
    pub command: String,
    pub pid: u32,
    pub status: String,
    pub persistent: bool,
    pub timeout_secs: Option<u64>,
    pub started_at_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ended_at_ms: Option<u64>,
    pub lines_sent: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PersistedMonitor {
    pub id: String,
    pub session: String,
    pub root: String,
    pub name: String,
    pub description: String,
}

struct RunningMonitor {
    info: MonitorInfo,
    stop: Arc<AtomicBool>,
    stopped_by_user: Arc<AtomicBool>,
    wake: Arc<(Mutex<bool>, Condvar)>,
}

struct Inner {
    running: HashMap<String, RunningMonitor>,
    history: HashMap<String, VecDeque<MonitorInfo>>,
    next_seq: u64,
    shutting_down: bool,
}

pub struct Monitors {
    data_dir: PathBuf,
    inner: Mutex<Inner>,
    /// Coalescing window (overridable in tests for deterministic speed).
    coalesce_window: Duration,
    min_notify_interval: Duration,
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

fn persisted_path(data_dir: &Path) -> PathBuf {
    data_dir.join("daemon").join("monitors.json")
}

fn sanitize_name(raw: Option<&str>, fallback_id: &str) -> String {
    let cleaned: String = raw
        .unwrap_or("")
        .trim()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' })
        .take(40)
        .collect();
    let trimmed = cleaned.trim_matches('-');
    if trimmed.is_empty() { fallback_id.to_string() } else { trimmed.to_string() }
}

/// Kills the child's entire process group (Unix) or process tree (Windows), leaving no orphans.
pub fn kill_process_group(pid: u32) {
    if pid == 0 {
        return;
    }
    #[cfg(unix)]
    {
        // SAFETY: `pid` was spawned in its own process group (`process_group(0)`), so `-pid`
        // targets strictly that monitor's process group.
        unsafe {
            let pgid = -(pid as libc::pid_t);
            let _ = libc::kill(pgid, libc::SIGTERM);
            std::thread::sleep(Duration::from_millis(50));
            let _ = libc::kill(pgid, libc::SIGKILL);
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let _ = Command::new("taskkill")
            .args(["/F", "/T", "/PID", &pid.to_string()])
            .creation_flags(CREATE_NO_WINDOW)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

fn spawn_command(command: &str, root: &str) -> Result<Child, String> {
    #[cfg(unix)]
    let mut cmd = {
        use std::os::unix::process::CommandExt;
        let mut c = Command::new("sh");
        c.arg("-c").arg(command);
        c.process_group(0);
        c
    };
    #[cfg(windows)]
    let mut cmd = {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut c = Command::new("cmd");
        c.args(["/C", command]).creation_flags(CREATE_NO_WINDOW);
        c
    };
    if !root.is_empty() && Path::new(root).is_dir() {
        cmd.current_dir(root);
    }
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    cmd.spawn().map_err(|e| format!("failed to spawn monitor command: {e}"))
}

/// Formats a batch of stdout lines within `MAX_LINES_PER_BATCH` and `MAX_BYTES_PER_BATCH`,
/// returning `(formatted_text, total_lines_consumed)`.
pub fn format_batch(lines: &mut VecDeque<String>) -> Option<(String, u64)> {
    if lines.is_empty() {
        return None;
    }
    let total = lines.len();
    let mut out = String::new();
    let mut taken = 0usize;
    while let Some(line) = lines.pop_front() {
        if taken >= MAX_LINES_PER_BATCH {
            break;
        }
        let extra = if out.is_empty() { line.len() } else { line.len() + 1 };
        if !out.is_empty() && out.len() + extra > MAX_BYTES_PER_BATCH {
            // Put back only if we want to count it as omitted below.
            break;
        }
        if !out.is_empty() {
            out.push('\n');
        }
        if line.len() > MAX_BYTES_PER_BATCH {
            let mut end = MAX_BYTES_PER_BATCH;
            while end > 0 && !line.is_char_boundary(end) {
                end -= 1;
            }
            out.push_str(&line[..end]);
            out.push_str("...[truncated]");
        } else {
            out.push_str(&line);
        }
        taken += 1;
    }
    let omitted = total.saturating_sub(taken);
    lines.clear();
    if omitted > 0 {
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&format!("[... {omitted} lines omitted ...]"));
    }
    Some((out, total as u64))
}

impl Monitors {
    pub fn new(data_dir: PathBuf) -> Arc<Self> {
        Self::with_timings(data_dir, COALESCE_WINDOW, MIN_NOTIFY_INTERVAL)
    }

    pub fn with_timings(data_dir: PathBuf, coalesce_window: Duration, min_notify_interval: Duration) -> Arc<Self> {
        Arc::new(Monitors {
            data_dir,
            inner: Mutex::new(Inner {
                running: HashMap::new(),
                history: HashMap::new(),
                next_seq: 0,
                shutting_down: false,
            }),
            coalesce_window,
            min_notify_interval,
        })
    }

    /// Reads any monitors left active by a prior daemon run, notifies their sessions that they
    /// were stopped by daemon restart (owner's choice, option 1, CON-235), and clears the file.
    pub fn recover_interrupted(&self, sink: &EventSink) -> Vec<PersistedMonitor> {
        let path = persisted_path(&self.data_dir);
        let Ok(raw) = std::fs::read_to_string(&path) else { return Vec::new() };
        let leftover: Vec<PersistedMonitor> = serde_json::from_str(&raw).unwrap_or_default();
        let _ = std::fs::remove_file(&path);
        for m in &leftover {
            let label = format!("monitor:{}", m.name);
            let text = format!("stopped (daemon restart) — {} ({})", m.description, m.id);
            sink(&m.session, &m.root, &label, &text);
        }
        leftover
    }

    fn save_persisted_locked(&self, inner: &Inner) {
        let path = persisted_path(&self.data_dir);
        let list: Vec<PersistedMonitor> = inner
            .running
            .values()
            .map(|r| PersistedMonitor {
                id: r.info.id.clone(),
                session: r.info.session.clone(),
                root: r.info.root.clone(),
                name: r.info.name.clone(),
                description: r.info.description.clone(),
            })
            .collect();
        if list.is_empty() {
            let _ = std::fs::remove_file(&path);
        } else if let Ok(text) = serde_json::to_string_pretty(&list) {
            let _ = super::write_private(&path, &text);
        }
    }

    /// Starts a new daemon-hosted monitor for `req.session`.
    pub fn start(self: &Arc<Self>, req: StartRequest, sink: EventSink) -> Result<MonitorInfo, String> {
        if req.session.trim().is_empty() {
            return Err("session is required".to_string());
        }
        if req.command.trim().is_empty() {
            return Err("command is required".to_string());
        }
        let timeout_secs = if req.persistent {
            None
        } else {
            let t = req.timeout_secs.unwrap_or(DEFAULT_TIMEOUT_SECS);
            if t == 0 || t > MAX_TIMEOUT_SECS {
                return Err(format!("timeout_secs must be between 1 and {MAX_TIMEOUT_SECS}"));
            }
            Some(t)
        };

        let (id, name) = {
            let mut inner = self.inner.lock().expect("monitors");
            if inner.shutting_down {
                return Err("daemon is shutting down".to_string());
            }
            let active_for_session = inner.running.values().filter(|r| r.info.session == req.session).count();
            if active_for_session >= MAX_MONITORS_PER_SESSION {
                return Err(format!("at most {MAX_MONITORS_PER_SESSION} active monitors per session; stop one with monitor_stop first"));
            }
            inner.next_seq += 1;
            let id = format!("mon-{}", inner.next_seq);
            let name = sanitize_name(req.name.as_deref(), &id);
            (id, name)
        };

        let mut child = spawn_command(&req.command, &req.root)?;
        let pid = child.id();
        let stdout = child.stdout.take().ok_or("monitor stdout pipe unavailable")?;
        let stderr = child.stderr.take().ok_or("monitor stderr pipe unavailable")?;

        let info = MonitorInfo {
            id: id.clone(),
            session: req.session.clone(),
            root: req.root.clone(),
            name: name.clone(),
            description: req.description.clone(),
            command: req.command.clone(),
            pid,
            status: "running".to_string(),
            persistent: req.persistent,
            timeout_secs,
            started_at_ms: now_ms(),
            ended_at_ms: None,
            lines_sent: 0,
        };

        let stop = Arc::new(AtomicBool::new(false));
        let stopped_by_user = Arc::new(AtomicBool::new(false));
        let timed_out = Arc::new(AtomicBool::new(false));
        let wake = Arc::new((Mutex::new(false), Condvar::new()));

        {
            let mut inner = self.inner.lock().expect("monitors");
            inner.running.insert(
                id.clone(),
                RunningMonitor {
                    info: info.clone(),
                    stop: stop.clone(),
                    stopped_by_user: stopped_by_user.clone(),
                    wake: wake.clone(),
                },
            );
            self.save_persisted_locked(&inner);
        }

        // Bounded stderr reader (keeps last MAX_STDERR_BYTES).
        let stderr_tail = Arc::new(Mutex::new(VecDeque::<u8>::new()));
        let stderr_buf = stderr_tail.clone();
        std::thread::spawn(move || {
            let mut reader = stderr;
            let mut chunk = [0u8; 1024];
            while let Ok(n) = reader.read(&mut chunk) {
                if n == 0 {
                    break;
                }
                let mut tail = stderr_buf.lock().expect("stderr");
                for &b in &chunk[..n] {
                    if tail.len() >= MAX_STDERR_BYTES {
                        tail.pop_front();
                    }
                    tail.push_back(b);
                }
            }
        });

        // Stdout line reader + anti-flood coalescer.
        let line_queue = Arc::new((Mutex::new((VecDeque::<String>::new(), false)), Condvar::new()));
        let lq_writer = line_queue.clone();
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            let mut line = String::new();
            loop {
                line.clear();
                match reader.read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        let trimmed = line.trim_end_matches(&['\r', '\n'][..]).to_string();
                        let (lock, cv) = &*lq_writer;
                        let mut guard = lock.lock().expect("lines");
                        // Hard memory cap in case stdout is a runaway flood.
                        if guard.0.len() < 4096 {
                            guard.0.push_back(trimmed);
                        }
                        cv.notify_one();
                    }
                }
            }
            let (lock, cv) = &*lq_writer;
            let mut guard = lock.lock().expect("lines");
            guard.1 = true;
            cv.notify_one();
        });

        let lines_sent_counter = Arc::new(AtomicU64::new(0));
        let flusher_lines = lines_sent_counter.clone();
        let flusher_sink = sink.clone();
        let flusher_session = req.session.clone();
        let flusher_root = req.root.clone();
        let flusher_label = format!("monitor:{name}");
        let flusher_stop = stop.clone();
        let coalesce = self.coalesce_window;
        let min_interval = self.min_notify_interval;
        let flusher = std::thread::spawn(move || {
            let (lock, cv) = &*line_queue;
            let mut last_sent: Option<Instant> = None;
            loop {
                let batch = {
                    let mut guard = lock.lock().expect("lines");
                    while guard.0.is_empty() && !guard.1 && !flusher_stop.load(Ordering::SeqCst) {
                        guard = cv.wait_timeout(guard, Duration::from_millis(100)).expect("lines").0;
                    }
                    if guard.0.is_empty() {
                        if guard.1 || flusher_stop.load(Ordering::SeqCst) {
                            break;
                        }
                        continue;
                    }
                    // Wait briefly to coalesce rapid bursts.
                    let deadline = Instant::now() + coalesce;
                    while !guard.1 && !flusher_stop.load(Ordering::SeqCst) && guard.0.len() < MAX_LINES_PER_BATCH {
                        let Some(rem) = deadline.checked_duration_since(Instant::now()) else { break };
                        guard = cv.wait_timeout(guard, rem).expect("lines").0;
                    }
                    format_batch(&mut guard.0)
                };
                if let Some((text, count)) = batch {
                    if let Some(prev) = last_sent
                        && let Some(wait) = min_interval.checked_sub(prev.elapsed())
                        && !flusher_stop.load(Ordering::SeqCst)
                    {
                        std::thread::sleep(wait);
                    }
                    flusher_sink(&flusher_session, &flusher_root, &flusher_label, &text);
                    flusher_lines.fetch_add(count, Ordering::SeqCst);
                    last_sent = Some(Instant::now());
                }
            }
        });

        // Optional timeout watchdog thread.
        if let Some(secs) = timeout_secs {
            let w_stop = stop.clone();
            let w_to = timed_out.clone();
            let w_wake = wake.clone();
            std::thread::spawn(move || {
                let (lock, cv) = &*w_wake;
                let guard = lock.lock().expect("wake");
                let deadline = Instant::now() + Duration::from_secs(secs);
                let mut g = guard;
                while !*g && !w_stop.load(Ordering::SeqCst) {
                    let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
                        w_to.store(true, Ordering::SeqCst);
                        w_stop.store(true, Ordering::SeqCst);
                        kill_process_group(pid);
                        break;
                    };
                    g = cv.wait_timeout(g, rem).expect("wake").0;
                }
            });
        }

        // Waiter thread: waits for child exit, joins flusher, updates state, emits final callback.
        let mgr = Arc::clone(self);
        let w_id = id.clone();
        let w_session = req.session;
        let w_root = req.root;
        let w_name = name;
        let w_stop = stop;
        let w_user = stopped_by_user;
        let w_to = timed_out;
        let w_wake = wake;
        std::thread::spawn(move || {
            let status = child.wait();
            {
                let (lock, cv) = &*w_wake;
                *lock.lock().expect("wake") = true;
                cv.notify_all();
            }
            let _ = flusher.join();

            let was_user_stop = w_user.load(Ordering::SeqCst);
            let was_timeout = w_to.load(Ordering::SeqCst);
            let is_daemon_shutdown = mgr.inner.lock().expect("monitors").shutting_down;
            let sent = lines_sent_counter.load(Ordering::SeqCst);

            let (final_status, summary) = if is_daemon_shutdown || was_user_stop {
                ("stopped".to_string(), None)
            } else if was_timeout {
                let secs = timeout_secs.unwrap_or(DEFAULT_TIMEOUT_SECS);
                ("timed_out".to_string(), Some(format!("timed out after {secs}s")))
            } else {
                match status {
                    Ok(s) => {
                        let code = s.code().unwrap_or(-1);
                        let tail = {
                            let bytes: Vec<u8> = stderr_tail.lock().expect("stderr").iter().copied().collect();
                            String::from_utf8_lossy(&bytes).trim().to_string()
                        };
                        let msg = if code == 0 || tail.is_empty() {
                            format!("exited (code {code})")
                        } else {
                            format!("exited (code {code})\nstderr:\n{tail}")
                        };
                        (format!("exited ({code})"), Some(msg))
                    }
                    Err(e) => ("error".to_string(), Some(format!("wait failed: {e}"))),
                }
            };

            w_stop.store(true, Ordering::SeqCst);

            {
                let mut inner = mgr.inner.lock().expect("monitors");
                if !inner.shutting_down
                    && let Some(mut finished) = inner.running.remove(&w_id)
                {
                    finished.info.status = final_status;
                    finished.info.ended_at_ms = Some(now_ms());
                    finished.info.lines_sent = sent;
                    let hist = inner.history.entry(w_session.clone()).or_default();
                    hist.push_back(finished.info);
                    while hist.len() > MAX_HISTORY_PER_SESSION {
                        hist.pop_front();
                    }
                    mgr.save_persisted_locked(&inner);
                }
            }

            if let Some(msg) = summary {
                let label = format!("monitor:{w_name}");
                sink(&w_session, &w_root, &label, &msg);
            }
        });

        Ok(info)
    }

    /// Stops a running monitor owned by `session` (or any session if `session` is None, for TUI `/monitors stop`).
    pub fn stop(&self, id: &str, session: Option<&str>) -> Result<MonitorInfo, String> {
        let (pid, info) = {
            let mut inner = self.inner.lock().expect("monitors");
            let Some(running) = inner.running.get(id) else {
                return Err(format!("no active monitor '{id}'"));
            };
            if let Some(owner) = session
                && running.info.session != owner
            {
                return Err(format!("monitor '{id}' belongs to another session"));
            }
            running.stopped_by_user.store(true, Ordering::SeqCst);
            running.stop.store(true, Ordering::SeqCst);
            {
                let (lock, cv) = &*running.wake;
                *lock.lock().expect("wake") = true;
                cv.notify_all();
            }
            let pid = running.info.pid;
            let mut info = running.info.clone();
            info.status = "stopped".to_string();
            info.ended_at_ms = Some(now_ms());
            inner.running.remove(id);
            let hist = inner.history.entry(info.session.clone()).or_default();
            hist.push_back(info.clone());
            while hist.len() > MAX_HISTORY_PER_SESSION {
                hist.pop_front();
            }
            self.save_persisted_locked(&inner);
            (pid, info)
        };
        kill_process_group(pid);
        Ok(info)
    }

    /// Lists active and recently finished monitors for `session` (or all sessions if `None`).
    pub fn list(&self, session: Option<&str>) -> Value {
        let inner = self.inner.lock().expect("monitors");
        let active: Vec<MonitorInfo> = inner
            .running
            .values()
            .filter(|r| session.is_none_or(|s| r.info.session == s))
            .map(|r| r.info.clone())
            .collect();
        let recent: Vec<MonitorInfo> = match session {
            Some(s) => inner.history.get(s).into_iter().flatten().cloned().collect(),
            None => inner.history.values().flatten().cloned().collect(),
        };
        json!({"active": active, "recent": recent})
    }

    /// Active monitors formatted as `BackgroundTask` entries for the TUI panel (CON-84, CON-235).
    pub fn background_tasks_for(&self, session: &str) -> Vec<harness_api::event::BackgroundTask> {
        let inner = self.inner.lock().expect("monitors");
        inner
            .running
            .values()
            .filter(|r| r.info.session == session)
            .map(|r| harness_api::event::BackgroundTask {
                id: r.info.id.clone(),
                kind: "monitor".to_string(),
                description: format!("{}: {}", r.info.name, r.info.description),
            })
            .collect()
    }

    /// Called on `Daemon::stop_local`: kills all active monitor process groups cleanly, keeping
    /// `<data>/daemon/monitors.json` intact so the next daemon startup notifies interrupted
    /// sessions (`stopped (daemon restart)`, owner's choice option 1).
    pub fn stop_all_for_shutdown(&self) {
        let pids: Vec<u32> = {
            let mut inner = self.inner.lock().expect("monitors");
            inner.shutting_down = true;
            // Save persisted snapshot before killing so interrupted monitors are reported on next start.
            self.save_persisted_locked(&inner);
            inner
                .running
                .values()
                .map(|r| {
                    r.stop.store(true, Ordering::SeqCst);
                    let (lock, cv) = &*r.wake;
                    *lock.lock().expect("wake") = true;
                    cv.notify_all();
                    r.info.pid
                })
                .collect()
        };
        for pid in pids {
            kill_process_group(pid);
        }
    }
}
