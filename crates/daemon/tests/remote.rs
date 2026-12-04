//! A shared daemon's windows from other machines (CON-225, T1 journal#2170): a window's client,
//! through the relay of MULTITOOL_DAEMON_URL, reaches the daemon's remote port with a member's
//! token, speaks the protocol of the local socket, is refused without a token, and comes back by
//! itself after the daemon restarts.

use std::io::{BufRead, BufReader, Write};
use std::time::{Duration, Instant};

use harness_daemon::client::Client;
use harness_daemon::members::Members;
use harness_daemon::{Address, Daemon, remote};
use serde_json::{Value, json};

fn address(data: &std::path::Path) -> Address {
    serde_json::from_str(&std::fs::read_to_string(harness_daemon::address_path(data)).unwrap()).unwrap()
}

fn wait(what: &str, mut ok: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !ok() {
        assert!(Instant::now() < end, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// One raw line exchange over a relay's socket: the hello, and what comes back first.
fn hello_through(relay: &std::path::Path) -> Value {
    let socket = harness_daemon::socket::connect(relay).unwrap();
    socket.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let mut out = socket.try_clone().unwrap();
    out.write_all(format!("{}\n", json!({"hello": {"protocol": harness_daemon::socket::PROTOCOL, "build": "test", "role": "window"}})).as_bytes()).unwrap();
    let mut line = String::new();
    BufReader::new(socket).read_line(&mut line).unwrap();
    serde_json::from_str(&line).unwrap_or(Value::Null)
}

#[test]
fn a_member_reaches_the_shared_daemon_and_nobody_else_does() {
    let data = tempfile::tempdir().unwrap();
    // A daemon with no members opens no remote port.
    {
        let d = Daemon::start(data.path(), 0).unwrap();
        assert_eq!(address(data.path()).remote_port, 0, "no members, no remote port");
        d.shut_down();
    }
    let mut members = Members::load(data.path());
    let token = members.add("alice", false, 1).unwrap();
    members.save(data.path()).unwrap();
    // A fixed port, as the server's proxy points at one.
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    // SAFETY: set before any thread of this test reads it; this test binary has this one test.
    unsafe { std::env::set_var("MULTITOOL_REMOTE_PORT", port.to_string()) };
    let start = || {
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            match Daemon::start(data.path(), 0) {
                Ok(d) => return d,
                Err(e) if Instant::now() < end => {
                    let _ = e;
                    std::thread::sleep(Duration::from_millis(200));
                }
                Err(e) => panic!("{e}"),
            }
        }
    };
    let daemon = start();
    assert_eq!(address(data.path()).remote_port, port);
    let url = format!("http://127.0.0.1:{port}");

    // No token, or a wrong one: refused with the reason, before any session.
    unsafe { std::env::set_var(remote::TOKEN_ENV, "mt_not_a_member") };
    let bad = remote::relay(&url).unwrap();
    let refused = hello_through(&bad);
    assert!(refused["refused"]["error"].as_str().unwrap_or_default().contains("401"), "{refused}");

    // The member's token: welcomed, as on the local socket.
    unsafe { std::env::set_var(remote::TOKEN_ENV, &token) };
    let good = remote::relay(&url).unwrap();
    let welcome = hello_through(&good);
    assert!(welcome["welcome"]["pid"].as_u64().is_some(), "{welcome}");

    // A whole client over the relay: it registers a window, as a window does.
    let client = Client::new(&Address { socket: Some(good.clone()), ..Address::default() });
    wait("the client's connection", || client.current());
    // A clone of a project the daemon serves (CON-225 T3): a window with MULTITOOL_DAEMON_URL names
    // it by its remote.
    let folder = tempfile::tempdir().unwrap();
    let git = |dir: &std::path::Path, args: &[&str]| assert!(std::process::Command::new("git").arg("-C").arg(dir).args(args).status().unwrap().success(), "{args:?}");
    git(folder.path(), &["init", "-q", "-b", "main"]);
    git(folder.path(), &["-c", "user.email=t@t", "-c", "user.name=t", "commit", "-q", "--allow-empty", "-m", "first"]);
    git(folder.path(), &["remote", "add", "origin", "git@example.com:acme/app.git"]);
    harness_daemon::team::add_project(data.path(), "git@example.com:acme/app.git", folder.path()).unwrap();
    // SAFETY: this test binary has this one test; the client reads it once, here.
    unsafe { std::env::set_var(remote::URL_ENV, &url) };
    let registered = client.register(&folder.path().to_string_lossy()).expect("a window registers over the relay");
    assert!(!registered.window.is_empty());

    // The daemon restarts: the client comes back by itself.
    let first_pid = client.pid().unwrap_or(0);
    daemon.shut_down();
    wait("the loss", || !client.current());
    let daemon = start();
    wait("the reconnect", || client.current());
    assert_eq!(address(data.path()).remote_port, port, "the same port after a restart");
    assert!(client.pid().is_some_and(|p| p == first_pid || p > 0));
    assert!(client.register(&folder.path().to_string_lossy()).is_ok(), "requests work after the reconnect");

    // A member removed is refused at their next connection.
    let mut members = Members::load(data.path());
    members.remove("alice");
    members.save(data.path()).unwrap();
    let again = remote::relay(&url).unwrap();
    assert!(hello_through(&again)["refused"]["error"].as_str().unwrap_or_default().contains("401"));
    daemon.shut_down();
}
