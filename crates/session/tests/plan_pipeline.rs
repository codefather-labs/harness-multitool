//! CON-226 (journal#2300, journal#2305, todo journal#2302): a plan pipeline. A session runs the
//! plan's chain of todos; each todo closed with its verification wakes it with the next, the chart
//! drawn in its window with the current task lit; an abandon pauses it; the last close, with
//! exit_at_end, asks for the report and the window leaves; plan mode refuses a start; a restart of
//! the daemon keeps it.

use std::sync::Arc;
use std::time::{Duration, Instant};

use harness_session::*;
use serde_json::{Value, json};

mod common;
use common::*;

fn git(dir: &str, args: &[&str]) {
    assert!(std::process::Command::new("git").arg("-C").arg(dir).args(args).status().unwrap().success(), "{args:?}");
}

fn start(data: &str) -> (Arc<harness_daemon::Daemon>, harness_daemon::client::Client) {
    use harness_session::remote::{DaemonHost, MakeHost};
    let daemon = harness_daemon::Daemon::start(std::path::Path::new(data), 0).unwrap();
    let make_host: MakeHost = Arc::new(|_, note, reload| Host { note, plugins: Arc::new(|| json!({})), reload, environment: None, window: None, choices: Default::default() });
    daemon.host_conversations(DaemonHost::new(std::path::Path::new(data), make_host));
    let client = harness_daemon::client::Client::find(std::path::Path::new(data)).unwrap();
    let end = Instant::now() + Duration::from_secs(5);
    while !client.current() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(50));
    }
    (daemon, client)
}

fn wait_for(what: &str, secs: u64, mut ok: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + Duration::from_secs(secs);
    while !ok() {
        if Instant::now() > end {
            eprintln!("timed out waiting for {what}");
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    true
}

fn memory(client: &harness_daemon::client::Client, root: &str, call: Value) -> Value {
    let (status, reply) = client.request("POST", "/memory", "", &json!({"root": root, "owner": "t", "call": call}).to_string()).unwrap();
    assert_eq!(status, 200, "{call}: {reply}");
    reply["result"].clone()
}

fn add(client: &harness_daemon::client::Client, root: &str, body: &str, flags: &[&str]) -> u64 {
    memory(client, root, json!({"op": "journal_add", "entry": {"body": body, "category": "update", "tags": ["t"], "flags": flags, "salience": null, "feature": null}}))["id"].as_u64().unwrap()
}

/// A todo's work done and verified: the verification closes a running pipeline's current todo by
/// itself (CON-226 as amended, journal#2369), and that close moves the pipeline on.
fn finish(client: &harness_daemon::client::Client, root: &str, todo: u64) {
    let made = add(client, root, &format!("Implements journal#{todo}: done."), &["unverified"]);
    let proof = json!({"op": "journal_add", "entry": {"body": format!("Verifies journal#{made}: the test passed, run once on this machine."), "category": "update", "tags": ["t"], "flags": ["verified"], "salience": null, "feature": null, "proofs": ["cargo test plan_pipeline: ok"]}});
    memory(client, root, proof);
    let entry = memory(client, root, json!({"op": "journal_get", "id": todo}));
    assert_ne!(entry["open"], json!(true), "the verification closed journal#{todo} by itself: {entry}");
}

fn node(client: &harness_daemon::client::Client, root: &str, map: u64, kind: &str, text: &str, after: u64, refs: &[u64]) -> u64 {
    let read = memory(client, root, json!({"op": "map_add", "map": map, "node": {"text": text, "kind": kind, "parent": null, "after": after, "label": "", "refs": refs}}));
    read["nodes"].as_array().unwrap().iter().filter_map(|n| n["id"].as_u64()).max().unwrap()
}

#[test]
fn a_plan_runs_task_by_task_and_its_window_leaves_at_the_end() {
    let data = temp_dir("plan-pipeline-data");
    let root = temp_dir("plan-pipeline-app");
    git(&root, &["init", "-q", "-b", "main"]);
    let (daemon, client) = start(&data);

    // The plan: three todos, and its chart, a chain of them.
    let todos: Vec<u64> = (1..=3).map(|k| add(&client, &root, &format!("Todo {k} of the plan."), &["todo"])).collect();
    let map = memory(&client, &root, json!({"op": "map_new", "kind": "flowchart", "title": "the plan", "direction": "right"}));
    let (map, map_root) = (map["id"].as_u64().unwrap(), map["root"].as_u64().unwrap());
    let s = node(&client, &root, map, "start", "approved", map_root, &[]);
    let n1 = node(&client, &root, map, "process", "task 1", s, &[todos[0]]);
    let n2 = node(&client, &root, map, "process", "task 2", n1, &[todos[1]]);
    let n3 = node(&client, &root, map, "process", "task 3", n2, &[todos[2]]);
    node(&client, &root, map, "end", "done", n3, &[]);

    // The agent's session, and this window's tab registered so the chart is drawn in it.
    let (url, seen) = fake_endpoint((0..12).map(|i| anthropic_turn(None, &format!("Working {i}."))).collect());
    let op = |window: &str, op: Value| {
        let mut op = op;
        op["window"] = json!(window);
        client.request("POST", "/conversations", "", &op.to_string()).unwrap().1
    };
    op("conv-1", json!({"op": "open", "root": root, "settings": settings(&url, "k")}));
    op("conv-1", json!({"op": "prompt", "tab": 1, "text": "hi"}));
    assert!(wait_for("the first turn", 15, || seen.lock().unwrap().len() == 1));
    let (_, reg) = client.request("POST", "/register", "", &json!({"root": root, "host": "conv-1", "tab": 1}).to_string()).unwrap();
    let tab_window = reg["window"].as_str().unwrap().to_string();
    let flows = client.subscribe("events", &tab_window, 0);
    let next_flow = |secs: u64| -> Option<Value> {
        let end = Instant::now() + Duration::from_secs(secs);
        while Instant::now() < end {
            if let Ok(batch) = flows.recv_timeout(Duration::from_millis(200))
                && let Some(f) = batch.into_iter().find(|e| e["event"]["event"] == "flow")
            {
                return Some(f["event"].clone());
            }
        }
        None
    };
    let tool = |name: &str, input: Value| -> Value {
        let mut input = input;
        input["op"] = json!(name);
        input["tab"] = json!(1);
        input["root"] = json!(root);
        op("conv-1", input)
    };

    // Plan mode refuses a start: a second tab's session in plan mode.
    op("conv-1", json!({"op": "prompt", "tab": 2, "text": "hi"}));
    assert!(wait_for("tab 2's turn", 15, || seen.lock().unwrap().len() == 2));
    op("conv-1", json!({"op": "mode__plan_enter", "tab": 2}));
    let refused = op("conv-1", json!({"op": "plan_pipeline_start", "tab": 2, "root": root, "flowchart": map}));
    assert!(refused.to_string().contains("plan mode is on"), "{refused}");

    // Started: it names the first task, and the chart is drawn with it lit.
    let started = tool("plan_pipeline_start", json!({"flowchart": map, "exit_at_end": true}));
    assert!(started["next"].as_str().unwrap_or_default().contains(&format!("journal#{}", todos[0])), "{started}");
    let flow = next_flow(10).expect("the chart drawn at the start");
    assert_eq!((flow["map"]["id"].as_u64(), flow["node"].as_u64()), (Some(map), Some(n1)), "{flow}");

    // Task 1 closed with its verification: the session is woken with task 2, its node lit, task 1 done.
    finish(&client, &root, todos[0]);
    assert!(wait_for("the wake with task 2", 20, || seen.lock().unwrap().iter().any(|r| r.contains("[callback:pipeline:plan]") && r.contains(&format!("journal#{}", todos[1])))));
    let flow = next_flow(10).expect("the chart drawn after the close");
    assert_eq!(flow["node"].as_u64(), Some(n2), "{flow}");
    assert_eq!(flow["path"], json!([n1]), "task 1 shows done: {flow}");
    let chart = memory(&client, &root, json!({"op": "map_read", "map": map}));
    assert!(chart["nodes"].as_array().unwrap().iter().any(|n| n["id"] == n1 && n["state"] == "done"), "{chart}");

    // Task 2 abandoned: the pipeline pauses and nobody is woken. Reopened as work, the pipeline
    // is resumed at it.
    let before = seen.lock().unwrap().len();
    memory(&client, &root, json!({"op": "more", "more": {"op": "journal_abandon", "id": todos[1], "resolution": "cannot be done"}}));
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(seen.lock().unwrap().len(), before, "a pause wakes nobody");
    let status = tool("plan_pipeline_status", json!({}));
    assert!(status.to_string().contains("paused") && status.to_string().contains("abandoned"), "{status}");
    memory(&client, &root, json!({"op": "more", "more": {"op": "journal_reopen", "id": todos[1], "flags": ["todo"]}}));
    let resumed = tool("plan_pipeline_start", json!({"flowchart": map}));
    assert!(resumed["resumed"] == json!(map) && resumed["next"].as_str().unwrap_or_default().contains(&format!("journal#{}", todos[1])), "{resumed}");

    // A restart of the daemon keeps it: read back, task 2 still current.
    daemon.shut_down();
    let (_daemon, client2) = start(&data);
    let kept = harness_daemon::plan_pipeline::load(std::path::Path::new(&data));
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].current().map(|t| t.todo), Some(todos[1]), "{kept:?}");
    // A close after the restart moves it on.
    finish(&client2, &root, todos[1]);
    let kept = harness_daemon::plan_pipeline::load(std::path::Path::new(&data));
    assert_eq!(kept[0].current().map(|t| t.todo), Some(todos[2]), "{kept:?}");
    let _ = (n3, client2);
}

#[test]
fn the_last_close_asks_for_the_report_and_the_window_leaves() {
    let data = temp_dir("plan-pipeline-end-data");
    let root = temp_dir("plan-pipeline-end-app");
    git(&root, &["init", "-q", "-b", "main"]);
    let (_daemon, client) = start(&data);
    let todo = add(&client, &root, "The only todo.", &["todo"]);
    let map = memory(&client, &root, json!({"op": "map_new", "kind": "flowchart", "title": "the plan", "direction": "right"}));
    let (map, map_root) = (map["id"].as_u64().unwrap(), map["root"].as_u64().unwrap());
    let s = node(&client, &root, map, "start", "approved", map_root, &[]);
    let n1 = node(&client, &root, map, "process", "task", s, &[todo]);
    node(&client, &root, map, "end", "done", n1, &[]);
    let (url, seen) = fake_endpoint((0..6).map(|i| anthropic_turn(None, &format!("Report {i}."))).collect());
    let op = |op: Value| {
        let mut op = op;
        op["window"] = json!("conv-1");
        client.request("POST", "/conversations", "", &op.to_string()).unwrap().1
    };
    op(json!({"op": "open", "root": root, "settings": settings(&url, "k")}));
    op(json!({"op": "prompt", "tab": 1, "text": "hi"}));
    assert!(wait_for("the first turn", 15, || seen.lock().unwrap().len() == 1));
    let started = op(json!({"op": "plan_pipeline_start", "tab": 1, "root": root, "flowchart": map, "exit_at_end": true}));
    assert_eq!(started["started"], json!(map), "{started}");

    finish(&client, &root, todo);
    assert!(wait_for("the report instruction", 20, || seen.lock().unwrap().iter().any(|r| r.contains("[callback:pipeline:plan]") && r.contains("final report"))));
    let mut after = 0;
    let left = wait_for("the window told to leave", 20, || {
        let mut found = false;
        for event in client.conversation_events("conv-1", after).unwrap_or_default() {
            after = event["seq"].as_u64().unwrap_or(after);
            found |= event["event"]["kind"] == "exit" && event["event"]["leave"] == "finish-work";
        }
        found
    });
    assert!(left, "the window leaves once the report's turn ends");
    let kept = harness_daemon::plan_pipeline::load(std::path::Path::new(&data));
    assert!(kept[0].current().is_none() && serde_json::to_string(&kept[0]).unwrap().contains("\"done\""), "{kept:?}");
    // The plan done, a chart whose todo is closed is refused.
    let again = op(json!({"op": "plan_pipeline_start", "tab": 1, "root": root, "flowchart": map}));
    assert!(again.to_string().contains("is not an open todo"), "{again}");
}
