//! Members of a shared daemon (CON-225, T2 journal#2171): what a member may do, whose windows are
//! whose, and who wrote a journal entry, over the remote relay as a remote window does.

use std::io::{BufRead, BufReader, Write};
use std::time::{Duration, Instant};

use harness_daemon::members::Members;
use harness_daemon::{Daemon, remote};
use serde_json::{Value, json};

/// A raw protocol connection through a relay: requests out, their replies in.
struct Conn {
    out: socket2::Socket,
    lines: std::io::Lines<BufReader<socket2::Socket>>,
    next: u64,
}

impl Conn {
    fn open(relay: &std::path::Path) -> (Conn, Value) {
        let socket = harness_daemon::socket::connect(relay).unwrap();
        socket.set_read_timeout(Some(Duration::from_secs(15))).unwrap();
        let mut c = Conn { out: socket.try_clone().unwrap(), lines: BufReader::new(socket).lines(), next: 1 };
        c.out.write_all(format!("{}\n", json!({"hello": {"protocol": harness_daemon::socket::PROTOCOL, "build": "test", "role": "window"}})).as_bytes()).unwrap();
        let welcome = serde_json::from_str(&c.lines.next().unwrap().unwrap()).unwrap();
        (c, welcome)
    }

    fn request(&mut self, method: &str, path: &str, query: &str, body: Value) -> (u64, Value) {
        let id = self.next;
        self.next += 1;
        self.out.write_all(format!("{}\n", json!({"id": id, "method": method, "path": path, "query": query, "body": body.to_string()})).as_bytes()).unwrap();
        loop {
            let line: Value = serde_json::from_str(&self.lines.next().unwrap().unwrap()).unwrap();
            if line["id"] == id {
                return (line["status"].as_u64().unwrap(), line["reply"].clone());
            }
        }
    }
}

/// A relay with this token, as a window with MULTITOOL_DAEMON_URL makes one.
fn relay_for(url: &str, token: &str) -> std::path::PathBuf {
    // SAFETY: the relay reads it at once, on this thread; this test binary has this one test.
    unsafe { std::env::set_var(remote::TOKEN_ENV, token) };
    remote::relay(url).unwrap()
}

#[test]
fn members_reach_their_own_and_write_as_themselves() {
    let data = tempfile::tempdir().unwrap();
    let mut members = Members::load(data.path());
    let alice = members.add("alice", false, 1).unwrap();
    let bob = members.add("bob", true, 2).unwrap();
    members.save(data.path()).unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    // SAFETY: before the daemon starts; this test binary has this one test.
    unsafe { std::env::set_var("MULTITOOL_REMOTE_PORT", port.to_string()) };
    let daemon = Daemon::start(data.path(), 0).unwrap();
    let url = format!("http://127.0.0.1:{port}");
    let (mut a, welcome_a) = Conn::open(&relay_for(&url, &alice));
    let (mut b, welcome_b) = Conn::open(&relay_for(&url, &bob));
    assert_eq!((welcome_a["welcome"]["member"].as_str(), welcome_b["welcome"]["member"].as_str()), (Some("alice"), Some("bob")));

    // Only an admin stops the daemon or reads its own state.
    assert_eq!(a.request("POST", "/shutdown", "", json!({"if_idle": true})).0, 403);
    assert_eq!(a.request("GET", "/stats", "", Value::Null).0, 403);
    assert_eq!(b.request("GET", "/stats", "", Value::Null).0, 200);

    // A window is its member's: another member, even an admin, is refused it.
    // A project the daemon serves: its checkout here, named by its remote (CON-225 T3).
    let folder = tempfile::tempdir().unwrap();
    let checkout = folder.path().join("app");
    std::fs::create_dir_all(&checkout).unwrap();
    let git = |args: &[&str]| assert!(std::process::Command::new("git").arg("-C").arg(&checkout).args(args).status().unwrap().success(), "{args:?}");
    git(&["init", "-q", "-b", "main"]);
    git(&["-c", "user.email=t@t", "-c", "user.name=t", "commit", "-q", "--allow-empty", "-m", "first"]);
    // The journal is keyed by the remote (CON-197), so every member's worktree shares it.
    git(&["remote", "add", "origin", "git@example.com:acme/app.git"]);
    harness_daemon::team::add_project(data.path(), "git@example.com:acme/app.git", &checkout).unwrap();
    let root = "/home/alice/code/app".to_string();
    let (status, registered) = a.request("POST", "/register", "", json!({"root": root, "remote": "git@example.com:acme/app.git"}));
    assert_eq!(status, 200, "{registered}");
    let window = registered["window"].as_str().unwrap().to_string();
    // (The window's events are a long poll; step-debug answers at once.)
    assert_eq!(a.request("POST", "/window/step-debug", "", json!({"window": window, "on": false})).0, 200);
    assert_eq!(b.request("POST", "/window/step-debug", "", json!({"window": window, "on": true})).0, 403);
    assert_eq!(b.request("GET", "/events", &format!("window={window}&after=0"), Value::Null).0, 403);

    // A journal entry written by a member's request is theirs, whatever member the body claims.
    let entry = json!({"body": "a finding of alice's", "category": "finding", "tags": ["t"], "flags": [], "salience": null, "feature": null});
    let (status, added) = a.request("POST", "/memory", "", json!({"root": root, "owner": "t", "member": "mallory", "call": {"op": "journal_add", "entry": entry}}));
    assert_eq!(status, 200, "{added}");
    let id = added["result"]["id"].as_u64().unwrap();
    // Both read one journal, and see who wrote it.
    assert_eq!(b.request("POST", "/register", "", json!({"root": "/Users/bob/app", "remote": "https://example.com/acme/app"})).0, 200);
    let (status, got) = b.request("POST", "/memory", "", json!({"root": "/Users/bob/app", "owner": "t", "call": {"op": "journal_get", "id": id}}));
    assert_eq!(status, 200, "{got}");
    let text = got.to_string();
    assert!(text.contains("\"member\":\"alice\"") && !text.contains("mallory"), "{text}");

    // A map node a member's request adds is theirs too (journal#2216 p.3); a local one has no member.
    let (status, map) = a.request("POST", "/memory", "", json!({"root": root, "owner": "t", "member": "mallory", "call": {"op": "map_new", "kind": "mindmap", "title": "alice's map", "direction": null}}));
    assert_eq!(status, 200, "{map}");
    let map_id = map["result"]["id"].as_u64().unwrap();
    let node = |text: &str| json!({"text": text, "kind": "fact", "parent": null, "after": null, "label": "", "refs": []});
    let (status, added) = a.request("POST", "/memory", "", json!({"root": root, "owner": "t", "member": "mallory", "call": {"op": "map_add", "map": map_id, "node": node("alice's fact")}}));
    assert_eq!(status, 200, "{added}");
    let (_, read) = b.request("POST", "/memory", "", json!({"root": "/Users/bob/app", "owner": "t", "call": {"op": "map_read", "map": map_id}}));
    let nodes = read["result"]["nodes"].as_array().cloned().unwrap_or_default();
    let fact = nodes.iter().find(|n| n["text"] == "alice's fact").expect("the node");
    assert_eq!(fact["member"], "alice", "the member who added it, whatever the body claims: {read}");

    // This machine's own client is not a member, and may do anything, as before.
    let local = harness_daemon::client::Client::find(data.path()).expect("the local socket");
    let end = Instant::now() + Duration::from_secs(5);
    while !local.current() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(local.stats().is_ok(), "a local client reads the daemon's state");
    let checkout_root = checkout.to_string_lossy().into_owned();
    let (status, local_added) = local.request("POST", "/memory", "", &json!({"root": checkout_root, "owner": "t", "call": {"op": "map_add", "map": map_id, "node": node("a local fact")}}).to_string()).unwrap();
    assert_eq!(status, 200, "{local_added}");
    let mine = local_added["result"]["nodes"].as_array().cloned().unwrap_or_default();
    let local_node = mine.iter().find(|n| n["text"] == "a local fact").expect("the local node");
    assert!(local_node.get("member").is_none_or(|m| m.is_null()), "a local client's node has no member: {local_node}");
    daemon.shut_down();
}
