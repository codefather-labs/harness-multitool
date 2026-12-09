//! CON-226 as amended (journal#2371, todos journal#2372 to journal#2374): pipeline is a mode. A
//! plan made in Plan + Pipeline is checked at its exit, and its approval switches the session to
//! Debug + Pipeline and starts the pipeline by the harness; each verification closes its todo and
//! brings the next; after the last one the session is back in normal mode.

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

/// A task implemented and verified: the verification is all the agent writes.
fn verify(client: &harness_daemon::client::Client, root: &str, todo: u64) {
    let made = add(client, root, &format!("Implements journal#{todo}: done."), &["unverified"]);
    memory(client, root, json!({"op": "journal_add", "entry": {"body": format!("Verifies journal#{made}: the test passed, run once on this machine."), "category": "update", "tags": ["t"], "flags": ["verified"], "salience": null, "feature": null, "proofs": ["cargo test: ok"]}}));
}

fn node(client: &harness_daemon::client::Client, root: &str, map: u64, kind: &str, text: &str, after: u64, refs: &[u64]) -> u64 {
    let read = memory(client, root, json!({"op": "map_add", "map": map, "node": {"text": text, "kind": kind, "parent": null, "after": after, "label": "", "refs": refs}}));
    read["nodes"].as_array().unwrap().iter().filter_map(|n| n["id"].as_u64()).max().unwrap()
}

#[test]
fn plan_and_pipeline_then_debug_and_pipeline_then_normal() {
    let data = temp_dir("pipeline-modes-data");
    let root = temp_dir("pipeline-modes-app");
    git(&root, &["init", "-q", "-b", "main"]);
    let (_daemon, client) = start(&data);

    // What the plan made: two todos, its chain chart, a mind map and a second chart to draw in.
    let todos: Vec<u64> = (1..=2).map(|k| add(&client, &root, &format!("Todo {k} of the plan."), &["todo"])).collect();
    let chart = memory(&client, &root, json!({"op": "map_new", "kind": "flowchart", "title": "the plan", "direction": "right"}));
    let (chart, chart_root) = (chart["id"].as_u64().unwrap(), chart["root"].as_u64().unwrap());
    let s = node(&client, &root, chart, "start", "approved", chart_root, &[]);
    let n1 = node(&client, &root, chart, "process", "task 1", s, &[todos[0]]);
    let n2 = node(&client, &root, chart, "process", "task 2", n1, &[todos[1]]);
    node(&client, &root, chart, "end", "done", n2, &[]);
    let mind = memory(&client, &root, json!({"op": "map_new", "kind": "mindmap", "title": "the strategy", "direction": "right"}))["id"].as_u64().unwrap();
    let logic = memory(&client, &root, json!({"op": "map_new", "kind": "flowchart", "title": "the logic", "direction": "down"}))["id"].as_u64().unwrap();
    // A branching chart, for the refusal.
    let bad = memory(&client, &root, json!({"op": "map_new", "kind": "flowchart", "title": "not a chain", "direction": "right"}));
    let (bad, bad_root) = (bad["id"].as_u64().unwrap(), bad["root"].as_u64().unwrap());
    let bs = node(&client, &root, bad, "start", "s", bad_root, &[]);
    node(&client, &root, bad, "process", "a", bs, &[todos[0]]);
    node(&client, &root, bad, "process", "b", bs, &[todos[1]]);

    let mut turns = vec![
        anthropic_turn(Some(("p1", "mode__plan_enter", json!({"pipeline": true}))), ""),
        anthropic_turn(Some(("p1j", "journal_add", json!({"body": "Decision: the plan runs as a pipeline.", "category": "decision", "tags": ["plan"]}))), ""),
        anthropic_turn(Some(("p2", "mindmap_add", json!({"map": mind, "text": "the work", "refs": [todos[0]]}))), ""),
        anthropic_turn(Some(("p3", "flowchart_add", json!({"map": logic, "text": "a branch", "kind": "process"}))), ""),
        anthropic_turn(Some(("p4", "mode__plan_exit", json!({"plan": "two tasks"}))), ""),
        anthropic_turn(Some(("p5", "mode__plan_exit", json!({"plan": "two tasks", "flowchart": bad}))), ""),
        anthropic_turn(Some(("p6", "mode__plan_exit", json!({"plan": "two tasks", "flowchart": chart, "user_said": "go ahead"}))), ""),
        anthropic_turn(Some(("p7", "mode__debug", json!({"on": false}))), "Working."),
    ];
    turns.extend((0..10).map(|i| anthropic_turn(None, &format!("Task work {i}."))));
    let (url, seen) = fake_endpoint(turns);
    let op = |op: Value| {
        let mut op = op;
        op["window"] = json!("conv-1");
        client.request("POST", "/conversations", "", &op.to_string()).unwrap().1
    };
    op(json!({"op": "open", "root": root, "settings": settings(&url, "k")}));
    op(json!({"op": "prompt", "tab": 1, "text": "plan it as a pipeline, then go ahead"}));

    // The session's log, as the window sees it.
    let mut after = 0;
    let mut lines: Vec<String> = Vec::new();
    let mut read = |lines: &mut Vec<String>| {
        for event in client.conversation_events("conv-1", after).unwrap_or_default() {
            after = event["seq"].as_u64().unwrap_or(after);
            if let Some(line) = event["event"]["line"].as_str() {
                lines.push(line.to_string());
            }
        }
    };
    let result_of = |lines: &[String], id: &str| -> Option<String> {
        lines.iter().filter_map(|l| serde_json::from_str::<Value>(l).ok()).find(|l| l["event"] == "tool_result" && l["id"] == id).map(|l| l["output"].as_str().unwrap_or_default().to_string())
    };
    assert!(wait_for("the plan approved", 30, || {
        read(&mut lines);
        result_of(&lines, "p7").is_some()
    }), "{}", lines.join("\n"));
    let all = lines.join("\n");
    assert!(all.contains(r#""pipeline_mode""#) && all.contains(r#""by":"agent""#), "plan + pipeline entered: {all}");
    assert!(result_of(&lines, "p4").unwrap().contains("name the plan's chart in flowchart"), "no chart named");
    assert!(result_of(&lines, "p5").unwrap().contains("not a chain"), "a branching chart: {:?}", result_of(&lines, "p5"));
    assert!(result_of(&lines, "p6").unwrap().contains("debug and pipeline mode are on"), "approved: {:?}", result_of(&lines, "p6"));
    assert!(all.contains(r#""by":"approved""#) && all.contains(&format!(r#""flowchart":{chart}"#)), "debug + pipeline names the chart");
    assert!(result_of(&lines, "p7").unwrap().contains("debug stays on"), "debug cannot be switched off while the pipeline runs");

    // The harness started the pipeline and gave the agent task 1.
    assert!(wait_for("task 1 given", 20, || seen.lock().unwrap().iter().any(|r| r.contains("[callback:pipeline:plan]") && r.contains(&format!("journal#{}", todos[0])))));
    let kept = harness_daemon::plan_pipeline::load(std::path::Path::new(&data));
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert_eq!(kept[0].current().map(|t| t.todo), Some(todos[0]));

    // Each verification closes its todo and brings the next.
    verify(&client, &root, todos[0]);
    assert_ne!(memory(&client, &root, json!({"op": "journal_get", "id": todos[0]}))["open"], json!(true), "closed by its verification");
    assert!(wait_for("task 2 given", 20, || seen.lock().unwrap().iter().any(|r| r.contains("[callback:pipeline:plan]") && r.contains(&format!("journal#{}", todos[1])))));

    // The last one: back to normal mode, the window stays (no exit_at_end).
    verify(&client, &root, todos[1]);
    assert!(wait_for("normal mode", 20, || {
        read(&mut lines);
        let all = lines.join("\n");
        all.contains(r#""by":"done""#) && lines.iter().any(|l| l.contains(r#""step_debug""#) && l.contains(r#""on":false"#))
    }), "{:?} {}", harness_daemon::plan_pipeline::load(std::path::Path::new(&data)), lines.iter().filter(|l| l.contains("mode") || l.contains("debug") || l.contains("callback")).map(|l| l.chars().take(250).collect::<String>()).collect::<Vec<_>>().join("\n"));
    let kept = harness_daemon::plan_pipeline::load(std::path::Path::new(&data));
    assert!(kept[0].current().is_none(), "{kept:?}");
}

/// The delegate's way (its mode server's ops), approved by the person's words or on Telegram: the
/// same switch to Debug + Pipeline, and the same start by the harness.
#[test]
fn a_delegates_pipeline_plan_approved_in_words_or_on_telegram_starts_the_pipeline() {
    use harness_session::remote::{DaemonHost, MakeHost};
    // A step that never returns fails the run, naming the step, instead of hanging the CI job
    // (it hung on windows-latest, journal#2390): printed past the test harness's capture.
    let step = Arc::new(std::sync::Mutex::new(String::from("start")));
    {
        let step = step.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(120));
            use std::io::Write;
            let _ = writeln!(std::io::stderr(), "plan_pipeline_modes: stuck at step '{}'", step.lock().unwrap());
            std::process::exit(101);
        });
    }
    let at = |name: String| *step.lock().unwrap() = name;
    for telegram in [false, true] {
        at(format!("telegram {telegram}: daemon start"));
        let data = temp_dir(if telegram { "pipeline-modes-tg-data" } else { "pipeline-modes-dg-data" });
        let root = temp_dir(if telegram { "pipeline-modes-tg-app" } else { "pipeline-modes-dg-app" });
        git(&root, &["init", "-q", "-b", "main"]);
        let daemon = harness_daemon::Daemon::start(std::path::Path::new(&data), 0).unwrap();
        let make_host: MakeHost = Arc::new(|_, note, reload| Host { note, plugins: Arc::new(|| json!({})), reload, environment: None, window: None, choices: Default::default() });
        let host = DaemonHost::new(std::path::Path::new(&data), make_host);
        daemon.host_conversations(host.clone());
        let client = harness_daemon::client::Client::find(std::path::Path::new(&data)).unwrap();
        assert!(wait_for("the daemon", 5, || client.current()));

        at(format!("telegram {telegram}: journal and chart"));
        let todo = add(&client, &root, "The only todo of the plan.", &["todo"]);
        let chart = memory(&client, &root, json!({"op": "map_new", "kind": "flowchart", "title": "the plan", "direction": "right"}));
        let (chart, chart_root) = (chart["id"].as_u64().unwrap(), chart["root"].as_u64().unwrap());
        let s = node(&client, &root, chart, "start", "approved", chart_root, &[]);
        let n1 = node(&client, &root, chart, "process", "task", s, &[todo]);
        node(&client, &root, chart, "end", "done", n1, &[]);

        let mut turns = vec![
            anthropic_turn(None, "Hello."),
            anthropic_turn(Some(("d1", "journal_add", json!({"body": "Decision: one task, as a pipeline.", "category": "decision", "tags": ["plan"]}))), ""),
            anthropic_turn(Some(("d2", "mindmap_new", json!({"title": "strategy"}))), ""),
            anthropic_turn(Some(("d3", "flowchart_new", json!({"title": "logic"}))), ""),
            anthropic_turn(Some(("d4", "mindmap_add", json!({"map": chart + 1, "text": "the work", "refs": [todo]}))), ""),
            anthropic_turn(Some(("d5", "flowchart_add", json!({"map": chart + 2, "text": "a branch", "kind": "process"}))), "Planned."),
        ];
        turns.extend((0..6).map(|i| anthropic_turn(None, &format!("Work {i}."))));
        let (url, seen) = fake_endpoint(turns);
        let op = |op: Value| -> Result<Value, String> {
            let mut op = op;
            op["window"] = json!("conv-1");
            let (status, reply) = client.request("POST", "/conversations", "", &op.to_string()).unwrap();
            if status == 200 { Ok(reply) } else { Err(reply["error"].as_str().unwrap_or_default().to_string()) }
        };
        at(format!("telegram {telegram}: open"));
        op(json!({"op": "open", "root": root, "settings": settings(&url, "k")})).unwrap();
        op(json!({"op": "prompt", "tab": 1, "text": "hi"})).unwrap();
        assert!(wait_for("the first turn", 15, || seen.lock().unwrap().len() == 1));
        at(format!("telegram {telegram}: plan_enter"));
        let entered = op(json!({"op": "mode__plan_enter", "tab": 1, "pipeline": true})).unwrap();
        assert!(entered.to_string().contains("Plan + Pipeline"), "{entered}");
        at(format!("telegram {telegram}: the plan prompt"));
        op(json!({"op": "prompt", "tab": 1, "text": "plan it as a pipeline, go ahead"})).unwrap();
        assert!(wait_for("the plan's calls", 20, || seen.lock().unwrap().len() >= 6));
        std::thread::sleep(Duration::from_millis(500));
        // A pipeline plan with no chart is refused; with it, approved.
        at(format!("telegram {telegram}: plan_exit without a chart"));
        let refused = op(json!({"op": "mode__plan_exit", "tab": 1, "plan": "one task"})).unwrap_err();
        assert!(refused.contains("flowchart"), "{refused}");
        at(format!("telegram {telegram}: plan_exit with the chart"));
        if telegram {
            let asked = op(json!({"op": "mode__plan_exit", "tab": 1, "plan": "one task", "flowchart": chart})).unwrap_err();
            assert!(asked.contains("Only the user approves"), "{asked}");
            let session = harness_daemon::ConversationHost::open_sessions(&*host).into_iter().next().expect("open").id;
            harness_daemon::ConversationHost::approve_plan(&*host, &session, true).unwrap();
        } else {
            let approved = op(json!({"op": "mode__plan_exit", "tab": 1, "plan": "one task", "flowchart": chart, "user_said": "go ahead"})).unwrap();
            assert!(approved.to_string().contains("debug and pipeline mode are on"), "{approved}");
        }
        at(format!("telegram {telegram}: the pipeline start"));
        assert!(
            wait_for("the pipeline started by the harness", 20, || harness_daemon::plan_pipeline::load(std::path::Path::new(&data)).iter().any(|p| p.map == chart && p.current().map(|t| t.todo) == Some(todo))),
            "telegram: {telegram}"
        );
        assert!(wait_for("task 1 given", 20, || seen.lock().unwrap().iter().any(|r| r.contains("[callback:pipeline:plan]") && r.contains(&format!("journal#{todo}")))));
        // Debug stays on while it runs.
        at(format!("telegram {telegram}: debug off"));
        let kept_on = op(json!({"op": "mode__debug", "tab": 1, "on": false})).unwrap_err();
        assert!(kept_on.contains("debug stays on"), "{kept_on}");
        at(format!("telegram {telegram}: shut_down"));
        daemon.shut_down();
    }
    at("done".into());
}
