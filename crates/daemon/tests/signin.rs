//! A member signs in on the shared daemon's server from their window (CON-225 as amended,
//! journal#2216 p.2, todo journal#2218): the vendor's CLI runs under a pseudo-terminal there, in the
//! member's profile; its screen comes back and the member's keys go to it; it is theirs alone, and
//! nothing of what was typed is kept by the daemon.
#![cfg(unix)]

use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, Instant};

use base64::Engine as _;
use harness_daemon::members::Members;
use harness_daemon::{Daemon, remote, signin};
use serde_json::{Value, json};

struct Conn {
    out: socket2::Socket,
    lines: std::io::Lines<BufReader<socket2::Socket>>,
    next: u64,
}

impl Conn {
    fn open(relay: &std::path::Path) -> Conn {
        let socket = harness_daemon::socket::connect(relay).unwrap();
        socket.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        let mut c = Conn { out: socket.try_clone().unwrap(), lines: BufReader::new(socket).lines(), next: 1 };
        c.out.write_all(format!("{}\n", json!({"hello": {"protocol": harness_daemon::socket::PROTOCOL, "build": "test", "role": "window"}})).as_bytes()).unwrap();
        let _welcome = c.lines.next().unwrap().unwrap();
        c
    }

    fn post(&mut self, path: &str, body: Value) -> (u64, Value) {
        let id = self.next;
        self.next += 1;
        self.out.write_all(format!("{}\n", json!({"id": id, "method": "POST", "path": path, "query": "", "body": body.to_string()})).as_bytes()).unwrap();
        loop {
            let line: Value = serde_json::from_str(&self.lines.next().unwrap().unwrap()).unwrap();
            if line["id"] == id {
                return (line["status"].as_u64().unwrap(), line["reply"].clone());
            }
        }
    }

    /// The screen until `want` shows or the program ends: what came, and its exit.
    fn screen_until(&mut self, adapter: &str, want: &str, after: &mut u64) -> (String, Option<i64>) {
        let (mut text, end) = (String::new(), Instant::now() + Duration::from_secs(20));
        loop {
            let (status, r) = self.post("/signin/read", json!({"adapter": adapter, "after": *after, "wait_ms": 500}));
            assert_eq!(status, 200, "{r}");
            text.push_str(&String::from_utf8_lossy(&base64::engine::general_purpose::STANDARD.decode(r["data"].as_str().unwrap()).unwrap()));
            *after = r["next"].as_u64().unwrap();
            if (!want.is_empty() && text.contains(want)) || r["exit"].is_i64() || Instant::now() > end {
                return (text, r["exit"].as_i64());
            }
        }
    }
}

fn relay_for(url: &str, token: &str) -> std::path::PathBuf {
    // SAFETY: the relay reads it at once, on this thread; this test binary has this one test.
    unsafe { std::env::set_var(remote::TOKEN_ENV, token) };
    remote::relay(url).unwrap()
}

/// Claude Code's sign-in as it goes in a terminal: an address, then a code pasted back.
const FAKE_CLAUDE: &str = r#"#!/usr/bin/env python3
import os, sys
creds = os.path.join(os.environ["CLAUDE_CONFIG_DIR"], ".credentials.json")
args = sys.argv[1:]
if args == ["auth", "status"]:
    sys.exit(0 if os.path.exists(creds) else 1)
if args == ["auth", "logout"]:
    if os.path.exists(creds): os.remove(creds)
    sys.exit(0)
if args == ["auth", "login"]:
    print("Open: https://example.test/login?x tty=" + str(os.isatty(0)), flush=True)
    sys.stdout.write("Paste code here if prompted > "); sys.stdout.flush()
    code = sys.stdin.readline().strip()
    if code != "CODE123":
        print("Wrong code"); sys.exit(1)
    os.makedirs(os.environ["CLAUDE_CONFIG_DIR"], exist_ok=True)
    open(creds, "w").write('{"token": "issued-by-the-vendor"}')
    print("Login successful", flush=True)
    sys.exit(0)
sys.exit(2)
"#;

/// Codex's device sign-in: a link and a one-time code, nothing to type.
const FAKE_CODEX: &str = r#"#!/usr/bin/env python3
import os, sys, time
args = sys.argv[1:]
auth = os.path.join(os.environ["CODEX_HOME"], "auth.json")
if args == ["login", "status"]:
    sys.exit(0 if os.path.exists(auth) else 1)
if args == ["login", "--device-auth"]:
    print("Open https://example.test/device and enter ABCD-1234", flush=True)
    time.sleep(0.5)
    os.makedirs(os.environ["CODEX_HOME"], exist_ok=True)
    open(auth, "w").write("{}")
    print("Successfully logged in", flush=True)
    sys.exit(0)
sys.exit(2)
"#;

#[test]
fn a_member_signs_in_on_the_server_in_their_own_profile() {
    let data = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let (fake_claude, fake_codex) = (home.path().join("claude"), home.path().join("codex"));
    for (path, text) in [(&fake_claude, FAKE_CLAUDE), (&fake_codex, FAKE_CODEX)] {
        std::fs::write(path, text).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let mut members = Members::load(data.path());
    let alice = members.add("alice", false, 1).unwrap();
    let bob = members.add("bob", false, 2).unwrap();
    members.save(data.path()).unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    // SAFETY: before the daemon starts; this test binary has this one test.
    unsafe { std::env::set_var("MULTITOOL_REMOTE_PORT", port.to_string()) };
    let daemon = Daemon::start(data.path(), 0).unwrap();
    // As the program gives it: the vendor's binary, in the member's profile's folders.
    let profiles = home.path().join("profiles");
    let (claude, codex) = (fake_claude.clone(), fake_codex.clone());
    daemon.signin_from(std::sync::Arc::new(move |member: &str, adapter: &str, action: &str| {
        let profile = profiles.join(member);
        let mut env = std::collections::BTreeMap::new();
        env.insert("PATH".to_string(), std::env::var("PATH").unwrap_or_default());
        env.insert("CLAUDE_CONFIG_DIR".to_string(), profile.join("claude").to_string_lossy().into_owned());
        env.insert("CODEX_HOME".to_string(), profile.join("codex").to_string_lossy().into_owned());
        let (program, args) = match (adapter, action) {
            ("claude-code", a) => (claude.clone(), vec!["auth".to_string(), a.to_string()]),
            ("codex", "login") => (codex.clone(), vec!["login".to_string(), "--device-auth".to_string()]),
            ("codex", "status") => (codex.clone(), vec!["login".to_string(), "status".to_string()]),
            (_, a) => (codex.clone(), vec![a.to_string()]),
        };
        Ok(signin::Command { program, args, env })
    }));
    let url = format!("http://127.0.0.1:{port}");
    let mut a = Conn::open(&relay_for(&url, &alice));
    let mut b = Conn::open(&relay_for(&url, &bob));

    // Not signed in yet.
    assert_eq!(a.post("/signin/status", json!({"adapter": "claude-code"})).1["signed_in"], false);

    // alice's sign-in: the address comes to her, under a real terminal; her code goes back.
    assert_eq!(a.post("/signin/open", json!({"adapter": "claude-code", "cols": 100, "rows": 30})).0, 200);
    assert_eq!(a.post("/signin/open", json!({"adapter": "claude-code"})).0, 409, "one at a time");
    let mut after = 0;
    let (screen, _) = a.screen_until("claude-code", "Paste code here", &mut after);
    assert!(screen.contains("Open: https://example.test/login?x tty=True"), "{screen}");
    // bob can reach no sign-in but his own, and he has none.
    assert_eq!(b.post("/signin/input", json!({"data": base64::engine::general_purpose::STANDARD.encode("CODE999\r")})).0, 404);
    assert_eq!(a.post("/signin/input", json!({"data": base64::engine::general_purpose::STANDARD.encode("CODE123\r")})).0, 200);
    let (screen, exit) = a.screen_until("claude-code", "", &mut after);
    assert_eq!(exit, Some(0), "{screen}");
    assert!(screen.contains("Login successful"), "{screen}");

    // Signed in in her profile only.
    assert!(home.path().join("profiles/alice/claude/.credentials.json").exists());
    assert!(!home.path().join("profiles/bob/claude/.credentials.json").exists());
    assert_eq!(a.post("/signin/status", json!({"adapter": "claude-code"})).1["signed_in"], true);
    assert_eq!(b.post("/signin/status", json!({"adapter": "claude-code"})).1["signed_in"], false);

    // Codex's device sign-in: a link and a code, nothing typed.
    assert_eq!(b.post("/signin/open", json!({"adapter": "codex"})).0, 200);
    let mut after_b = 0;
    let (screen, exit) = b.screen_until("codex", "", &mut after_b);
    assert!(screen.contains("ABCD-1234") && exit == Some(0), "{screen}");
    assert_eq!(b.post("/signin/status", json!({"adapter": "codex"})).1["signed_in"], true);
    assert!(home.path().join("profiles/bob/codex/auth.json").exists());

    // Sign-out in her profile.
    assert_eq!(a.post("/signin/logout", json!({"adapter": "claude-code"})).1["ok"], true);
    assert_eq!(a.post("/signin/status", json!({"adapter": "claude-code"})).1["signed_in"], false);

    // Nothing the member typed is kept by the daemon: not in its data, logs or stats.
    let mut found = Vec::new();
    for entry in walk(data.path()) {
        if std::fs::read(&entry).is_ok_and(|b| b.windows(7).any(|w| w == b"CODE123")) {
            found.push(entry);
        }
    }
    assert!(found.is_empty(), "the code is in {found:?}");
    let local = harness_daemon::client::Client::find(data.path()).unwrap();
    let end = Instant::now() + Duration::from_secs(5);
    while !local.current() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(50));
    }
    let stats = local.stats().unwrap().to_string();
    assert!(!stats.contains("CODE123") && !stats.contains("example.test"), "{stats}");
    // A local client is no member: a sign-in on the server is a member's.
    assert_eq!(local.request("POST", "/signin/open", "", &json!({"adapter": "claude-code"}).to_string()).unwrap().0, 400);
    daemon.shut_down();
}

fn walk(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(walk(&path));
        } else {
            out.push(path);
        }
    }
    out
}
