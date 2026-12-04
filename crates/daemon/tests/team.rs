//! A shared daemon's projects (CON-225, T3 journal#2172): found by their remote, each member in a
//! worktree of their own, one journal for all, over the remote relay as a remote window does.

use std::io::{BufRead, BufReader, Write};
use std::time::Duration;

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
fn members_share_a_project_by_its_remote_each_in_their_own_worktree() {
    let data = tempfile::tempdir().unwrap();
    let place = tempfile::tempdir().unwrap();
    // The project: a bare origin and the server's checkout of it.
    let origin = place.path().join("origin.git");
    let checkout = place.path().join("srv-app");
    let git = |dir: &std::path::Path, args: &[&str]| assert!(std::process::Command::new("git").arg("-C").arg(dir).args(args).status().unwrap().success(), "{args:?}");
    std::fs::create_dir_all(&origin).unwrap();
    git(&origin, &["init", "-q", "--bare", "-b", "main"]);
    std::fs::create_dir_all(&checkout).unwrap();
    git(&checkout, &["init", "-q", "-b", "main"]);
    git(&checkout, &["-c", "user.email=t@t", "-c", "user.name=t", "commit", "-q", "--allow-empty", "-m", "first"]);
    let remote_url = format!("file://{}", origin.display());
    git(&checkout, &["remote", "add", "origin", &remote_url]);
    harness_daemon::team::add_project(data.path(), &remote_url, &checkout).unwrap();
    let mut members = Members::load(data.path());
    let alice = members.add("alice", false, 1).unwrap();
    let bob = members.add("bob", false, 2).unwrap();
    members.save(data.path()).unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    // SAFETY: before the daemon starts; this test binary's tests do not read it otherwise.
    unsafe { std::env::set_var("MULTITOOL_REMOTE_PORT", port.to_string()) };
    let daemon = Daemon::start(data.path(), 0).unwrap();
    let url = format!("http://127.0.0.1:{port}");
    let (mut a, _) = Conn::open(&relay_for(&url, &alice));
    let (mut b, _) = Conn::open(&relay_for(&url, &bob));
    // Each developer's own clone, at a path of their own machine, with the same remote.
    let (alice_clone, bob_clone) = ("/home/alice/code/app", "/Users/bob/src/app");
    let (status, ra) = a.request("POST", "/register", "", json!({"root": alice_clone, "remote": remote_url}));
    assert_eq!(status, 200, "{ra}");
    let (status, rb) = b.request("POST", "/register", "", json!({"root": bob_clone, "remote": remote_url}));
    assert_eq!(status, 200, "{rb}");
    let wa = checkout.join(".harness/worktrees/alice");
    let wb = checkout.join(".harness/worktrees/bob");
    assert!(wa.join(".git").exists() && wb.join(".git").exists(), "a worktree each");
    // One journal: alice writes under her machine's path, bob reads it under his.
    let entry = json!({"body": "alice found it", "category": "finding", "tags": ["t"], "flags": [], "salience": null, "feature": null});
    let (status, added) = a.request("POST", "/memory", "", json!({"root": alice_clone, "owner": "t", "call": {"op": "journal_add", "entry": entry}}));
    assert_eq!(status, 200, "{added}");
    let id = added["result"]["id"].as_u64().unwrap();
    let (status, got) = b.request("POST", "/memory", "", json!({"root": bob_clone, "owner": "t", "call": {"op": "journal_get", "id": id}}));
    assert_eq!(status, 200, "{got}");
    assert!(got.to_string().contains("alice found it") && got.to_string().contains("\"member\":\"alice\""), "{got}");
    // A remote the server does not serve, and a root with no remote first, are refused.
    let (status, why) = a.request("POST", "/register", "", json!({"root": "/x", "remote": "git@github.com:acme/other.git"}));
    assert_eq!(status, 404, "{why}");
    let (status, why) = b.request("POST", "/memory", "", json!({"root": "/never/opened", "owner": "t", "call": {"op": "journal_list"}}));
    assert_eq!(status, 400, "{why}");
    daemon.shut_down();
}
