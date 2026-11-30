//! Copying the window's selection to the system's clipboard (CON-188): the clipboard program of
//! the session (wl-copy, xclip, xsel, pbcopy, clip.exe), and OSC 52 for the terminals that take
//! it, over SSH too.

use std::io::Write;
use std::process::{Command, Stdio};

/// The program that puts text on this session's clipboard, by the environment and the OS:
/// (program, arguments). None when none applies or none is installed.
pub fn program(env: &dyn Fn(&str) -> Option<String>, os: &str, on_path: &dyn Fn(&str) -> bool) -> Option<(&'static str, Vec<&'static str>)> {
    let set = |name: &str| env(name).is_some_and(|v| !v.is_empty());
    let candidates: Vec<(&'static str, Vec<&'static str>)> = match os {
        "macos" => vec![("pbcopy", vec![])],
        "windows" => vec![("clip.exe", vec![]), ("clip", vec![])],
        _ => {
            let mut c = Vec::new();
            if set("WAYLAND_DISPLAY") {
                c.push(("wl-copy", vec![]));
            }
            if set("DISPLAY") {
                c.push(("xclip", vec!["-selection", "clipboard"]));
                c.push(("xsel", vec!["--clipboard", "--input"]));
            }
            c
        }
    };
    candidates.into_iter().find(|(p, _)| on_path(p))
}

/// OSC 52: the terminal puts the text on the clipboard, `ESC ] 52 ; c ; <base64> BEL`.
pub fn osc52(text: &str) -> String {
    format!("\x1b]52;c;{}\x07", base64(text.as_bytes()))
}

fn base64(bytes: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(A[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn on_path(program: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|paths| std::env::split_paths(&paths).any(|dir| dir.join(program).is_file()))
}

fn os() -> &'static str {
    if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(windows) {
        "windows"
    } else {
        "unix"
    }
}

/// The window's own clipboard (journal#1754): made once and kept, since on Wayland and X11 the
/// process that copied serves the text to whoever pastes, for as long as it runs.
static NATIVE: std::sync::Mutex<Option<arboard::Clipboard>> = std::sync::Mutex::new(None);

/// Puts the text on the system's clipboard from this process, with no program: arboard, on
/// Wayland's data-control protocol where the compositor offers it, else X11 (XWayland too),
/// macOS's pasteboard or Windows' clipboard.
fn native(text: &str) -> Result<(), String> {
    let mut held = NATIVE.lock().map_err(|_| "the clipboard broke earlier".to_string())?;
    if held.is_none() {
        *held = Some(arboard::Clipboard::new().map_err(|e| e.to_string())?);
    }
    let clipboard = held.as_mut().expect("just made");
    clipboard.set_text(text.to_string()).map_err(|e| {
        // A broken connection is made anew next time.
        *held = None;
        e.to_string()
    })
}

/// What the toast says when only OSC 52 could be tried: the terminal may not take it, and what
/// makes copying work.
fn osc52_only(chars: usize, why: &str) -> String {
    let fix = if cfg!(target_os = "macos") || cfg!(windows) { "" } else { " To copy surely, install wl-clipboard (sudo apt install wl-clipboard) or xclip." };
    format!("Sent {chars} characters to the terminal (OSC 52), which may ignore it: {why}.{fix}")
}

/// Copies the text: to the clipboard natively, else by the session's clipboard program, and as
/// OSC 52 in every case. Answers what the toast says.
pub fn copy(text: &str) -> String {
    let chars = text.chars().count();
    // OSC 52 goes straight to the terminal; a terminal that does not take it ignores it.
    let mut out = std::io::stdout();
    let _ = out.write_all(osc52(text).as_bytes());
    let _ = out.flush();
    let native = native(text);
    if native.is_ok() {
        return format!("Copied {chars} characters.");
    }
    let Some((program, args)) = program(&|k| std::env::var(k).ok(), os(), &on_path) else {
        let why = native.err().unwrap_or_default();
        return osc52_only(chars, &format!("the clipboard could not be reached ({why}) and no clipboard program was found"));
    };
    let spawned = Command::new(program).args(&args).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    match spawned {
        Ok(mut child) => {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(text.as_bytes());
            }
            // wl-copy and xclip stay to serve the clipboard: reaped off the window's thread.
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            format!("Copied {chars} characters.")
        }
        Err(e) => osc52_only(chars, &format!("{program} failed: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env_of(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
        move |k| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string())
    }

    #[test]
    fn the_program_follows_the_session() {
        let all = |_: &str| true;
        assert_eq!(program(&env_of(&[("WAYLAND_DISPLAY", "wayland-0"), ("DISPLAY", ":0")]), "unix", &all).unwrap().0, "wl-copy");
        assert_eq!(program(&env_of(&[("DISPLAY", ":0")]), "unix", &all).unwrap(), ("xclip", vec!["-selection", "clipboard"]));
        assert_eq!(program(&env_of(&[("DISPLAY", ":0")]), "unix", &|p: &str| p == "xsel").unwrap(), ("xsel", vec!["--clipboard", "--input"]), "xsel when xclip is missing");
        assert_eq!(program(&env_of(&[]), "macos", &all).unwrap().0, "pbcopy");
        assert_eq!(program(&env_of(&[]), "windows", &all).unwrap().0, "clip.exe");
        assert!(program(&env_of(&[]), "unix", &all).is_none(), "no display: none");
        assert!(program(&env_of(&[("WAYLAND_DISPLAY", "wayland-0")]), "unix", &|_: &str| false).is_none(), "not installed: none");
    }

    /// journal#1753: what the window copies is on the system's clipboard, read back by another
    /// process. Needs a desktop session (WAYLAND_DISPLAY or DISPLAY): run with --ignored.
    #[test]
    #[ignore]
    fn a_copy_reaches_the_system_clipboard() {
        let text = format!("multitool clipboard check {}", std::process::id());
        let toast = copy(&text);
        let read = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "clipboard::tests::read_the_clipboard", "--ignored", "--nocapture"])
            .env("MT_CLIPBOARD_READ", "1")
            .output()
            .unwrap();
        let out = String::from_utf8_lossy(&read.stdout);
        assert!(out.contains(&format!("CLIPBOARD=[{text}]")), "toast: {toast}; another process read: {out}");
        assert_eq!(toast, format!("Copied {} characters.", text.chars().count()));
        // A reader that is not arboard, when there is one: what a desktop app pastes.
        if let Some(reader) = std::env::var("MT_CLIPBOARD_OTHER_READER").ok().filter(|r| !r.is_empty()) {
            let got = std::process::Command::new("sh").args(["-c", &reader]).output().unwrap();
            assert_eq!(String::from_utf8_lossy(&got.stdout).trim(), text, "{reader}: {}", String::from_utf8_lossy(&got.stderr));
        }
    }

    /// The other process of a_copy_reaches_the_system_clipboard.
    #[test]
    #[ignore]
    fn read_the_clipboard() {
        if std::env::var("MT_CLIPBOARD_READ").is_err() {
            return;
        }
        let text = arboard::Clipboard::new().and_then(|mut c| c.get_text()).unwrap_or_else(|e| format!("<error: {e}>"));
        println!("CLIPBOARD=[{text}]");
    }

    #[test]
    fn osc52_carries_the_text_in_base64() {
        assert_eq!(osc52("hello"), "\x1b]52;c;aGVsbG8=\x07");
        assert_eq!(base64(b"ab"), "YWI=");
        assert_eq!(base64(b"abc"), "YWJj");
        assert_eq!(base64("привет".as_bytes()), "0L/RgNC40LLQtdGC");
    }
}
