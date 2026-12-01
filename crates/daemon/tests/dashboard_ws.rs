//! journal#1039, CON-213: the games' feed is a WebSocket of the project dashboard the daemon pushes
//! on, at once on a change, with no polling; a wrong token gets no socket. The old dashboard's
//! routes are gone.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

use harness_daemon::games::{self, GameSettings, Player};
use harness_daemon::*;
use serde_json::{Value, json};

/// A project the daemon knows (a journal call made in its folder), and its dashboard's path.
fn project(data: &std::path::Path) -> (tempfile::TempDir, String) {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().to_string_lossy().into_owned();
    let client = client::Client::find(data).unwrap();
    client.request("POST", "/memory", "", &json!({"root": root, "owner": "t", "call": {"op": "journal_add", "entry": {"body": "x", "category": "finding", "tags": ["t"], "flags": [], "salience": null, "feature": null}}}).to_string()).unwrap();
    let path = format!("/dashboard/project/{}", project_dash::id_of_folder(data, &root));
    (folder, path)
}

fn handshake(port: u16, path: &str, token: &str) -> (TcpStream, String) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    write!(s, "GET {path}?token={token} HTTP/1.1\r\nHost: 127.0.0.1\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n").unwrap();
    let mut head = Vec::new();
    let mut b = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if s.read(&mut b).unwrap() == 0 {
            break;
        }
        head.push(b[0]);
    }
    (s, String::from_utf8_lossy(&head).into_owned())
}

/// The next text message, skipping pings.
fn next_text(s: &mut TcpStream) -> Value {
    loop {
        let mut h = [0u8; 2];
        s.read_exact(&mut h).unwrap();
        let mut len = u64::from(h[1] & 0x7f);
        if len == 126 {
            let mut b = [0u8; 2];
            s.read_exact(&mut b).unwrap();
            len = u64::from(u16::from_be_bytes(b));
        } else if len == 127 {
            let mut b = [0u8; 8];
            s.read_exact(&mut b).unwrap();
            len = u64::from_be_bytes(b);
        }
        assert_eq!(h[1] & 0x80, 0, "a server's frames are not masked");
        let mut payload = vec![0u8; len as usize];
        s.read_exact(&mut payload).unwrap();
        if h[0] & 0x0f == 0x1 {
            return serde_json::from_slice(&payload).unwrap();
        }
    }
}

#[test]
fn the_dashboard_feed_pushes_tables_as_they_change() {
    let data = tempfile::tempdir().unwrap();
    games::write_settings(data.path(), &GameSettings { enabled: true, ..Default::default() }).unwrap();
    let daemon = Daemon::start(data.path(), 0).unwrap();
    let (_folder, page) = project(data.path());
    let socket = format!("{page}/games/ws");
    let (_, refused) = handshake(daemon.port(), &socket, "wrong");
    assert!(refused.starts_with("HTTP/1.1 401"), "{refused}");
    // The old dashboard's socket is gone, whatever the token.
    let (_, gone) = handshake(daemon.port(), "/dashboard/ws", daemon.admin_token());
    assert!(!gone.starts_with("HTTP/1.1 101"), "{gone}");

    // The lasting dashboard token opens it (CON-212, CON-213).
    let (mut s, head) = handshake(daemon.port(), &socket, &dashboard_token(data.path()).unwrap());
    assert!(head.starts_with("HTTP/1.1 101"), "{head}");
    assert!(head.to_lowercase().contains("sec-websocket-accept: s3pplmbitxaq9kygzzhzrbk+xoo="), "{head}");
    assert!(head.to_lowercase().contains("upgrade: websocket"), "{head}");
    assert_eq!(next_text(&mut s)["type"], "hello");
    assert_eq!(next_text(&mut s)["type"], "agents");

    // A table made now reaches the page at once, not at the next poll.
    let deliver = |_: &str, _: &str| true;
    let players = vec![Player { session: "s-a".into(), nick: "a".into() }, Player { session: "s-b".into(), nick: "b".into() }];
    let made = Instant::now();
    let id = daemon.games().create("texas_holdem", players, &deliver).unwrap();
    let msg = next_text(&mut s);
    assert!(made.elapsed() < Duration::from_millis(1500), "pushed in {:?}", made.elapsed());
    assert_eq!((msg["type"].as_str(), msg["table"]["id"].as_str(), msg["table"]["state"].as_str()), (Some("table"), Some(id.as_str()), Some("inviting")), "{msg}");

    // Both join: the table plays, and its feed carries the hand's public events.
    daemon.games().op("s-a", "game_join", &json!({"table": id}), &deliver).unwrap();
    let mut msg = next_text(&mut s);
    daemon.games().op("s-b", "game_join", &json!({"table": id}), &deliver).unwrap();
    let end = Instant::now() + Duration::from_secs(5);
    while msg["table"]["state"] != "playing" && Instant::now() < end {
        msg = next_text(&mut s);
    }
    assert_eq!(msg["table"]["state"], "playing", "{msg}");
    assert_eq!(msg["feed"]["events"][0]["kind"], "hand", "{msg}");
    assert!(!msg.to_string().contains("\"cards\""), "no one's cards: {msg}");
}

/// For watching the dashboard (CON-152): with MT_DASHBOARD_LIVE=<seconds> and MT_DASHBOARD_URL=<file>,
/// a daemon of its own plays a table of four, one move every 1.2 s, and writes the dashboard's
/// address to the file. Skipped otherwise.
#[test]
fn dashboard_live_demo() {
    let (Some(secs), Some(out)) = (std::env::var("MT_DASHBOARD_LIVE").ok().and_then(|s| s.parse::<u64>().ok()), std::env::var_os("MT_DASHBOARD_URL")) else { return };
    let data = tempfile::tempdir().unwrap();
    games::write_settings(data.path(), &GameSettings { enabled: true, ..Default::default() }).unwrap();
    let daemon = Daemon::start(data.path(), 0).unwrap();
    let (_folder, page) = project(data.path());
    std::fs::write(&out, format!("http://127.0.0.1:{}{page}?token={}#games", daemon.port(), dashboard_token(data.path()).unwrap())).unwrap();
    let deliver = |_: &str, _: &str| true;
    let names = ["north", "east", "south", "west"];
    let players: Vec<Player> = names.iter().map(|n| Player { session: format!("s-{n}"), nick: n.to_string() }).collect();
    let id = daemon.games().create("texas_holdem", players.clone(), &deliver).unwrap();
    std::thread::sleep(Duration::from_secs(3));
    for p in &players {
        daemon.games().op(&p.session, "game_join", &json!({"table": id}), &deliver).unwrap();
        std::thread::sleep(Duration::from_millis(400));
    }
    let end = Instant::now() + Duration::from_secs(secs);
    let mut n = 0u64;
    while Instant::now() < end {
        std::thread::sleep(Duration::from_millis(1200));
        let t = daemon.games().table(&id).unwrap();
        let Some(to) = t["view"]["to_act"].as_str() else { continue };
        n += 1;
        let state = daemon.games().op(&format!("s-{to}"), "game_state", &json!({"table": id}), &deliver).unwrap();
        let legal: Vec<&str> = state["you"]["legal"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
        let min = state["you"]["min_raise_to"].as_u64().unwrap_or(40);
        let what = if n % 7 == 3 && legal.contains(&"raise") { json!({"do": "raise", "amount": min}) }
            else if n % 9 == 5 && legal.contains(&"bet") { json!({"do": "bet", "amount": min.max(40)}) }
            else if n % 11 == 7 { json!({"do": "fold"}) }
            else if legal.contains(&"check") { json!({"do": "check"}) } else { json!({"do": "call"}) };
        let mut args = what;
        args["table"] = json!(id);
        let _ = daemon.games().op(&format!("s-{to}"), "game_act", &args, &deliver);
    }
}

fn http(port: u16, method: &str, path: &str) -> (u16, String) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    write!(s, "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}").unwrap();
    // Bytes, not a string: a chunked body may split a character between two chunks.
    let mut bytes = Vec::new();
    let _ = s.read_to_end(&mut bytes);
    let raw = String::from_utf8_lossy(&bytes).into_owned();
    (raw.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0), raw)
}

/// CON-213: the old dashboard is a list of the projects; its API is gone, and its two writes say
/// where they went.
#[test]
fn the_old_dashboard_lists_the_projects_and_its_api_is_gone() {
    let data = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path(), 0).unwrap();
    let (folder, page) = project(data.path());
    let admin = daemon.admin_token().to_string();
    let (status, body) = http(daemon.port(), "GET", &format!("/dashboard?token={admin}"));
    assert_eq!(status, 200);
    let token = dashboard_token(data.path()).unwrap();
    assert!(body.contains(&format!("{page}?token={token}")), "a link to the project's dashboard: {body}");
    assert!(body.contains(&*folder.path().to_string_lossy()));
    assert_eq!(http(daemon.port(), "GET", &format!("/dashboard?token={token}")).0, 401, "the dashboard token is not the admin's");
    for route in ["tables", "settings"] {
        let (status, body) = http(daemon.port(), "POST", &format!("/dashboard/api/{route}?token={admin}"));
        assert_eq!(status, 410, "{body}");
        assert!(body.contains("game_invite") && body.contains("Settings > Games"), "{body}");
    }
    for route in ["/dashboard/api/tables", "/dashboard/api/agents", "/dashboard/api/settings"] {
        assert_eq!(http(daemon.port(), "GET", &format!("{route}?token={admin}")).0, 404, "{route}");
    }
    // The project's own page answers with the link's token.
    assert_eq!(http(daemon.port(), "GET", &format!("{page}?token={token}")).0, 200);
}
