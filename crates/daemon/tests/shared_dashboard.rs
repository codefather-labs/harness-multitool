//! CON-225 as amended (journal#2254 p.5-6, todo journal#2259): through a developer's own local
//! daemon, a bound project's Settings > Team is the shared daemon's team (an admin changes it,
//! anyone else is refused), and its dashboard shows the shared journal with each entry's member,
//! a colleague's new entry coming without a reload.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::time::{Duration, Instant};

use harness_daemon::client::Client;
use harness_daemon::members::Members;
use harness_daemon::*;
use serde_json::{Value, json};

const REMOTE: &str = "git@example.com:team/app.git";

fn clone_of(dir: &Path) -> String {
    let git = |args: &[&str]| assert!(std::process::Command::new("git").arg("-C").arg(dir).args(args).status().unwrap().success(), "{args:?}");
    std::fs::create_dir_all(dir).unwrap();
    git(&["init", "-q", "-b", "main"]);
    git(&["remote", "add", "origin", REMOTE]);
    dir.to_string_lossy().into_owned()
}

fn local(data: &Path) -> (std::sync::Arc<Daemon>, Client) {
    let daemon = Daemon::start(data, 0).unwrap();
    let client = Client::find(data).expect("the local daemon");
    let end = Instant::now() + Duration::from_secs(5);
    while !client.current() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(50));
    }
    (daemon, client)
}

fn handshake(port: u16, path: &str) -> TcpStream {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(15))).unwrap();
    write!(s, "GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n").unwrap();
    let mut head = Vec::new();
    let mut b = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if s.read(&mut b).unwrap() == 0 {
            break;
        }
        head.push(b[0]);
    }
    assert!(String::from_utf8_lossy(&head).starts_with("HTTP/1.1 101"), "{}", String::from_utf8_lossy(&head));
    s
}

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
        let mut payload = vec![0u8; len as usize];
        s.read_exact(&mut payload).unwrap();
        if h[0] & 0x0f == 0x1 {
            return serde_json::from_slice(&payload).unwrap();
        }
    }
}

fn add(client: &Client, root: &str, body: &str) -> u64 {
    let entry = json!({"op": "journal_add", "entry": {"body": body, "category": "finding", "tags": ["t"], "flags": [], "salience": null, "feature": null}});
    let (status, added) = client.request("POST", "/memory", "", &json!({"root": root, "owner": "t", "call": entry}).to_string()).unwrap();
    assert_eq!(status, 200, "{added}");
    added["result"]["id"].as_u64().unwrap()
}

#[test]
fn a_bound_projects_team_and_dashboard_are_the_shared_daemons() {
    let place = tempfile::tempdir().unwrap();
    let shared = place.path().join("shared");
    let mut members = Members::load(&shared);
    let ann = members.add("ann", true, 1).unwrap();
    let bob = members.add("bob", false, 2).unwrap();
    members.save(&shared).unwrap();
    harness_daemon::team::add_project(&shared, REMOTE).unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    // SAFETY: before any daemon starts; this test binary has this one test.
    unsafe { std::env::set_var("MULTITOOL_REMOTE_PORT", port.to_string()) };
    let _server = Daemon::start(&shared, 0).unwrap();
    let url = format!("http://127.0.0.1:{port}");
    let (a_data, b_data) = (place.path().join("ann-data"), place.path().join("bob-data"));
    let (a_daemon, a) = local(&a_data);
    let (_b_daemon, b) = local(&b_data);
    let a_root = clone_of(&place.path().join("ann/app"));
    let b_root = clone_of(&place.path().join("bob/app"));
    for (client, root, token) in [(&a, &a_root, &ann), (&b, &b_root, &bob)] {
        let (status, reg) = client.request("POST", "/register", "", &json!({"root": root, "shared": {"url": url, "token": token}}).to_string()).unwrap();
        assert_eq!(status, 200, "{reg}");
    }
    let enc = |root: &str| root.replace('/', "%2F");

    // Settings > Team on ann's own daemon is the shared daemon's team; an admin changes it.
    let (status, team) = a.request("GET", "/team", &format!("root={}", enc(&a_root)), "").unwrap();
    assert_eq!(status, 200, "{team}");
    assert!(team.to_string().contains("\"ann\"") && team.to_string().contains("\"bob\"") && !team.to_string().contains("token_sha256"), "{team}");
    let (status, added) = a.request("POST", "/team/member", "", &json!({"name": "carol", "admin": false, "root": a_root}).to_string()).unwrap();
    assert_eq!(status, 200, "{added}");
    assert!(Members::load(&shared).members.iter().any(|m| m.name == "carol"), "carol is the shared daemon's member");
    assert!(!Members::load(&a_data).members.iter().any(|m| m.name == "carol"), "not ann's own daemon's");
    // A project added from there is the one named, served by the shared daemon.
    let (status, served) = a.request("POST", "/team/project", "", &json!({"remote": "git@example.com:team/other.git", "root": a_root}).to_string()).unwrap();
    assert_eq!(status, 200, "{served}");
    assert!(harness_daemon::team::checkout_for(&shared, "https://example.com/team/other").is_some(), "the new project is served");
    // bob, no admin, is refused it, through his own daemon.
    assert_eq!(b.request("GET", "/team", &format!("root={}", enc(&b_root)), "").unwrap().0, 403);
    // An unbound project's team is this daemon's own, as ever (no members here).
    assert_eq!(a.request("GET", "/team", "", "").unwrap().0, 200);

    // ann's dashboard of the bound project shows the shared journal, bob's entry with his name.
    add(&b, &b_root, "bob's finding");
    add(&a, &a_root, "ann's finding");
    let key = harness_memory_journal::project::place(&a_data, Path::new(&a_root), git_origin(&a_root).as_deref()).key;
    let path = format!("/dashboard/project/{}/ws?token={}", project_dash::project_id(&key), a_daemon.admin_token());
    let mut s = handshake(a_daemon.port(), &path);
    assert_eq!(next_text(&mut s)["t"], "hello");
    let state = next_text(&mut s);
    let text = state.to_string();
    assert!(text.contains("bob's finding") && text.contains("\"member\":\"bob\"") && text.contains("ann's finding"), "the shared journal: {}", &text[..text.len().min(600)]);
    // A colleague's new entry comes to it without a reload.
    add(&b, &b_root, "bob again");
    let end = Instant::now() + Duration::from_secs(15);
    let mut seen = false;
    while !seen && Instant::now() < end {
        let delta = next_text(&mut s);
        seen = delta.to_string().contains("bob again");
    }
    assert!(seen, "bob's new entry reached ann's dashboard");
}
