//! CON-212: a project dashboard's address outlives a daemon's restart. Its token is kept in the
//! data dir, opens the project dashboards and nothing else, and a rotation ends it at once.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::time::{Duration, Instant};

use harness_daemon::*;
use serde_json::json;

fn status(port: u16, method: &str, path: &str, body: &[u8]) -> u16 {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    write!(s, "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).unwrap();
    s.write_all(body).unwrap();
    let mut raw = Vec::new();
    let _ = s.read_to_end(&mut raw);
    let head = String::from_utf8_lossy(&raw);
    head.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0)
}

/// A GET of the project's feed socket: 101 when the token opens it.
fn socket_status(port: u16, path: &str) -> u16 {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    write!(s, "GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n").unwrap();
    let mut buf = [0u8; 64];
    let n = s.read(&mut buf).unwrap_or(0);
    String::from_utf8_lossy(&buf[..n]).split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0)
}

fn known_project(data: &Path, root: &str) -> String {
    let client = client::Client::find(data).unwrap();
    client.request("POST", "/memory", "", &json!({"root": root, "owner": "t", "call": {"op": "journal_add", "entry": {"body": "x", "category": "finding", "tags": ["t"], "flags": [], "salience": null, "feature": null}}}).to_string()).unwrap();
    format!("/dashboard/project/{}", project_dash::id_of_folder(data, root))
}

#[test]
fn a_dashboard_address_outlives_a_restart_and_opens_only_the_project_dashboards() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().to_string_lossy().into_owned();
    let first = Daemon::start(data.path(), 0).unwrap();
    let port = first.port();
    let page = known_project(data.path(), &root);
    let token = dashboard_token(data.path()).unwrap();
    let old_admin = first.admin_token().to_string();

    // (d) Readable only by the user.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(dashboard_token_path(data.path())).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "{mode:o}");
    }

    // (b) It opens the project's page, feed and encoder; never the games dashboard or its feed.
    assert_eq!(status(port, "GET", &format!("{page}?token={token}"), b""), 200);
    assert_eq!(socket_status(port, &format!("{page}/ws?token={token}")), 101);
    assert_ne!(status(port, "POST", &format!("{page}/encode?to=gif&token={token}"), b""), 401, "the encoder takes it");
    assert_eq!(status(port, "GET", &format!("/dashboard?token={token}"), b""), 401);
    assert_ne!(socket_status(port, &format!("/dashboard/ws?token={token}")), 101, "the old games socket is gone (CON-213)");
    assert_eq!(socket_status(port, &format!("{page}/games/ws?token={token}")), 101, "the games socket of the project dashboard");
    assert_eq!(status(port, "GET", &format!("{page}?token=wrong"), b""), 401);
    assert_eq!(status(port, "GET", &format!("{page}?token="), b""), 401);
    // The admin token still opens it.
    assert_eq!(status(port, "GET", &format!("{page}?token={old_admin}"), b""), 200);

    // (a) A restart on the same port: the same dashboard token opens the page again; the old
    // admin token does not.
    first.shut_down();
    drop(first);
    let deadline = Instant::now() + Duration::from_secs(20);
    let second = loop {
        match Daemon::start(data.path(), port) {
            Ok(d) => break d,
            Err(e) if Instant::now() < deadline => {
                let _ = e;
                std::thread::sleep(Duration::from_millis(200));
            }
            Err(e) => panic!("restart: {e}"),
        }
    };
    assert_eq!(second.port(), port);
    assert_eq!(dashboard_token(data.path()).unwrap(), token, "the token is kept");
    assert_ne!(second.admin_token(), old_admin);
    let page = known_project(data.path(), &root);
    assert_eq!(status(port, "GET", &format!("{page}?token={token}"), b""), 200, "the address still works");
    assert_eq!(status(port, "GET", &format!("{page}?token={old_admin}"), b""), 401);

    // (c) A rotation while it runs: the old token stops at once, the new one works.
    std::thread::sleep(Duration::from_millis(20));
    let fresh = rotate_dashboard_token(data.path()).unwrap();
    assert_ne!(fresh, token);
    assert_eq!(status(port, "GET", &format!("{page}?token={token}"), b""), 401);
    assert_eq!(status(port, "GET", &format!("{page}?token={fresh}"), b""), 200);
}
