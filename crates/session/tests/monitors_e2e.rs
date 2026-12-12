//! CON-235 M2 (journal#2596): end-to-end tests for `monitor_start`, `monitor_stop`, `monitor_list`
//! over the daemon conversation host (Planning Pipeline refusal, callback delivery waking an idle
//! session, list & stop).

use std::sync::Arc;
use std::time::{Duration, Instant};

use harness_session::*;
use serde_json::{Value, json};

mod common;
use common::*;

fn wait_for(secs: u64, mut ok: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + Duration::from_secs(secs);
    while !ok() {
        if Instant::now() > end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(80));
    }
    true
}

#[test]
fn monitor_tools_refuse_in_plan_mode_and_wake_session_with_callback() {
    use harness_session::remote::{DaemonHost, MakeHost};
    let data = temp_dir("monitors-e2e-data");
    let root = temp_dir("monitors-e2e-app");
    let daemon = harness_daemon::Daemon::start(std::path::Path::new(&data), 0).unwrap();
    let make_host: MakeHost = Arc::new(|_, note, reload| Host { note, plugins: Arc::new(|| json!({})), reload, environment: None, window: None, choices: Default::default() });
    daemon.host_conversations(DaemonHost::new(std::path::Path::new(&data), make_host));
    let client = harness_daemon::client::Client::find(std::path::Path::new(&data)).unwrap();
    assert!(wait_for(5, || client.current()));

    let turns: Vec<String> = (0..6).map(|i| anthropic_turn(None, &format!("Ack {i}."))).collect();
    let (url, seen) = fake_endpoint(turns);
    let op = |op: Value| -> Result<Value, String> {
        let mut op = op;
        op["window"] = json!("conv-mon");
        let (status, reply) = client.request("POST", "/conversations", "", &op.to_string()).unwrap();
        if status == 200 { Ok(reply) } else { Err(reply["error"].as_str().unwrap_or_default().to_string()) }
    };
    op(json!({"op": "open", "root": root, "settings": settings(&url, "k")})).unwrap();
    op(json!({"op": "prompt", "tab": 1, "text": "hello"})).unwrap();
    assert!(wait_for(15, || !seen.lock().unwrap().is_empty()));

    // Refused in Planning Pipeline.
    op(json!({"op": "mode__plan_enter", "tab": 1})).unwrap();
    let refused = op(json!({
        "op": "monitor_start",
        "tab": 1,
        "command": "echo hi",
        "description": "test",
    }))
    .unwrap_err();
    assert!(refused.contains("Planning Pipeline"), "{refused}");

    // Leave plan mode via tab switch / second tab without plan mode.
    op(json!({"op": "open", "root": root, "settings": settings(&url, "k")})).unwrap();
    op(json!({"op": "prompt", "tab": 2, "text": "hello tab 2"})).unwrap();
    assert!(wait_for(15, || seen.lock().unwrap().len() >= 2));

    let cmd = "echo monitor-ready";
    let started = op(json!({
        "op": "monitor_start",
        "tab": 2,
        "command": cmd,
        "description": "emit ready",
        "name": "ci",
        "timeout_secs": 15,
    }))
    .unwrap();
    assert_eq!(started["status"], "running");
    assert_eq!(started["name"], "ci");

    // Monitor stdout line wakes the idle session as `[callback:monitor:ci]`.
    assert!(
        wait_for(15, || seen.lock().unwrap().iter().any(|r| r.contains("[callback:monitor:ci]") && r.contains("monitor-ready"))),
        "requests: {:?}",
        seen.lock().unwrap()
    );

    // Start a persistent monitor, list it, then stop it.
    let sleep_cmd = if cfg!(windows) { "ping -n 30 127.0.0.1 >nul" } else { "sleep 30" };
    let pers = op(json!({
        "op": "monitor_start",
        "tab": 2,
        "command": sleep_cmd,
        "description": "keep watching",
        "name": "watcher",
        "persistent": true,
    }))
    .unwrap();
    let id = pers["id"].as_str().unwrap().to_string();
    let listed = op(json!({"op": "monitor_list", "tab": 2})).unwrap();
    assert!(listed["active"].as_array().unwrap().iter().any(|m| m["id"] == id), "{listed}");
    let stopped = op(json!({"op": "monitor_stop", "tab": 2, "id": id})).unwrap();
    assert_eq!(stopped["status"], "stopped");
    daemon.shut_down();
}
