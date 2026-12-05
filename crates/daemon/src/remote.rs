//! A shared daemon's windows on other machines (CON-225, ADR 0032, the design journal#2177).
//!
//! - The daemon's side, [`serve`]: a listener on 127.0.0.1 (the server's reverse proxy brings
//!   `https://host/daemon/ws` to it, TLS ending there) that takes a WebSocket with a member's token,
//!   then relays it to the daemon's own local socket, a text frame for each line both ways. So a
//!   remote window speaks exactly the protocol of a local one (socket.rs), and its connection is
//!   served by the same code. Its hello is stamped with the member, whatever the window wrote there.
//! - The window's side, [`relay`]: with `MULTITOOL_DAEMON_URL` set, a private local socket whose
//!   every connection is relayed to that URL's WebSocket. The window's client connects to it as to a
//!   daemon's socket, so its reconnects and toasts (CON-131, CON-132) are unchanged; a refusal (an
//!   unknown token, no such route) comes back as the protocol's `refused`, with its reason.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use socket2::{Domain, SockAddr, Socket, Type};

use crate::members::Members;
use crate::ws;

/// The path a remote window opens, behind the proxy.
pub const PATH: &str = "/daemon/ws";
/// The env a window reads: the shared daemon's address, and the member's token.
pub const URL_ENV: &str = "MULTITOOL_DAEMON_URL";
pub const TOKEN_ENV: &str = "MULTITOOL_DAEMON_TOKEN";
/// The largest message a remote window may send: a message with its pasted files.
const MAX_MESSAGE: u64 = 64 << 20;

/// How often the daemon pings each window's WebSocket (CON-225 as amended, journal#2216 p.5): a
/// proxy such as Cloudflare closes a socket silent for 100 s, and a quiet window must not flap.
/// `MULTITOOL_REMOTE_PING_SECS` changes it, for tests.
fn ping_every() -> Duration {
    let secs = std::env::var("MULTITOOL_REMOTE_PING_SECS").ok().and_then(|s| s.trim().parse::<u64>().ok()).filter(|s| *s > 0).unwrap_or(30);
    Duration::from_secs(secs)
}

// ---- the daemon's side ------------------------------------------------------------------------

/// The remote windows' listener, held by the daemon and stopped with it.
pub struct Server {
    pub port: u16,
    stopped: Arc<AtomicBool>,
}

impl Server {
    /// Takes no more windows and lets its port go. The windows it relays end as the local socket
    /// they reach stops.
    pub fn stop(&self) {
        if !self.stopped.swap(true, Ordering::SeqCst) {
            let _ = TcpStream::connect(("127.0.0.1", self.port));
        }
    }
}

/// Listens on 127.0.0.1:`port` (0: any) for remote windows, relayed to the local socket at `local`.
/// Members are read again at each connection, so one added or removed counts at once. The port
/// before may still be let go by the daemon before: tried for a little while.
pub fn serve(data_dir: &Path, local: &Path, port: u16) -> Result<Server, String> {
    let end = std::time::Instant::now() + Duration::from_secs(if port == 0 { 0 } else { 10 });
    let listener = loop {
        match TcpListener::bind(("127.0.0.1", port)) {
            Ok(l) => break l,
            Err(_) if std::time::Instant::now() < end => std::thread::sleep(Duration::from_millis(100)),
            Err(e) => return Err(format!("binding the remote windows' port {port}: {e}")),
        }
    };
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let (data_dir, local) = (data_dir.to_path_buf(), local.to_path_buf());
    let stopped = Arc::new(AtomicBool::new(false));
    let stop = stopped.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            if stop.load(Ordering::SeqCst) {
                break;
            }
            let (data_dir, local) = (data_dir.clone(), local.clone());
            std::thread::spawn(move || {
                let _ = one_window(stream, &data_dir, &local);
            });
        }
    });
    Ok(Server { port, stopped })
}

fn respond(mut stream: &TcpStream, status: &str, text: &str) -> std::io::Result<()> {
    write!(stream, "HTTP/1.1 {status}\r\ncontent-type: text/plain\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{text}", text.len())
}

/// One remote window: the handshake with its token checked, then the relay until either side ends.
fn one_window(stream: TcpStream, data_dir: &Path, local: &Path) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    let mut reader = &stream;
    while !head.ends_with(b"\r\n\r\n") {
        if reader.read(&mut byte)? == 0 || head.len() > 16 * 1024 {
            return Ok(());
        }
        head.push(byte[0]);
    }
    let text = String::from_utf8_lossy(&head);
    let mut lines = text.split("\r\n");
    let request = lines.next().unwrap_or_default();
    let header = |name: &str| text.split("\r\n").skip(1).find_map(|l| l.split_once(':').filter(|(k, _)| k.trim().eq_ignore_ascii_case(name)).map(|(_, v)| v.trim().to_string()));
    let path = request.split_whitespace().nth(1).unwrap_or_default().split('?').next().unwrap_or_default();
    if !request.starts_with("GET ") || path != PATH {
        return respond(&stream, "404 Not Found", "a shared daemon's windows connect at /daemon/ws (CON-225)\n");
    }
    let Some(key) = header("sec-websocket-key") else { return respond(&stream, "400 Bad Request", "a WebSocket is expected\n") };
    let token = header("authorization").map(|v| v.trim_start_matches("Bearer ").trim().to_string()).unwrap_or_default();
    let members = Members::load(data_dir);
    let Some(member) = members.check(&token).cloned() else {
        return respond(&stream, "401 Unauthorized", "not a member's token: `multitool members add <name>` on the daemon's machine makes one\n");
    };
    write!(&stream, "HTTP/1.1 101 Switching Protocols\r\nupgrade: websocket\r\nconnection: Upgrade\r\nsec-websocket-accept: {}\r\n\r\n", ws::accept(&key))?;
    stream.set_read_timeout(None)?;
    let daemon = crate::socket::connect(local)?;
    let to_window = Arc::new(Mutex::new(stream.try_clone()?));
    // The daemon's lines, each a text frame to the window.
    {
        let (daemon, to_window, window) = (daemon.try_clone()?, to_window.clone(), stream.try_clone()?);
        std::thread::spawn(move || {
            for line in BufReader::new(daemon).lines() {
                let Ok(line) = line else { break };
                if ws::send_text(&mut *to_window.lock().expect("window"), &line).is_err() {
                    break;
                }
            }
            let _ = to_window.lock().expect("window").write_all(&ws::frame(0x8, &[]));
            let _ = window.shutdown(std::net::Shutdown::Both);
        });
    }
    // A ping every so often, so no proxy between finds the socket silent.
    let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
    {
        let (to_window, done) = (to_window.clone(), done.clone());
        std::thread::spawn(move || {
            let every = ping_every();
            loop {
                let until = std::time::Instant::now() + every;
                while std::time::Instant::now() < until {
                    if done.load(std::sync::atomic::Ordering::Relaxed) {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(200).min(every));
                }
                if to_window.lock().expect("window").write_all(&ws::frame(0x9, b"mt")).is_err() {
                    return;
                }
            }
        });
    }
    // The window's frames, each a line to the daemon; its hello stamped with the member.
    let mut first = true;
    let mut window = stream.try_clone()?;
    let mut to_daemon = daemon.try_clone()?;
    loop {
        match ws::read_message(&mut window, MAX_MESSAGE) {
            Ok(ws::Message::Text(text)) => {
                let line = if first { stamp(&text, &member.name, member.admin) } else { text };
                first = false;
                if to_daemon.write_all((line.replace('\n', " ") + "\n").as_bytes()).is_err() {
                    break;
                }
            }
            Ok(ws::Message::Ping(payload)) => {
                let _ = to_window.lock().expect("window").write_all(&ws::frame(0xA, &payload));
            }
            Ok(ws::Message::Other) => {}
            Ok(ws::Message::Close) | Err(_) => break,
        }
    }
    done.store(true, std::sync::atomic::Ordering::Relaxed);
    let _ = daemon.shutdown(std::net::Shutdown::Both);
    let _ = stream.shutdown(std::net::Shutdown::Both);
    Ok(())
}

/// The hello with the member who connected: written here, never taken from the window.
fn stamp(first: &str, member: &str, admin: bool) -> String {
    let mut hello: Value = serde_json::from_str(first).unwrap_or(Value::Null);
    if hello.get("hello").is_some_and(Value::is_object) {
        hello["hello"]["member"] = json!(member);
        hello["hello"]["admin"] = json!(admin);
        hello["hello"]["remote"] = json!(true);
        hello.to_string()
    } else {
        // Anything else first (a stop request, say) is not a remote window's to send.
        json!({"hello": {"protocol": 0, "member": member, "remote": true}}).to_string()
    }
}

// ---- the window's side ------------------------------------------------------------------------

/// The WebSocket URL of a shared daemon's address: `https://host[/base]` → `wss://host[/base]/daemon/ws`.
/// Plain http or ws only to this machine: a token never travels unencrypted (CON-225 p.2).
pub fn ws_url(address: &str) -> Result<String, String> {
    let address = address.trim().trim_end_matches('/');
    let (scheme, rest) = address.split_once("://").ok_or_else(|| format!("{URL_ENV}={address}: an address like https://host is expected"))?;
    let host = rest.split(['/', '?']).next().unwrap_or_default();
    let host_only = host.rsplit_once(':').filter(|(h, p)| !h.ends_with(']') || p.chars().all(|c| c.is_ascii_digit())).map_or(host, |(h, _)| h);
    let local = matches!(host_only, "127.0.0.1" | "localhost" | "[::1]");
    let scheme = match scheme {
        "https" | "wss" => "wss",
        "http" | "ws" if local => "ws",
        "http" | "ws" => return Err(format!("{URL_ENV}={address}: plain {scheme} only to this machine; use https, so the token is not sent in the clear")),
        other => return Err(format!("{URL_ENV}={address}: {other}:// is not an address of a daemon")),
    };
    if host.is_empty() {
        return Err(format!("{URL_ENV}={address}: no host"));
    }
    let base = rest.trim_end_matches(PATH);
    Ok(format!("{scheme}://{base}{PATH}"))
}

/// The member's token: the env, else the one `multitool remote login` kept for this address.
pub fn token_for(address: &str) -> Option<String> {
    if let Ok(t) = std::env::var(TOKEN_ENV).map(|t| t.trim().to_string())
        && !t.is_empty()
    {
        return Some(t);
    }
    let file = remotes_path()?;
    let text = std::fs::read_to_string(file).ok()?;
    let table: toml::Table = text.parse().ok()?;
    table.get(address.trim().trim_end_matches('/'))?.get("token")?.as_str().map(str::to_string)
}

/// `~/.harness/remotes.toml`: each shared daemon's address and the member's token for it.
pub fn remotes_path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))?;
    Some(PathBuf::from(home).join(".harness").join("remotes.toml"))
}

/// Keeps a token for an address, readable only by the user.
pub fn remember(address: &str, token: &str) -> Result<PathBuf, String> {
    let file = remotes_path().ok_or("no home folder")?;
    let mut table: toml::Table = std::fs::read_to_string(&file).ok().and_then(|t| t.parse().ok()).unwrap_or_default();
    let mut entry = toml::Table::new();
    entry.insert("token".into(), toml::Value::String(token.trim().to_string()));
    table.insert(address.trim().trim_end_matches('/').to_string(), toml::Value::Table(entry));
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    crate::write_private(&file, &toml::to_string(&table).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    Ok(file)
}

pub fn forget(address: &str) -> Result<bool, String> {
    let Some(file) = remotes_path() else { return Ok(false) };
    let mut table: toml::Table = std::fs::read_to_string(&file).ok().and_then(|t| t.parse().ok()).unwrap_or_default();
    let gone = table.remove(address.trim().trim_end_matches('/')).is_some();
    if gone {
        crate::write_private(&file, &toml::to_string(&table).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    }
    Ok(gone)
}

/// A relay's folder in the temp dir: `<prefix><pid>-<uuid>`, holding its `d.sock`.
const RELAY_PREFIX: &str = "multitool-remote-";

/// Removes the relay folders in `temp` of processes that are gone (journal#2279). Only where a
/// process can be asked whether it lives (unix); a folder of a live process, this one's included,
/// stays.
pub(crate) fn sweep_relays(temp: &Path) {
    #[cfg(unix)]
    for entry in std::fs::read_dir(temp).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(pid) = name.strip_prefix(RELAY_PREFIX).and_then(|rest| rest.split('-').next()).and_then(|p| p.parse::<i32>().ok()) else { continue };
        // SAFETY: signal 0 only asks whether the process exists; nothing is sent.
        let alive = pid > 0 && (unsafe { libc::kill(pid, 0) } == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM));
        if !alive {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
    #[cfg(not(unix))]
    let _ = temp;
}

/// Where a new relay's folder goes: the temp dir, or /tmp where the temp dir is too long for a
/// socket's path. sun_path holds 104 bytes on macOS and the BSDs, 108 on Linux, and macOS's
/// TMPDIR (/var/folders/…/T/) is long (journal#2316).
fn relay_dir() -> PathBuf {
    let id = uuid::Uuid::new_v4().simple().to_string();
    let name = format!("{RELAY_PREFIX}{}-{}", std::process::id(), &id[..12]);
    let temp = std::env::temp_dir();
    #[cfg(unix)]
    if temp.join(&name).join("d.sock").as_os_str().len() >= 100 {
        return PathBuf::from("/tmp").join(name);
    }
    temp.join(name)
}

/// A relay's folder, removed when the daemon that made it stops (journal#2279).
pub fn remove_relay(socket: &Path) {
    if let Some(dir) = socket.parent().filter(|d| d.file_name().is_some_and(|n| n.to_string_lossy().starts_with(RELAY_PREFIX))) {
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// The window's relay: a private local socket for this process, each connection to it carried to
/// the shared daemon at `address`. Answers the socket's path.
pub fn relay(address: &str) -> Result<PathBuf, String> {
    let token = token_for(address).ok_or_else(|| format!("no token for {address}: set {TOKEN_ENV}, or run `multitool remote login {address}`"))?;
    relay_with(address, &token)
}

/// The same, with the member's token given: a local daemon's link to a shared daemon, the token
/// passed by the window that bound the project (CON-225 as amended, journal#2254).
pub fn relay_with(address: &str, token: &str) -> Result<PathBuf, String> {
    let url = ws_url(address)?;
    let token = token.to_string();
    let dir = relay_dir();
    // Those a process left when it ended without removing them (journal#2279).
    if let Some(base) = dir.parent() {
        sweep_relays(base);
    }
    std::fs::create_dir_all(&dir).map_err(|e| format!("making {}: {e}", dir.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).map_err(|e| e.to_string())?;
    }
    let path = dir.join("d.sock");
    let listener = Socket::new(Domain::UNIX, Type::STREAM, None).map_err(|e| e.to_string())?;
    listener.bind(&SockAddr::unix(&path).map_err(|e| e.to_string())?).map_err(|e| format!("binding {}: {e}", path.display()))?;
    listener.listen(16).map_err(|e| e.to_string())?;
    std::thread::spawn(move || {
        while let Ok((local, _)) = listener.accept() {
            let (url, token) = (url.clone(), token.clone());
            std::thread::spawn(move || carry(local, &url, &token));
        }
    });
    Ok(path)
}

/// One local connection, carried to the shared daemon until either side ends.
fn carry(local: Socket, url: &str, token: &str) {
    use tungstenite::client::IntoClientRequest;
    let refuse = |local: &Socket, why: String| {
        let mut w: &Socket = local;
        let _ = w.write_all((json!({"refused": {"error": why}}).to_string() + "\n").as_bytes());
        let _ = local.shutdown(std::net::Shutdown::Both);
    };
    let mut request = match url.into_client_request() {
        Ok(r) => r,
        Err(e) => return refuse(&local, format!("{url}: {e}")),
    };
    if let Ok(value) = format!("Bearer {token}").parse() {
        request.headers_mut().insert("authorization", value);
    }
    let mut socket = match tungstenite::connect(request) {
        Ok((socket, _)) => socket,
        Err(tungstenite::Error::Http(response)) => {
            let body = response.body().as_ref().map(|b| String::from_utf8_lossy(b).trim().to_string()).unwrap_or_default();
            let status = response.status().as_u16();
            // The body may not be read yet: the reason a refusal has is said here.
            let why = match status {
                401 => "a token the shared daemon does not know: check MULTITOOL_DAEMON_TOKEN or `multitool remote login`".to_string(),
                404 => "no shared daemon at this address's /daemon/ws".to_string(),
                _ if body.is_empty() => "refused".to_string(),
                _ => body,
            };
            return refuse(&local, format!("the shared daemon answered {status}: {why}"));
        }
        Err(e) => return refuse(&local, format!("the shared daemon at {url} is not reachable: {e}")),
    };
    match socket.get_ref() {
        tungstenite::stream::MaybeTlsStream::Plain(s) => {
            let _ = s.set_read_timeout(Some(Duration::from_millis(50)));
        }
        tungstenite::stream::MaybeTlsStream::Rustls(s) => {
            let _ = s.sock.set_read_timeout(Some(Duration::from_millis(50)));
        }
        _ => {}
    }
    // The window's lines, read on a thread of their own.
    let lines: Receiver<Option<String>> = {
        let (tx, rx) = mpsc::channel();
        let reader = match local.try_clone() {
            Ok(r) => r,
            Err(_) => return,
        };
        std::thread::spawn(move || {
            for line in BufReader::new(reader).lines() {
                match line {
                    Ok(line) => {
                        if tx.send(Some(line)).is_err() {
                            return;
                        }
                    }
                    Err(_) => break,
                }
            }
            let _ = tx.send(None);
        });
        rx
    };
    let mut writer: &Socket = &local;
    loop {
        match socket.read() {
            Ok(tungstenite::Message::Text(text)) => {
                if writer.write_all((text.as_str().to_string() + "\n").as_bytes()).is_err() {
                    break;
                }
            }
            Ok(tungstenite::Message::Close(_)) => break,
            Ok(_) => {}
            Err(tungstenite::Error::Io(e)) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
            Err(_) => break,
        }
        // A pong to the daemon's ping (CON-225, journal#2216 p.5) goes out now, not with the
        // window's next line.
        match socket.flush() {
            Ok(()) => {}
            Err(tungstenite::Error::Io(e)) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
            Err(_) => break,
        }
        let mut ended = false;
        loop {
            match lines.try_recv() {
                Ok(Some(line)) => {
                    if socket.send(tungstenite::Message::text(line)).is_err() {
                        ended = true;
                        break;
                    }
                }
                Ok(None) | Err(mpsc::TryRecvError::Disconnected) => {
                    ended = true;
                    break;
                }
                Err(mpsc::TryRecvError::Empty) => break,
            }
        }
        if ended {
            let _ = socket.close(None);
            break;
        }
    }
    let _ = local.shutdown(std::net::Shutdown::Both);
}

#[cfg(test)]
mod tests {
    /// journal#2316: a relay's socket path fits sun_path even where the temp dir is long.
    #[cfg(unix)]
    #[test]
    fn a_relays_socket_fits_however_long_the_temp_dir() {
        let long = std::env::temp_dir().join("x".repeat(80));
        std::fs::create_dir_all(&long).unwrap();
        // SAFETY: this unit test only reads TMPDIR through relay_dir, at once.
        unsafe { std::env::set_var("TMPDIR", &long) };
        let dir = relay_dir();
        unsafe { std::env::remove_var("TMPDIR") };
        let _ = std::fs::remove_dir_all(&long);
        assert!(dir.join("d.sock").as_os_str().len() < 100, "{}", dir.display());
        assert!(dir.file_name().unwrap().to_string_lossy().starts_with(RELAY_PREFIX));
    }

    /// journal#2279: a relay folder of a process that is gone is swept; one of a live process stays.
    #[cfg(unix)]
    #[test]
    fn relay_folders_of_ended_processes_are_swept() {
        let temp = tempfile::tempdir().unwrap();
        let mut child = std::process::Command::new("true").spawn().unwrap();
        let dead = child.id();
        child.wait().unwrap();
        let gone = temp.path().join(format!("{RELAY_PREFIX}{dead}-abc"));
        let mine = temp.path().join(format!("{RELAY_PREFIX}{}-def", std::process::id()));
        let other = temp.path().join("multitool-something-else");
        for d in [&gone, &mine, &other] {
            std::fs::create_dir_all(d).unwrap();
        }
        sweep_relays(temp.path());
        assert!(!gone.exists(), "the ended process's folder is swept");
        assert!(mine.exists() && other.exists(), "a live process's and another's stay");
        remove_relay(&mine.join("d.sock"));
        assert!(!mine.exists(), "a daemon removes its own");
    }

    use super::*;

    #[test]
    fn an_address_becomes_its_websocket_and_plain_http_only_locally() {
        assert_eq!(ws_url("https://dev.example.com").unwrap(), "wss://dev.example.com/daemon/ws");
        assert_eq!(ws_url("https://dev.example.com/team/").unwrap(), "wss://dev.example.com/team/daemon/ws");
        assert_eq!(ws_url("wss://dev.example.com/daemon/ws").unwrap(), "wss://dev.example.com/daemon/ws");
        assert_eq!(ws_url("http://127.0.0.1:7070").unwrap(), "ws://127.0.0.1:7070/daemon/ws");
        assert_eq!(ws_url("http://localhost:7070").unwrap(), "ws://localhost:7070/daemon/ws");
        assert!(ws_url("http://dev.example.com").unwrap_err().contains("use https"));
        assert!(ws_url("dev.example.com").is_err());
        assert!(ws_url("ftp://x").is_err());
    }

    #[test]
    fn the_hello_carries_the_member_who_connected_not_what_the_window_said() {
        let s: Value = serde_json::from_str(&stamp(r#"{"hello":{"protocol":1,"role":"window","member":"mallory"}}"#, "alice", false)).unwrap();
        assert_eq!((s["hello"]["member"].as_str(), s["hello"]["remote"].as_bool(), s["hello"]["protocol"].as_u64()), (Some("alice"), Some(true), Some(1)));
        let s: Value = serde_json::from_str(&stamp(r#"{"stop_if_idle":true}"#, "bob", true)).unwrap();
        assert!(s.get("stop_if_idle").is_none() && s["hello"]["protocol"] == 0, "no stop from a remote window");
    }
}
