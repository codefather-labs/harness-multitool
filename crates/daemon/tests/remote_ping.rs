//! CON-225 as amended (journal#2216 p.5, todo journal#2219): the daemon pings every member's
//! WebSocket, so a proxy that closes a silent socket (Cloudflare, after 100 s) keeps a quiet window
//! connected. The interval is shortened here with MULTITOOL_REMOTE_PING_SECS.

use std::time::{Duration, Instant};

use harness_daemon::client::Client;
use harness_daemon::members::Members;
use harness_daemon::{Address, Daemon, remote};
use serde_json::json;

#[test]
fn a_quiet_window_is_pinged_and_stays_connected() {
    let data = tempfile::tempdir().unwrap();
    let mut members = Members::load(data.path());
    let token = members.add("alice", false, 1).unwrap();
    members.save(data.path()).unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    // SAFETY: set before the daemon starts; this test binary has this one test.
    unsafe {
        std::env::set_var("MULTITOOL_REMOTE_PORT", port.to_string());
        std::env::set_var("MULTITOOL_REMOTE_PING_SECS", "1");
    }
    let daemon = Daemon::start(data.path(), 0).unwrap();

    // A raw WebSocket client that says hello and then nothing: pings come to it.
    use tungstenite::client::IntoClientRequest;
    let mut request = format!("ws://127.0.0.1:{port}/daemon/ws").into_client_request().unwrap();
    request.headers_mut().insert("authorization", format!("Bearer {token}").parse().unwrap());
    let (mut socket, _) = tungstenite::connect(request).unwrap();
    socket.send(tungstenite::Message::text(json!({"hello": {"protocol": harness_daemon::socket::PROTOCOL, "build": "test", "role": "window"}}).to_string())).unwrap();
    if let tungstenite::stream::MaybeTlsStream::Plain(s) = socket.get_ref() {
        s.set_read_timeout(Some(Duration::from_millis(200))).unwrap();
    }
    let (mut pings, end) = (0, Instant::now() + Duration::from_millis(3500));
    while Instant::now() < end {
        match socket.read() {
            Ok(tungstenite::Message::Ping(_)) => pings += 1,
            Ok(_) => {}
            Err(tungstenite::Error::Io(e)) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
            Err(e) => panic!("the quiet socket was closed: {e}"),
        }
    }
    assert!(pings >= 2, "a ping every second, and this client sent nothing for 3.5 s: {pings}");

    // A window's client through the relay stays connected across three quiet intervals.
    // SAFETY: this test binary has this one test; the relay reads it at once.
    unsafe { std::env::set_var(remote::TOKEN_ENV, &token) };
    let relay = remote::relay(&format!("http://127.0.0.1:{port}")).unwrap();
    let client = Client::new(&Address { socket: Some(relay), ..Address::default() });
    let end = Instant::now() + Duration::from_secs(10);
    while !client.current() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(client.current(), "the relay client connects");
    let pid = client.pid();
    std::thread::sleep(Duration::from_millis(3500));
    assert!(client.current() && client.pid() == pid, "still connected, the same daemon");
    // A member may not read the daemon's stats: the answer, 403, shows the link carries requests.
    let (status, _) = client.request("GET", "/stats", "", "").expect("an answer after the quiet");
    assert_eq!(status, 403);
    daemon.shut_down();
}
