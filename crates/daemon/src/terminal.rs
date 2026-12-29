//! A new terminal window running multitool, opened by the daemon for Telegram's /open and /new
//! (CON-167). On Linux it runs in a systemd scope of its own, and on Windows it breaks away from
//! the service supervisor's job object with a new console (`CON-228`), so daemon restarts leave it be.
//!
//! The terminal is the one the user names (`[telegram] terminal`, a command the multitool command
//! line is put after), else the first found of the usual ones.

/// The terminals tried, in order, each with what goes before the command it runs.
const KNOWN: [(&str, &[&str]); 4] = [("xdg-terminal-exec", &[]), ("ptyxis", &["--new-window", "--"]), ("gnome-terminal", &["--"]), ("x-terminal-emulator", &["-e"])];

/// The command line that opens a window running `command`: the named terminal, or the first of
/// [`KNOWN`] that `on_path` finds.
pub fn command_line(configured: Option<&str>, on_path: impl Fn(&str) -> bool, command: &[String]) -> Result<Vec<String>, String> {
    let mut line: Vec<String> = match configured.map(str::trim).filter(|c| !c.is_empty()) {
        Some(named) => named.split_whitespace().map(str::to_string).collect(),
        None => {
            let (program, before) = KNOWN.iter().find(|(program, _)| on_path(program)).ok_or("no terminal found: set [telegram] terminal in the settings to the command that opens one")?;
            std::iter::once(program.to_string()).chain(before.iter().map(|a| a.to_string())).collect()
        }
    };
    line.extend(command.iter().cloned());
    Ok(line)
}

/// What a window needs from the graphical session, as the user manager has it now.
const GRAPHICAL: [&str; 6] = ["DISPLAY", "WAYLAND_DISPLAY", "XDG_SESSION_TYPE", "XDG_CURRENT_DESKTOP", "XAUTHORITY", "DBUS_SESSION_BUS_ADDRESS"];

/// The graphical variables out of `systemctl --user show-environment`'s lines.
pub fn graphical_env(shown: &str) -> Vec<(String, String)> {
    shown.lines().filter_map(|line| line.split_once('=')).filter(|(name, value)| GRAPHICAL.contains(name) && !value.is_empty()).map(|(n, v)| (n.to_string(), v.to_string())).collect()
}

/// The graphical session's variables as they are now (journal#1252): a daemon started before the
/// login has none of its own, and the user manager has them once the desktop is up. This
/// process's own are the fallback.
fn display_now() -> Vec<(String, String)> {
    let shown = std::process::Command::new("systemctl").args(["--user", "show-environment"]).stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null()).output().ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    let mut vars = graphical_env(&shown);
    for name in GRAPHICAL {
        if !vars.iter().any(|(n, _)| n == name)
            && let Ok(value) = std::env::var(name)
            && !value.is_empty()
        {
            vars.push((name.to_string(), value));
        }
    }
    vars
}

/// Whether these variables name a display a window can open on.
fn shows(display: &[(String, String)]) -> bool {
    display.iter().any(|(n, _)| n == "DISPLAY" || n == "WAYLAND_DISPLAY")
}

/// Whether a graphical session is open now, so that [`open`] can open a window.
pub fn graphical_session() -> bool {
    shows(&display_now())
}

fn on_path(program: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|dirs| std::env::split_paths(&dirs).any(|dir| dir.join(program).is_file()))
}

/// The command line that opens a window on Windows: the user's `[telegram] terminal` if named,
/// else Windows Terminal (`wt.exe -d <root> <command...>`), else `multitool.exe` directly in its
/// own console (`CREATE_NEW_CONSOLE`).
pub fn windows_command_line(configured: Option<&str>, root: &str, on_path: impl Fn(&str) -> bool, command: &[String]) -> Vec<String> {
    if let Some(named) = configured.map(str::trim).filter(|c| !c.is_empty()) {
        let mut line: Vec<String> = named.split_whitespace().map(str::to_string).collect();
        line.extend(command.iter().cloned());
        return line;
    }
    if on_path("wt.exe") {
        let mut line = vec!["wt.exe".to_string(), "-d".to_string(), root.to_string()];
        line.extend(command.iter().cloned());
        return line;
    }
    command.to_vec()
}

/// Opens a terminal window running multitool with `args` in `root`. Answers which terminal.
pub fn open(configured: Option<&str>, root: &str, args: &[&str]) -> Result<String, String> {
    if !cfg!(target_os = "linux") && !cfg!(windows) && !cfg!(target_os = "macos") {
        return Err("opening a terminal remotely works on Linux, Windows, and macOS".to_string());
    }
    if !std::path::Path::new(root).is_dir() {
        return Err(format!("{root} is not there any more"));
    }
    let program = crate::own_program().map_err(|e| e.to_string())?;
    let mut command = vec![program.to_string_lossy().into_owned(), "--dir".to_string(), root.to_string()];
    command.extend(args.iter().map(|a| a.to_string()));
    #[cfg(target_os = "macos")]
    {
        if let Some(words) = configured.map(|s| s.split_whitespace().map(str::to_string).collect::<Vec<_>>()).filter(|w| !w.is_empty()) {
            let mut line = words;
            line.extend(command);
            let mut spawn = std::process::Command::new(&line[0]);
            spawn.args(&line[1..]).current_dir(root).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
            let mut child = spawn.spawn().map_err(|e| format!("{}: {e}", line[0]))?;
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            return Ok(line[0].clone());
        }
        let quoted: Vec<String> = command.iter().map(|a| format!("'{}'", a.replace('\'', "'\\''"))).collect();
        let script = format!("tell application \"Terminal\" to do script \"{}\"", quoted.join(" ").replace('\\', "\\\\").replace('"', "\\\""));
        let mut spawn = std::process::Command::new("osascript");
        spawn.args(["-e", &script]).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        let mut child = spawn.spawn().map_err(|e| format!("osascript: {e}"))?;
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        return Ok("Terminal.app".to_string());
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
        const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
        let line = windows_command_line(configured, root, on_path, &command);
        let spawn_window = |breakaway: bool| {
            let mut spawn = std::process::Command::new(&line[0]);
            spawn
                .args(&line[1..])
                .current_dir(root)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .creation_flags(if breakaway { CREATE_NEW_CONSOLE | CREATE_BREAKAWAY_FROM_JOB } else { CREATE_NEW_CONSOLE });
            spawn.spawn()
        };
        // Under multitool-daemon.exe (CON-228), the supervisor job sets JOB_OBJECT_LIMIT_BREAKAWAY_OK
        // so the window outlives daemon restarts. Under a parent job that forbids breakaway (e.g. a
        // CI runner), ERROR_ACCESS_DENIED (5) retries with CREATE_NEW_CONSOLE alone (journal#2490).
        let mut child = match spawn_window(true) {
            Ok(child) => child,
            Err(e) if e.raw_os_error() == Some(5) => spawn_window(false).map_err(|e| format!("{}: {e}", line[0]))?,
            Err(e) => return Err(format!("{}: {e}", line[0])),
        };
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        Ok(line[0].clone())
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        let display = display_now();
        if !shows(&display) {
            return Err("no graphical session is open: log in to the desktop first".to_string());
        }
        let line = command_line(configured, on_path, &command)?;
        let mut spawn = harness_platform_native::scope::window_command(&line[0]);
        spawn.args(&line[1..]).envs(display).current_dir(root).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        let mut child = spawn.spawn().map_err(|e| format!("{}: {e}", line[0]))?;
        // Reaped when it ends: a terminal's launcher returns at once, the window lives on elsewhere.
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        Ok(line[0].clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmd() -> Vec<String> {
        ["/bin/multitool", "--dir", "/p", "--resume", "s1"].map(String::from).to_vec()
    }

    /// Only the graphical variables are taken from the user manager's environment.
    #[test]
    fn the_display_comes_from_the_user_manager() {
        let shown = "HOME=/home/u\nDISPLAY=:0\nWAYLAND_DISPLAY=wayland-0\nXDG_SESSION_TYPE=wayland\nXAUTHORITY=\nPATH=/usr/bin\n";
        assert_eq!(graphical_env(shown), [("DISPLAY".to_string(), ":0".to_string()), ("WAYLAND_DISPLAY".to_string(), "wayland-0".to_string()), ("XDG_SESSION_TYPE".to_string(), "wayland".to_string())]);
        assert!(graphical_env("HOME=/h\n").is_empty());
    }

    /// The named terminal wins; else the first found, each with its own form.
    #[test]
    fn the_terminal_is_the_named_one_or_the_first_found() {
        assert_eq!(command_line(Some("kitty --hold"), |_| true, &cmd()).unwrap(), ["kitty", "--hold", "/bin/multitool", "--dir", "/p", "--resume", "s1"]);
        assert_eq!(command_line(None, |p| p == "xdg-terminal-exec", &cmd()).unwrap()[..2], ["xdg-terminal-exec", "/bin/multitool"]);
        assert_eq!(command_line(None, |p| p == "ptyxis", &cmd()).unwrap()[..4], ["ptyxis", "--new-window", "--", "/bin/multitool"]);
        assert_eq!(command_line(None, |p| p == "gnome-terminal", &cmd()).unwrap()[..3], ["gnome-terminal", "--", "/bin/multitool"]);
        assert_eq!(command_line(None, |p| p == "x-terminal-emulator", &cmd()).unwrap()[..3], ["x-terminal-emulator", "-e", "/bin/multitool"]);
        assert!(command_line(None, |_| false, &cmd()).unwrap_err().contains("[telegram] terminal"));
        assert_eq!(command_line(Some("  "), |p| p == "ptyxis", &cmd()).unwrap()[0], "ptyxis", "a blank setting is no setting");
    }

    #[test]
    fn windows_terminal_prefers_configured_then_wt_then_direct_console() {
        let c = vec!["C:\\bin\\multitool.exe".to_string(), "--dir".to_string(), "C:\\proj".to_string(), "--new".to_string()];
        assert_eq!(windows_command_line(Some("alacritty -e"), "C:\\proj", |_| true, &c)[..2], ["alacritty", "-e"]);
        assert_eq!(windows_command_line(None, "C:\\proj", |p| p == "wt.exe", &c)[..3], ["wt.exe", "-d", "C:\\proj"]);
        assert_eq!(windows_command_line(None, "C:\\proj", |_| false, &c), c);
    }
}
