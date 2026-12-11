//! CON-230 (journal#2270, spec journal#2473, todo journal#2476): `session_exit` closes the agent's
//! own session and window cleanly (`leave = "finish-work"`) without a permission prompt, lets the
//! current turn finish writing its closing summary and `TurnEnd` to `<session>.jsonl`, drops the
//! window from `open_windows()`, and is refused on orchestra slaves and in plan mode.

use std::sync::Arc;
use std::time::{Duration, Instant};

use harness_api::Answer;
use harness_daemon::ConversationHost;
use harness_session::remote::{DaemonHost, MakeHost};
use harness_session::*;
use serde_json::{Value, json};

mod common;
use common::*;

fn start_daemon(data: &str) -> (Arc<harness_daemon::Daemon>, Arc<DaemonHost>, harness_daemon::client::Client) {
    let daemon = harness_daemon::Daemon::start(std::path::Path::new(data), 0).unwrap();
    let make_host: MakeHost = Arc::new(|_, note, reload| Host {
        note,
        plugins: Arc::new(|| json!({})),
        reload,
        environment: None,
        window: None,
        choices: Default::default(),
    });
    let host = DaemonHost::new(std::path::Path::new(data), make_host);
    daemon.host_conversations(host.clone());
    let client = harness_daemon::client::Client::find(std::path::Path::new(data)).unwrap();
    let end = Instant::now() + Duration::from_secs(5);
    while !client.current() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(50));
    }
    (daemon, host, client)
}

fn wait_for(what: &str, secs: u64, mut ok: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + Duration::from_secs(secs);
    while !ok() {
        if Instant::now() > end {
            eprintln!("timed out waiting for {what}");
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    true
}

#[test]
fn session_exit_closes_the_window_with_no_permission_prompt_and_finishes_the_log() {
    let data = temp_dir("session-exit-data");
    let root = temp_dir("session-exit-app");
    let (daemon, host, client) = start_daemon(&data);

    let (url, seen) = fake_endpoint(vec![
        anthropic_turn(Some(("t1", "session_exit", json!({}))), "Wrapping up."),
        anthropic_turn(None, "Task complete: closing session now."),
    ]);
    let op = |op: Value| -> Value {
        let mut op = op;
        op["window"] = json!("win-exit");
        client.request("POST", "/conversations", "", &op.to_string()).unwrap().1
    };
    op(json!({"op": "open", "root": root, "settings": settings(&url, "k")}));
    op(json!({"op": "prompt", "tab": 1, "text": "Finish the task and close your session."}));

    // The window hears `{kind: "exit", leave: "finish-work"}` with no permission card asked.
    let mut after = 0;
    let mut saw_ask = false;
    let saw_exit = wait_for("exit finish-work event", 15, || {
        let mut found = false;
        for event in client.conversation_events("win-exit", after).unwrap_or_default() {
            after = event["seq"].as_u64().unwrap_or(after);
            if event["event"]["kind"] == "ask" {
                saw_ask = true;
            }
            if event["event"]["kind"] == "exit" && event["event"]["leave"] == "finish-work" {
                found = true;
            }
        }
        found
    });
    assert!(saw_exit, "the window must receive kind=exit leave=finish-work");
    assert!(!saw_ask, "session_exit must not open a permission prompt");

    let session = op(json!({"op": "session_of", "tab": 1}))["session"].as_str().unwrap().to_string();
    // Just like the TUI on `exit_asked()`, the window closes itself with `leave: "finish-work"`.
    op(json!({"op": "close", "leave": "finish-work"}));

    // Both model turns finish cleanly, the window is gone from `open_windows()`, and the session
    // log holds the tool result, the final summary text, and `turn_end`.
    assert!(wait_for("both turns to finish", 15, || seen.lock().unwrap().len() == 2));
    assert!(wait_for("window to drop once turn finishes", 15, || {
        host.open_windows().is_empty() && op(json!({"op": "busy"}))["busy"] == json!(false)
    }));

    let log_dir = harness_daemon::project_dash::sessions_dir(std::path::Path::new(&data), &root);
    let log = std::fs::read_to_string(log_dir.join(format!("{session}.jsonl"))).unwrap();
    assert!(log.contains("Closing: this window will leave once your turn ends."), "{log}");
    assert!(log.contains("Task complete: closing session now."), "{log}");
    assert!(log.contains("\"event\":\"turn_finished\"") && log.contains("\"stop\":\"end_turn\""), "{log}");
    daemon.shut_down();
}

#[test]
fn session_exit_is_refused_in_plan_mode_and_on_orchestra_slaves() {
    let data = temp_dir("session-exit-guards-data");
    let root = temp_dir("session-exit-guards-app");
    let (daemon, _host, client) = start_daemon(&data);

    // 1. Own loop in plan mode: `mode__plan_enter`, then an attempted `session_exit` is refused by
    //    the mode guard without emitting `exit`.
    let (url, seen) = fake_endpoint(vec![
        anthropic_turn(Some(("p1", "mode__plan_enter", json!({}))), "Entering plan mode."),
        anthropic_turn(Some(("p2", "session_exit", json!({}))), "Trying to exit while planning."),
        anthropic_turn(None, "Stayed open because plan mode refused session_exit."),
        // Master tab first prompt (turn index 3), slave tab inbound turn attempting session_exit (4), slave end (5).
        anthropic_turn(None, "Master ready."),
        anthropic_turn(Some(("s1", "session_exit", json!({}))), "Slave trying to exit."),
        anthropic_turn(None, "Slave told to ask its orchestrator."),
    ]);
    let op = |window: &str, op: Value| -> (u16, Value) {
        let mut op = op;
        op["window"] = json!(window);
        client.request("POST", "/conversations", "", &op.to_string()).unwrap()
    };
    op("win-plan", json!({"op": "open", "root": root, "settings": settings(&url, "k")}));
    op("win-plan", json!({"op": "prompt", "tab": 1, "text": "Plan first."}));
    assert!(wait_for("plan mode turn to finish", 15, || seen.lock().unwrap().len() == 3));
    let reqs = seen.lock().unwrap().clone();
    assert!(
        reqs[2].contains("plan mode is on: finish or leave plan mode before closing the session"),
        "third request must carry plan-mode refusal: {}",
        reqs[2]
    );
    let events = client.conversation_events("win-plan", 0).unwrap_or_default();
    assert!(
        !events.iter().any(|e| e["event"]["kind"] == "exit"),
        "refused session_exit must not emit exit: {events:?}"
    );

    // 2. Orchestra slave: both the own-loop engine and `DaemonHost` (`mcp__harness__session_exit`)
    //    refuse `session_exit` and direct the slave to `agent_send` its orchestrator.
    op("win-orch", json!({"op": "open", "root": root, "settings": settings(&url, "k")}));
    op("win-orch", json!({"op": "prompt", "tab": 1, "text": "Start master."}));
    assert!(wait_for("master turn", 15, || seen.lock().unwrap().len() >= 4));

    // Create a todo in the journal so `adopt` has a task id, start tab 2, and adopt it as a slave.
    let (_, added) = client
        .request(
            "POST",
            "/memory",
            "",
            &json!({"root": root, "owner": "master", "call": {"op": "journal_add", "entry": {"body": "Slave task.", "category": "todo", "tags": ["t"], "flags": ["todo"], "salience": null, "feature": null}}}).to_string(),
        )
        .unwrap();
    let task_id = added["result"]["id"].as_u64().unwrap();

    // Start tab 2's session handle via resume/nick or adopt after ensure: `prompt` or `nick` starts a handle?
    // Wait: `adopt` requires tab 2 to have a session (`session_of(tab)` is `Some`). Let's check:
    op("win-orch", json!({"op": "plan", "tab": 2, "on": false}));
    // Direct daemon-level slave refusal check once adopted:
    op("win-orch", json!({"op": "adopt", "tab": 2, "master_tab": 1, "nick": "worker-1", "provider": "anthropic", "model": "claude-sonnet-4-6", "task": task_id}));
    let (status, mcp_refused) = op("win-orch", json!({"op": "session_exit", "tab": 2}));
    assert_ne!(status, 200, "DaemonHost must refuse session_exit on a slave: {mcp_refused}");
    assert!(
        mcp_refused.to_string().contains("ask your orchestrator to close your session with agent_send"),
        "{mcp_refused}"
    );

    assert!(wait_for("slave own-loop refusal turn", 15, || seen.lock().unwrap().len() >= 6));
    let reqs = seen.lock().unwrap().clone();
    assert!(
        reqs[5].contains("ask your orchestrator to close your session with agent_send"),
        "slave own-loop turn must receive orchestrator refusal: {}",
        reqs[5]
    );

    // 3. Local window (`SessionLink::Local`, no daemon): `session_exit` sets `exit_asked()` once `!busy`.
    let local_data = temp_dir("session-exit-local-data");
    let local_root = temp_dir("session-exit-local-app");
    let (local_url, _) = fake_endpoint(vec![
        anthropic_turn(Some(("l1", "session_exit", json!({}))), "Exiting local window."),
        anthropic_turn(None, "Local bye."),
    ]);
    let factory = hermetic_factory(settings(&local_url, "k"), local_root.clone(), std::path::PathBuf::from(&local_data));
    let mut sessions = Sessions::new(factory, local_root);
    let (_, ends, asked) = drive(&mut sessions, &["Close when done."], Answer::Deny);
    assert_eq!(asked, 0, "local session_exit asks no permission");
    assert_eq!(ends.len(), 1);
    let link = harness_session::remote::SessionLink::Local(sessions);
    assert_eq!(link.exit_asked().as_deref(), Some("finish-work"));
    assert_eq!(link.exit_asked(), None, "consumed once");

    daemon.shut_down();
}
