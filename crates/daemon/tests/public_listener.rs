//! CON-215: the public listener a tunnel reaches answers only the project dashboards, serves the
//! page with its tunnel headers, and opens a socket only for launch data Telegram signed for this
//! daemon's bot, for an allowed user.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use base64::Engine;
use harness_api::Secret;
use harness_daemon::telegram::Config;
use harness_daemon::*;
use serde_json::json;
use sha2::Digest;

const TOKEN: &str = "123456:test-token";

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Launch data as Telegram signs it for `token`, url-encoded as initData is.
fn launch(token: &str, user: i64, at: u64) -> String {
    let user = format!(r#"{{"id":{user},"first_name":"V"}}"#);
    let mut fields = [("auth_date", at.to_string()), ("query_id", "AAH".to_string()), ("user", user)];
    fields.sort();
    let check = fields.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("\n");
    let hash = hex(&webapp::hmac_sha256(&webapp::hmac_sha256(b"WebAppData", token.as_bytes()), check.as_bytes()));
    let enc = |s: &str| s.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect::<String>();
    let mut parts: Vec<String> = fields.iter().map(|(k, v)| format!("{k}={}", enc(v))).collect();
    parts.push(format!("hash={hash}"));
    parts.join("&")
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs()
}

fn get(port: u16, path: &str, socket: bool) -> (u16, String, String) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let upgrade = if socket { "Upgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n" } else { "Connection: close\r\n" };
    write!(s, "GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\n{upgrade}\r\n").unwrap();
    let mut raw = Vec::new();
    let mut buf = [0u8; 65536];
    loop {
        match s.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                raw.extend_from_slice(&buf[..n]);
                if socket && raw.windows(4).any(|w| w == b"\r\n\r\n") {
                    break;
                }
            }
        }
    }
    let text = String::from_utf8_lossy(&raw).into_owned();
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    (head.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0), head.to_string(), body.to_string())
}

#[test]
fn the_public_listener_opens_only_the_dashboards_and_only_for_the_bots_allowed_user() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().to_string_lossy().into_owned();
    let daemon = Daemon::start(data.path(), 0).unwrap();
    daemon.start_telegram(Config { base_url: "http://127.0.0.1:1".into(), token: Secret::new(TOKEN), allowed_users: vec![42], chat: None, poll_timeout_s: 0, transcriber: None, terminal: None, local_server: None, shared: None });
    let client = client::Client::find(data.path()).unwrap();
    client.request("POST", "/memory", "", &json!({"root": root, "owner": "t", "call": {"op": "journal_add", "entry": {"body": "x", "category": "finding", "tags": ["t"], "flags": [], "salience": null, "feature": null}}}).to_string()).unwrap();
    let page = format!("/dashboard/project/{}", project_dash::id_of_folder(data.path(), &root));
    let port = daemon.public_port();
    assert_ne!(port, daemon.port(), "a listener of its own");

    // The page, with Telegram's script and a CSP that names exactly its inline scripts.
    let (status, head, body) = get(port, &page, false);
    assert_eq!(status, 200, "{head}");
    assert!(body.contains(TELEGRAM_WEB_APP_JS));
    let csp = head.lines().find(|l| l.to_lowercase().starts_with("content-security-policy:")).expect("a CSP").to_string();
    let scripts = inline_scripts(&body);
    assert_eq!(scripts.len(), 2, "the theme script and the page's");
    for script in scripts {
        let hash = base64::engine::general_purpose::STANDARD.encode(sha2::Sha256::digest(script.as_bytes()));
        assert!(csp.contains(&format!("'sha256-{hash}'")), "{csp}");
    }
    for part in ["default-src 'none'", "object-src 'none'", "base-uri 'none'", "connect-src 'self'", "frame-ancestors"] {
        assert!(csp.contains(part), "{part}: {csp}");
    }

    // Its sockets: only with this bot's launch data for an allowed user, fresh.
    let good = launch(TOKEN, 42, now() - 60);
    let enc = |s: &str| s.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect::<String>();
    for tail in ["ws", "games/ws"] {
        assert_eq!(get(port, &format!("{page}/{tail}"), true).0, 401, "{tail} with no launch data");
        assert_eq!(get(port, &format!("{page}/{tail}?init={}", enc(&launch("999:other", 42, now() - 60))), true).0, 401, "{tail}: another bot");
        assert_eq!(get(port, &format!("{page}/{tail}?init={}", enc(&launch(TOKEN, 7, now() - 60))), true).0, 401, "{tail}: not allowed");
        assert_eq!(get(port, &format!("{page}/{tail}?init={}", enc(&launch(TOKEN, 42, now() - 3 * 24 * 3600))), true).0, 401, "{tail}: too old");
        assert_eq!(get(port, &format!("{page}/{tail}?init={}", enc(&good)), true).0, 101, "{tail}: the owner, from Telegram");
    }

    // Nothing else, even with good launch data.
    let token = format!("init={}", enc(&good));
    for path in ["/memory", "/dashboard", "/callback/x", "/health", &format!("{page}/encode"), &format!("{page}/log/../../x/ws"), "/dashboard/project/"] {
        assert_eq!(get(port, &format!("{path}?{token}"), false).0, 404, "{path}");
    }

    // The main port is as it was: the page without the tunnel's headers.
    let (status, head, body) = get(daemon.port(), &format!("{page}?token={}", daemon.admin_token()), false);
    assert_eq!(status, 200);
    assert!(!head.to_lowercase().contains("content-security-policy") && !body.contains(TELEGRAM_WEB_APP_JS));
}

#[test]
fn the_public_port_is_kept_across_a_restart() {
    let data = tempfile::tempdir().unwrap();
    let first = Daemon::start(data.path(), 0).unwrap();
    let port = first.public_port();
    first.shut_down();
    drop(first);
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    let second = loop {
        match Daemon::start(data.path(), 0) {
            Ok(d) => break d,
            Err(_) if std::time::Instant::now() < deadline => std::thread::sleep(Duration::from_millis(200)),
            Err(e) => panic!("{e}"),
        }
    };
    assert_eq!(second.public_port(), port);
}
