//! A local Bot API server (CON-207, journal#1742): Telegram's own server, built from source, run
//! by the daemon in its local mode, so a bot gets files of any size and sends files of up to
//! 2000 MB, past the cloud server's 20 MB and 50 MB.
//!
//! The daemon starts it as its child on 127.0.0.1, with the owner's api_id and api_hash in its
//! environment only (never on its command line, which any process can read), and stops it with
//! the channel. A server a daemon left behind (one killed outright) is found by its pid file and
//! stopped at the next start.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use harness_api::Secret;

/// The commit of github.com/tdlib/telegram-bot-api that `multitool telegram server build`
/// builds: the repository has no release tags, so a commit pins it.
pub const PINNED_COMMIT: &str = "5df614c91dab8662cfbb24a501ec89949fdcfebb";
pub const REPOSITORY: &str = "https://github.com/tdlib/telegram-bot-api.git";
/// The largest file a bot sends through the local server.
pub const MAX_LOCAL_DOCUMENT: u64 = 2000 * 1024 * 1024;

/// What the daemon needs to run the server.
#[derive(Clone)]
pub struct LocalServer {
    pub binary: PathBuf,
    pub api_id: String,
    pub api_hash: Secret,
    /// Its own folder: work/ for the bots' data and the files they get, tmp/, the log and the
    /// pid file.
    pub dir: PathBuf,
}

/// Where everything of the server lives in the data dir.
pub fn home(data_dir: &Path) -> PathBuf {
    data_dir.join("telegram-bot-api")
}

/// The binary `multitool telegram server build` installs.
pub fn binary(data_dir: &Path) -> PathBuf {
    home(data_dir).join("bin").join(if cfg!(windows) { "telegram-bot-api.exe" } else { "telegram-bot-api" })
}

fn pid_file(dir: &Path) -> PathBuf {
    dir.join("server.pid")
}

/// A server this daemon started; stopped when dropped.
pub struct Running {
    child: Child,
    pub base_url: String,
    dir: PathBuf,
}

impl Running {
    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    pub fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        stop_pid(self.child.id());
        let _ = self.child.wait();
        let _ = std::fs::remove_file(pid_file(&self.dir));
    }
}

/// SIGTERM, then SIGKILL if it is still there after 3 s.
fn stop_pid(pid: u32) {
    #[cfg(unix)]
    {
        // SAFETY: kill(2) with a pid of a process this daemon started; at worst it is gone.
        unsafe { libc::kill(pid as i32, libc::SIGTERM) };
        let end = Instant::now() + Duration::from_secs(3);
        while Instant::now() < end {
            // SAFETY: signal 0 only asks whether the process is there.
            if unsafe { libc::kill(pid as i32, 0) } != 0 {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        // SAFETY: as above.
        unsafe { libc::kill(pid as i32, libc::SIGKILL) };
    }
    #[cfg(not(unix))]
    {
        let mut c = Command::new("taskkill");
        harness_platform_native::no_window(&mut c);
        let _ = c.args(["/F", "/PID", &pid.to_string()]).stdout(Stdio::null()).stderr(Stdio::null()).status();
    }
}

/// A server a daemon before this one left running: stopped, if the pid is still the server.
fn stop_leftover(dir: &Path, binary: &Path) {
    let Some(pid) = std::fs::read_to_string(pid_file(dir)).ok().and_then(|t| t.trim().parse::<u32>().ok()) else { return };
    #[cfg(target_os = "linux")]
    {
        // Only a process running this binary: a pid can be reused by anything.
        let name = binary.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let ours = std::fs::read(format!("/proc/{pid}/cmdline")).is_ok_and(|c| String::from_utf8_lossy(&c).contains(&name));
        if ours {
            stop_pid(pid);
        }
    }
    #[cfg(all(unix, not(target_os = "linux")))]
    {
        // No /proc: `ps` names the program a pid runs.
        let name = binary.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let ours = Command::new("ps").args(["-p", &pid.to_string(), "-o", "comm="]).output().is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains(&name));
        if ours {
            stop_pid(pid);
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (pid, binary);
    }
    let _ = std::fs::remove_file(pid_file(dir));
}

/// A free port on 127.0.0.1, for the server to take.
fn free_port() -> Result<u16, String> {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).map_err(|e| format!("finding a free port: {e}"))?;
    listener.local_addr().map(|a| a.port()).map_err(|e| e.to_string())
}

/// The command line the server runs with: no credential is on it.
pub fn arguments(port: u16, dir: &Path) -> Vec<String> {
    vec![
        "--local".to_string(),
        "--http-ip-address=127.0.0.1".to_string(),
        format!("--http-port={port}"),
        format!("--dir={}", dir.join("work").display()),
        format!("--temp-dir={}", dir.join("tmp").display()),
        format!("--log={}", dir.join("server.log").display()),
    ]
}

/// Starts the server and waits until it answers getMe for this bot, up to `wait`.
pub fn start(server: &LocalServer, token: &Secret, wait: Duration) -> Result<Running, String> {
    if !server.binary.is_file() {
        return Err(format!("{} is not built: run `multitool telegram server build`", server.binary.display()));
    }
    stop_leftover(&server.dir, &server.binary);
    for sub in ["work", "tmp"] {
        std::fs::create_dir_all(server.dir.join(sub)).map_err(|e| format!("creating {}: {e}", server.dir.join(sub).display()))?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&server.dir, std::fs::Permissions::from_mode(0o700));
    }
    let port = free_port()?;
    let mut command = Command::new(&server.binary);
    harness_platform_native::no_window(&mut command);
    command
        .args(arguments(port, &server.dir))
        .env("TELEGRAM_API_ID", &server.api_id)
        .env("TELEGRAM_API_HASH", server.api_hash.expose())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::process::CommandExt;
        // SAFETY: prctl in the child before exec: it dies with the thread that started it, so a
        // daemon killed outright leaves no server behind.
        unsafe {
            command.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                Ok(())
            });
        }
    }
    let child = command.spawn().map_err(|e| format!("starting {}: {e}", server.binary.display()))?;
    let _ = std::fs::write(pid_file(&server.dir), child.id().to_string());
    let mut running = Running { child, base_url: format!("http://127.0.0.1:{port}"), dir: server.dir.clone() };
    let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).timeout_global(Some(Duration::from_secs(5))).build().into();
    let url = format!("{}/bot{}/getMe", running.base_url, token.expose());
    let end = Instant::now() + wait;
    loop {
        if !running.alive() {
            return Err(format!("the local Bot API server ended as it started: see {}", server.dir.join("server.log").display()));
        }
        if let Ok(mut response) = agent.get(&url).call()
            && let Ok(answer) = response.body_mut().read_json::<serde_json::Value>()
        {
            if answer["ok"] == true {
                return Ok(running);
            }
            // It answers, but refuses the bot: the token, or credentials it does not take.
            if let Some(why) = answer["description"].as_str() {
                return Err(format!("the local Bot API server refused the bot: {why}"));
            }
        }
        if Instant::now() > end {
            return Err(format!("the local Bot API server did not answer within {} s", wait.as_secs()));
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_credential_is_on_the_command_line() {
        let args = arguments(8090, Path::new("/d"));
        assert!(args.contains(&"--local".to_string()));
        assert!(args.contains(&"--http-ip-address=127.0.0.1".to_string()));
        assert!(args.contains(&"--http-port=8090".to_string()));
        assert!(args.iter().all(|a| !a.contains("api-hash") && !a.contains("api-id")));
    }
}
