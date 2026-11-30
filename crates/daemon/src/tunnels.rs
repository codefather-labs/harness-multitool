//! A project dashboard's tunnels (CON-215, journal#1863, protocol journal#1872): the way a
//! Telegram Mini App on the user's phone reaches the daemon's public listener (journal#1862).
//! Two kinds: the site's relay (the daemon connects out to harness-multitool.dev, which serves the
//! page and relays the sockets), or the user's own ngrok (which the daemon runs, pointed at its
//! public listener). Kept in <data>/daemon/tunnels.json, readable only by the user, and started
//! again at every daemon start.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Where the site's relay is; MULTITOOL_RELAY_URL names another (tests, a staging site).
pub const RELAY_URL: &str = "wss://harness-multitool.dev/relay";

fn relay_url() -> String {
    std::env::var("MULTITOOL_RELAY_URL").ok().filter(|u| !u.is_empty()).unwrap_or_else(|| RELAY_URL.to_string())
}

/// How often a site tunnel's lease is renewed (the site ends one not renewed in 15 min).
const RENEW: Duration = Duration::from_secs(300);
/// A frame for the browser, at most (the site refuses more).
const MOST_FRAME: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Tunnel {
    /// "site" or "ngrok".
    pub kind: String,
    /// The project dashboard's id (project_dash::project_id).
    pub project: String,
    /// Where the Mini App opens it; for a site tunnel known once the site has answered.
    #[serde(default)]
    pub url: String,
    /// The site tunnel's id and the secret that holds it; empty for ngrok.
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub secret: String,
    /// The ngrok domain.
    #[serde(default)]
    pub domain: String,
    #[serde(default)]
    pub since_ms: u64,
    /// What went wrong last, if anything: shown by dashboard_tunnel_status.
    #[serde(default)]
    pub problem: Option<String>,
}

pub fn path(data_dir: &Path) -> PathBuf {
    data_dir.join("daemon").join("tunnels.json")
}

pub fn load(data_dir: &Path) -> BTreeMap<String, Tunnel> {
    std::fs::read_to_string(path(data_dir)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

pub fn save(data_dir: &Path, tunnels: &BTreeMap<String, Tunnel>) -> std::io::Result<()> {
    let target = path(data_dir);
    if let Some(dir) = target.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let fresh = target.with_extension("new");
    let _ = std::fs::remove_file(&fresh);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(&fresh)?.write_all(serde_json::to_string_pretty(tunnels).unwrap_or_default().as_bytes())?;
    std::fs::rename(fresh, target)
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

fn random_hex(bytes: usize) -> String {
    (0..bytes.div_ceil(16)).map(|_| uuid::Uuid::new_v4().simple().to_string()).collect::<String>()[..bytes * 2].to_string()
}

/// A new site tunnel for a project: its id and its secret, made here.
pub fn new_site(project: &str) -> Tunnel {
    Tunnel { kind: "site".into(), project: project.into(), id: uuid::Uuid::new_v4().simple().to_string(), secret: random_hex(32), since_ms: now_ms(), ..Default::default() }
}

/// An ngrok tunnel for a project at `domain` (with or without its scheme).
pub fn new_ngrok(project: &str, domain: &str) -> Result<Tunnel, String> {
    let domain = domain.trim().trim_start_matches("https://").trim_start_matches("http://").trim_end_matches('/').to_string();
    if domain.is_empty() || domain.contains('/') || domain.contains(' ') || !domain.contains('.') {
        return Err("give the ngrok domain, such as your-name.ngrok-free.dev (ngrok's dashboard, Domains)".into());
    }
    Ok(Tunnel { kind: "ngrok".into(), project: project.into(), url: format!("https://{domain}/dashboard/project/{project}/"), domain, since_ms: now_ms(), ..Default::default() })
}


/// What runs a tunnel while it is open: stopped when it is closed or the daemon stops.
pub struct Running {
    stop: Arc<AtomicBool>,
}

impl Running {
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Reports from a running tunnel to the daemon: its URL once known, or what went wrong.
pub type Report = Arc<dyn Fn(&str, Result<String, String>) + Send + Sync>;

/// Starts what keeps `tunnel` open: the relay client for a site tunnel, ngrok for an ngrok one.
/// `public_port` is the daemon's public listener.
pub fn start(tunnel: &Tunnel, public_port: u16, report: Report) -> Running {
    let stop = Arc::new(AtomicBool::new(false));
    let (t, s) = (tunnel.clone(), stop.clone());
    match tunnel.kind.as_str() {
        "ngrok" => std::thread::spawn(move || run_ngrok(&t, public_port, &s, &report)),
        _ => std::thread::spawn(move || run_site(&t, public_port, &s, &report)),
    };
    Running { stop }
}

// ---- ngrok ------------------------------------------------------------------------------------

/// The ngrok program: MULTITOOL_NGROK names another (tests).
fn ngrok_program() -> String {
    std::env::var("MULTITOOL_NGROK").ok().filter(|p| !p.is_empty()).unwrap_or_else(|| "ngrok".to_string())
}

/// ngrok, run and kept running in a scope of its own (CON-166), until the tunnel closes.
fn run_ngrok(tunnel: &Tunnel, public_port: u16, stop: &AtomicBool, report: &Report) {
    let program = ngrok_program();
    let mut backoff = Duration::from_secs(2);
    while !stop.load(Ordering::SeqCst) {
        let mut command = harness_platform_native::scope::agent_command(&program, "ngrok");
        command.args(["http", "--url", &format!("https://{}", tunnel.domain), &public_port.to_string(), "--log", "stdout"]);
        command.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::piped());
        let started = Instant::now();
        match command.spawn() {
            Err(e) => {
                report(&tunnel.project, Err(format!("ngrok could not be started ({e}): install it, and set its authtoken with `ngrok config add-authtoken <token>`")));
            }
            Ok(mut child) => {
                report(&tunnel.project, Ok(tunnel.url.clone()));
                loop {
                    if stop.load(Ordering::SeqCst) {
                        let _ = child.kill();
                        let _ = child.wait();
                        return;
                    }
                    if let Ok(Some(status)) = child.try_wait() {
                        let mut err = String::new();
                        if let Some(mut e) = child.stderr.take() {
                            let _ = e.read_to_string(&mut err);
                        }
                        let tail: String = err.lines().rev().take(3).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join(" ");
                        report(&tunnel.project, Err(format!("ngrok stopped ({status}): {tail}")));
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(250));
                }
            }
        }
        if started.elapsed() > Duration::from_secs(60) {
            backoff = Duration::from_secs(2);
        }
        let until = Instant::now() + backoff;
        while Instant::now() < until && !stop.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(200));
        }
        backoff = (backoff * 2).min(Duration::from_secs(60));
    }
}

// ---- the site's relay -------------------------------------------------------------------------

type Ws<S> = tungstenite::WebSocket<S>;

/// A read that times out is no message: the loops below poll both ways on one thread.
fn timed_out(e: &tungstenite::Error) -> bool {
    matches!(e, tungstenite::Error::Io(io) if matches!(io.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut))
}

/// The relay connection: registered, then serving opens until it drops; again with backoff.
fn run_site(tunnel: &Tunnel, public_port: u16, stop: &AtomicBool, report: &Report) {
    let mut backoff = Duration::from_secs(1);
    while !stop.load(Ordering::SeqCst) {
        let started = Instant::now();
        if let Err(why) = relay_once(tunnel, public_port, stop, report) {
            report(&tunnel.project, Err(why));
        }
        if started.elapsed() > Duration::from_secs(60) {
            backoff = Duration::from_secs(1);
        }
        let until = Instant::now() + backoff;
        while Instant::now() < until && !stop.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(200));
        }
        backoff = (backoff * 2).min(Duration::from_secs(60));
    }
}

fn set_timeout(ws: &Ws<tungstenite::stream::MaybeTlsStream<TcpStream>>, timeout: Duration) {
    let _ = match ws.get_ref() {
        tungstenite::stream::MaybeTlsStream::Plain(s) => s.set_read_timeout(Some(timeout)),
        tungstenite::stream::MaybeTlsStream::Rustls(s) => s.sock.set_read_timeout(Some(timeout)),
        _ => Ok(()),
    };
}

fn relay_once(tunnel: &Tunnel, public_port: u16, stop: &AtomicBool, report: &Report) -> Result<(), String> {
    let (mut relay, _) = tungstenite::connect(relay_url()).map_err(|e| format!("the site's relay is not reachable: {e}"))?;
    // The page by its hash: the site serves its own copy of exactly that page (journal#1859).
    let register = json!({"t": "register", "tunnel": tunnel.id, "secret": tunnel.secret, "page": crate::page_hash(), "version": env!("CARGO_PKG_VERSION")});
    relay.send(tungstenite::Message::text(register.to_string())).map_err(|e| e.to_string())?;
    set_timeout(&relay, Duration::from_millis(50));
    // Frames from the local sockets, for the site.
    let (to_relay, outgoing): (Sender<Value>, Receiver<Value>) = mpsc::channel();
    let streams: Arc<Mutex<BTreeMap<u64, Sender<Option<String>>>>> = Arc::new(Mutex::new(BTreeMap::new()));
    let mut renewed = Instant::now();
    loop {
        if stop.load(Ordering::SeqCst) {
            let _ = relay.close(None);
            return Ok(());
        }
        match relay.read() {
            Ok(tungstenite::Message::Text(text)) => {
                let m: Value = serde_json::from_str(text.as_str()).unwrap_or_default();
                match m["t"].as_str() {
                    Some("ok") => report(&tunnel.project, Ok(m["url"].as_str().unwrap_or_default().to_string())),
                    Some("error") => return Err(format!("the site refused the tunnel: {}", m["why"].as_str().unwrap_or("no reason given"))),
                    Some("open") => {
                        let stream = m["stream"].as_u64().unwrap_or(0);
                        let (tx, rx) = mpsc::channel();
                        streams.lock().expect("streams").insert(stream, tx);
                        let path = format!("/dashboard/project/{}/{}?{}", tunnel.project, m["tail"].as_str().unwrap_or_default(), m["query"].as_str().unwrap_or_default());
                        let (out, streams) = (to_relay.clone(), streams.clone());
                        std::thread::spawn(move || {
                            local_stream(public_port, &path, stream, rx, &out);
                            streams.lock().expect("streams").remove(&stream);
                        });
                    }
                    Some("data") => {
                        if let Some(tx) = streams.lock().expect("streams").get(&m["stream"].as_u64().unwrap_or(0)) {
                            let _ = tx.send(m["text"].as_str().map(str::to_string));
                        }
                    }
                    Some("close") => {
                        if let Some(tx) = streams.lock().expect("streams").remove(&m["stream"].as_u64().unwrap_or(0)) {
                            let _ = tx.send(None);
                        }
                    }
                    _ => {}
                }
            }
            Ok(tungstenite::Message::Close(_)) => return Err("the site closed the relay".into()),
            Ok(_) => {}
            Err(e) if timed_out(&e) => {}
            Err(e) => return Err(format!("the relay dropped: {e}")),
        }
        while let Ok(frame) = outgoing.try_recv() {
            relay.send(tungstenite::Message::text(frame.to_string())).map_err(|e| format!("the relay dropped: {e}"))?;
        }
        if renewed.elapsed() > RENEW {
            relay.send(tungstenite::Message::text(json!({"t": "renew"}).to_string())).map_err(|e| e.to_string())?;
            renewed = Instant::now();
        }
    }
}

/// One browser socket, relayed: a socket to the daemon's own public listener at `path` (so the
/// launch-data check is the listener's), its frames to the site and the site's to it.
fn local_stream(public_port: u16, path: &str, stream: u64, inbox: Receiver<Option<String>>, out: &Sender<Value>) {
    let url = format!("ws://127.0.0.1:{public_port}{path}");
    let mut ws = match tungstenite::connect(url) {
        Ok((ws, _)) => ws,
        Err(tungstenite::Error::Http(response)) => {
            let _ = out.send(json!({"t": "close", "stream": stream, "status": response.status().as_u16()}));
            return;
        }
        Err(_) => {
            let _ = out.send(json!({"t": "close", "stream": stream, "status": 502}));
            return;
        }
    };
    set_timeout(&ws, Duration::from_millis(50));
    loop {
        match ws.read() {
            Ok(tungstenite::Message::Text(text)) => {
                if text.len() <= MOST_FRAME {
                    let _ = out.send(json!({"t": "data", "stream": stream, "text": text.as_str()}));
                }
            }
            Ok(tungstenite::Message::Close(_)) => break,
            Ok(_) => {}
            Err(e) if timed_out(&e) => {}
            Err(_) => break,
        }
        loop {
            match inbox.try_recv() {
                Ok(Some(text)) => {
                    if ws.send(tungstenite::Message::text(text)).is_err() {
                        let _ = out.send(json!({"t": "close", "stream": stream}));
                        return;
                    }
                }
                Ok(None) | Err(mpsc::TryRecvError::Disconnected) => {
                    let _ = ws.close(None);
                    return;
                }
                Err(mpsc::TryRecvError::Empty) => break,
            }
        }
    }
    let _ = out.send(json!({"t": "close", "stream": stream}));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tunnels_are_kept_readable_only_by_the_user() {
        let dir = tempfile::tempdir().unwrap();
        let mut all = BTreeMap::new();
        all.insert("p1".to_string(), new_site("p1"));
        all.insert("p2".to_string(), new_ngrok("p2", "https://me.ngrok-free.dev/").unwrap());
        save(dir.path(), &all).unwrap();
        assert_eq!(load(dir.path()), all);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(path(dir.path())).unwrap().permissions().mode() & 0o777, 0o600);
        }
        assert_eq!(all["p2"].url, "https://me.ngrok-free.dev/dashboard/project/p2/");
        assert_eq!(all["p1"].secret.len(), 64);
        assert!(new_ngrok("p", "not a domain").is_err() && new_ngrok("p", "").is_err());
    }
}
