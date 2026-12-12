//! CON-236 E2E test: runs a full `Session` turn through the `opencode` delegate (`opencode acp`)
//! against a fake `opencode` executable, verifying `initialize`, `session/new` (stdio MCP servers
//! without `"type"`), `session/set_config_option`, streaming thought/tool/text events, and
//! `BackendSession` persistence in the session log.

#[cfg(unix)]
#[test]
fn opencode_delegate_runs_end_to_end_through_session() {
    use std::os::unix::fs::PermissionsExt;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use harness_api::Event;
    use harness_session::remote::{DaemonHost, MakeHost};
    use harness_session::*;
    use serde_json::{Value, json};

    let base = std::env::temp_dir().join(format!("mt-opencode-e2e-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let data = base.join("data");
    let root = base.join("app");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::create_dir_all(&root).unwrap();
    assert!(std::process::Command::new("git").args(["-C", root.to_str().unwrap(), "init", "-q", "-b", "main"]).status().unwrap().success());

    let fake = base.join("opencode");
    let script = r#"#!/usr/bin/env python3
import json, sys

assert len(sys.argv) > 1 and sys.argv[1] == "acp", f"expected acp, got {sys.argv}"

def send(o):
    sys.stdout.write(json.dumps(o) + "\n")
    sys.stdout.flush()

sid = "oc-e2e-99"
selected_model = None
for line in sys.stdin:
    m = json.loads(line)
    mid = m.get("id")
    method = m.get("method")
    if method == "initialize":
        send({"jsonrpc": "2.0", "id": mid, "result": {"protocolVersion": 1, "agentCapabilities": {}}})
    elif method in ("session/new", "session/resume", "session/fork"):
        servers = m["params"].get("mcpServers", [])
        for srv in servers:
            assert "type" not in srv, f"stdio MCP server must omit type: {srv}"
        sid = m["params"].get("sessionId") or sid
        send({"jsonrpc": "2.0", "id": mid, "result": {"sessionId": sid}})
    elif method == "session/set_config_option":
        assert m["params"]["configId"] == "model"
        selected_model = m["params"]["value"]
        send({"jsonrpc": "2.0", "id": mid, "result": {}})
    elif method in ("session/set_mode", "session/close"):
        send({"jsonrpc": "2.0", "id": mid, "result": {}})
    elif method == "session/prompt":
        send({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": sid, "update": {"sessionUpdate": "agent_thought_chunk", "content": {"type": "text", "text": "checking repo"}}}})
        send({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": sid, "update": {"sessionUpdate": "tool_call", "toolCallId": "t1", "name": "harness_journal_list", "rawInput": {"limit": 1}, "status": "in_progress"}}})
        send({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": sid, "update": {"sessionUpdate": "tool_call_update", "toolCallId": "t1", "name": "harness_journal_list", "status": "completed", "content": [{"type": "content", "content": {"type": "text", "text": "[]"}}]}}})
        send({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": sid, "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": f"OPENCODE_E2E_OK:{selected_model}"}}}})
        send({"jsonrpc": "2.0", "id": mid, "result": {"stopReason": "end_turn", "usage": {"inputTokens": 42, "outputTokens": 11}}})
"#;
    std::fs::write(&fake, script).unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();

    let daemon = harness_daemon::Daemon::start(&data, 0).unwrap();
    let make_host: MakeHost = Arc::new(|_, note, reload| Host {
        note,
        plugins: Arc::new(|| json!({})),
        reload,
        environment: None,
        window: None,
        choices: Default::default(),
    });
    daemon.host_conversations(DaemonHost::new(&data, make_host));
    let client = harness_daemon::client::Client::find(&data).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !client.current() {
        assert!(Instant::now() < deadline, "daemon did not come up");
        std::thread::sleep(Duration::from_millis(50));
    }

    let mut cfg = Settings {
        provider: "opencode".into(),
        model: "opencode/big-pickle".into(),
        ..Default::default()
    };
    cfg.providers.insert(
        "opencode".into(),
        json!({"kind": "opencode", "binary": fake.to_string_lossy(), "permissions": "skip"}),
    );

    let op = |mut body: Value| -> Value {
        body["window"] = json!("oc-win-1");
        let (status, reply) = client.request("POST", "/conversations", "", &body.to_string()).unwrap();
        assert_eq!(status, 200, "{reply}");
        reply
    };

    op(json!({"op": "open", "root": root.to_str().unwrap(), "settings": cfg}));
    op(json!({"op": "prompt", "tab": 1, "text": "ping opencode"}));

    let end = Instant::now() + Duration::from_secs(15);
    let mut events = Vec::new();
    while Instant::now() < end {
        for info in recent(data.to_str().unwrap(), root.to_str().unwrap()) {
            events = read_log(data.to_str().unwrap(), root.to_str().unwrap(), &info.id);
            if events.iter().any(|e| matches!(e.event, Event::TurnFinished { .. })) {
                break;
            }
        }
        if events.iter().any(|e| matches!(e.event, Event::TurnFinished { .. })) {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }

    assert!(events.iter().any(|e| matches!(&e.event, Event::BackendSession { id } if id == "oc-e2e-99")), "expected BackendSession: {events:?}");
    assert!(events.iter().any(|e| matches!(&e.event, Event::ThinkingDelta { text } if text == "checking repo")), "expected ThinkingDelta: {events:?}");
    assert!(events.iter().any(|e| matches!(&e.event, Event::ModelToolCall { call } if call.name == "mcp__harness__journal_list")), "expected normalized MCP tool call: {events:?}");
    assert!(events.iter().any(|e| matches!(&e.event, Event::TextDelta { text } if text.contains("OPENCODE_E2E_OK:opencode/big-pickle"))), "expected reply with selected model: {events:?}");
    assert!(events.iter().any(|e| matches!(e.event, Event::TurnFinished { .. })), "expected TurnFinished: {events:?}");

    daemon.shut_down();
    let _ = std::fs::remove_dir_all(&base);
}
