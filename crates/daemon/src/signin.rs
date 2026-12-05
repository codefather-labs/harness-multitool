//! A member signs in on a shared daemon's server (CON-225 as amended, journal#2216 p.2, todo
//! journal#2218): the vendor's own, unmodified CLI (`claude auth login`, `codex login
//! --device-auth`) runs here, in the member's server profile, under a pseudo-terminal; the
//! member's window shows its screen and sends its keys, as over ssh, for that one command. The
//! bytes pass through: nothing of them is logged or kept beyond the screen the window has not read
//! yet, so the vendor's own flow is the only one that sees a code (CON-56).

use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// What runs for a member's sign-in, status or sign-out: given by the program, which knows the
/// profiles and the vendors' binaries.
#[derive(Debug, Clone)]
pub struct Command {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
}

/// `(member, adapter, action)` → the command; action is `login`, `status` or `logout`.
pub type MakeCommand = Arc<dyn Fn(&str, &str, &str) -> Result<Command, String> + Send + Sync>;

/// A sign-in left with no key from its member this long is ended.
pub const IDLE: Duration = Duration::from_secs(600);
/// The most of its screen kept unread; older bytes go first.
const KEEP: usize = 1 << 20;

struct Screen {
    /// The bytes not yet dropped, and how many came before them.
    bytes: Vec<u8>,
    dropped: u64,
    exit: Option<i32>,
    last_input: Instant,
}

pub struct Signin {
    pub adapter: String,
    master: Mutex<std::fs::File>,
    screen: Mutex<Screen>,
    changed: Condvar,
    child: Mutex<std::process::Child>,
}

impl Signin {
    /// Starts the command under a new pseudo-terminal of `cols` by `rows`.
    pub fn start(adapter: &str, command: &Command, cols: u16, rows: u16) -> Result<Arc<Signin>, String> {
        let (master, slave) = open_pty(cols, rows)?;
        let slave_fd = slave.as_raw_fd();
        let mut cmd = std::process::Command::new(&command.program);
        cmd.args(&command.args).env_clear().envs(&command.env).env("TERM", "xterm-256color");
        let io = |fd: &OwnedFd| fd.try_clone().map(std::process::Stdio::from).map_err(|e| e.to_string());
        cmd.stdin(io(&slave)?).stdout(io(&slave)?).stderr(io(&slave)?);
        // SAFETY: only async-signal-safe calls between fork and exec: a new session, and the
        // pseudo-terminal as its controlling terminal.
        unsafe {
            use std::os::unix::process::CommandExt;
            cmd.pre_exec(move || {
                if libc::setsid() < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                if libc::ioctl(slave_fd, libc::TIOCSCTTY as _, 0) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let child = cmd.spawn().map_err(|e| format!("starting {}: {e}", command.program.display()))?;
        drop(slave);
        let reader = std::fs::File::from(master.try_clone().map_err(|e| e.to_string())?);
        let signin = Arc::new(Signin {
            adapter: adapter.to_string(),
            master: Mutex::new(std::fs::File::from(master)),
            screen: Mutex::new(Screen { bytes: Vec::new(), dropped: 0, exit: None, last_input: Instant::now() }),
            changed: Condvar::new(),
            child: Mutex::new(child),
        });
        // Its screen, as it comes.
        let s = signin.clone();
        std::thread::spawn(move || {
            let mut reader = reader;
            let mut buf = [0u8; 4096];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        let mut screen = s.screen.lock().expect("screen");
                        screen.bytes.extend_from_slice(&buf[..n]);
                        if screen.bytes.len() > KEEP {
                            let cut = screen.bytes.len() - KEEP;
                            screen.bytes.drain(..cut);
                            screen.dropped += cut as u64;
                        }
                        s.changed.notify_all();
                    }
                }
            }
            // The program is done once its terminal is: its exit is what it said.
            let code = s.child.lock().expect("child").wait().ok().and_then(|st| st.code()).unwrap_or(-1);
            s.screen.lock().expect("screen").exit = Some(code);
            s.changed.notify_all();
        });
        Ok(signin)
    }

    /// The member's keys, as bytes.
    pub fn input(&self, bytes: &[u8]) -> Result<(), String> {
        self.screen.lock().expect("screen").last_input = Instant::now();
        self.master.lock().expect("master").write_all(bytes).map_err(|e| e.to_string())
    }

    pub fn resize(&self, cols: u16, rows: u16) {
        let size = libc::winsize { ws_row: rows, ws_col: cols, ws_xpixel: 0, ws_ypixel: 0 };
        let fd = self.master.lock().expect("master").as_raw_fd();
        // SAFETY: a valid descriptor and a winsize the call only reads.
        unsafe { libc::ioctl(fd, libc::TIOCSWINSZ as _, &size) };
    }

    /// The screen from byte `after` on, waiting up to `wait` for something new; with where the
    /// next read starts and the exit code once the program has ended.
    pub fn read(&self, after: u64, wait: Duration) -> (Vec<u8>, u64, Option<i32>) {
        let mut screen = self.screen.lock().expect("screen");
        let end = Instant::now() + wait;
        loop {
            let total = screen.dropped + screen.bytes.len() as u64;
            if total > after || screen.exit.is_some() || Instant::now() >= end {
                let from = after.max(screen.dropped);
                let bytes = screen.bytes[(from - screen.dropped) as usize..].to_vec();
                return (bytes, total, screen.exit);
            }
            let left = end.saturating_duration_since(Instant::now());
            screen = self.changed.wait_timeout(screen, left).expect("screen").0;
        }
    }

    pub fn ended(&self) -> bool {
        self.screen.lock().expect("screen").exit.is_some()
    }

    pub fn idle(&self) -> bool {
        self.screen.lock().expect("screen").last_input.elapsed() > IDLE
    }

    pub fn stop(&self) {
        let _ = self.child.lock().expect("child").kill();
    }
}

impl Drop for Signin {
    fn drop(&mut self) {
        self.stop();
    }
}

fn open_pty(cols: u16, rows: u16) -> Result<(OwnedFd, OwnedFd), String> {
    let (mut master, mut slave) = (-1, -1);
    let size = libc::winsize { ws_row: rows.max(1), ws_col: cols.max(1), ws_xpixel: 0, ws_ypixel: 0 };
    // SAFETY: openpty writes two descriptors it opened; null name and termios mean the defaults.
    let done = unsafe { libc::openpty(&mut master, &mut slave, std::ptr::null_mut(), std::ptr::null(), &size) };
    if done != 0 {
        return Err(format!("no pseudo-terminal: {}", std::io::Error::last_os_error()));
    }
    // SAFETY: both were just opened by openpty and are owned here alone.
    Ok(unsafe { (OwnedFd::from_raw_fd(master), OwnedFd::from_raw_fd(slave)) })
}

/// Every member's running sign-in, one each.
#[derive(Default)]
pub struct Signins {
    running: Mutex<HashMap<String, Arc<Signin>>>,
}

impl Signins {
    /// The member's sign-in, if one runs; an ended or idle one is let go.
    pub fn of(&self, member: &str) -> Option<Arc<Signin>> {
        let running = self.running.lock().expect("signins");
        if let Some(s) = running.get(member)
            && s.idle()
            && !s.ended()
        {
            s.stop();
        }
        running.get(member).cloned()
    }

    pub fn open(&self, member: &str, adapter: &str, command: &Command, cols: u16, rows: u16) -> Result<Arc<Signin>, String> {
        let mut running = self.running.lock().expect("signins");
        if running.get(member).is_some_and(|s| !s.ended() && !s.idle()) {
            return Err("a sign-in of yours is running already: finish it or close it first".to_string());
        }
        let signin = Signin::start(adapter, command, cols, rows)?;
        running.insert(member.to_string(), signin.clone());
        Ok(signin)
    }

    pub fn close(&self, member: &str) -> bool {
        self.running.lock().expect("signins").remove(member).map(|s| s.stop()).is_some()
    }

    /// How many run now, for the daemon's stats: never what they show.
    pub fn count(&self) -> usize {
        self.running.lock().expect("signins").values().filter(|s| !s.ended()).count()
    }
}

/// Runs a status or sign-out command to its end, with no terminal: its exit code only.
pub fn run(command: &Command) -> Result<i32, String> {
    let out = std::process::Command::new(&command.program)
        .args(&command.args)
        .env_clear()
        .envs(&command.env)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map_err(|e| format!("running {}: {e}", command.program.display()))?;
    Ok(out.code().unwrap_or(-1))
}
