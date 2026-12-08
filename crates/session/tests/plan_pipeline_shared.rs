//! CON-226 (journal#2300, todo journal#2302 point 6): a plan pipeline in a project bound to a shared
//! daemon (CON-225 as amended). Its todos and chart are on the shared daemon; a close forwarded
//! there moves the pipeline on this machine, and the next task wakes the session.

use std::sync::Arc;
use std::time::{Duration, Instant};

use harness_session::*;
use serde_json::{Value, json};

mod common;
use common::*;

const REMOTE: &str = "git@example.com:team/app.git";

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

#[test]
fn a_close_forwarded_to_the_shared_daemon_moves_the_local_pipeline_on() {
    use harness_session::remote::{DaemonHost, MakeHost};
    let shared = temp_dir("plan-shared");
    let shared_path = std::path::Path::new(&shared);
    let mut members = harness_daemon::members::Members::load(shared_path);
    let token = members.add("alice", false, 1).unwrap();
    members.save(shared_path).unwrap();
    harness_daemon::team::add_project(shared_path, REMOTE).unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    // SAFETY: before any daemon starts; this test binary has this one test.
    unsafe { std::env::set_var("MULTITOOL_REMOTE_PORT", port.to_string()) };
    let _server = harness_daemon::Daemon::start(shared_path, 0).unwrap();
    let url = format!("http://127.0.0.1:{port}");

    let data = temp_dir("plan-shared-alice");
    let daemon = harness_daemon::Daemon::start(std::path::Path::new(&data), 0).unwrap();
    let make_host: MakeHost = Arc::new(|_, note, reload| Host { note, plugins: Arc::new(|| json!({})), reload, environment: None, window: None, choices: Default::default() });
    daemon.host_conversations(DaemonHost::new(std::path::Path::new(&data), make_host));
    let client = harness_daemon::client::Client::find(std::path::Path::new(&data)).unwrap();
    let root = temp_dir("plan-shared-app");
    for args in [&["init", "-q", "-b", "main"][..], &["remote", "add", "origin", REMOTE][..]] {
        assert!(std::process::Command::new("git").arg("-C").arg(&root).args(args).status().unwrap().success());
    }
    let (status, reg) = client.request("POST", "/register", "", &json!({"root": root, "shared": {"url": url, "token": token}}).to_string()).unwrap();
    assert_eq!((status, reg["shared"]["remote"].as_str()), (200, Some("example.com/team/app")), "{reg}");

    let memory = |call: Value| -> Value {
        let (status, reply) = client.request("POST", "/memory", "", &json!({"root": root, "owner": "t", "call": call}).to_string()).unwrap();
        assert_eq!(status, 200, "{call}: {reply}");
        reply["result"].clone()
    };
    let add = |body: &str, flags: &[&str]| memory(json!({"op": "journal_add", "entry": {"body": body, "category": "update", "tags": ["t"], "flags": flags, "salience": null, "feature": null}}))["id"].as_u64().unwrap();
    let todos = [add("Todo 1.", &["todo"]), add("Todo 2.", &["todo"])];
    let map = memory(json!({"op": "map_new", "kind": "flowchart", "title": "the plan", "direction": "right"}));
    let (map, map_root) = (map["id"].as_u64().unwrap(), map["root"].as_u64().unwrap());
    let node = |kind: &str, after: u64, refs: &[u64]| -> u64 {
        let read = memory(json!({"op": "map_add", "map": map, "node": {"text": kind, "kind": kind, "parent": null, "after": after, "label": "", "refs": refs}}));
        read["nodes"].as_array().unwrap().iter().filter_map(|n| n["id"].as_u64()).max().unwrap()
    };
    let s = node("start", map_root, &[]);
    let n1 = node("process", s, &[todos[0]]);
    let n2 = node("process", n1, &[todos[1]]);
    node("end", n2, &[]);
    // Nothing of it is in this machine's journals: it is the shared daemon's.
    assert!(!std::path::Path::new(&data).join("journals").exists() || std::fs::read_dir(std::path::Path::new(&data).join("journals")).unwrap().next().is_none());

    let (model, seen) = fake_endpoint((0..6).map(|i| anthropic_turn(None, &format!("Working {i}."))).collect());
    let op = |op: Value| {
        let mut op = op;
        op["window"] = json!("conv-1");
        client.request("POST", "/conversations", "", &op.to_string()).unwrap().1
    };
    op(json!({"op": "open", "root": root, "settings": settings(&model, "k")}));
    op(json!({"op": "prompt", "tab": 1, "text": "hi"}));
    assert!(wait_for("the first turn", 15, || seen.lock().unwrap().len() == 1));
    let started = op(json!({"op": "plan_pipeline_start", "tab": 1, "root": root, "flowchart": map}));
    assert_eq!(started["started"], json!(map), "the chart read from the shared daemon: {started}");

    let made = add(&format!("Implements journal#{}: done.", todos[0]), &["unverified"]);
    memory(json!({"op": "journal_add", "entry": {"body": format!("Verifies journal#{made}: the test passed, run once on this machine."), "category": "update", "tags": ["t"], "flags": ["verified"], "salience": null, "feature": null, "proofs": ["cargo test: ok"]}}));
    // The verification closes the todo by itself (CON-226 as amended), through the shared daemon.
    assert_ne!(memory(json!({"op": "journal_get", "id": todos[0]}))["open"], json!(true), "closed by its verification");
    assert!(wait_for("the wake with task 2", 20, || seen.lock().unwrap().iter().any(|r| r.contains("[callback:pipeline:plan]") && r.contains(&format!("journal#{}", todos[1])))));
    // Task 1's node is done on the shared daemon's chart.
    let chart = memory(json!({"op": "map_read", "map": map}));
    assert!(chart["nodes"].as_array().unwrap().iter().any(|n| n["id"] == n1 && n["state"] == "done"), "{chart}");
}
