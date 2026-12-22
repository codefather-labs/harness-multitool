//! The daemon as a user service, as install.sh installs it (CON-162). With one installed for a data
//! directory, every start of that directory's daemon goes through it, and a restart is one step of
//! the service manager: a window that finds no daemon never starts one beside it (journal#1181).
//!
//! The service serves the default data directory only, the one HOME alone gives: a test or a
//! temporary home with a data directory of its own never touches the user's service.
//!
//! `multitool daemon stop` stops the daemon through its own socket, never through the service: the
//! service's ExecStop is that very command.

use std::path::{Path, PathBuf};

/// The systemd user unit's name.
pub const UNIT: &str = "multitool-daemon";
/// The macOS LaunchAgent's label.
pub const LAUNCH_AGENT: &str = "dev.multitool.daemon";
/// The Windows Service's name, as `multitool-daemon.exe --install-service` registers it (CON-228).
pub const WINDOWS_SERVICE: &str = "multitool-daemon";
/// The fallback Windows Scheduled Task's name, as install.ps1 registers it when UAC is declined.
pub const TASK: &str = "multitool-daemon";

/// Which service manager runs the daemon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Systemd,
    Launchd,
    /// The Windows Service `multitool-daemon` (CON-228).
    WindowsService,
    /// A Scheduled Task run at the user's logon (Windows fallback).
    Task,
}

/// The data directory the service's daemon serves: the default one, from HOME alone.
fn served(home: &Path) -> PathBuf {
    if cfg!(target_os = "macos") { home.join("Library/Application Support/harness-multitool") } else { home.join(".local/share/harness-multitool") }
}

/// The unit file install.sh writes.
fn unit_file(home: &Path) -> PathBuf {
    let config = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()).map_or_else(|| home.join(".config"), PathBuf::from);
    config.join("systemd/user").join(format!("{UNIT}.service"))
}

fn plist(home: &Path) -> PathBuf {
    home.join("Library/LaunchAgents").join(format!("{LAUNCH_AGENT}.plist"))
}

/// Parses `sc.exe query multitool-daemon` output into its SCM state (`"STOPPED"`, `"START_PENDING"`,
/// `"STOP_PENDING"`, `"RUNNING"`), or `None` when the service is absent (`1060`) or marked for deletion (`1072`).
pub fn sc_state(query_stdout: &str) -> Option<&'static str> {
    if query_stdout.contains("1060") || query_stdout.contains("1072") {
        return None;
    }
    for line in query_stdout.lines() {
        let trimmed = line.trim();
        if let Some((_, rhs)) = trimmed.split_once(':') {
            let code = rhs.split_whitespace().next().unwrap_or_default();
            if trimmed.contains("RUNNING") || (trimmed.contains("STATE") && code == "4") {
                return Some("RUNNING");
            }
            if trimmed.contains("STOPPED") || (trimmed.contains("STATE") && code == "1") {
                return Some("STOPPED");
            }
            if trimmed.contains("STOP_PENDING") || (trimmed.contains("STATE") && code == "3") {
                return Some("STOP_PENDING");
            }
            if trimmed.contains("START_PENDING") || (trimmed.contains("STATE") && code == "2") {
                return Some("START_PENDING");
            }
        }
    }
    None
}

fn query_windows_service() -> Option<&'static str> {
    let mut cmd = std::process::Command::new("sc.exe");
    cmd.args(["query", WINDOWS_SERVICE]).stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let out = cmd.output().ok().filter(|o| o.status.success())?;
    sc_state(&String::from_utf8_lossy(&out.stdout))
}

/// Diagnostic command a user can run to inspect the service's status.
pub fn status_command(kind: Kind) -> String {
    match kind {
        Kind::Systemd => format!("systemctl --user status {UNIT}"),
        Kind::Launchd => format!("launchctl list {LAUNCH_AGENT}"),
        Kind::WindowsService => format!("sc.exe query {WINDOWS_SERVICE}"),
        Kind::Task => format!("schtasks /Query /TN {TASK} /V /FO LIST"),
    }
}

/// The service that runs `data_dir`'s daemon, if one is installed.
pub fn installed_for(data_dir: &Path) -> Option<Kind> {
    // Windows: the data directory is the roaming AppData's, as the dirs crate gives it.
    if cfg!(windows) {
        let served = PathBuf::from(std::env::var_os("APPDATA")?).join("harness-multitool");
        let same = data_dir.canonicalize().ok().zip(served.canonicalize().ok()).is_some_and(|(a, b)| a == b);
        if !same {
            return None;
        }
        if query_windows_service().is_some() {
            return Some(Kind::WindowsService);
        }
        return run("schtasks", &["/Query", "/TN", TASK]).is_ok().then_some(Kind::Task);
    }
    let home = PathBuf::from(std::env::var_os("HOME")?);
    let ours = |a: &Path, b: &Path| a.canonicalize().ok().zip(b.canonicalize().ok()).is_some_and(|(a, b)| a == b);
    if !ours(data_dir, &served(&home)) {
        return None;
    }
    if cfg!(target_os = "linux") && unit_file(&home).exists() {
        return Some(Kind::Systemd);
    }
    if cfg!(target_os = "macos") && plist(&home).exists() {
        return Some(Kind::Launchd);
    }
    None
}

fn run(program: &str, args: &[&str]) -> Result<(), String> {
    let mut cmd = std::process::Command::new(program);
    cmd.args(args).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let status = cmd.status().map_err(|e| format!("{program}: {e}"))?;
    if status.success() { Ok(()) } else { Err(format!("`{program} {}` ended with {status}", args.join(" "))) }
}

/// launchd's domain for this user: the owner of HOME.
#[cfg(unix)]
fn gui_domain() -> Result<String, String> {
    use std::os::unix::fs::MetadataExt;
    let home = std::env::var_os("HOME").ok_or("no HOME")?;
    let uid = std::fs::metadata(home).map_err(|e| e.to_string())?.uid();
    Ok(format!("gui/{uid}/{LAUNCH_AGENT}"))
}
#[cfg(not(unix))]
fn gui_domain() -> Result<String, String> {
    Err("launchd is macOS's".to_string())
}

/// Starts the service; one already running is left as it is.
pub fn start(kind: Kind) -> Result<(), String> {
    match kind {
        Kind::Systemd => run("systemctl", &["--user", "start", UNIT]),
        Kind::Launchd => run("launchctl", &["kickstart", &gui_domain()?]),
        Kind::WindowsService => {
            if active(Kind::WindowsService) {
                return Ok(());
            }
            run("sc.exe", &["start", WINDOWS_SERVICE])
        }
        Kind::Task => run("schtasks", &["/Run", "/TN", TASK]),
    }
}

/// Restarts the service in one step: its stop ends the daemon cleanly (ExecStop), and the new one
/// follows with no gap for another starter.
pub fn restart(kind: Kind) -> Result<(), String> {
    match kind {
        Kind::Systemd => run("systemctl", &["--user", "restart", UNIT]),
        Kind::Launchd => run("launchctl", &["kickstart", "-k", &gui_domain()?]),
        Kind::WindowsService => {
            let _ = run("sc.exe", &["stop", WINDOWS_SERVICE]);
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while std::time::Instant::now() < deadline {
                if query_windows_service() == Some("STOPPED") {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
            run("sc.exe", &["start", WINDOWS_SERVICE])
        }
        // The task's end stops its process; the daemon's own stop is not run there.
        Kind::Task => {
            let _ = run("schtasks", &["/End", "/TN", TASK]);
            run("schtasks", &["/Run", "/TN", TASK])
        }
    }
}

/// A restart asked of the daemon by itself (CON-167): systemd/SCM is told and the call returns at
/// once, so the daemon can answer first and is then stopped by its service.
pub fn restart_detached(kind: Kind) -> Result<(), String> {
    match kind {
        Kind::Systemd => run("systemctl", &["--user", "--no-block", "restart", UNIT]),
        Kind::Launchd => run("launchctl", &["kickstart", "-k", &gui_domain()?]),
        Kind::WindowsService => {
            let script = format!("Stop-Service -Name '{WINDOWS_SERVICE}' -Force -ErrorAction SilentlyContinue; Start-Service -Name '{WINDOWS_SERVICE}'");
            let mut cmd = std::process::Command::new("powershell.exe");
            cmd.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", &script])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null());
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                // Break away from the service supervisor's kill-on-close Job so Stop-Service
                // closing the job does not terminate this helper before Start-Service runs.
                const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
                const CREATE_NO_WINDOW: u32 = 0x0800_0000;
                cmd.creation_flags(CREATE_BREAKAWAY_FROM_JOB | CREATE_NO_WINDOW);
            }
            cmd.spawn().map(|_| ()).map_err(|e| format!("powershell.exe: {e}"))
        }
        Kind::Task => Err("a restart from Telegram needs the Windows Service installed: run `multitool daemon restart`".to_string()),
    }
}

/// Whether the service has its daemon running now.
pub fn active(kind: Kind) -> bool {
    match kind {
        Kind::Systemd => run("systemctl", &["--user", "is-active", "--quiet", UNIT]).is_ok(),
        Kind::Launchd => gui_domain().is_ok_and(|domain| run("launchctl", &["print", &domain]).is_ok()),
        Kind::WindowsService => query_windows_service() == Some("RUNNING"),
        Kind::Task => {
            let mut cmd = std::process::Command::new("schtasks");
            harness_platform_native::no_window(&mut cmd);
            cmd.args(["/Query", "/TN", TASK, "/FO", "CSV", "/NH"])
                .stdin(std::process::Stdio::null())
                .output()
                .is_ok_and(|out| out.status.success() && String::from_utf8_lossy(&out.stdout).contains("\"Running\""))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A data directory other than the default is never the service's, whatever is installed.
    #[test]
    fn only_the_default_data_directory_is_the_services() {
        let temp = std::env::temp_dir().join(format!("mt-service-{}", std::process::id()));
        std::fs::create_dir_all(&temp).unwrap();
        assert_eq!(installed_for(&temp), None);
        let _ = std::fs::remove_dir_all(&temp);
    }

    #[test]
    fn sc_state_parses_windows_scm_states_and_rejects_absent_or_deleting_services() {
        let running = "SERVICE_NAME: multitool-daemon\n        TYPE               : 10  WIN32_OWN_PROCESS\n        STATE              : 4  RUNNING\n";
        let stopped = "SERVICE_NAME: multitool-daemon\n        STATE              : 1  STOPPED\n";
        let pending = "SERVICE_NAME: multitool-daemon\n        STATE              : 3  STOP_PENDING\n";
        let localized = "SERVICE_NAME: multitool-daemon\n        STATE              : 4  \n";
        let absent = "[SC] EnumQueryServicesStatus:OpenService FAILED 1060:\nThe specified service does not exist as an installed service.\n";
        let deleting = "[SC] StartService FAILED 1072:\nThe specified service has been marked for deletion.\n";
        assert_eq!(sc_state(running), Some("RUNNING"));
        assert_eq!(sc_state(stopped), Some("STOPPED"));
        assert_eq!(sc_state(pending), Some("STOP_PENDING"));
        assert_eq!(sc_state(localized), Some("RUNNING"));
        assert_eq!(sc_state(absent), None);
        assert_eq!(sc_state(deleting), None);
        assert_eq!(status_command(Kind::WindowsService), "sc.exe query multitool-daemon");
    }
}
