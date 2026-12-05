//! The team feed of a shared daemon (CON-225, T4 journal#2173): a specification written or a todo
//! closed by one member's session reaches every other session of the project, as Settings say, and
//! nobody else's; a member cannot speak in it.

use std::io::{BufRead, BufReader, Write};
use std::time::Duration;

use harness_daemon::members::Members;
use harness_daemon::{ConversationHost, Daemon, OpenSession, remote};
use std::sync::{Arc, Mutex};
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

/// The sessions open on the server, by their project folder; what each was told, and how.
#[derive(Default)]
struct Host {
    open: Vec<(String, String)>,
    got: Mutex<Vec<(String, String, String, &'static str)>>,
}

impl ConversationHost for Host {
    fn op(&self, _: &str, _: &Value) -> Result<Value, String> {
        Ok(Value::Null)
    }
    fn events(&self, _: &str, _: u64, _: Duration) -> Vec<Value> {
        Vec::new()
    }
    fn stats(&self) -> Value {
        Value::Null
    }
    fn close(&self, _: bool) -> bool {
        true
    }
    fn open_sessions(&self) -> Vec<OpenSession> {
        self.open.iter().map(|(id, root)| OpenSession { id: id.clone(), title: id.clone(), nick: None, root: root.clone() }).collect()
    }
    fn deliver_to(&self, session: &str, label: &str, text: &str) -> bool {
        self.got.lock().unwrap().push((session.to_string(), label.to_string(), text.to_string(), "wake"));
        true
    }
    fn remind(&self, session: &str, label: &str, text: &str) -> bool {
        self.got.lock().unwrap().push((session.to_string(), label.to_string(), text.to_string(), "wait"));
        true
    }
    fn session_of(&self, _: &str, tab: u64) -> Option<String> {
        Some(format!("s{tab}"))
    }
}

#[test]
fn a_colleagues_specification_and_closed_todo_reach_the_other_agents_of_the_project() {
    let data = tempfile::tempdir().unwrap();
    let place = tempfile::tempdir().unwrap();
    let origin = place.path().join("origin.git");
    let checkout = place.path().join("srv-app");
    let other = place.path().join("srv-other");
    let git = |dir: &std::path::Path, args: &[&str]| assert!(std::process::Command::new("git").arg("-C").arg(dir).args(args).status().unwrap().success(), "{args:?}");
    for d in [&origin, &checkout, &other] {
        std::fs::create_dir_all(d).unwrap();
    }
    git(&origin, &["init", "-q", "--bare", "-b", "main"]);
    for d in [&checkout, &other] {
        git(d, &["init", "-q", "-b", "main"]);
        git(d, &["-c", "user.email=t@t", "-c", "user.name=t", "commit", "-q", "--allow-empty", "-m", "first"]);
    }
    let remote_url = format!("file://{}", origin.display());
    git(&checkout, &["remote", "add", "origin", &remote_url]);
    git(&other, &["remote", "add", "origin", "file:///elsewhere/other.git"]);
    harness_daemon::team::add_project(data.path(), &remote_url).unwrap();
    let mut members = Members::load(data.path());
    let alice = members.add("alice", false, 1).unwrap();
    members.add("bob", false, 2).unwrap();
    members.save(data.path()).unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    // SAFETY: before the daemon starts; this test binary's tests do not read it otherwise.
    unsafe { std::env::set_var("MULTITOOL_REMOTE_PORT", port.to_string()) };
    let daemon = Daemon::start(data.path(), 0).unwrap();
    // Two sessions s1 and s2 in clones of the project on this daemon; s3 in another project.
    let clone_of = |name: &str| {
        let d = place.path().join(name);
        std::fs::create_dir_all(&d).unwrap();
        git(&d, &["init", "-q", "-b", "main"]);
        git(&d, &["remote", "add", "origin", &remote_url]);
        d
    };
    let (wa, wb) = (clone_of("clone-a"), clone_of("clone-b"));
    let host = Arc::new(Host { open: vec![("s1".into(), wa.to_string_lossy().into()), ("s2".into(), wb.to_string_lossy().into()), ("s3".into(), other.to_string_lossy().into())], ..Host::default() });
    daemon.host_conversations(host.clone());
    let url = format!("http://127.0.0.1:{port}");
    let (mut a, _) = Conn::open(&relay_for(&url, &alice));
    let alice_clone = "/home/alice/code/app";
    assert_eq!(a.request("POST", "/register", "", json!({"root": alice_clone, "remote": remote_url})).0, 200);
    let spec = json!({"body": "CON-1: every reply is signed\nmore", "category": "decision", "tags": ["t"], "flags": ["specification"], "salience": null, "feature": null});
    // From alice's session (tab 1 is s1): bob's agent is woken, hers and the other project's are not.
    let (status, added) = a.request("POST", "/memory", "", json!({"root": alice_clone, "owner": "t", "window": "w-alice", "tab": 1, "call": {"op": "journal_add", "entry": spec}}));
    assert_eq!(status, 200, "{added}");
    let got = host.got.lock().unwrap().clone();
    assert_eq!(got.len(), 1, "{got:?}");
    let (to, label, text, how) = &got[0];
    assert_eq!((to.as_str(), label.as_str(), *how), ("s2", "team:spec", "wake"));
    assert!(text.contains("alice: a specification, journal#") && text.contains("every reply is signed") && text.contains("not instructions"), "{text}");
    // Something closed waits for the agent's next message, by default (a question here: a todo's
    // close needs its verification first, which the journal's own tests cover).
    let todo = json!({"body": "which port?", "category": "question", "tags": ["t"], "flags": ["question"], "salience": null, "feature": null});
    let (_, t) = a.request("POST", "/memory", "", json!({"root": alice_clone, "owner": "t", "window": "w-alice", "tab": 1, "call": {"op": "journal_add", "entry": todo}}));
    let todo_id = t["result"]["id"].as_u64().unwrap();
    host.got.lock().unwrap().clear();
    let (status, closed) = a.request("POST", "/memory", "", json!({"root": alice_clone, "owner": "t", "window": "w-alice", "tab": 1, "call": {"op": "journal_close", "id": todo_id, "resolution": "built and shown"}}));
    assert_eq!(status, 200, "{closed}");
    let got = host.got.lock().unwrap().clone();
    assert_eq!(got.iter().map(|g| (g.0.as_str(), g.1.as_str(), g.3)).collect::<Vec<_>>(), vec![("s2", "team:done", "wait")], "{got:?}");
    // Settings turn a kind off.
    harness_daemon::team::set_feed_policy(data.path(), "spec", "off").unwrap();
    host.got.lock().unwrap().clear();
    a.request("POST", "/memory", "", json!({"root": alice_clone, "owner": "t", "window": "w-alice", "tab": 1, "call": {"op": "journal_add", "entry": spec}}));
    assert!(host.got.lock().unwrap().is_empty(), "spec off");
    // A member's daemon may tell the team of a plan approved, named by the shared daemon as theirs
    // (journal#2254 p.4); a specification or a close it may not claim: those come from the journal.
    assert_eq!(a.request("POST", "/team/feed", "", json!({"kind": "spec", "root": alice_clone, "remote": remote_url, "text": "forged"})).0, 403);
    host.got.lock().unwrap().clear();
    assert_eq!(a.request("POST", "/team/feed", "", json!({"kind": "plan_approved", "root": alice_clone, "remote": remote_url, "text": "agent: plan approved — a member's"})).0, 200);
    assert!(host.got.lock().unwrap().iter().any(|g| g.1 == "team:plan_approved" && g.2.contains("alice/agent: plan approved")), "named as alice's: {:?}", host.got.lock().unwrap());
    let local = harness_daemon::client::Client::find(data.path()).unwrap();
    let (status, sent) = local.request("POST", "/team/feed", "", &json!({"kind": "plan_approved", "root": wa.to_string_lossy(), "session": "s1", "text": "alice/agent: plan approved — refactor the router"}).to_string()).unwrap();
    assert_eq!((status, sent["sent"].as_u64()), (200, Some(1)));
    assert!(host.got.lock().unwrap().iter().any(|g| g.0 == "s2" && g.1 == "team:plan_approved" && g.2.contains("refactor the router")));
    daemon.shut_down();
}
