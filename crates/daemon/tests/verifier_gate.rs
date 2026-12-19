//! Integration tests for CON-244: Optional Terminal Verifier-Subagent Gate & Harness-Enforced
//! A2A Review/Rework State Machine.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use harness_api::{JournalEntry, MapKind, MemoryOp, NewMapNode};
use harness_daemon::client::Client;
use harness_daemon::memory::{Call, Request};
use harness_daemon::{ConversationHost, Daemon};
use serde_json::{Value, json};

#[derive(Default)]
struct MockHostState {
    delivered: Vec<(String, String, String)>,
    spawned: Vec<(String, String, u64, String)>,
    ended_pipelines: Vec<String>,
    closed_sessions: Vec<String>,
}

struct MockHost {
    state: Arc<Mutex<MockHostState>>,
}

impl ConversationHost for MockHost {
    fn op(&self, _id: &str, _op: &Value) -> Result<Value, String> {
        Ok(json!({}))
    }
    fn events(&self, _id: &str, _after: u64, _wait: Duration) -> Vec<Value> {
        Vec::new()
    }
    fn stats(&self) -> Value {
        json!({})
    }
    fn close(&self, _only_if_idle: bool) -> bool {
        true
    }
    fn session_of(&self, _window: &str, tab: u64) -> Option<String> {
        match tab {
            1 => Some("sess-impl".into()),
            2 => Some("sess-verifier".into()),
            _ => None,
        }
    }
    fn deliver_to(&self, session: &str, label: &str, text: &str) -> bool {
        self.state.lock().unwrap().delivered.push((session.into(), label.into(), text.into()));
        true
    }
    fn pipeline_end(&self, session: &str) -> bool {
        self.state.lock().unwrap().ended_pipelines.push(session.into());
        true
    }
    fn spawn_verifier(
        &self,
        implementer_session: &str,
        nick: &str,
        task: u64,
        _adapter: Option<&str>,
        _model: Option<&str>,
        prompt: &str,
    ) -> Option<String> {
        self.state.lock().unwrap().spawned.push((implementer_session.into(), nick.into(), task, prompt.into()));
        Some("sess-verifier".into())
    }
    fn close_session(&self, session: &str) -> bool {
        self.state.lock().unwrap().closed_sessions.push(session.into());
        true
    }
}

fn mem(client: &Client, root: &str, tab: u64, call: Call) -> Result<Value, String> {
    client
        .memory(&Request {
            root: root.into(),
            owner: "test-agent".into(),
            call,
            window: Some("w1".into()),
            tab: Some(tab),
        })
        .map_err(|e| format!("{e:?}"))
}

fn add_node(client: &Client, root: &str, map: u64, kind: &str, text: &str, after: Option<u64>, refs: Vec<u64>) -> u64 {
    let reply = mem(
        client,
        root,
        1,
        Call::MapAdd {
            map,
            node: NewMapNode { parent: None, kind: kind.into(), text: text.into(), after, label: String::new(), refs },
        },
    )
    .unwrap();
    reply["nodes"].as_array().unwrap().iter().map(|n| n["id"].as_u64().unwrap()).max().unwrap()
}

fn setup_two_task_plan(client: &Client, root: &str) -> (u64, u64, u64) {
    let t1 = mem(
        client,
        root,
        1,
        Call::JournalAdd {
            entry: JournalEntry {
                body: "Todo 1: implement core feature".into(),
                category: "todo".into(),
                tags: vec!["con-244".into()],
                flags: vec!["todo".into()],
                ..Default::default()
            },
        },
    )
    .unwrap()["id"]
        .as_u64()
        .unwrap();
    let t2 = mem(
        client,
        root,
        1,
        Call::JournalAdd {
            entry: JournalEntry {
                body: "Todo 2: terminal Verifier Gate".into(),
                category: "todo".into(),
                tags: vec!["con-244".into(), "verifier".into()],
                flags: vec!["todo".into()],
                ..Default::default()
            },
        },
    )
    .unwrap()["id"]
        .as_u64()
        .unwrap();

    let map = mem(client, root, 1, Call::MapNew { title: "CON-244 test plan".into(), kind: MapKind::Flowchart, direction: Some("right".into()) }).unwrap()["id"].as_u64().unwrap();
    let start = add_node(client, root, map, "start", "Start", None, vec![]);
    let n1 = add_node(client, root, map, "process", "Task 1", Some(start), vec![t1]);
    let n2 = add_node(client, root, map, "process", "Verify Gate", Some(n1), vec![t2]);
    let _end = add_node(client, root, map, "end", "Done", Some(n2), vec![]);
    (map, t1, t2)
}

fn complete_task_with_verifies(client: &Client, root: &str, tab: u64, todo: u64) {
    let imp = mem(
        client,
        root,
        tab,
        Call::JournalAdd {
            entry: JournalEntry {
                body: format!("Implements journal#{todo}: completed core feature implementation cleanly."),
                category: "update".into(),
                tags: vec!["con-244".into()],
                flags: vec!["unverified".into()],
                ..Default::default()
            },
        },
    )
    .unwrap()["id"]
        .as_u64()
        .unwrap();
    mem(
        client,
        root,
        tab,
        Call::JournalAdd {
            entry: JournalEntry {
                body: format!("Verifies journal#{imp}: ran full unit and integration suite, all checks passed with zero failures."),
                category: "verification".into(),
                tags: vec!["con-244".into(), "verified".into()],
                flags: vec!["verified".into()],
                proofs: vec!["cargo test 12/12 passed".into()],
                ..Default::default()
            },
        },
    )
    .unwrap();
}

#[test]
fn implementer_cannot_self_close_or_self_verify_verifier_gate() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("proj");
    std::fs::create_dir_all(&root).unwrap();
    let root_s = root.to_string_lossy().into_owned();

    let state = Arc::new(Mutex::new(MockHostState::default()));
    let daemon = Daemon::start(dir.path(), 0).unwrap();
    daemon.host_conversations(Arc::new(MockHost { state: state.clone() }));
    let client = Client::find(dir.path()).expect("daemon client");

    let (map, t1, t2) = setup_two_task_plan(&client, &root_s);

    // Start pipeline with terminal VerifierGate on t2.
    let started = client
        .conversation_op(&json!({
            "op": "plan_pipeline_start",
            "window": "w1",
            "tab": 1,
            "root": root_s,
            "flowchart": map,
            "verifier": { "protocol": "strict-qa", "criteria": "Zero panics" }
        }))
        .unwrap();
    assert_eq!(started["started"], map);

    // Complete task 1 via real Implements + Verifies -> harness closes t1 and spawns Verifier for t2.
    complete_task_with_verifies(&client, &root_s, 1, t1);
    assert_eq!(state.lock().unwrap().spawned.len(), 1);

    // 1. Implementer tries to directly close t2 -> MUST be rejected (HTTP 403).
    let close_err = mem(&client, &root_s, 1, Call::JournalClose { id: t2, resolution: "self close".into() }).unwrap_err();
    assert!(close_err.contains("Verifier Gate todo"), "unexpected error: {close_err}");

    // 2. Implementer tries to abandon t2 -> MUST be rejected (HTTP 403).
    let abandon_err = mem(
        &client,
        &root_s,
        1,
        Call::More { more: MemoryOp::JournalAbandon { id: t2, resolution: "skip gate".into() } },
    )
    .unwrap_err();
    assert!(abandon_err.contains("Verifier Gate todo"), "unexpected error: {abandon_err}");

    // 3. Implementer tries to call pipeline_verify_approve -> MUST be rejected (HTTP 403).
    let approve_err = client
        .conversation_op(&json!({
            "op": "pipeline_verify_approve",
            "window": "w1",
            "tab": 1,
            "root": root_s,
            "flowchart": map,
            "summary": "LGTM",
            "proof": "self-approved"
        }))
        .unwrap_err();
    assert!(approve_err.contains("only the assigned Verifier"), "unexpected error: {approve_err}");

    // 4. Implementer tries to call pipeline_verify_reject -> MUST be rejected (HTTP 403).
    let reject_err = client
        .conversation_op(&json!({
            "op": "pipeline_verify_reject",
            "window": "w1",
            "tab": 1,
            "root": root_s,
            "flowchart": map,
            "defects": "fake"
        }))
        .unwrap_err();
    assert!(reject_err.contains("only the assigned Verifier"), "unexpected error: {reject_err}");

    // 5. Implementer tries to self-verify via journal_add Verifies -> MUST NOT close t2.
    mem(
        &client,
        &root_s,
        1,
        Call::JournalAdd {
            entry: JournalEntry {
                body: format!("Verifies journal#{t2}: self verified"),
                category: "verification".into(),
                tags: vec!["verified".into()],
                flags: vec!["verified".into()],
                proofs: vec!["self proof".into()],
                ..Default::default()
            },
        },
    )
    .unwrap();
    let t2_after = mem(&client, &root_s, 1, Call::JournalGet { id: t2 }).unwrap();
    assert_eq!(t2_after["open"], true, "Verifier Gate todo must remain open after Implementer self-verify");
    assert!(
        state.lock().unwrap().delivered.iter().any(|(s, l, m)| s == "sess-impl" && l == "pipeline:verify" && m.contains("Self-verification blocked")),
        "Implementer must receive Self-verification blocked warning"
    );

    drop(daemon);
}

#[test]
fn verifier_a2a_reject_resubmit_approve_full_loop() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("proj");
    std::fs::create_dir_all(&root).unwrap();
    let root_s = root.to_string_lossy().into_owned();

    let state = Arc::new(Mutex::new(MockHostState::default()));
    let daemon = Daemon::start(dir.path(), 0).unwrap();
    daemon.host_conversations(Arc::new(MockHost { state: state.clone() }));
    let client = Client::find(dir.path()).expect("daemon client");

    let (map, t1, t2) = setup_two_task_plan(&client, &root_s);

    client
        .conversation_op(&json!({
            "op": "plan_pipeline_start",
            "window": "w1",
            "tab": 1,
            "root": root_s,
            "flowchart": map,
            "verifier": { "protocol": "3d-mesh-qa", "criteria": "Manifold geometry" }
        }))
        .unwrap();

    // Penultimate task closes via real Verifies -> Verifier spawns in sibling tab (Round 1 InReview).
    complete_task_with_verifies(&client, &root_s, 1, t1);
    {
        let st = state.lock().unwrap();
        assert_eq!(st.spawned.len(), 1);
        assert_eq!(st.spawned[0].2, t2);
        assert!(st.spawned[0].3.contains("3d-mesh-qa"));
        assert!(st.spawned[0].3.contains("pipeline_verify_approve"));
    }

    // Round 1: Verifier rejects with structured defects.
    let rej = client
        .conversation_op(&json!({
            "op": "pipeline_verify_reject",
            "window": "w1",
            "tab": 2,
            "root": root_s,
            "flowchart": map,
            "defects": "Non-manifold edge on vertex 42"
        }))
        .unwrap();
    assert_eq!(rej["status"], "rework_requested");
    assert_eq!(rej["round"], 1);

    // Verifier cannot call resubmit (403).
    assert!(client
        .conversation_op(&json!({
            "op": "pipeline_verify_resubmit",
            "window": "w1",
            "tab": 2,
            "root": root_s,
            "flowchart": map,
            "summary": "wrong caller"
        }))
        .is_err());

    // Round 2: Implementer fixes & resubmits.
    let resub = client
        .conversation_op(&json!({
            "op": "pipeline_verify_resubmit",
            "window": "w1",
            "tab": 1,
            "root": root_s,
            "flowchart": map,
            "summary": "Welded vertex 42 and re-ran mesh checks"
        }))
        .unwrap();
    assert_eq!(resub["status"], "in_review");
    assert_eq!(resub["round"], 2);

    // Round 2: Verifier approves via exclusive handle!
    let app = client
        .conversation_op(&json!({
            "op": "pipeline_verify_approve",
            "window": "w1",
            "tab": 2,
            "root": root_s,
            "flowchart": map,
            "summary": "All manifold checks pass",
            "proof": "mesh-check 12/12 green"
        }))
        .unwrap();
    assert_eq!(app["status"], "approved");
    assert_eq!(app["round"], 2);

    // Verify terminal todo closed, pipeline ended, and sibling Verifier tab closed.
    let t2_after = mem(&client, &root_s, 1, Call::JournalGet { id: t2 }).unwrap();
    assert_ne!(t2_after["open"], true, "Verifier Gate todo must be closed after Verifier approval: {t2_after}");
    {
        let st = state.lock().unwrap();
        assert_eq!(st.ended_pipelines, vec!["sess-impl".to_string()]);
        assert_eq!(st.closed_sessions, vec!["sess-verifier".to_string()]);
    }

    drop(daemon);
}
