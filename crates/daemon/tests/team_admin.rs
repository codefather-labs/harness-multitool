//! Settings > Team's routes (CON-225 as amended, journal#2216 p.4, todo journal#2191): an admin
//! (or this machine's own client) reads and changes the team; a member who is no admin cannot; a
//! token made here connects, and is never shown again; the feed policy set here is the one used.

use std::io::{BufRead, BufReader, Write};
use std::time::{Duration, Instant};

use harness_daemon::members::Members;
use harness_daemon::{Daemon, remote};
use serde_json::{Value, json};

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
        let first: Value = serde_json::from_str(&c.lines.next().unwrap().unwrap()).unwrap();
        (c, first)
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

fn relay_for(url: &str, token: &str) -> std::path::PathBuf {
    // SAFETY: the relay reads it at once, on this thread; this test binary has this one test.
    unsafe { std::env::set_var(remote::TOKEN_ENV, token) };
    remote::relay(url).unwrap()
}

#[test]
fn an_admin_runs_the_team_and_a_member_cannot() {
    let data = tempfile::tempdir().unwrap();
    let mut members = Members::load(data.path());
    let admin = members.add("ann", true, 1).unwrap();
    let plain = members.add("bob", false, 2).unwrap();
    members.save(data.path()).unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    // SAFETY: before the daemon starts; this test binary has this one test.
    unsafe { std::env::set_var("MULTITOOL_REMOTE_PORT", port.to_string()) };
    let daemon = Daemon::start(data.path(), 0).unwrap();
    let url = format!("http://127.0.0.1:{port}");
    let (mut ann, _) = Conn::open(&relay_for(&url, &admin));
    let (mut bob, _) = Conn::open(&relay_for(&url, &plain));

    // An admin reads the team: no hash of any token in it.
    let (status, team) = ann.request("GET", "/team", "", Value::Null);
    assert_eq!(status, 200, "{team}");
    let text = team.to_string();
    assert!(text.contains("\"ann\"") && text.contains("\"bob\"") && !text.contains("token_sha256"), "{text}");
    assert_eq!(team["feed"]["plan_approved"], "wake");
    // A member who is no admin reads and changes nothing of it.
    assert_eq!(bob.request("GET", "/team", "", Value::Null).0, 403);
    assert_eq!(bob.request("POST", "/team/member", "", json!({"name": "eve"})).0, 403);

    // A member added here: their token is answered once, and connects.
    let (status, added) = ann.request("POST", "/team/member", "", json!({"name": "carol", "admin": false}));
    assert_eq!(status, 200, "{added}");
    let carol = added["token"].as_str().unwrap().to_string();
    let (_, welcome) = Conn::open(&relay_for(&url, &carol));
    assert_eq!(welcome["welcome"]["member"], "carol", "{welcome}");
    assert!(!ann.request("GET", "/team", "", Value::Null).1.to_string().contains(&carol), "the token is never shown again");
    // A name that is no profile's is refused.
    assert_eq!(ann.request("POST", "/team/member", "", json!({"name": "Carol_2"})).0, 400);

    // Her Telegram id, then removed: refused at her next connection.
    assert_eq!(ann.request("POST", "/team/member/telegram", "", json!({"name": "carol", "telegram": 777})).0, 200);
    assert_eq!(Members::load(data.path()).by_telegram(777).map(|m| m.name.clone()).as_deref(), Some("carol"));
    assert_eq!(ann.request("POST", "/team/member/remove", "", json!({"name": "carol"})).0, 200);
    let (_, refused) = Conn::open(&relay_for(&url, &carol));
    assert!(refused["refused"]["error"].as_str().unwrap_or_default().contains("401"), "{refused}");

    // A project, and the feed's policy as team_feed will read it.
    let checkout = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(checkout.path().join(".git")).unwrap();
    assert_eq!(ann.request("POST", "/team/project", "", json!({"remote": "git@example.com:acme/app.git", "checkout": checkout.path()})).0, 200);
    assert_eq!(harness_daemon::team::checkout_for(data.path(), "https://example.com/acme/app"), Some(checkout.path().to_path_buf()));
    assert_eq!(ann.request("POST", "/team/feed_policy", "", json!({"kind": "done", "how": "off"})).0, 200);
    assert_eq!(harness_daemon::team::feed_policy(data.path(), "done"), "off");
    assert_eq!(ann.request("POST", "/team/feed_policy", "", json!({"kind": "done", "how": "loud"})).0, 400);

    // This machine's own client is no member and may, as for every other route.
    let local = harness_daemon::client::Client::find(data.path()).unwrap();
    let end = Instant::now() + Duration::from_secs(5);
    while !local.current() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(local.request("GET", "/team", "", "").unwrap().0, 200);
    daemon.shut_down();
}
