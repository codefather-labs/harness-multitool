//! journal#2377: a delegate's mode__plan_exit takes a plan that brought an existing mind map and
//! flowchart up to date (mindmap_add, flowchart_add), as the native loop does (CON-196, W-37), and
//! still refuses one that touched no map or chart.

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
        std::thread::sleep(Duration::from_millis(100));
    }
    true
}

#[test]
fn a_delegates_plan_may_update_existing_maps_instead_of_making_new_ones() {
    use harness_session::remote::{DaemonHost, MakeHost};
    let data = temp_dir("delegate-plan-maps-data");
    let root = temp_dir("delegate-plan-maps-app");
    assert!(std::process::Command::new("git").args(["-C", &root, "init", "-q", "-b", "main"]).status().unwrap().success());
    let daemon = harness_daemon::Daemon::start(std::path::Path::new(&data), 0).unwrap();
    let make_host: MakeHost = Arc::new(|_, note, reload| Host { note, plugins: Arc::new(|| json!({})), reload, environment: None, window: None, choices: Default::default() });
    daemon.host_conversations(DaemonHost::new(std::path::Path::new(&data), make_host));
    let client = harness_daemon::client::Client::find(std::path::Path::new(&data)).unwrap();
    assert!(wait_for(5, || client.current()));
    let memory = |call: Value| -> Value {
        let (status, reply) = client.request("POST", "/memory", "", &json!({"root": root, "owner": "t", "call": call}).to_string()).unwrap();
        assert_eq!(status, 200, "{reply}");
        reply["result"].clone()
    };
    // What the project knew before: an entry, a mind map and a flowchart.
    let old = memory(json!({"op": "journal_add", "entry": {"body": "Decision: the parser reads TOML.", "category": "decision", "tags": ["parser"], "flags": [], "salience": null, "feature": null}}))["id"].as_u64().unwrap();
    let mind = memory(json!({"op": "map_new", "kind": "mindmap", "title": "the parser", "direction": "right"}))["id"].as_u64().unwrap();
    let chart = memory(json!({"op": "map_new", "kind": "flowchart", "title": "a parse", "direction": "down"}));
    let (chart, chart_root) = (chart["id"].as_u64().unwrap(), chart["root"].as_u64().unwrap());
    let plan_todo = memory(json!({"op": "journal_add", "entry": {"body": "Todo: YAML support.", "category": "todo", "tags": ["parser"], "flags": ["todo"], "salience": null, "feature": null}}))["id"].as_u64().unwrap();
    let s = memory(json!({"op": "map_add", "map": chart, "node": {"text": "approved", "kind": "start", "parent": null, "after": chart_root, "label": "", "refs": []}}))["nodes"].as_array().unwrap().iter().filter_map(|n| n["id"].as_u64()).max().unwrap();
    let n1 = memory(json!({"op": "map_add", "map": chart, "node": {"text": "yaml", "kind": "process", "parent": null, "after": s, "label": "", "refs": [plan_todo]}}))["nodes"].as_array().unwrap().iter().filter_map(|n| n["id"].as_u64()).max().unwrap();
    memory(json!({"op": "map_add", "map": chart, "node": {"text": "done", "kind": "end", "parent": null, "after": n1, "label": "", "refs": []}}));
    let logic = memory(json!({"op": "map_new", "kind": "flowchart", "title": "logic", "direction": "down"}))["id"].as_u64().unwrap();

    let mut turns = vec![
        anthropic_turn(None, "Hello."),
        anthropic_turn(Some(("u1", "journal_add", json!({"body": "Todo: the parser reads YAML too.", "category": "todo", "tags": ["parser"], "flags": ["todo"]}))), ""),
        anthropic_turn(Some(("u2", "mindmap_add", json!({"map": mind, "text": "YAML as well", "refs": [old]}))), ""),
        anthropic_turn(Some(("u3", "flowchart_add", json!({"map": logic, "text": "a YAML file", "kind": "process"}))), "Planned."),
    ];
    turns.extend((0..4).map(|i| anthropic_turn(None, &format!("Work {i}."))));
    let (url, seen) = fake_endpoint(turns);
    let op = |op: Value| -> Result<Value, String> {
        let mut op = op;
        op["window"] = json!("conv-1");
        let (status, reply) = client.request("POST", "/conversations", "", &op.to_string()).unwrap();
        if status == 200 { Ok(reply) } else { Err(reply["error"].as_str().unwrap_or_default().to_string()) }
    };
    op(json!({"op": "open", "root": root, "settings": settings(&url, "k")})).unwrap();
    op(json!({"op": "prompt", "tab": 1, "text": "hi"})).unwrap();
    assert!(wait_for(15, || seen.lock().unwrap().len() == 1));
    op(json!({"op": "mode__plan_enter", "tab": 1})).unwrap();
    // Nothing recorded yet: refused, naming what is missing.
    let refused = op(json!({"op": "mode__plan_exit", "tab": 1, "plan": "YAML too"})).unwrap_err();
    assert!(refused.contains("journal_add"), "{refused}");
    op(json!({"op": "prompt", "tab": 1, "text": "plan YAML, go ahead"})).unwrap();
    assert!(wait_for(20, || seen.lock().unwrap().len() >= 4));
    std::thread::sleep(Duration::from_millis(500));
    let approved = op(json!({"op": "mode__plan_exit", "tab": 1, "plan": "YAML too", "flowchart": chart, "user_said": "go ahead"}));
    assert!(approved.as_ref().is_ok_and(|a| a.to_string().contains("approved the plan")), "the existing maps brought up to date count: {approved:?}");
    daemon.shut_down();
}
