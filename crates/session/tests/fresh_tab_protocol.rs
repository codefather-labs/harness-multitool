//! CON-223 (journal#2103, decision journal#2475, todo journal#2479): proposing a protocol by user
//! action (`multitool --protocol` or `/protocol` typed first) on a brand-new tab with no prior
//! message validates/fetches the protocol first, creates the tab's session only when valid, and
//! opens the approval card.

use std::sync::Arc;
use std::time::{Duration, Instant};

use harness_session::remote::{DaemonHost, MakeHost};
use harness_session::*;
use serde_json::{Value, json};

mod common;
use common::*;

fn start_daemon(data: &str) -> (Arc<harness_daemon::Daemon>, harness_daemon::client::Client) {
    let daemon = harness_daemon::Daemon::start(std::path::Path::new(data), 0).unwrap();
    let make_host: MakeHost = Arc::new(|_, note, reload| Host {
        note,
        plugins: Arc::new(|| json!({})),
        reload,
        environment: None,
        window: None,
        choices: Default::default(),
    });
    daemon.host_conversations(DaemonHost::new(std::path::Path::new(data), make_host));
    let client = harness_daemon::client::Client::find(std::path::Path::new(data)).unwrap();
    let end = Instant::now() + Duration::from_secs(5);
    while !client.current() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(50));
    }
    (daemon, client)
}

#[test]
fn protocol_on_a_fresh_tab_validates_first_and_starts_its_session_when_valid() {
    let data = temp_dir("fresh-tab-proto-data");
    let root = temp_dir("fresh-tab-proto-app");
    let proto_dir = std::path::Path::new(&root).join(".harness/protocols/ne-mimic");
    std::fs::create_dir_all(&proto_dir).unwrap();
    std::fs::write(
        proto_dir.join("PROTOCOL.md"),
        include_str!("../../../.harness/protocols/ne-mimic/PROTOCOL.md"),
    )
    .unwrap();

    let (daemon, client) = start_daemon(&data);
    let (url, _seen) = fake_endpoint(vec![]);
    let op = |op: Value| -> (u16, Value) {
        let mut op = op;
        op["window"] = json!("win-fresh-proto");
        client.request("POST", "/conversations", "", &op.to_string()).unwrap()
    };
    assert_eq!(op(json!({"op": "open", "root": root, "settings": settings(&url, "k")})).0, 200);

    // 1. Invalid protocol name on a brand-new tab (`tab: 1`): refused without creating an orphan session.
    let (bad_status, bad_reply) = op(json!({"op": "mode__protocol", "tab": 1, "name": "does-not-exist", "by": "user"}));
    assert_eq!(bad_status, 400, "{bad_reply}");
    assert!(bad_reply.to_string().contains("no protocol"), "{bad_reply}");
    let (_, sess_after_bad) = op(json!({"op": "session_of", "tab": 1}));
    assert!(sess_after_bad["session"].is_null(), "bad protocol must not create an orphan session: {sess_after_bad}");

    // 2. Valid protocol (`ne-mimic`) on the still-fresh tab (`tab: 1`): auto-starts the session and shows the approval card.
    let (ok_status, ok_reply) = op(json!({"op": "mode__protocol", "tab": 1, "name": ".harness/protocols/ne-mimic/PROTOCOL.md", "by": "user"}));
    assert_eq!(ok_status, 200, "{ok_reply}");
    let (_, sess_after_ok) = op(json!({"op": "session_of", "tab": 1}));
    assert!(sess_after_ok["session"].as_str().is_some_and(|s| !s.is_empty()), "{sess_after_ok}");

    let events = client.conversation_events("win-fresh-proto", 0).unwrap_or_default();
    assert!(
        events.iter().any(|e| e["event"]["kind"] == "ask" && e["event"]["call"]["name"] == "mode__protocol"),
        "approval card event must be emitted on the fresh tab: {events:?}"
    );
    daemon.shut_down();
}
