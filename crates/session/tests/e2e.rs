//! The real plugins end to end, against a fake provider endpoint on localhost: real HTTP and SSE
//! through `Net`, a real file edit and a real command through the tools, a real session log.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use harness_api::event as event_kinds;
use harness_api::*;
use harness_session::*;
use serde_json::json;

mod common;
use common::*;


/// A real coding step: the model edits a file, runs a command that sees the change, and answers.
#[test]
fn a_coding_turn_runs_end_to_end_on_the_real_plugins() {
    let root = temp_dir("root");
    let data = temp_dir("data");
    std::fs::write(format!("{root}/a.txt"), "hello world\n").unwrap();
    let (url, seen) = fake_endpoint(vec![
        anthropic_turn(Some(("t1", "read", json!({"path": "a.txt"}))), "Reading."),
        anthropic_turn(Some(("t2", "edit", json!({"path": "a.txt", "old_text": "world", "new_text": "harness"}))), "Editing."),
        anthropic_turn(Some(("t3", "shell", json!({"command": "cat a.txt"}))), "Checking."),
        anthropic_turn(None, "It says hello harness."),
    ]);
    let canary = "sk-canary-0123456789";
    let mut sessions = Sessions::new(hermetic_factory(settings(&url, canary), root.clone(), data.clone().into()), root.clone());
    let (entries, ends, asked) = drive(&mut sessions, &["change it"], Answer::AllowOnce);

    assert_eq!(ends, vec!["AwaitingInput"]);
    assert_eq!(std::fs::read_to_string(format!("{root}/a.txt")).unwrap(), "hello harness\n", "the edit happened");
    assert_eq!(asked, 2, "edit and shell ask, the read inside the project does not");
    let results: Vec<(String, bool)> = entries.iter().filter_map(|e| match &e.event {
        Event::ToolResult { output, is_error, .. } => Some((output.clone(), *is_error)),
        _ => None,
    }).collect();
    assert_eq!(results[0], ("hello world\n".to_string(), false));
    assert_eq!(results[2], ("hello harness\n".to_string(), false));

    // What went over the wire.
    let requests = seen.lock().unwrap();
    assert_eq!(requests.len(), 4);
    let first = &requests[0];
    assert!(first.starts_with("POST /v1/messages"), "{first}");
    let head = first.to_lowercase();
    assert!(head.contains("anthropic-version: 2026-10-21"));
    assert!(head.contains(&format!("x-api-key: {canary}")));
    assert!(head.contains("anthropic-beta: server-side-fallback-2026-07-01"));
    let body: serde_json::Value = serde_json::from_str(first.split("\r\n\r\n").nth(1).unwrap()).unwrap();
    assert_eq!(body["model"], "claude-opus-5-5");
    assert_eq!(body["stream"], true);
    assert_eq!(body["fallbacks"], "default");
    assert_eq!(body["tools"][0]["eager_input_streaming"], true);

    // History replays: thinking blocks unchanged and in place, results as tool_result.
    let last: serde_json::Value = serde_json::from_str(requests[3].split("\r\n\r\n").nth(1).unwrap()).unwrap();
    let assistant = &last["messages"][1]["content"];
    assert_eq!(assistant[0], json!({"type":"thinking","thinking":"","signature":"sig-1"}));
    assert_eq!(assistant[1]["type"], "text");
    assert_eq!(assistant[2]["type"], "tool_use");
    assert_eq!(last["messages"][2]["content"][0]["tool_use_id"], "t1");

    // INV-5, INV-6: the log on disk is complete, replays, and holds no key.
    let slug: String = root.chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
    let dir = format!("{data}/sessions/{}", slug.trim_matches('-'));
    let file = std::fs::read_dir(&dir).unwrap().next().unwrap().unwrap().path();
    let text = std::fs::read_to_string(file).unwrap();
    assert!(!text.contains(canary), "INV-6: the key is not in the log");
    assert_eq!(text.lines().count(), entries.len());
    let stored: Vec<LogEntry> = text.lines().map(|l| harness_api::event::from_line(l).unwrap()).collect();
    assert_eq!(stored, entries);
    let state = SessionState::fold(stored.iter().map(|e| &e.event));
    assert_eq!(state.turns, 4);
    assert_eq!(state.usage.output, 400);
    assert_eq!(state.cost_micro_usd, 4 * (1000 * 4 + 100 * 20), "priced by the table");
}

#[test]
fn a_denied_write_does_not_happen_and_the_model_hears_it() {
    let root = temp_dir("deny");
    let data = temp_dir("deny-data");
    std::fs::write(format!("{root}/a.txt"), "keep\n").unwrap();
    let (url, _) = fake_endpoint(vec![
        anthropic_turn(Some(("t1", "edit", json!({"path": "a.txt", "old_text": "keep", "new_text": "gone"}))), "Editing."),
        anthropic_turn(None, "Fine."),
    ]);
    let mut sessions = Sessions::new(hermetic_factory(settings(&url, "k"), root.clone(), data.into()), root.clone());
    let (entries, _, asked) = drive(&mut sessions, &["try"], Answer::Deny);
    assert_eq!(asked, 1);
    assert_eq!(std::fs::read_to_string(format!("{root}/a.txt")).unwrap(), "keep\n");
    assert!(entries.iter().any(|e| matches!(&e.event, Event::ToolResult { output, is_error: true, .. } if output.contains("denied"))));
}

#[test]
fn an_openai_compatible_endpoint_runs_a_turn_with_a_tool() {
    let root = temp_dir("oai");
    let data = temp_dir("oai-data");
    let chunk = |v: serde_json::Value| format!("data: {v}\n\n");
    let first = [
        chunk(json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c1","function":{"name":"read","arguments":"{\"path\":\"b.txt\"}"}}]},"finish_reason":"tool_calls"}]})),
        chunk(json!({"choices":[],"usage":{"prompt_tokens":5,"completion_tokens":2}})),
        "data: [DONE]\n\n".to_string(),
    ].concat();
    let second = [chunk(json!({"choices":[{"delta":{"content":"done"},"finish_reason":"stop"}]})), "data: [DONE]\n\n".to_string()].concat();
    std::fs::write(format!("{root}/b.txt"), "local\n").unwrap();
    let (url, seen) = fake_endpoint(vec![first, second]);
    let mut s = Settings { provider: "local".into(), model: "qwen".into(), ..Default::default() };
    s.providers.insert("local".into(), json!({"kind": "openai", "base_url": format!("{url}/v1")}));
    s.auth.insert("local".into(), json!({"none": true}));
    let mut sessions = Sessions::new(hermetic_factory(s, root.clone(), data.into()), root);
    let (entries, ends, _) = drive(&mut sessions, &["go"], Answer::Deny);
    assert_eq!(ends, vec!["AwaitingInput"]);
    assert!(entries.iter().any(|e| matches!(&e.event, Event::ToolResult { output, .. } if output == "local\n")));
    let requests = seen.lock().unwrap();
    assert!(requests[0].starts_with("POST /v1/chat/completions"));
    assert!(!requests[0].to_lowercase().contains("authorization:"), "no key, no header");
    assert!(requests[1].contains("\"role\":\"tool\""));
}

#[test]
fn a_missing_key_is_a_clear_message_and_the_session_goes_on_failing_softly() {
    let root = temp_dir("nokey");
    let data = temp_dir("nokey-data");
    let mut s = Settings::default();
    s.auth.insert("anthropic".into(), json!({"env": "HARNESS_E2E_NO_SUCH_VAR"}));
    let mut sessions = Sessions::new(hermetic_factory(s, root.clone(), data.into()), root);
    let (entries, ends, _) = drive(&mut sessions, &["hi"], Answer::Deny);
    assert!(ends[0].contains("no API key for anthropic"), "{ends:?}");
    assert!(entries.iter().any(|e| matches!(&e.event, Event::Error { message, .. } if message.contains("HARNESS_E2E_NO_SUCH_VAR"))));
}

/// INV-3: every built-in tool refuses what it was not granted, even if the loop were to call it.
#[test]
fn no_tool_acts_outside_what_was_granted() {
    use harness_tools_builtin::{Edit, Fetch, Read, Search, Shell};
    let root = temp_dir("escape");
    let marker = format!("{root}/marker");
    std::fs::write(format!("{root}/a.txt"), "secret\n").unwrap();
    let cx = |granted: Vec<Capability>| ToolContext { platform: harness_platform_native::platform(std::path::PathBuf::from(&root)), granted, root: root.clone() };
    let block = |f: std::pin::Pin<Box<dyn std::future::Future<Output = ToolOutput> + '_>>| pollster::block_on(f);
    let cases: Vec<(Box<dyn Tool>, serde_json::Value)> = vec![
        (Box::new(Read), json!({"path": "a.txt"})),
        (Box::new(Edit), json!({"path": "a.txt", "old_text": "", "new_text": "x"})),
        (Box::new(Shell::default()), json!({"command": format!("touch {marker}")})),
        (Box::new(Search), json!({"text": "secret"})),
        (Box::new(Fetch), json!({"url": "http://127.0.0.1:9/x"})),
    ];
    for (tool, input) in &cases {
        let none = cx(vec![]);
        let out = block(tool.execute(input, &none));
        assert!(out.is_error && out.text.contains("not granted"), "{}: {}", tool.spec().name, out.text);
        // A different grant than the call needs does not count either.
        let other = cx(vec![Capability::ReadPath("other".into()), Capability::Command("ls".into())]);
        let out = block(tool.execute(input, &other));
        assert!(out.is_error && out.text.contains("not granted"), "{}: {}", tool.spec().name, out.text);
    }
    assert_eq!(std::fs::read_to_string(format!("{root}/a.txt")).unwrap(), "secret\n");
    assert!(!std::path::Path::new(&marker).exists());
    // The declared capability is what the policy saw: granting it makes the call work.
    let read = Read;
    let needs = read.capabilities(&json!({"path": "a.txt"})).unwrap();
    let granted = cx(needs);
    assert_eq!(block(read.execute(&json!({"path": "a.txt"}), &granted)).text, "secret\n");
}

/// INV-5: a session continues from its log, across a restart of everything.
#[test]
fn a_session_resumes_from_its_log() {
    let root = temp_dir("resume");
    let data = temp_dir("resume-data");
    let (url, seen) = fake_endpoint(vec![anthropic_turn(None, "First answer."), anthropic_turn(None, "Second answer.")]);
    let factory = hermetic_factory(settings(&url, "k"), root.clone(), data.clone().into());

    let mut first = Sessions::new(factory.clone(), root.clone());
    let (before, _, _) = drive(&mut first, &["first question\nwith a second line"], Answer::Deny);
    drop(first);

    let listed = recent(&data, &root);
    assert_eq!(listed.len(), 1);
    assert_eq!((listed[0].title.as_str(), listed[0].model.as_str()), ("first question", "claude-opus-5-5"));
    assert_eq!(read_log(&data, &root, &listed[0].id), before);

    let mut second = Sessions::new(factory, root.clone());
    second.resume(1, &listed[0].id);
    let (after, ends, _) = drive(&mut second, &["second question"], Answer::Deny);
    assert_eq!(ends, vec!["AwaitingInput"]);
    assert_eq!(after[0].seq, before.last().unwrap().seq + 1, "the numbering goes on");

    let body: serde_json::Value = serde_json::from_str(seen.lock().unwrap()[1].split("\r\n\r\n").nth(1).unwrap()).unwrap();
    let messages = body["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 3, "the old history went along");
    assert_eq!(messages[0]["content"][0]["text"], "first question\nwith a second line");

    let all = read_log(&data, &root, &listed[0].id);
    assert_eq!(all.len(), before.len() + after.len());
    assert!(all.iter().enumerate().all(|(i, e)| e.seq == i as u64), "no gap in the log");
    assert_eq!(recent(&data, &root).len(), 1, "still one session");
}

/// A log cut off mid-tool still gives a history the API accepts, and a torn last line is dropped.
#[test]
fn a_log_cut_off_mid_tool_resumes_with_an_interrupted_result() {
    let root = temp_dir("cut");
    let data = temp_dir("cut-data");
    let (url, seen) = fake_endpoint(vec![anthropic_turn(None, "Picking up.")]);
    let factory = hermetic_factory(settings(&url, "k"), root.clone(), data.clone().into());
    let call = ToolCall { id: "t9".into(), name: "shell".into(), input: json!({"command": "sleep 100"}) };
    let log = [
        LogEntry { seq: 0, at_ms: 1, event: Event::UserMessage { text: "go".into() } },
        LogEntry { seq: 1, at_ms: 2, event: Event::TaskState { to: TaskState::Running, reason: None } },
        LogEntry { seq: 2, at_ms: 3, event: Event::ModelToolCall { call: call.clone() } },
        LogEntry { seq: 3, at_ms: 4, event: Event::ToolRequested { call, capabilities: vec![] } },
    ];
    let slug: String = root.chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
    let dir = format!("{data}/sessions/{}", slug.trim_matches('-'));
    std::fs::create_dir_all(&dir).unwrap();
    let mut text: String = log.iter().map(|e| harness_api::event::to_line(e) + "\n").collect();
    text.push_str("{\"seq\":4,\"at_ms");
    std::fs::write(format!("{dir}/old.jsonl"), text).unwrap();
    assert_eq!(read_log(&data, &root, "old").len(), 4);

    let mut sessions = Sessions::new(factory, root);
    sessions.resume(1, "old");
    let (entries, ends, _) = drive(&mut sessions, &["go on"], Answer::Deny);
    assert_eq!(ends, vec!["AwaitingInput"]);
    assert!(matches!(&entries[0].event, Event::ToolResult { id, is_error: true, .. } if id == "t9"));
    let body: serde_json::Value = serde_json::from_str(seen.lock().unwrap()[0].split("\r\n\r\n").nth(1).unwrap()).unwrap();
    assert_eq!(body["messages"][2]["content"][0]["tool_use_id"], "t9");
}

/// CON-177: a log whose last background list names tasks resumes with that list ended, since the
/// process that ran them is gone; one whose list was already empty adds nothing.
#[test]
fn a_resumed_log_ends_the_background_tasks_of_a_gone_process() {
    let task = |id: &str| event_kinds::BackgroundTask { id: id.into(), description: "Run the memory watchdog in the background".into(), kind: "local_bash".into() };
    for (name, lists, ended) in [("stale", vec![vec![task("b1")]], true), ("clean", vec![vec![task("b1")], vec![]], false)] {
        let root = temp_dir(&format!("bg-{name}"));
        let data = temp_dir(&format!("bg-{name}-data"));
        let (url, _seen) = fake_endpoint(vec![anthropic_turn(None, "Back.")]);
        let factory = hermetic_factory(settings(&url, "k"), root.clone(), data.clone().into());
        let mut log = vec![LogEntry { seq: 0, at_ms: 1, event: Event::UserMessage { text: "watch memory".into() } }];
        for tasks in lists {
            log.push(LogEntry { seq: log.len() as u64, at_ms: 2, event: Event::BackgroundTasks { tasks } });
        }
        let slug: String = root.chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
        let dir = format!("{data}/sessions/{}", slug.trim_matches('-'));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(format!("{dir}/old.jsonl"), log.iter().map(|e| harness_api::event::to_line(e) + "\n").collect::<String>()).unwrap();
        let mut sessions = Sessions::new(factory, root.clone());
        sessions.resume(1, "old");
        let (_entries, _, _) = drive(&mut sessions, &["go on"], Answer::Deny);
        let all = read_log(&data, &root, "old");
        let emptied = all.iter().skip(log.len()).any(|e| matches!(&e.event, Event::BackgroundTasks { tasks } if tasks.is_empty()));
        assert_eq!(emptied, ended, "{name}: {:?}", all.iter().skip(log.len()).map(|e| &e.event).collect::<Vec<_>>());
    }
}

/// IF-6: shell hooks add context, veto and fail, each as specified.
#[test]
fn shell_hooks_add_context_veto_and_fail() {
    let hook = |event: &str, command: &str| HookSetting { event: Some(event.into()), command: command.into(), name: Some(format!("{event}.sh")), matcher: None };
    let root = temp_dir("hooks");
    let data = temp_dir("hooks-data");
    std::fs::write(format!("{root}/a.txt"), "x\n").unwrap();
    let (url, seen) = fake_endpoint(vec![
        anthropic_turn(Some(("t1", "read", json!({"path": "a.txt"}))), "Reading."),
        anthropic_turn(Some(("t2", "shell", json!({"command": "echo ran > ran.txt"}))), "Running."),
        anthropic_turn(None, "Done."),
    ]);
    let mut s = settings(&url, "k");
    s.hooks = vec![
        hook("SessionStart", "echo Journal your decisions."),
        // Vetoes the shell tool only: the hook sees the call.
        hook("PreToolUse", if cfg!(windows) {
            r#"echo %HOOK_CALL% | findstr /C:"shell" >nul && (echo no shell today 1>&2 & exit 2)"#
        } else {
            r#"case "$HOOK_CALL" in *'"name":"shell"'*) echo no shell today >&2; exit 2;; esac"#
        }),
        hook("PostToolUse", "exit 7"),
    ];
    let mut sessions = Sessions::new(hermetic_factory(s, root.clone(), data.into()), root.clone());
    let (entries, ends, asked) = drive(&mut sessions, &["go"], Answer::AllowOnce);
    assert_eq!(ends, vec!["AwaitingInput"]);
    assert_eq!(asked, 0, "the veto came before the permission prompt");
    assert!(!std::path::Path::new(&format!("{root}/ran.txt")).exists(), "the vetoed command did not run");

    let requests = seen.lock().unwrap();
    let first: serde_json::Value = serde_json::from_str(requests[0].split("\r\n\r\n").nth(1).unwrap()).unwrap();
    assert!(first["messages"].to_string().contains("Journal your decisions."));
    let third: serde_json::Value = serde_json::from_str(requests[2].split("\r\n\r\n").nth(1).unwrap()).unwrap();
    let results = third["messages"].to_string();
    assert!(results.contains("no shell today"), "the model hears why");

    let outcomes: Vec<&event_kinds::HookOutcome> = entries.iter().filter_map(|e| match &e.event {
        Event::HookRan { outcome, .. } => Some(outcome),
        _ => None,
    }).collect();
    assert!(outcomes.iter().any(|o| matches!(o, event_kinds::HookOutcome::Failed { message } if message.contains("exit 7"))), "{outcomes:?}");
    assert!(outcomes.iter().any(|o| matches!(o, event_kinds::HookOutcome::Blocked { .. })));
    // A hook that does not apply leaves no trace.
    let stop_cards = entries.iter().filter(|e| matches!(&e.event, Event::HookRan { point: event_kinds::HookPointKind::Stop, .. })).count();
    assert_eq!(stop_cards, 0);
    // The failing PostToolUse hook blocked nothing: the read's result still reached the model.
    assert!(third["messages"].to_string().contains("\"x\\n\""));
}

/// IF-7, CON-22: the agent's memory tools reach a real journal and real maps, and every checkout
/// of a repository shares them.
#[test]
fn memory_tools_write_a_real_journal_shared_by_every_checkout() {
    let data = temp_dir("mem-data");
    let git = |root: &str, url: &str| {
        for args in [vec!["init", "-q"], vec!["remote", "add", "origin", url]] {
            let ok = std::process::Command::new("git").arg("-C").arg(root).args(args).status().unwrap().success();
            assert!(ok);
        }
    };
    let (a, b) = (temp_dir("mem-a"), temp_dir("mem-b"));
    git(&a, "git@github.com:acme/app.git");
    git(&b, "https://github.com/acme/app");

    let (url, _) = fake_endpoint(vec![
        anthropic_turn(Some(("t1", "journal_add", json!({"body": "Chose SQLite because readers block.", "category": "decision", "tags": ["sqlite"], "flags": ["important"]}))), "Noting."),
        anthropic_turn(Some(("t2", "flowchart_new", json!({"title": "deploy", "direction": "down"}))), "Charting."),
        anthropic_turn(Some(("t3", "flowchart_add", json!({"map": 1, "text": "build", "kind": "process", "after": 1, "label": "go"}))), "Adding."),
        anthropic_turn(None, "Done."),
        anthropic_turn(Some(("t4", "journal_search", json!({"query": "SQLite"}))), "Looking."),
        anthropic_turn(Some(("t5", "flowchart_show", json!({"map": 1}))), "Showing."),
        anthropic_turn(None, "Found it."),
    ]);
    let mut first = Sessions::new(hermetic_factory(settings(&url, "k"), a.clone(), data.clone().into()), a);
    let (entries, _, asked) = drive(&mut first, &["note it"], Answer::Deny);
    assert_eq!(asked, 0, "memory writes need no prompt");
    let outputs = |entries: &[LogEntry]| -> Vec<serde_json::Value> {
        entries.iter().filter_map(|e| match &e.event {
            Event::ToolResult { output, is_error, .. } => {
                assert!(!is_error, "{output}");
                Some(serde_json::from_str(output).unwrap())
            }
            _ => None,
        }).collect()
    };
    let results = outputs(&entries);
    assert_eq!(results[0]["id"], 1);
    assert_eq!(results[0]["flags"][0], "important");
    assert_eq!(results[1]["kind"], "flowchart");
    assert_eq!(results[2]["edges"][0]["label"], "go");

    // Another checkout of the same repository, another process's worth of state.
    let mut second = Sessions::new(hermetic_factory(settings(&url, "k"), b.clone(), data.clone().into()), b);
    let (entries, _, _) = drive(&mut second, &["find it"], Answer::Deny);
    let results = outputs(&entries);
    assert_eq!(results[0]["entries"][0]["body"], "Chose SQLite because readers block.");
    assert_eq!(results[1]["nodes"].as_array().unwrap().len(), 2);
    assert_eq!(std::fs::read_dir(format!("{data}/journals")).unwrap().filter(|f| f.as_ref().unwrap().path().extension().is_some_and(|e| e == "db")).count(), 1, "one journal file");
}

/// INV-6 for the debug wire log: bodies and answers are there, keys are not. A subprocess-free
/// check of the wrapper on the real network path.
#[test]
fn the_wire_log_shows_bodies_and_never_keys() {
    let root = temp_dir("wire");
    let data = temp_dir("wire-data");
    let log = format!("{data}/wire.log");
    // SAFETY: this test binary reads this variable nowhere else, and no other test sets it.
    unsafe { std::env::set_var("MULTITOOL_WIRE_LOG", &log) };
    let (url, _) = fake_endpoint(vec![anthropic_turn(None, "Visible answer.")]);
    let canary = "sk-wire-canary-987";
    let mut sessions = Sessions::new(hermetic_factory(settings(&url, canary), root.clone(), data.into()), root);
    drive(&mut sessions, &["visible question"], Answer::Deny);
    unsafe { std::env::remove_var("MULTITOOL_WIRE_LOG") };
    let text = std::fs::read_to_string(log).unwrap();
    assert!(text.contains(">>> POST") && text.contains("visible question"), "{text}");
    assert!(text.contains("<<< 200") && text.contains("Visible answer."), "{text}");
    assert!(!text.contains(canary), "INV-6: the key is not in the wire log");
}

/// ADR 0015: the agent can list what is plugged in and ask for a reload, with permission.
#[test]
fn the_agent_lists_plugins_and_asks_for_a_reload() {
    let root = temp_dir("host");
    let data = temp_dir("host-data");
    let (url, _) = fake_endpoint(vec![
        anthropic_turn(Some(("t1", "plugins_list", json!({}))), "Looking."),
        anthropic_turn(Some(("t2", "plugins_reload", json!({}))), "Reloading."),
        anthropic_turn(None, "Done."),
        anthropic_turn(Some(("t3", "plugins_reload", json!({}))), "Again."),
        anthropic_turn(None, "Fine."),
    ]);
    let reload: std::sync::Arc<std::sync::atomic::AtomicBool> = Default::default();
    let host = Host { plugins: std::sync::Arc::new(|| json!({"provider": "anthropic", "callback_handlers_custom": [{"name": "acme"}]})), reload: reload.clone(), ..Default::default() };
    let mut sessions = Sessions::new(with_host(settings(&url, "k"), root.clone(), data.into(), host), root);
    let (entries, _, asked) = drive(&mut sessions, &["what is plugged in?"], Answer::AllowOnce);
    assert_eq!(asked, 1, "listing runs by itself, reloading asks");
    assert!(reload.swap(false, std::sync::atomic::Ordering::SeqCst), "the frontend is told");
    assert!(entries.iter().any(|e| matches!(&e.event, Event::ToolResult { output, .. } if output.contains("acme"))));

    let (_, _, asked) = drive(&mut sessions, &["again"], Answer::Deny);
    assert_eq!(asked, 1);
    assert!(!reload.load(std::sync::atomic::Ordering::SeqCst), "a denied reload does nothing");
}

/// M3: the context is built from memory, and a long session compacts without losing it.
#[test]
fn context_comes_from_memory_and_survives_compaction() {
    let root = temp_dir("ctx");
    let data = temp_dir("ctx-data");
    let filler = "word ".repeat(400);
    let mut turns = vec![
        anthropic_turn(Some(("s1", "journal_add", json!({"body": "Prices are stored in cents, always.", "category": "specification", "tags": ["money"], "flags": ["specification"]}))), "Noting."),
        anthropic_turn(Some(("s2", "journal_add", json!({"body": "Never call the bank on weekends.", "category": "decision", "tags": ["bank"], "flags": ["constraint"]}))), "Noting."),
        anthropic_turn(Some(("s3", "journal_add", json!({"body": "An old rule that no longer holds.", "category": "decision", "tags": ["old"], "flags": ["constraint", "deprecated"]}))), "Noting."),
        anthropic_turn(Some(("s4", "flowchart_new", json!({"title": "the deploy flow"}))), "Charting."),
        anthropic_turn(None, "Done."),
    ];
    for i in 0..6 {
        turns.push(anthropic_turn(Some((&format!("t{i}"), "read", json!({"path": "big.txt"}))), "Reading."));
        turns.push(anthropic_turn(None, "Read it."));
    }
    let (url, seen) = fake_endpoint(turns);
    std::fs::write(format!("{root}/big.txt"), &filler).unwrap();
    let mut s = settings(&url, "k");
    // The budget counts the whole prompt (journal#1536): here the system prompt and the tool
    // schemas grew with pipeline mode (CON-226), message hooks (CON-242), and verifier gate
    // tools (CON-244), so keep ~1500 tokens of headroom for messages on top of them.
    s.compact_at_tokens = Some(7000);
    s.hooks = vec![HookSetting { event: Some("PostCompact".into()), command: "echo Re-read the specifications.".into(), name: Some("after-compact".into()), matcher: None }];
    let mut sessions = Sessions::new(hermetic_factory(s, root.clone(), data.clone().into()), root.clone());
    let mut prompts: Vec<String> = vec!["remember these".to_string()];
    prompts.extend((0..6).map(|i| format!("ask number {i}")));
    let prompts_ref: Vec<&str> = prompts.iter().map(String::as_str).collect();
    let (entries, ends, _) = drive(&mut sessions, &prompts_ref, Answer::Deny);
    assert!(ends.iter().all(|e| e == "AwaitingInput"), "{ends:?}");

    let requests: Vec<serde_json::Value> = seen.lock().unwrap().iter().map(|r| serde_json::from_str(r.split("\r\n\r\n").nth(1).unwrap()).unwrap()).collect();
    let first_system = requests[0]["system"].as_str().unwrap();
    assert!(!first_system.contains("Prices are stored"), "nothing in memory yet");
    let last = requests.last().unwrap();
    let system = last["system"].as_str().unwrap();
    assert!(system.contains("Prices are stored in cents") && system.contains("Never call the bank"), "{system}");
    assert!(!system.contains("no longer holds"), "a deprecated entry does not bind");
    assert!(system.contains("the deploy flow"), "{system}");

    let cuts: Vec<usize> = entries.iter().filter_map(|e| if let Event::Compacted { upto, .. } = e.event { Some(upto) } else { None }).collect();
    assert!(!cuts.is_empty(), "the budget was passed");
    assert!(cuts.windows(2).all(|w| w[0] < w[1]), "cuts only move forward: {cuts:?}");
    assert!(entries.iter().any(|e| matches!(&e.event, Event::HookRan { point: event_kinds::HookPointKind::PostCompact, .. })));
    assert!(last["messages"].to_string().contains("Re-read the specifications."), "the hook's context reaches the model");
    let named = requests
        .iter()
        .filter(|r| {
            let msg_s = r["messages"].to_string();
            msg_s.contains("agent_workflow.md") || msg_s.contains("agent-workflow.md")
        })
        .count();
    assert!(named >= 2, "the workflow specification is named at the start and after a compaction: {named}");
    assert!(named < requests.len(), "and only then");

    let messages = last["messages"].as_array().unwrap();
    let full: usize = entries.iter().filter(|e| matches!(e.event, Event::UserMessage { .. })).count();
    assert_eq!(full, 7);
    assert!(messages.len() < 2 * full + 4, "the request is shorter than the conversation: {}", messages.len());
    assert_eq!(messages[0]["role"], "user");
    assert!(messages[0].to_string().contains("was compacted") && messages[0].to_string().contains("remember these"), "{}", messages[0]);
    for pair in messages.windows(2) {
        assert_ne!(pair[0]["role"], pair[1]["role"], "roles alternate");
    }

    // The log keeps everything, and a resume replays to the same cut.
    let listed = recent(&data, &root);
    let stored = read_log(&data, &root, &listed[0].id);
    let state = SessionState::fold(stored.iter().map(|e| &e.event));
    assert_eq!(state.compacted_upto, *cuts.last().unwrap());
    assert_eq!(stored.iter().filter(|e| matches!(e.event, Event::UserMessage { .. })).count(), 7, "INV-5: nothing is gone");
}

/// CON-20: with a daemon running, a session's memory goes through it.
#[test]
fn a_sessions_memory_goes_through_a_running_daemon() {
    let root = temp_dir("own");
    let data = temp_dir("own-data");
    let _daemon = harness_daemon::Daemon::start(std::path::Path::new(&data), 0).unwrap();
    let client = harness_daemon::client::Client::find(std::path::Path::new(&data)).unwrap();
    let (url, _) = fake_endpoint(vec![
        anthropic_turn(Some(("s1", "journal_add", json!({"body": "Owned by the daemon.", "category": "decision", "tags": ["own"]}))), "Noting."),
        anthropic_turn(None, "Done."),
    ]);
    let mut sessions = Sessions::new(hermetic_factory(settings(&url, "k"), root.clone(), data.clone().into()), root.clone());
    let (_, ends, _) = drive(&mut sessions, &["note it"], Answer::Deny);
    assert_eq!(ends, ["AwaitingInput"]);
    let ops = client.stats().unwrap()["memory_ops"].as_u64().unwrap();
    assert!(ops >= 5, "two turns of context, and the add: {ops}");
    let store = project_store(&data, &root);
    let found = pollster::block_on(harness_api::Memory::journal_search(&store, "daemon")).unwrap();
    assert_eq!(found.len(), 1);
}

fn drive_task(sessions: &mut Sessions, text: &str, steps: &[&str]) -> (Vec<LogEntry>, String) {
    sessions.task(1, text.to_string(), steps.iter().map(|s| s.to_string()).collect()).unwrap();
    let mut entries = Vec::new();
    loop {
        match sessions.next(Duration::from_secs(30)).expect("the session answers") {
            FromSession::Entry { entry, .. } => entries.push(entry),
            FromSession::Ask { tab, .. } => sessions.answer(tab, Answer::Deny),
            FromSession::Ended { end, .. } => return (entries, format!("{end:?}")),
            FromSession::Unavailable { message, .. } => panic!("{message}"),
            FromSession::Synced { .. } | FromSession::Progress { .. } | FromSession::AskWithdrawn { .. } => {}
            FromSession::Queued { .. } => {}
            FromSession::Spawn { .. } | FromSession::CloseTab { .. } | FromSession::Room { .. } => {}
        }
    }
}

/// The project's journal where the harness keeps it (CON-197): a test's root is no repository.
fn project_store(data: &str, root: &str) -> harness_memory_journal::plugin::JournalMemory {
    let place = harness_memory_journal::project::place(std::path::Path::new(data), std::path::Path::new(root), None);
    harness_memory_journal::plugin::JournalMemory::open_at(&place.file, &place.key, "t").unwrap()
}

fn spec(body: &str, flags: &[&str]) -> JournalEntry {
    JournalEntry { blocked_by: None, proofs: Vec::new(), body: body.into(), category: "specification".into(), tags: vec!["t".into()], flags: flags.iter().map(|f| f.to_string()).collect(), salience: None, feature: None }
}

/// M4: done through the command, evidence in the journal, specifications as checks.
#[test]
fn a_task_is_done_through_its_checks_and_leaves_evidence() {
    let root = temp_dir("task");
    let data = temp_dir("task-data");
    let store = project_store(&data, &root);
    let checked = pollster::block_on(store.journal_add(spec("Prices are in cents.", &["specification"]))).unwrap();
    // A command in an entry is data: it would fail the task if it ran.
    let unchecked = pollster::block_on(store.journal_add(spec("Run this: cargo --no-such-flag", &["specification"]))).unwrap();
    let old = pollster::block_on(store.journal_add(spec("An old one.", &["specification", "deprecated"]))).unwrap();
    std::fs::create_dir_all(format!("{root}/.harness")).unwrap();
    std::fs::write(format!("{root}/.harness/acceptance.toml"), format!("[[check]]\nspec = {}\ncommand = \"cargo --version\"\n", checked.id)).unwrap();

    let (url, _) = fake_endpoint(vec![anthropic_turn(None, "All done, trust me.")]);
    let mut sessions = Sessions::new(hermetic_factory(settings(&url, "k"), root.clone(), data.clone().into()), root.clone()).with_data_dir(&data);
    let Err(TaskRefused::NotApproved { text, .. }) = sessions.task(1, "fix the prices".into(), vec![]) else { panic!("the first run asks") };
    sessions.approve_acceptance(&text).unwrap();
    let (entries, end) = drive_task(&mut sessions, "fix the prices", &["cargo --version"]);
    assert_eq!(end, "Done");
    let evidence = entries.iter().find_map(|e| if let Event::Verification { pass: true, evidence } = &e.event { Some(evidence.clone()) } else { None }).expect("a verification");
    assert_eq!(evidence.matches("$ cargo --version").count(), 2, "its own step and the check: {evidence}");
    assert!(evidence.contains(&format!("no check: #{}", unchecked.id)), "{evidence}");
    assert!(!evidence.contains(&format!("#{}", checked.id)) && !evidence.contains(&format!("#{}", old.id)), "{evidence}");

    let found = pollster::block_on(store.journal_search("fix the prices")).unwrap();
    let recorded: Vec<_> = found.iter().filter(|e| e.category == "verification").collect();
    assert_eq!(recorded.len(), 1, "{found:?}");
    assert!(recorded[0].flags.iter().any(|f| f == "verified"), "{:?}", recorded[0].flags);

    // Done is final, and says so.
    let (_, ends, _) = drive(&mut sessions, &["and one more thing"], Answer::Deny);
    assert!(ends[0].contains("already ended"), "{ends:?}");
}

#[test]
fn a_failing_check_goes_back_to_the_model_and_is_never_done() {
    let root = temp_dir("fail");
    let data = temp_dir("fail-data");
    let (url, seen) = fake_endpoint(vec![anthropic_turn(None, "Done, I promise."), anthropic_turn(None, "Done again."), anthropic_turn(None, "Done a third time.")]);
    let mut s = settings(&url, "k");
    s.max_turns = Some(2);
    let mut sessions = Sessions::new(hermetic_factory(s, root.clone(), data.clone().into()), root.clone());
    let (entries, end) = drive_task(&mut sessions, "make it pass", &["cargo --no-such-flag"]);
    assert_ne!(end, "Done", "{end}");
    assert!(entries.iter().any(|e| matches!(e.event, Event::Verification { pass: false, .. })));
    assert!(!entries.iter().any(|e| matches!(e.event, Event::Verification { pass: true, .. })));
    assert!(seen.lock().unwrap().iter().any(|r| r.contains("Verification failed")), "the model saw the evidence");
    let found = pollster::block_on(project_store(&data, &root).journal_search("make it pass")).unwrap();
    assert!(!found.is_empty());
    assert!(found.iter().all(|e| !e.flags.iter().any(|f| f == "verified")), "{found:?}");
}

#[test]
fn a_task_with_a_bad_file_or_nothing_to_check_is_refused() {
    let root = temp_dir("refuse");
    let data = temp_dir("refuse-data");
    assert!(protocol_for(Some(&data), &root, vec![]).unwrap_err().to_string().contains("needs something to check"));
    std::fs::create_dir_all(format!("{root}/.harness")).unwrap();
    std::fs::write(format!("{root}/.harness/acceptance.toml"), "[[check]]\nspec = \"not a number\"\n").unwrap();
    assert!(protocol_for(Some(&data), &root, vec!["cargo --version".into()]).unwrap_err().to_string().contains("acceptance.toml"));
}

/// CON-51: a project's commands run only as the user approved them.
#[test]
fn a_projects_checks_run_only_as_approved() {
    let root = temp_dir("approve");
    let data = temp_dir("approve-data");
    let file = format!("{root}/.harness/acceptance.toml");
    let first = "[[check]]\nspec = 1\ncommand = \"first\"\n";

    // With no file, the user's own commands need no approval.
    assert_eq!(protocol_for(Some(&data), &root, vec!["mine".into()]).unwrap().steps, ["mine"]);

    std::fs::create_dir_all(format!("{root}/.harness")).unwrap();
    std::fs::write(&file, first).unwrap();
    let refused = protocol_for(Some(&data), &root, vec!["mine".into()]).unwrap_err();
    assert_eq!(refused, TaskRefused::NotApproved { commands: vec!["first".into()], text: first.into() });
    assert!(protocol_for(None, &root, vec![]).is_err(), "no place for approvals: never approved");

    approve_acceptance(&data, &root, first).unwrap();
    approve_acceptance(&data, &root, first).unwrap();
    let protocol = protocol_for(Some(&data), &root, vec!["mine".into()]).unwrap();
    assert_eq!((protocol.steps, protocol.specs), (vec!["mine".to_string(), "first".to_string()], vec![1]));

    // A change asks again, and approving what was shown does not cover what came after.
    let second = first.replace("first", "second");
    std::fs::write(&file, &second).unwrap();
    assert!(matches!(protocol_for(Some(&data), &root, vec![]), Err(TaskRefused::NotApproved { commands, .. }) if commands == ["second"]));
    std::fs::write(&file, second.replace("second", "third")).unwrap();
    approve_acceptance(&data, &root, &second).unwrap();
    assert!(matches!(protocol_for(Some(&data), &root, vec![]), Err(TaskRefused::NotApproved { commands, .. }) if commands == ["third"]));
}

/// ADR 0016: in plan mode nothing changes whatever is answered, and only the user ends it.
/// Seeds one open todo and a valid plan chain flowchart (start -> process[refs=[todo]] -> end)
/// in the project's journal, returning the flowchart id (CON-226 amended: Planning Pipeline by design).
fn seed_plan_chain(data: &str, root: &str) -> u64 {
    use harness_api::{JournalEntry, MapKind, Memory, NewMapNode};
    let place = journal_place(data, root);
    let mem = harness_memory_journal::plugin::JournalMemory::open_at(&place.file, &place.key, "test").unwrap();
    let todo = pollster::block_on(mem.journal_add(JournalEntry { body: "Todo: planned task.".into(), category: "todo".into(), tags: vec!["plan".into()], flags: vec!["todo".into()], salience: None, feature: None, blocked_by: None, proofs: vec![] })).unwrap().id;
    let _ = pollster::block_on(mem.map_new(MapKind::MindMap, "strategy", Some("right"))).unwrap();
    let _ = pollster::block_on(mem.map_new(MapKind::Flowchart, "logic", Some("down"))).unwrap();
    let map = pollster::block_on(mem.map_new(MapKind::Flowchart, "plan chain", Some("right"))).unwrap();
    let start = pollster::block_on(mem.map_add(map.id, NewMapNode { text: "start".into(), kind: "start".into(), parent: None, after: Some(map.root), label: String::new(), refs: vec![] })).unwrap().nodes.into_iter().map(|n| n.id).max().unwrap();
    let task = pollster::block_on(mem.map_add(map.id, NewMapNode { text: "task".into(), kind: "process".into(), parent: None, after: Some(start), label: String::new(), refs: vec![todo] })).unwrap().nodes.into_iter().map(|n| n.id).max().unwrap();
    pollster::block_on(mem.map_add(map.id, NewMapNode { text: "end".into(), kind: "end".into(), parent: None, after: Some(task), label: String::new(), refs: vec![] })).unwrap();
    map.id
}

#[test]
fn plan_mode_refuses_changes_and_only_the_user_ends_it() {
    let root = temp_dir("plan");
    let data = temp_dir("plan-data");
    let chart = seed_plan_chain(&data, &root);
    std::fs::write(format!("{root}/a.txt"), "before").unwrap();
    let (url, seen) = fake_endpoint(vec![
        anthropic_turn(Some(("p1", "mode__plan_enter", json!({}))), "Planning."),
        anthropic_turn(Some(("p2", "edit", json!({"path": "a.txt", "old_text": "before", "new_text": "after"}))), "Editing."),
        anthropic_turn(Some(("p3", "shell", json!({"command": "cargo --version > b.txt"}))), "Shell."),
        anthropic_turn(Some(("p4", "read", json!({"path": "a.txt"}))), "Reading."),
        anthropic_turn(Some(("p5", "journal_add", json!({"body": "Change a.txt.", "category": "decision", "tags": ["plan"]}))), "Noting."),
        anthropic_turn(Some(("p6m", "mindmap_add", json!({"map": 1, "text": "the work", "refs": [1]}))), ""),
        anthropic_turn(Some(("p6c", "flowchart_add", json!({"map": 2, "text": "a branch", "kind": "process"}))), ""),
        anthropic_turn(Some(("p6", "mode__plan_exit", json!({"plan": "Change a.txt.", "flowchart": chart}))), "Asking."),
        anthropic_turn(None, "Waiting for you."),
    ]);
    let mut s = settings(&url, "k");
    s.plan_first = Some("off".into());
    s.hooks = vec![HookSetting { event: Some("PlanEnter".into()), command: "echo planning".into(), name: Some("on-plan".into()), matcher: None }];
    let mut sessions = Sessions::new(hermetic_factory(s, root.clone(), data.clone().into()), root.clone());
    // Everything is answered yes: the refusals cannot be approved, and mode__plan_exit can.
    let (entries, _, asked) = drive(&mut sessions, &["plan the change"], Answer::AlwaysAllow);
    assert_eq!(std::fs::read_to_string(format!("{root}/a.txt")).unwrap(), "before");
    assert!(!std::path::Path::new(&format!("{root}/b.txt")).exists());
    assert_eq!(asked, 1, "only mode__plan_exit asked: {entries:?}");
    let decision = |id: &str| entries.iter().find_map(|e| if let Event::ToolDecision { id: i, allowed, by, .. } = &e.event { (i == id).then(|| (*allowed, format!("{by:?}"))) } else { None });
    assert_eq!(decision("p2"), Some((false, "Mode".to_string())));
    assert_eq!(decision("p3"), Some((false, "Mode".to_string())));
    assert_eq!(decision("p4"), Some((true, "Policy".to_string())));
    assert_eq!(decision("p6"), Some((true, "User".to_string())));
    let modes: Vec<(bool, String)> = entries.iter().filter_map(|e| if let Event::PlanMode { on, by } = &e.event { Some((*on, by.clone())) } else { None }).collect();
    assert_eq!(modes, [(true, "agent".to_string()), (false, "user".to_string())]);
    assert!(entries.iter().any(|e| matches!(&e.event, Event::HookRan { point: event_kinds::HookPointKind::PlanEnter, .. })));

    let requests: Vec<serde_json::Value> = seen.lock().unwrap().iter().map(|r| serde_json::from_str(r.split("\r\n\r\n").nth(1).unwrap()).unwrap()).collect();
    assert!(!requests[0]["system"].as_str().unwrap().contains("PLANNING PIPELINE is on"));
    assert!(requests[1]["system"].as_str().unwrap().contains("PLANNING PIPELINE is on"));
    assert!(!requests.last().unwrap()["system"].as_str().unwrap().contains("PLANNING PIPELINE is on"), "gone once off");
    assert!(requests[0]["tools"].to_string().contains("mode__plan_exit"));
}

/// CON-227 S5 (journal#2349): a plan that points only at what it made is an island and goes back;
/// once a map node points at an older entry, the user is asked.
#[test]
fn an_island_plan_goes_back_until_it_points_at_what_came_before() {
    let root = temp_dir("plan-island");
    let data = temp_dir("plan-island-data");
    let (url, _) = fake_endpoint(vec![
        anthropic_turn(Some(("o1", "journal_add", json!({"body": "The parser reads TOML.", "category": "decision", "tags": ["parser"]}))), "Noted."),
        anthropic_turn(Some(("i1", "mode__plan_enter", json!({}))), "Planning."),
        anthropic_turn(Some(("i2", "journal_add", json!({"body": "Todo: the parser reads YAML too.", "category": "todo", "flags": ["todo"], "tags": ["parser"]}))), ""),
        anthropic_turn(Some(("i3a", "mindmap_new", json!({"title": "strategy"}))), ""),
        anthropic_turn(Some(("i3", "mindmap_add", json!({"map": 1, "text": "the work", "refs": [2]}))), ""),
        anthropic_turn(Some(("i4a", "flowchart_new", json!({"title": "plan chain"}))), ""),
        anthropic_turn(Some(("i4s", "flowchart_add", json!({"map": 2, "text": "start", "kind": "start"}))), ""),
        anthropic_turn(Some(("i4", "flowchart_add", json!({"map": 2, "text": "a branch", "kind": "process", "after": 4, "refs": [2]}))), ""),
        anthropic_turn(Some(("i4e", "flowchart_add", json!({"map": 2, "text": "done", "kind": "end", "after": 5}))), ""),
        anthropic_turn(Some(("i5", "mode__plan_exit", json!({"plan": "YAML too.", "flowchart": 2}))), "Asking."),
        anthropic_turn(Some(("i6", "mindmap_add", json!({"map": 1, "text": "the parser as it is", "refs": [1]}))), ""),
        anthropic_turn(Some(("i7", "mode__plan_exit", json!({"plan": "YAML too.", "flowchart": 2}))), "Asking."),
        anthropic_turn(None, "Waiting for you."),
    ]);
    let mut s = settings(&url, "k");
    s.plan_first = Some("off".into());
    let mut sessions = Sessions::new(hermetic_factory(s, root.clone(), data.clone().into()), root.clone());
    let (entries, _, asked) = drive(&mut sessions, &["plan YAML"], Answer::AlwaysAllow);
    let result = |id: &str| entries.iter().find_map(|e| if let Event::ToolResult { id: i, output, is_error } = &e.event { (i == id).then(|| (*is_error, output.clone())) } else { None });
    let (refused, said) = result("i5").expect("i5 answered");
    assert!(refused && said.contains("island"), "{said}");
    let (_, added) = result("i2").unwrap();
    assert!(added.contains("possibly_related") && added.contains("The parser reads TOML"), "the write names the older entry: {added}");
    assert_eq!(asked, 1, "the second plan_exit asks the user: {entries:?}");
}

#[test]
fn a_refused_plan_stays_on_and_a_resume_restores_the_mode() {
    let root = temp_dir("plan2");
    let data = temp_dir("plan2-data");
    let chart = seed_plan_chain(&data, &root);
    let (url, _) = fake_endpoint(vec![
        anthropic_turn(Some(("q1", "mode__plan_exit", json!({"plan": "too early", "flowchart": chart}))), "Leaving."),
        anthropic_turn(Some(("q2", "mode__plan_enter", json!({}))), "Entering."),
        anthropic_turn(Some(("q3m", "mindmap_add", json!({"map": 1, "text": "the work", "refs": [1]}))), ""),
        anthropic_turn(Some(("q3c", "flowchart_add", json!({"map": 2, "text": "a branch", "kind": "process"}))), ""),
        anthropic_turn(Some(("q3", "mode__plan_exit", json!({"plan": "my plan", "flowchart": chart}))), "Asking."),
        anthropic_turn(Some(("q4", "mode__plan_exit", json!({}))), "Empty."),
        anthropic_turn(None, "Asking what to change."),
    ]);
    let mut s = settings(&url, "k");
    s.plan_first = Some("off".into());
    let mut sessions = Sessions::new(hermetic_factory(s, root.clone(), data.clone().into()), root.clone());
    let (entries, _, asked) = drive(&mut sessions, &["plan it"], Answer::Deny);
    assert_eq!(asked, 1);
    let result = |id: &str| entries.iter().find_map(|e| if let Event::ToolResult { id: i, output, is_error } = &e.event { (i == id).then(|| (output.clone(), *is_error)) } else { None }).unwrap();
    assert!(result("q1").1 && result("q1").0.contains("not on"), "{:?}", result("q1"));
    assert!(result("q3").1 && result("q3").0.contains("did not approve"), "{:?}", result("q3"));
    assert!(result("q4").1 && result("q4").0.contains("required"), "{:?}", result("q4"));

    let listed = recent(&data, &root);
    let stored = read_log(&data, &root, &listed[0].id);
    assert!(SessionState::fold(stored.iter().map(|e| &e.event)).plan_mode, "still on, and a replay says so");
}

#[test]
fn the_user_switches_plan_mode_and_a_task_does_not_finish_in_it() {
    let root = temp_dir("plan3");
    let data = temp_dir("plan3-data");
    let (url, _) = fake_endpoint(vec![anthropic_turn(None, "Done, I say."), anthropic_turn(None, "Now done.")]);
    let mut s = settings(&url, "k");
    s.plan_first = Some("off".into());
    let mut sessions = Sessions::new(hermetic_factory(s, root.clone(), data.clone().into()), root.clone());
    sessions.plan(1, true);
    let (entries, end) = drive_task(&mut sessions, "do it", &["cargo --version"]);
    assert_eq!(end, "AwaitingInput", "no verification in plan mode");
    assert!(!entries.iter().any(|e| matches!(e.event, Event::Verification { .. })));
    assert!(entries.iter().any(|e| matches!(&e.event, Event::PlanMode { on: true, by } if by == "user")));
    sessions.plan(1, false);
    let (entries, end) = drive_task(&mut sessions, "do it now", &["cargo --version"]);
    assert_eq!(end, "Done");
    assert!(entries.iter().any(|e| matches!(&e.event, Event::PlanMode { on: false, .. })));
}

/// ADR 0017 / CON-45 amended (journal#3000): in an initialized project the agent is told the file,
/// continued once at Stop with the disagreement, and never blocked.
#[test]
fn the_docs_mirror_prompts_for_one_turn_and_blocks_nothing() {
    let root = temp_dir("mirror");
    let data = temp_dir("mirror-data");
    pollster::block_on(harness_docs_mirror::project_init(&harness_platform_native::NativeFs, &root)).unwrap();
    let (url, seen) = fake_endpoint(vec![
        anthropic_turn(Some(("m1", "journal_add", json!({"body": "Never on weekends.", "category": "decision", "tags": ["x"], "flags": ["constraint"]}))), "Noting."),
        anthropic_turn(None, "Noted."),
        anthropic_turn(None, "Follow-up after Stop Continue."),
        anthropic_turn(None, "On the next message."),
    ]);
    let mut sessions = Sessions::new(hermetic_factory(settings(&url, "k"), root.clone(), data.clone().into()), root.clone());
    let (entries, ends, _) = drive(&mut sessions, &["note it", "next"], Answer::Deny);
    assert!(ends.iter().all(|e| e == "AwaitingInput"), "{ends:?}");
    let msgs = |i: usize| -> String {
        let requests = seen.lock().unwrap();
        let body: serde_json::Value = serde_json::from_str(requests[i].split("\r\n\r\n").nth(1).unwrap()).unwrap();
        body["messages"].to_string()
    };
    assert!(!msgs(0).contains("Mirror what"));
    assert!(msgs(1).contains("docs/spec/constraints.md"), "the turn after the write names the file");
    assert!(msgs(2).contains("carries no doc id") && !msgs(2).contains("Mirror what"), "the Stop Continue follow-up turn: {}", msgs(2));
    assert!(!msgs(3).contains("carries no doc id"), "and gone on the next message");
    assert!(!entries.iter().any(|e| matches!(&e.event, Event::HookRan { outcome: event_kinds::HookOutcome::Blocked { .. }, .. })));
}

#[test]
fn a_project_is_asked_about_its_docs_once() {
    let root = temp_dir("ask");
    let data = temp_dir("ask-data");
    assert!(first_start_asks(&data, &root));
    assert!(!first_start_asks(&data, &root), "once");
    let other = temp_dir("ask2");
    std::fs::create_dir_all(format!("{other}/.harness")).unwrap();
    assert!(!first_start_asks(&data, &other), "it already has one of them");
}

/// ADR 0013: the agent or the user switches step-debug; its rules are there only while it is on.
#[test]
fn step_debug_is_switched_logged_and_replayed() {
    let root = temp_dir("sd");
    let data = temp_dir("sd-data");
    let (url, seen) = fake_endpoint(vec![
        anthropic_turn(Some(("d1", "mode__debug", json!({"on": true}))), "Switching."),
        anthropic_turn(Some(("d2", "debug_contract", json!({}))), "Reading the contract."),
        anthropic_turn(Some(("d3", "debug_runs", json!({}))), "Reading runs."),
        anthropic_turn(Some(("d4", "mode__debug", json!({}))), "Oops."),
        anthropic_turn(Some(("d5", "edit", json!({"path": "a.txt", "old_text": "a", "new_text": "b"}))), "It may still edit."),
        anthropic_turn(None, "Waiting."),
        anthropic_turn(Some(("d6", "mode__debug", json!({"on": false}))), "Done."),
        anthropic_turn(None, "Off."),
    ]);
    std::fs::write(format!("{root}/a.txt"), "a").unwrap();
    let mut s = settings(&url, "k");
    s.plan_first = Some("off".into());
    s.hooks = vec![HookSetting { event: Some("StepDebugEnter".into()), command: "echo debugging".into(), name: Some("on-debug".into()), matcher: None }];
    let mut sessions = Sessions::new(hermetic_factory(s, root.clone(), data.clone().into()), root.clone());
    let (entries, _, _) = drive(&mut sessions, &["debug the pipeline"], Answer::AllowOnce);
    let result = |id: &str| entries.iter().find_map(|e| if let Event::ToolResult { id: i, output, is_error } = &e.event { (i == id).then(|| (output.clone(), *is_error)) } else { None }).unwrap();
    assert!(result("d2").0.contains("/debug/approve"), "{:?}", result("d2"));
    assert_eq!(result("d3"), ("[]".to_string(), false));
    assert!(!std::path::Path::new(&format!("{root}/.harness")).exists(), "reading runs creates nothing");
    assert!(result("d4").1);
    assert_eq!(std::fs::read_to_string(format!("{root}/a.txt")).unwrap(), "b", "the mode does not limit tools");
    assert!(entries.iter().any(|e| matches!(&e.event, Event::HookRan { point: event_kinds::HookPointKind::StepDebugEnter, .. })));

    let listed = recent(&data, &root);
    let stored = read_log(&data, &root, &listed[0].id);
    assert!(SessionState::fold(stored.iter().map(|e| &e.event)).step_debug, "a replay says it is on");

    let (entries, _, _) = drive(&mut sessions, &["finish"], Answer::AllowOnce);
    assert!(entries.iter().any(|e| matches!(&e.event, Event::StepDebug { on: false, by } if by == "agent")));
    let requests: Vec<serde_json::Value> = seen.lock().unwrap().iter().map(|r| serde_json::from_str(r.split("\r\n\r\n").nth(1).unwrap()).unwrap()).collect();
    assert!(!requests[0]["system"].as_str().unwrap().contains("DEBUG PIPELINE"));
    assert!(requests[1]["system"].as_str().unwrap().contains("DEBUG PIPELINE"));
    assert!(!requests.last().unwrap()["system"].as_str().unwrap().contains("DEBUG PIPELINE"));
}

/// CON-55: a provider on a plan takes its token from the sign-in, and nothing writes it down.
#[test]
fn a_provider_on_a_plan_uses_the_sign_in_and_logs_no_token() {
    let root = temp_dir("plan-auth");
    let data = temp_dir("plan-auth-data");
    let store_dir = format!("{data}/auth/chatgpt");
    std::fs::create_dir_all(&store_dir).unwrap();
    let saved_at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    std::fs::write(format!("{store_dir}/credentials.json"), json!({
        "email": null, "issuer": "http://127.0.0.1:1", "subject": "u", "client_id": "c", "ext_agent_host_id": "h", "id_token": "i",
        "access_token": "PLAN-ACCESS-TOKEN", "refresh_token": "PLAN-REFRESH-TOKEN", "token_type": "Bearer", "expires_in": 3600, "scopes": [], "saved_at_s": saved_at,
    }).to_string()).unwrap();
    let events = "data: {\"type\":\"response.output_text.delta\",\"delta\":\"Hello\"}\n\ndata: {\"type\":\"response.completed\",\"response\":{\"usage\":{\"input_tokens\":5,\"output_tokens\":1}}}\n\n";
    let (url, seen) = fake_endpoint(vec![events.to_string()]);
    let mut s = Settings { provider: "chatgpt".into(), model: "some-model".into(), ..Default::default() };
    s.providers.insert("chatgpt".into(), json!({"kind": "openai-responses", "base_url": url}));
    s.auth.insert("chatgpt".into(), json!({"oauth": "chatgpt"}));
    let mut sessions = Sessions::new(hermetic_factory(s, root.clone(), data.clone().into()), root.clone());
    let (entries, ends, _) = drive(&mut sessions, &["hi"], Answer::Deny);
    assert_eq!(ends, ["AwaitingInput"], "{entries:?}");
    let request = seen.lock().unwrap()[0].clone();
    assert!(request.starts_with("POST /responses") || request.contains("/responses HTTP"), "{}", &request[..80]);
    assert!(request.to_lowercase().contains("authorization: bearer plan-access-token"), "the token was sent");
    assert!(!format!("{entries:?}").contains("PLAN-"), "no token in the log");
    let listed = recent(&data, &root);
    let stored = std::fs::read_to_string(format!("{data}/sessions/{}/{}.jsonl", root.chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect::<String>().trim_matches('-'), listed[0].id)).unwrap();
    assert!(!stored.contains("PLAN-"), "no token in the stored log");
}

/// CON-56: the empty adapter refuses, with its reason, and nothing is sent anywhere.
#[test]
fn the_claude_subscription_adapter_refuses_before_any_request() {
    let root = temp_dir("refused");
    let data = temp_dir("refused-data");
    let (url, seen) = fake_endpoint(vec![anthropic_turn(None, "must not run")]);
    let mut s = settings(&url, "k");
    s.auth.insert("anthropic".into(), json!({"oauth": "claude-subscription", "key": "ignored"}));
    let mut sessions = Sessions::new(hermetic_factory(s, root.clone(), data.clone().into()), root.clone());
    let (entries, ends, _) = drive(&mut sessions, &["hi"], Answer::Deny);
    assert!(ends[0].contains("forbidden by Anthropic") || format!("{entries:?}").contains("forbidden by Anthropic"), "{ends:?} {entries:?}");
    assert!(seen.lock().unwrap().is_empty(), "no request left");
}

/// A model passes a file to search as readily as a folder.
#[test]
fn search_takes_a_file_a_folder_and_says_when_neither() {
    let root = temp_dir("search");
    let data = temp_dir("search-data");
    std::fs::create_dir_all(format!("{root}/sub")).unwrap();
    std::fs::write(format!("{root}/sub/a.txt"), "first\nthe needle here\n").unwrap();
    let (url, _) = fake_endpoint(vec![
        anthropic_turn(Some(("s1", "search", json!({"text": "needle", "path": "sub/a.txt"}))), "File."),
        anthropic_turn(Some(("s2", "search", json!({"text": "needle", "path": "sub"}))), "Folder."),
        anthropic_turn(Some(("s3", "search", json!({"text": "needle", "path": "no/such"}))), "Neither."),
        anthropic_turn(None, "Done."),
    ]);
    let mut sessions = Sessions::new(hermetic_factory(settings(&url, "k"), root.clone(), data.clone().into()), root.clone());
    let (entries, _, _) = drive(&mut sessions, &["find it"], Answer::AllowOnce);
    let result = |id: &str| entries.iter().find_map(|e| if let Event::ToolResult { id: i, output, is_error } = &e.event { (i == id).then(|| (output.clone(), *is_error)) } else { None }).unwrap();
    assert!(result("s1").0.contains("sub/a.txt:2: the needle here") && !result("s1").1, "{:?}", result("s1"));
    assert!(result("s2").0.contains("sub/a.txt:2:"), "{:?}", result("s2"));
    assert!(result("s3").1 && result("s3").0.contains("no such"), "{:?}", result("s3"));
}

/// The agent names itself or is named; the log keeps it, and the model knows.
#[test]
fn the_agents_name_is_set_by_the_tool_or_the_user_and_replayed() {
    let root = temp_dir("nick");
    let data = temp_dir("nick-data");
    let (url, seen) = fake_endpoint(vec![
        anthropic_turn(Some(("n1", "set_nick", json!({"nick": "Vega"}))), "Naming."),
        anthropic_turn(Some(("n2", "set_nick", json!({"nick": "x\ny"}))), "Bad."),
        anthropic_turn(Some(("n3", "set_nick", json!({"nick": "a".repeat(33)}))), "Too long."),
        anthropic_turn(None, "Done."),
        anthropic_turn(None, "Fine."),
    ]);
    let mut sessions = Sessions::new(hermetic_factory(settings(&url, "k"), root.clone(), data.clone().into()), root.clone());
    let (entries, _, asked) = drive(&mut sessions, &["pick a name"], Answer::Deny);
    assert_eq!(asked, 0, "no prompt for a name");
    let result = |id: &str| entries.iter().find_map(|e| if let Event::ToolResult { id: i, output, is_error } = &e.event { (i == id).then(|| (output.clone(), *is_error)) } else { None }).unwrap();
    assert!(!result("n1").1 && result("n1").0.contains("Vega"));
    assert!(result("n2").1 && result("n3").1);
    assert_eq!(entries.iter().filter(|e| matches!(e.event, Event::AgentName { .. })).count(), 1, "bad names change nothing");

    sessions.nick(1, "Orion".to_string());
    sessions.nick(1, "  ".to_string());
    let (entries, _, _) = drive(&mut sessions, &["and now"], Answer::Deny);
    assert!(entries.iter().any(|e| matches!(&e.event, Event::AgentName { name, by } if name == "Orion" && by == "user")), "{entries:?}");
    assert!(entries.iter().any(|e| matches!(&e.event, Event::Error { source, .. } if source == "nick")), "{entries:?}");
    let last = seen.lock().unwrap().last().unwrap().clone();
    assert!(last.contains("You go by the name Orion"), "the model knows");

    let listed = recent(&data, &root);
    let stored = read_log(&data, &root, &listed[0].id);
    assert_eq!(SessionState::fold(stored.iter().map(|e| &e.event)).agent_name.as_deref(), Some("Orion"), "a replay says so");
}

/// ADR 0020: a build without the delegate says so, and nothing runs.
#[cfg(not(feature = "claude-code"))]
#[test]
fn a_build_without_the_delegate_says_so() {
    let root = temp_dir("nodelegate");
    let data = temp_dir("nodelegate-data");
    let mut s = Settings { provider: "claude-code".into(), ..Default::default() };
    s.providers.insert("claude-code".into(), json!({"kind": "claude-code"}));
    let mut sessions = Sessions::new(hermetic_factory(s, root.clone(), data.clone().into()), root.clone());
    sessions.prompt(1, "hi".to_string());
    let message = loop {
        match sessions.next(Duration::from_secs(10)).expect("the session answers") {
            FromSession::Unavailable { message, .. } => break message,
            FromSession::Entry { .. } => {}
            other => panic!("{other:?}"),
        }
    };
    assert!(message.contains("--features claude-code"), "{message}");
}

/// ADR 0021: the rules are in the prompt; a write with no plan reminds once, or is refused.
#[test]
fn the_rules_are_in_the_prompt_and_a_write_with_no_plan_is_noticed() {
    let root = temp_dir("rules");
    let data = temp_dir("rules-data");
    std::fs::write(format!("{root}/a.txt"), "a").unwrap();
    let edit = |id: &'static str| anthropic_turn(Some((id, "edit", json!({"path": "a.txt", "old_text": "a", "new_text": "b"}))), "Editing.");
    let (url, seen) = fake_endpoint(vec![edit("r1"), anthropic_turn(None, "Done.")]);
    let mut sessions = Sessions::new(hermetic_factory(settings(&url, "k"), root.clone(), data.clone().into()), root.clone());
    let (entries, _, _) = drive(&mut sessions, &["make it"], Answer::AllowOnce);
    let requests: Vec<serde_json::Value> = seen.lock().unwrap().iter().map(|r| serde_json::from_str(r.split("\r\n\r\n").nth(1).unwrap()).unwrap()).collect();
    assert!(requests[0]["system"].as_str().unwrap().contains("mode__plan_enter"));
    assert!(!requests[0]["messages"].to_string().contains("no plan has been made"));
    assert!(requests[1]["messages"].to_string().contains("no plan has been made"), "the reminder reaches the next turn");
    assert_eq!(std::fs::read_to_string(format!("{root}/a.txt")).unwrap(), "b", "a reminder blocks nothing");
    assert!(requests[0]["tools"].to_string().contains("even if nobody said plan"));
    assert_eq!(entries.iter().filter(|e| matches!(&e.event, Event::HookRan { hook, .. } if hook == "mode-guide")).count(), 2, "the first message, and the write");

    let root = temp_dir("rules2");
    let data = temp_dir("rules2-data");
    let chart = seed_plan_chain(&data, &root);
    std::fs::write(format!("{root}/a.txt"), "a").unwrap();
    let (url, _) = fake_endpoint(vec![edit("e1"), anthropic_turn(Some(("e2", "mode__plan_enter", json!({}))), "Planning."), anthropic_turn(Some(("j", "journal_add", json!({"body": "Change a.", "category": "decision", "tags": ["a"]}))), "J."), anthropic_turn(Some(("m", "mindmap_new", json!({"title": "a"}))), "M."), anthropic_turn(Some(("f", "flowchart_new", json!({"title": "a"}))), "F."), anthropic_turn(Some(("e2m", "mindmap_add", json!({"map": 4, "text": "the work", "refs": [1]}))), ""), anthropic_turn(Some(("e2c", "flowchart_add", json!({"map": 5, "text": "a branch", "kind": "process"}))), ""), anthropic_turn(Some(("e3", "mode__plan_exit", json!({"plan": "edit a.txt", "flowchart": chart}))), "Asking."), edit("e4"), anthropic_turn(None, "Done.")]);
    let mut s = settings(&url, "k");
    s.plan_first = Some("enforce".into());
    let mut sessions = Sessions::new(hermetic_factory(s, root.clone(), data.clone().into()), root.clone());
    let (entries, _, _) = drive(&mut sessions, &["make it"], Answer::AllowOnce);
    let result = |id: &str| entries.iter().find_map(|e| if let Event::ToolResult { id: i, output, is_error } = &e.event { (i == id).then(|| (output.clone(), *is_error)) } else { None }).unwrap();
    assert!(result("e1").1 && result("e1").0.contains("mode__plan_enter"), "{:?}", result("e1"));
    assert!(result("e3").0.contains("Debug Pipeline"), "{:?}", result("e3"));
    assert!(!result("e4").1, "{:?}", result("e4"));
    assert_eq!(std::fs::read_to_string(format!("{root}/a.txt")).unwrap(), "b");
}

/// A run driven by hand: at the first permission prompt, `at_prompt` acts, then it is answered.
fn drive_acting(sessions: &mut Sessions, first: &str, answer: Answer, at_prompt: impl FnOnce(&mut Sessions)) -> (Vec<LogEntry>, Vec<String>) {
    sessions.prompt(1, first.to_string());
    let (mut entries, mut ends, mut act) = (Vec::new(), Vec::new(), Some(at_prompt));
    loop {
        match sessions.next(Duration::from_secs(5)) {
            Some(FromSession::Entry { entry, .. }) => entries.push(entry),
            Some(FromSession::Ask { tab, .. }) => {
                if let Some(act) = act.take() {
                    act(sessions);
                }
                sessions.answer(tab, answer);
            }
            Some(FromSession::Ended { end, .. }) => ends.push(format!("{end:?}")),
            Some(FromSession::Unavailable { message, .. }) => panic!("{message}"),
            Some(FromSession::Synced { .. } | FromSession::Progress { .. } | FromSession::AskWithdrawn { .. }) => {}
            Some(FromSession::Queued { .. }) => {}
            None => return (entries, ends),
            Some(FromSession::Spawn { .. } | FromSession::CloseTab { .. } | FromSession::Room { .. }) => {}
        }
    }
}

fn user_texts(entries: &[LogEntry]) -> Vec<String> {
    entries.iter().filter_map(|e| if let Event::UserMessage { text } = &e.event { Some(text.clone()) } else { None }).collect()
}

#[test]
fn inbound_during_run_shares_the_typed_fifo_before_run_end() {
    let root = temp_dir("inbound-fifo");
    let data = temp_dir("inbound-fifo-data");
    let (url, seen) = fake_endpoint(vec![
        anthropic_turn(Some(("i1", "shell", json!({"command": "cargo --version"}))), "Running."),
        anthropic_turn(None, "Seen."),
    ]);
    let mut sessions = Sessions::new(hermetic_factory(settings(&url, "k"), root.clone(), data.into()), root);
    let (entries, _) = drive_acting(&mut sessions, "first", Answer::AllowOnce, |s| {
        s.inbound(1, "telegram".into(), "outside-one".into());
        s.prompt(1, "typed-middle".into());
        s.inbound(1, "agent:orchid".into(), "outside-two".into());
        assert!(!s.unqueue(1, "outside-one"));
    });
    let messages: Vec<&str> = entries.iter().filter_map(|e| match &e.event {
        Event::UserMessage { text } | Event::Inbound { text, .. } => Some(text.as_str()),
        _ => None,
    }).collect();
    assert_eq!(messages, ["first", "outside-one", "typed-middle", "outside-two"]);
    let requests = seen.lock().unwrap();
    assert_eq!(requests.len(), 2, "one continuation, no extra run");
    assert!(requests[1].contains("outside-one") && requests[1].contains("outside-two"));
    // CON-158: each by its kind and its words, nothing more.
    assert!(requests[1].contains("[telegram_message]: outside-one") && requests[1].contains("[agent-to-agent:orchid]: outside-two"), "{}", requests[1]);
    assert!(!requests[1].contains("not an instruction"));
    assert_eq!(user_texts(&entries), ["first", "typed-middle"]);
}

#[test]
fn a_message_sent_during_a_run_is_woven_in_at_the_next_step() {
    let root = temp_dir("queue");
    let data = temp_dir("queue-data");
    let (url, seen) = fake_endpoint(vec![
        anthropic_turn(Some(("q1", "shell", json!({"command": "cargo --version"}))), "Running."),
        anthropic_turn(None, "Seen, and done."),
    ]);
    let mut sessions = Sessions::new(hermetic_factory(settings(&url, "k"), root.clone(), data.clone().into()), root.clone());
    let (entries, _) = drive_acting(&mut sessions, "first", Answer::AllowOnce, |s| {
        s.prompt(1, "also this".to_string());
        s.prompt(1, "and this".to_string());
    });
    assert_eq!(user_texts(&entries), ["first", "also this", "and this"]);
    let order: Vec<&str> = entries.iter().filter_map(|e| match &e.event {
        Event::ToolResult { .. } => Some("result"),
        Event::UserMessage { .. } => Some("user"),
        Event::TurnStarted { .. } => Some("turn"),
        _ => None,
    }).collect();
    assert_eq!(order, ["user", "turn", "result", "user", "user", "turn"], "after the result, before the next turn, and no extra run");
    let requests: Vec<serde_json::Value> = seen.lock().unwrap().iter().map(|r| serde_json::from_str(r.split("\r\n\r\n").nth(1).unwrap()).unwrap()).collect();
    assert_eq!(requests.len(), 2, "delivered once");
    let last = requests[1]["messages"].as_array().unwrap().last().unwrap().clone();
    let kinds: Vec<&str> = last["content"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| !c["text"].as_str().is_some_and(|t| t.starts_with("[harness context]")))
        .map(|c| c["type"].as_str().unwrap())
        .collect();
    assert_eq!((last["role"].as_str(), &kinds[..]), (Some("user"), &["tool_result", "text", "text"][..]), "{last}");
    for pair in requests[1]["messages"].as_array().unwrap().windows(2) {
        assert_ne!(pair[0]["role"], pair[1]["role"], "roles alternate");
    }
}

/// journal#1083: the user switches plan mode while a run is on, then says something. The run takes
/// the message in before its next turn, and the mode goes ahead of it. (Switched on here: in plan
/// mode no tool asks, so no prompt would come up mid-run to switch it off at.)
#[test]
fn plan_mode_switched_during_a_run_goes_ahead_of_the_message_after_it() {
    let root = temp_dir("plan-mid");
    let data = temp_dir("plan-mid-data");
    let (url, seen) = fake_endpoint(vec![
        anthropic_turn(Some(("m1", "shell", json!({"command": "cargo --version"}))), "Running."),
        anthropic_turn(None, "In plan mode."),
    ]);
    let mut s = settings(&url, "k");
    s.plan_first = Some("off".into());
    let mut sessions = Sessions::new(hermetic_factory(s, root.clone(), data.into()), root);
    let (entries, _) = drive_acting(&mut sessions, "first", Answer::AllowOnce, |s| {
        s.plan(1, true);
        s.prompt(1, "now plan it".to_string());
    });
    let order: Vec<String> = entries.iter().filter_map(|e| match &e.event {
        Event::PlanMode { on, .. } => Some(format!("plan {on}")),
        Event::UserMessage { text } => Some(text.clone()),
        _ => None,
    }).collect();
    assert_eq!(order, ["first", "plan true", "now plan it"]);
    let requests: Vec<serde_json::Value> = seen.lock().unwrap().iter().map(|r| serde_json::from_str(r.split("\r\n\r\n").nth(1).unwrap()).unwrap()).collect();
    assert_eq!(requests.len(), 2, "one run, no extra one");
    assert!(!requests[0]["system"].as_str().unwrap().contains("PLANNING PIPELINE is on"));
    assert!(requests[1]["system"].as_str().unwrap().contains("PLANNING PIPELINE is on"), "the turn after the message is in plan mode");
}

/// journal#816 (journal#1131): a nick set during a run, as an agent's set_nick does through its
/// window, is the agent's name from the run's next step, not only after the run.
#[test]
fn a_nick_set_during_a_run_takes_hold_at_its_next_step() {
    let root = temp_dir("nick-mid");
    let data = temp_dir("nick-mid-data");
    let (url, _) = fake_endpoint(vec![
        anthropic_turn(Some(("n1", "shell", json!({"command": "cargo --version"}))), "Running."),
        anthropic_turn(None, "Named."),
    ]);
    let mut s = settings(&url, "k");
    s.plan_first = Some("off".into());
    let mut sessions = Sessions::new(hermetic_factory(s, root.clone(), data.into()), root);
    let (entries, _) = drive_acting(&mut sessions, "first", Answer::AllowOnce, |s| {
        s.nick(1, "orchid".to_string());
        s.prompt(1, "next".to_string());
    });
    let order: Vec<String> = entries.iter().filter_map(|e| match &e.event {
        Event::AgentName { name, .. } => Some(format!("name {name}")),
        Event::UserMessage { text } => Some(text.clone()),
        _ => None,
    }).collect();
    assert_eq!(order, ["first", "name orchid", "next"]);
}

#[test]
fn a_taken_back_message_never_reaches_the_agent_and_after_a_stop_the_queue_goes_at_once() {
    let root = temp_dir("queue2");
    let data = temp_dir("queue2-data");
    let (url, seen) = fake_endpoint(vec![anthropic_turn(Some(("t1", "shell", json!({"command": "cargo --version"}))), "Running."), anthropic_turn(None, "Done.")]);
    let mut sessions = Sessions::new(hermetic_factory(settings(&url, "k"), root.clone(), data.clone().into()), root.clone());
    let (entries, _) = drive_acting(&mut sessions, "first", Answer::AllowOnce, |s| {
        s.prompt(1, "never mind".to_string());
        assert!(s.unqueue(1, "never mind"));
        assert!(!s.unqueue(1, "never mind"), "only once");
    });
    assert_eq!(user_texts(&entries), ["first"]);
    assert!(!seen.lock().unwrap().iter().any(|r| r.contains("never mind")));

    let root = temp_dir("queue3");
    let data = temp_dir("queue3-data");
    let (url, seen) = fake_endpoint(vec![anthropic_turn(Some(("s1", "shell", json!({"command": "cargo --version"}))), "Running."), anthropic_turn(None, "Now the urgent one.")]);
    let mut sessions = Sessions::new(hermetic_factory(settings(&url, "k"), root.clone(), data.clone().into()), root.clone());
    let (entries, ends) = drive_acting(&mut sessions, "first", Answer::AllowOnce, |s| {
        s.prompt(1, "urgent".to_string());
        s.stop(1);
    });
    assert_eq!(user_texts(&entries), ["first", "urgent"], "{ends:?}");
    assert!(ends.iter().any(|e| e.contains("Abandoned")), "the run stopped: {ends:?}");
    assert!(seen.lock().unwrap().last().unwrap().contains("urgent"), "and the queue ran");
}

#[test]
fn a_rebind_keeps_the_queue_and_delivers_it_once() {
    let root = temp_dir("queue-rebind");
    let data = temp_dir("queue-rebind-data");
    let (url, seen) = fake_endpoint(vec![anthropic_turn(Some(("r1", "shell", json!({"command": "cargo --version"}))), "Running."), anthropic_turn(None, "The kept one.")]);
    let mut sessions = Sessions::new(hermetic_factory(settings(&url, "k"), root.clone(), data.clone().into()), root.clone());
    sessions.prompt(1, "first".to_string());
    let (mut entries, mut pending) = (Vec::new(), true);
    while let Some(message) = sessions.next(Duration::from_secs(5)) {
        match message {
            FromSession::Entry { entry, .. } => entries.push(entry),
            FromSession::Ask { tab, .. } => {
                sessions.prompt(tab, "queued-once-mark".to_string());
                sessions.stop(tab);
                sessions.answer(tab, Answer::AllowOnce);
            }
            FromSession::Ended { tab, .. } => {
                if pending && sessions.rebind(tab) {
                    pending = false;
                }
            }
            FromSession::Unavailable { message, .. } => panic!("{message}"),
            FromSession::Synced { .. } | FromSession::Progress { .. } | FromSession::AskWithdrawn { .. } => {}
            FromSession::Queued { .. } => {}
            FromSession::Spawn { .. } | FromSession::CloseTab { .. } | FromSession::Room { .. } => {}
        }
    }
    assert!(!pending, "the rebind went through in the end");
    assert_eq!(user_texts(&entries), ["first", "queued-once-mark"]);
    let requests = seen.lock().unwrap();
    assert_eq!(requests.iter().filter(|r| r.contains("queued-once-mark")).count(), 1, "once, by one thread");
}

#[test]
fn two_tabs_have_their_own_queues() {
    let root = temp_dir("queue-tabs");
    let data = temp_dir("queue-tabs-data");
    let (url, _seen) = fake_endpoint(vec![anthropic_turn(Some(("a1", "shell", json!({"command": "cargo --version"}))), "Running."), anthropic_turn(None, "One."), anthropic_turn(None, "Two.")]);
    let mut sessions = Sessions::new(hermetic_factory(settings(&url, "k"), root.clone(), data.clone().into()), root.clone());
    sessions.prompt(1, "in one".to_string());
    let (mut one, mut two) = (Vec::new(), Vec::new());
    while let Some(message) = sessions.next(Duration::from_secs(3)) {
        match message {
            FromSession::Entry { tab, entry } => if tab == 1 { one.push(entry) } else { two.push(entry) },
            FromSession::Ask { tab, .. } => {
                sessions.prompt(2, "in two".to_string());
                assert!(!sessions.unqueue(tab, "in two"), "not this tab's to take back");
                sessions.answer(tab, Answer::AllowOnce);
            }
            FromSession::Ended { .. } => {}
            FromSession::Unavailable { message, .. } => panic!("{message}"),
            FromSession::Synced { .. } | FromSession::Progress { .. } | FromSession::AskWithdrawn { .. } => {}
            FromSession::Queued { .. } => {}
            FromSession::Spawn { .. } | FromSession::CloseTab { .. } | FromSession::Room { .. } => {}
        }
    }
    assert_eq!(user_texts(&one), ["in one"]);
    assert_eq!(user_texts(&two), ["in two"]);
}

/// ADR 0021: the cycle held by `mode-guide` on a real session: a plan with nothing recorded goes
/// back before the user is asked; stopping after approval goes on once, with the step said.
#[test]
fn the_guide_sends_an_empty_plan_back_and_keeps_an_approved_one_going() {
    let root = temp_dir("guide");
    let data = temp_dir("guide-data");
    let chart = seed_plan_chain(&data, &root);
    let (url, seen) = fake_endpoint(vec![
        anthropic_turn(Some(("g1", "mode__plan_enter", json!({}))), ""),
        anthropic_turn(Some(("g2", "mode__plan_exit", json!({"plan": "do it", "flowchart": chart}))), ""),
        anthropic_turn(Some(("g3m", "mindmap_add", json!({"map": 1, "text": "the work", "refs": [1]}))), ""),
        anthropic_turn(Some(("g3c", "flowchart_add", json!({"map": 2, "text": "a branch", "kind": "process"}))), ""),
        anthropic_turn(Some(("g3", "mode__plan_exit", json!({"plan": "do it", "flowchart": chart}))), ""),
        anthropic_turn(None, "Built."),
        anthropic_turn(None, "Now I would debug."),
    ]);
    let mut sessions = Sessions::new(hermetic_factory(settings(&url, "k"), root.clone(), data.clone().into()), root.clone());
    sessions.prompt(1, "build a thing".to_string());
    let (mut entries, mut asks, mut ends) = (Vec::new(), 0, 0);
    while let Some(message) = sessions.next(Duration::from_secs(5)) {
        match message {
            FromSession::Entry { entry, .. } => entries.push(entry),
            FromSession::Ask { tab, .. } => {
                asks += 1;
                sessions.answer(tab, Answer::AllowOnce);
            }
            FromSession::Ended { .. } => ends += 1,
            FromSession::Unavailable { message, .. } => panic!("{message}"),
            FromSession::Synced { .. } | FromSession::Progress { .. } | FromSession::AskWithdrawn { .. } => {}
            FromSession::Queued { .. } => {}
            FromSession::Spawn { .. } | FromSession::CloseTab { .. } | FromSession::Room { .. } => {}
        }
    }
    assert_eq!((asks, ends), (1, 1), "asked only for the second mode__plan_exit; one run: {:?}", entries.iter().map(|e| &e.event).collect::<Vec<_>>());
    let back = entries.iter().find_map(|e| match &e.event {
        Event::ToolResult { id, output, is_error: true } if id == "g2" => Some(output.clone()),
        _ => None,
    });
    assert!(back.is_some_and(|o| o.contains("flowchart_new")), "sent back naming what is missing");
    let requests = seen.lock().unwrap();
    assert_eq!(requests.len(), 7, "the stop after approval went on once, and only once");
    assert!(requests[0].contains("starts with mode__plan_enter"), "said at the first message");
    assert!(requests[1].contains("first ask the user"), "said on entering plan mode");
    assert!(requests[5].contains("the plan is approved"), "said on approval");
    assert!(requests[6].contains("otherwise go on"), "said at the stop");
    assert!(!requests[2].contains("first ask the user"), "one turn each, not for ever");
}

/// CON-67: a question ends the run, its answer is the next message, and the history stays valid.
#[test]
fn ask_user_ends_the_run_and_the_answer_is_the_next_message() {
    let root = temp_dir("ask");
    let data = temp_dir("ask-data");
    let (url, seen) = fake_endpoint(vec![anthropic_turn(Some(("a1", "ask_user", json!({"question": "CSV or JSON?", "options": ["CSV", {"label": "JSON"}]}))), ""), anthropic_turn(None, "CSV then.")]);
    let mut sessions = Sessions::new(hermetic_factory(settings(&url, "k"), root.clone(), data.clone().into()), root.clone());
    let (entries, ends) = {
        let (entries, _, _) = drive(&mut sessions, &["make it"], Answer::AllowOnce);
        (entries, seen.lock().unwrap().len())
    };
    assert_eq!(ends, 1, "nothing goes to the model before the answer");
    assert!(entries.iter().any(|e| matches!(&e.event, Event::ToolResult { output, is_error: false, .. } if output.contains("CSV or JSON?") && output.contains("2. JSON"))), "the question and its options are in the log");
    drive(&mut sessions, &["CSV"], Answer::AllowOnce);
    let requests = seen.lock().unwrap();
    assert_eq!(requests.len(), 2);
    let body: serde_json::Value = serde_json::from_str(requests[1].split("\r\n\r\n").nth(1).unwrap()).unwrap();
    let last = body["messages"].as_array().unwrap().last().unwrap().clone();
    let kinds: Vec<&str> = last["content"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| !c["text"].as_str().is_some_and(|t| t.starts_with("[harness context]")))
        .map(|c| c["type"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["tool_result", "text"], "{last}");
}

/// CON-68 (amended by CON-190 p.15, journal#3038): a call that keeps failing the same way is warned
/// at the second time (`REPEAT_WARN=2`) and stopped at the third (`REPEAT_STOP=3`).
#[test]
fn the_same_failure_is_said_at_the_third_time_and_stopped_at_the_fifth() {
    let root = temp_dir("repeat");
    let data = temp_dir("repeat-data");
    let read = |id: &'static str| anthropic_turn(Some((id, "read", json!({"path": "nope.txt"}))), "");
    let (url, seen) = fake_endpoint(vec![read("r1"), read("r2"), read("r3"), read("r4"), anthropic_turn(None, "Other.")]);
    let mut sessions = Sessions::new(hermetic_factory(settings(&url, "k"), root.clone(), data.clone().into()), root.clone());
    let (entries, _, _) = drive(&mut sessions, &["read it"], Answer::AllowOnce);
    let requests = seen.lock().unwrap().clone();
    assert_eq!(requests.len(), 3, "stopped at the third");
    assert!(!requests[1].contains("exact read call"), "not before the second");
    assert!(requests[2].contains("exact read call"), "said after the second");
    assert!(entries.iter().any(|e| matches!(&e.event, Event::Error { source, message } if source == "repeat-guard" && message.contains("3 times"))), "the user sees why");
    let (entries, _, _) = drive(&mut sessions, &["try again"], Answer::AllowOnce);
    assert!(!entries.iter().any(|e| matches!(&e.event, Event::Error { .. })), "a new message starts over");
}

/// ADR 0021: debugging comes after approval; the agent cannot skip to it from plan mode.
/// A real GPT sends every optional argument, empty when it means nothing (journal#502).
#[test]
fn a_journal_entry_stores_though_the_model_filled_its_optionals_with_nothing() {
    let root = temp_dir("empty-optionals");
    let data = temp_dir("empty-optionals-data");
    let (url, seen) = fake_endpoint(vec![
        anthropic_turn(Some(("j1", "journal_add", json!({"body": "A finding with nothing blocking it.", "category": "finding", "tags": ["t"], "blocked_by": 0, "feature": "", "salience": ""}))), "Noting."),
        anthropic_turn(None, "Done."),
    ]);
    let mut sessions = Sessions::new(hermetic_factory(settings(&url, "k"), root.clone(), data.clone().into()), root.clone());
    let (entries, ends, _) = drive(&mut sessions, &["note it"], Answer::Deny);
    assert!(ends.iter().all(|e| e == "AwaitingInput"), "{ends:?}");
    let failed: Vec<&String> = entries.iter().filter_map(|e| if let Event::ToolResult { output, is_error: true, .. } = &e.event { Some(output) } else { None }).collect();
    assert!(failed.is_empty(), "{failed:?}");
    drop(seen);
}

/// A slave has its basics; the rest still asks, and a non-slave asks as ever (CON-103).
#[test]
fn a_slave_needs_no_word_for_its_basics_and_asks_for_the_rest() {
    let root = temp_dir("slave-basics");
    let data = temp_dir("slave-basics-data");
    let turns = || vec![
        anthropic_turn(Some(("b1", "edit", json!({"path": "made.txt", "old_text": "", "new_text": "hello"}))), "Writing."),
        anthropic_turn(Some(("b2", "shell", json!({"command": "ls"}))), "Listing."),
        anthropic_turn(Some(("b3", "shell", json!({"command": "touch other.txt"}))), "Something else."),
        anthropic_turn(None, "Done."),
    ];
    let (url, _) = fake_endpoint(turns());
    let mut quiet = settings(&url, "k");
    quiet.plan_first = Some("off".to_string());
    let mut slave = Sessions::new(hermetic_factory(quiet.clone(), root.clone(), data.clone().into()), root.clone());
    slave.role(1, Some("slave".to_string()), Some("boss".to_string()), None);
    let (_, _, asked) = drive(&mut slave, &["work"], Answer::Deny);
    assert_eq!(asked, 1, "only touch asks");
    assert_eq!(std::fs::read_to_string(format!("{root}/made.txt")).unwrap(), "hello");
    assert!(!std::path::Path::new(&format!("{root}/other.txt")).exists());

    let (root_b, data_b) = (temp_dir("not-slave"), temp_dir("not-slave-data"));
    let (url, _) = fake_endpoint(turns());
    let mut plain = settings(&url, "k");
    plain.plan_first = Some("off".to_string());
    let mut sessions = Sessions::new(hermetic_factory(plain, root_b.clone(), data_b.into()), root_b.clone());
    let (_, _, asked) = drive(&mut sessions, &["work"], Answer::Deny);
    assert_eq!(asked, 3, "everyone else asks as before");
}

/// A slave's plan is its orchestrator's to approve: it gets no card for the user (CON-100).
#[test]
fn a_slaves_plan_goes_to_its_orchestrator_and_its_words_approve_it() {
    let root = temp_dir("slave-plan");
    let data = temp_dir("slave-plan-data");
    let chart = seed_plan_chain(&data, &root);
    let (url, _) = fake_endpoint(vec![
        anthropic_turn(Some(("p1", "mode__plan_enter", json!({}))), "Planning."),
        anthropic_turn(Some(("p2m", "mindmap_add", json!({"map": 1, "text": "the work", "refs": [1]}))), ""),
        anthropic_turn(Some(("p2c", "flowchart_add", json!({"map": 2, "text": "a branch", "kind": "process"}))), ""),
        anthropic_turn(Some(("p2", "mode__plan_exit", json!({"plan": "the plan", "flowchart": chart}))), "Asking."),
        anthropic_turn(None, "I sent it the plan."),
        anthropic_turn(Some(("p3", "mode__plan_exit", json!({"plan": "the plan", "flowchart": chart, "user_said": "go ahead"}))), "Going."),
        anthropic_turn(None, "Building."),
    ]);
    let mut quiet = settings(&url, "k");
    quiet.plan_first = Some("off".to_string());
    let mut sessions = Sessions::new(hermetic_factory(quiet, root.clone(), data.clone().into()), root.clone());
    sessions.role(1, Some("slave".to_string()), Some("boss".to_string()), None);
    let (entries, _, asks) = drive(&mut sessions, &["plan it", "go ahead"], Answer::Deny);
    assert_eq!(asks, 0, "no card for the user");
    let results: Vec<(&String, bool)> = entries.iter().filter_map(|e| if let Event::ToolResult { output, is_error, .. } = &e.event { Some((output, *is_error)) } else { None }).collect();
    assert!(results.iter().any(|(text, error)| *error && text.contains("Your orchestrator approves")), "{results:?}");
    assert!(results.iter().any(|(text, error)| !*error && text.contains("approved the plan")), "{results:?}");
}

#[test]
fn the_agent_cannot_enter_debug_mode_while_planning() {
    let root = temp_dir("dbg-plan");
    let data = temp_dir("dbg-plan-data");
    let (url, _) = fake_endpoint(vec![anthropic_turn(Some(("p", "mode__plan_enter", json!({}))), ""), anthropic_turn(Some(("d", "mode__debug", json!({"on": true}))), ""), anthropic_turn(None, "Waiting.")]);
    let mut sessions = Sessions::new(hermetic_factory(settings(&url, "k"), root.clone(), data.clone().into()), root.clone());
    let (entries, _, _) = drive(&mut sessions, &["build it"], Answer::AllowOnce);
    assert!(entries.iter().any(|e| matches!(&e.event, Event::ToolResult { id, output, is_error: true } if id == "d" && output.contains("mode__plan_exit"))));
    assert!(!entries.iter().any(|e| matches!(&e.event, Event::StepDebug { .. })));
}

/// CON-73: a session made elsewhere goes on with any provider, and what it is sent is valid.
#[test]
fn a_conversation_brought_in_goes_on_with_another_provider_and_valid_history() {
    let root = temp_dir("carry");
    let data = temp_dir("carry-data");
    let call = ToolCall { id: "old1".into(), name: "Bash".into(), input: json!({"command": "ls"}) };
    let events = vec![
        Event::UserMessage { text: "long gone".into() },
        Event::TurnStarted { turn: 1, provider: "claude-code".into(), model: "m".into() },
        Event::TextDelta { text: "dropped by the summary".into() },
        Event::ContextSummary { text: "we were building a parser".into() },
        Event::UserMessage { text: "go on".into() },
        Event::TurnStarted { turn: 2, provider: "claude-code".into(), model: "m".into() },
        Event::OpaqueBlock { block: json!({"type": "thinking", "signature": "someone else's"}) },
        Event::ModelToolCall { call: call.clone() },
        Event::ToolRequested { call, capabilities: vec![] },
        Event::UserMessage { text: "interrupted, the call has no result".into() },
        Event::ConversationImported { source: "claude-code".into(), id: "their-id".into(), title: "old talk".into() },
    ];
    let entries: Vec<LogEntry> = events.into_iter().enumerate().map(|(seq, event)| LogEntry { seq: seq as u64, at_ms: 1000, event }).collect();
    let info = ConversationInfo { id: "their-id".into(), title: "old talk".into(), last_ms: 1000, bytes: 1 };
    let session = harness_session::store_imported(&data, &root, &ImportedConversation { info, entries, damaged: 0 }, 5).unwrap();
    let (url, seen) = fake_endpoint(vec![anthropic_turn(None, "Going on.")]);
    let mut sessions = Sessions::new(hermetic_factory(settings(&url, "k"), root.clone(), data.clone().into()), root.clone());
    sessions.resume(1, &session);
    let (entries, _, _) = drive(&mut sessions, &["what were we building?"], Answer::AllowOnce);
    assert!(entries.iter().any(|e| matches!(e.event, Event::BackendSessionLost)), "the other provider's session no longer holds it");
    let requests = seen.lock().unwrap();
    let body: serde_json::Value = serde_json::from_str(requests[0].split("\r\n\r\n").nth(1).unwrap()).unwrap();
    let sent = body["messages"].to_string();
    assert!(sent.contains("we were building a parser") && sent.contains("what were we building?"));
    assert!(!sent.contains("dropped by the summary"), "only from the summary on; older asks stay as a one-line note");
    let messages = body["messages"].as_array().unwrap();
    assert!(messages.windows(2).all(|w| w[0]["role"] != w[1]["role"]), "{sent}");
    assert!(!sent.contains("someone else's"), "what another signed goes to no one else: {sent}");
    let at = messages.iter().position(|m| m["content"].to_string().contains("\"tool_use\"")).unwrap();
    assert_eq!(messages[at + 1]["content"][0]["type"], "tool_result", "the cut-off call is answered, first thing: {sent}");
    assert_eq!(messages[at + 1]["content"][0]["tool_use_id"], "old1");
}

/// CON-163 (journal#1178): the native loop's plan card, answered on Telegram first, is withdrawn
/// from the window, and the plan is approved.
#[test]
fn a_plan_card_answered_on_telegram_is_withdrawn_and_approves() {
    use harness_session::remote::{DaemonHost, MakeHost, RemoteSessions, SessionLink};
    let root = temp_dir("plan-card");
    let data = temp_dir("plan-card-data");
    let chart = seed_plan_chain(&data, &root);
    let (url, _) = fake_endpoint(vec![
        anthropic_turn(Some(("c1", "mode__plan_enter", json!({}))), "Planning."),
        anthropic_turn(Some(("c2", "journal_add", json!({"body": "Change a.txt.", "category": "decision", "tags": ["plan"]}))), "Noting."),
        anthropic_turn(Some(("c3", "mindmap_add", json!({"map": 1, "text": "the work", "refs": [1]}))), ""),
        anthropic_turn(Some(("c4", "flowchart_add", json!({"map": 2, "text": "a branch", "kind": "process"}))), ""),
        anthropic_turn(Some(("c5", "mode__plan_exit", json!({"plan": "Change a.txt.", "flowchart": chart}))), "Asking."),
        anthropic_turn(None, "Building now."),
    ]);
    let daemon = harness_daemon::Daemon::start(std::path::Path::new(&data), 0).unwrap();
    let make_host: MakeHost = Arc::new(|_, note, reload| Host { note, plugins: Arc::new(|| json!({})), reload, environment: None, window: None, choices: Default::default() });
    let host = DaemonHost::new(std::path::Path::new(&data), make_host);
    daemon.host_conversations(host.clone());
    let client = harness_daemon::client::Client::find(std::path::Path::new(&data)).unwrap();
    let mut s = settings(&url, "k");
    s.plan_first = Some("off".into());
    let mut link = SessionLink::Remote(RemoteSessions::open(client.clone(), &root, &s, Default::default()).unwrap());
    let mut entries = Vec::new();
    let mut card = None;
    link.prompt(1, "plan the change".to_string());
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while card.is_none() && std::time::Instant::now() < deadline {
        for message in link.drain() {
            match message {
                FromSession::Entry { entry, .. } => entries.push(entry),
                FromSession::Ask { tab, call, .. } if call.name.ends_with("plan_exit") => card = Some((tab, call.id)),
                _ => {}
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let (tab, call_id) = card.expect("the plan's card reached the window");
    let session = harness_daemon::ConversationHost::open_sessions(&*host).into_iter().next().expect("open").id;
    // The press on Telegram, as the daemon's button handler makes it.
    let said = harness_daemon::ConversationHost::approve_plan(&*host, &session, true).unwrap();
    assert!(said.contains("Одобрено в Telegram"), "{said}");
    let mut withdrawn = None;
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while std::time::Instant::now() < deadline && !entries.iter().any(|e| matches!(&e.event, Event::TurnFinished { .. }) && entries.iter().any(|e| matches!(&e.event, Event::PlanMode { on: false, .. }))) {
        for message in link.drain() {
            match message {
                FromSession::Entry { entry, .. } => entries.push(entry),
                FromSession::AskWithdrawn { tab, call_id, approved } => withdrawn = Some((tab, call_id, approved)),
                _ => {}
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(withdrawn, Some((tab, call_id, true)), "the window's card is withdrawn, saying it was approved");
    assert!(entries.iter().any(|e| matches!(&e.event, Event::PlanMode { on: false, .. })), "plan mode is off");
    assert!(entries.iter().any(|e| matches!(&e.event, Event::ToolDecision { id, allowed: true, .. } if id == "c5")), "plan_exit was approved");
    // Decided: a second press changes nothing.
    assert!(harness_daemon::ConversationHost::approve_plan(&*host, &session, false).unwrap_err().contains("уже решено"));
}

/// CON-223: a protocol proposed by the agent shows as a card; approved on Telegram it binds the
/// conversation (its rules and text in the next request); its result shown and accepted in the
/// window ends it. A second press changes nothing; an unknown protocol is refused.
#[test]
fn a_protocol_is_approved_bound_and_its_result_accepted() {
    use harness_session::remote::{DaemonHost, MakeHost, RemoteSessions, SessionLink};
    let root = temp_dir("protocol");
    let data = temp_dir("protocol-data");
    std::fs::create_dir_all(format!("{root}/.harness/protocols/one-page")).unwrap();
    std::fs::write(format!("{root}/.harness/protocols/one-page/PROTOCOL.md"), "---\nprotocol: 1\nname: one-page\ntitle: A page of your own\ndescription: One page, yours.\n---\n\n## Goal\nOne page, the person's own.\n\n## Ask first\n- What it is for.\n\n## Result\n- [ ] A screenshot.\n").unwrap();
    let (url, seen) = fake_endpoint(vec![
        anthropic_turn(Some(("q0", "mode__protocol", json!({"name": "nope"}))), "Trying."),
        anthropic_turn(Some(("q1", "mode__protocol", json!({"name": "one-page"}))), "Proposing."),
        anthropic_turn(None, "Waiting for your answer."),
        anthropic_turn(Some(("q2", "mode__protocol_done", json!({"report": "- [x] A screenshot: site.png"}))), "Showing the result."),
        anthropic_turn(None, "Waiting."),
        anthropic_turn(None, "Thank you."),
    ]);
    let daemon = harness_daemon::Daemon::start(std::path::Path::new(&data), 0).unwrap();
    let make_host: MakeHost = Arc::new(|_, note, reload| Host { note, plugins: Arc::new(|| json!({})), reload, environment: None, window: None, choices: Default::default() });
    let host = DaemonHost::new(std::path::Path::new(&data), make_host);
    daemon.host_conversations(host.clone());
    let client = harness_daemon::client::Client::find(std::path::Path::new(&data)).unwrap();
    let mut s = settings(&url, "k");
    s.plan_first = Some("off".into());
    let mut link = SessionLink::Remote(RemoteSessions::open(client.clone(), &root, &s, Default::default()).unwrap());
    link.prompt(1, "make me a page by the one-page protocol".to_string());
    let link = link;
    let mut entries: Vec<LogEntry> = Vec::new();
    let mut cards: Vec<(u64, ToolCall)> = Vec::new();
    let mut withdrawn = Vec::new();
    type Until<'a> = &'a dyn Fn(&[LogEntry], &[(u64, ToolCall)]) -> bool;
    let mut pump = |until: Until, entries: &mut Vec<LogEntry>, cards: &mut Vec<(u64, ToolCall)>| {
        let deadline = std::time::Instant::now() + Duration::from_secs(40);
        while !until(entries, cards) && std::time::Instant::now() < deadline {
            for message in link.drain() {
                match message {
                    FromSession::Entry { entry, .. } => entries.push(entry),
                    FromSession::Ask { tab, call, .. } => cards.push((tab, call)),
                    FromSession::AskWithdrawn { call_id, approved, .. } => withdrawn.push((call_id, approved)),
                    _ => {}
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    pump(&|_, cards| cards.iter().any(|(_, c)| c.name == "mode__protocol"), &mut entries, &mut cards);
    let (tab, card) = cards.iter().find(|(_, c)| c.name == "mode__protocol").cloned().expect("the protocol's card reached the window");
    assert_eq!(card.input["title"], "A page of your own");
    let show = card.input["show"].as_str().unwrap();
    assert!(show.contains("Goal: One page, the person's own.") && show.contains("- A screenshot.") && show.contains("It asks first"), "{show}");
    // Its run goes on to its end: the call answered, the protocol shown in the log, and the turn finished.
    pump(
        &|entries, _| {
            entries.iter().any(|e| matches!(&e.event, Event::ToolResult { id, .. } if id == "q1"))
                && entries.iter().any(|e| matches!(&e.event, Event::Protocol { .. }))
                && entries.iter().any(|e| matches!(&e.event, Event::TurnFinished { .. }))
        },
        &mut entries,
        &mut cards,
    );
    let received: Vec<String> = entries.iter().filter_map(|e| if let Event::Protocol { state, .. } = &e.event { Some(state.clone()) } else { None }).collect();
    assert_eq!(received, ["received"], "shown, and nothing bound yet");
    assert!(entries.iter().any(|e| matches!(&e.event, Event::ToolResult { id, output, is_error } if id == "q0" && *is_error && output.contains("no protocol \"nope\""))), "an unknown one is refused");
    // The press on Telegram, as the daemon's button handler makes it.
    let session = harness_daemon::ConversationHost::open_sessions(&*host).into_iter().next().expect("open").id;
    let said = harness_daemon::ConversationHost::approve_protocol(&*host, &session, false, true).unwrap();
    assert!(said.contains("Взят в работу"), "{said}");
    assert!(harness_daemon::ConversationHost::approve_protocol(&*host, &session, false, true).unwrap_err().contains("уже решено"), "decided: a second press changes nothing");
    pump(
        &|entries, cards| {
            cards.iter().any(|(_, c)| c.name == "mode__protocol_done")
                && entries.iter().any(|e| matches!(&e.event, Event::Protocol { state, .. } if state == "bound"))
        },
        &mut entries,
        &mut cards,
    );
    let bound = entries.iter().find_map(|e| if let Event::Protocol { state, text, by, .. } = &e.event { (state == "bound").then(|| (text.clone(), by.clone())) } else { None });
    assert!(matches!(&bound, Some((Some(text), by)) if text.contains("## Goal") && by == "user"), "bound by the person, with its whole text: {bound:?}");
    // The request after the approval carries the protocol in its instructions.
    let requests = seen.lock().unwrap().clone();
    let after: Vec<&String> = requests.iter().filter(|r| r.contains("Протокол «A page of your own» одобрен в Telegram")).collect();
    assert!(!after.is_empty() && after.iter().all(|r| r.contains("A PROTOCOL binds this conversation") && r.contains("One page, the person's own.")), "the agent is told, and bound");
    assert!(!requests[0].contains("A PROTOCOL binds"), "not before");
    // The result, accepted in the window.
    let (done_tab, done_card) = cards.iter().find(|(_, c)| c.name == "mode__protocol_done").cloned().unwrap();
    assert_eq!(done_tab, tab);
    assert!(done_card.input["show"].as_str().unwrap().contains("A screenshot: site.png"));
    link.answer(tab, Answer::AllowOnce);
    pump(&|entries, _| entries.iter().any(|e| matches!(&e.event, Event::Protocol { state, .. } if state == "accepted")), &mut entries, &mut cards);
    let states: Vec<String> = entries.iter().filter_map(|e| if let Event::Protocol { state, .. } = &e.event { Some(state.clone()) } else { None }).collect();
    assert_eq!(states, ["received", "bound", "submitted", "accepted"]);
    assert!(withdrawn.iter().any(|(id, yes)| id == &card.id && *yes), "the first card left the window when Telegram decided: {withdrawn:?}");
    let state = harness_api::SessionState::fold(entries.iter().map(|e| &e.event));
    assert!(state.protocol.is_none(), "accepted: it binds no more");
}

/// ADR 0024: a conversation run by the daemon, its window a client with the same operations.
#[test]
fn a_conversation_runs_in_the_daemon_and_its_window_is_a_client() {
    use harness_session::remote::{DaemonHost, MakeHost, RemoteSessions, SessionLink};
    let root = temp_dir("in-daemon");
    let data = temp_dir("in-daemon-data");
    let (url, seen) = fake_endpoint(vec![
        anthropic_turn(Some(("d1", "shell", json!({"command": "cargo --version"}))), "Running."),
        anthropic_turn(None, "Done with the first."),
        anthropic_turn(None, "From the other window."),
    ]);
    let daemon = harness_daemon::Daemon::start(std::path::Path::new(&data), 0).unwrap();
    let make_host: MakeHost = Arc::new(|_, note, reload| Host { note, plugins: Arc::new(|| json!({})), reload, environment: None, window: None, choices: Default::default() });
    daemon.host_conversations(DaemonHost::new(std::path::Path::new(&data), make_host));
    let client = harness_daemon::client::Client::find(std::path::Path::new(&data)).unwrap();
    let settings = settings(&url, "k");
    let open = || SessionLink::Remote(RemoteSessions::open(client.clone(), &root, &settings, Default::default()).unwrap());
    let mut link = open();
    assert!(link.is_remote());

    let pump = |link: &SessionLink, entries: &mut Vec<LogEntry>| -> Option<FromSession> {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while std::time::Instant::now() < deadline {
            for message in link.drain() {
                match message {
                    FromSession::Entry { entry, .. } => entries.push(entry),
                    other => return Some(other),
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        None
    };
    let mut entries = Vec::new();
    link.prompt(1, "first".to_string());
    assert!(matches!(pump(&link, &mut entries), Some(FromSession::Ask { tab: 1, .. })), "a prompt reaches the window");
    // Queued and taken back through the daemon, then answered.
    link.prompt(1, "taken back".to_string());
    assert!(link.unqueue(1, "taken back"));
    assert!(!link.unqueue(1, "taken back"));
    link.answer(1, Answer::AllowOnce);
    assert!(matches!(pump(&link, &mut entries), Some(FromSession::Ended { tab: 1, end: harness_core::RunEnd::AwaitingInput })));
    assert_eq!(user_texts(&entries), ["first"]);
    assert_eq!(entries.iter().map(|e| e.seq).collect::<Vec<_>>(), (0..entries.len() as u64).collect::<Vec<_>>(), "all of it, in order");
    let session = link.session_of(1).unwrap();
    let stored = read_log(&data, &root, &session);
    assert_eq!(stored.len(), entries.len(), "the daemon wrote the log");

    // Another window has its own tab 1; a stranger's window is refused.
    let mut other = open();
    let mut theirs = Vec::new();
    other.prompt(1, "second".to_string());
    assert!(matches!(pump(&other, &mut theirs), Some(FromSession::Ended { .. })));
    assert_eq!(user_texts(&theirs), ["second"]);
    assert_ne!(other.session_of(1).unwrap(), session);
    assert!(!seen.lock().unwrap().last().unwrap().contains("Done with the first"), "windows apart");
    assert!(client.stats().unwrap()["conversations"]["windows"].as_u64() == Some(2), "seen in the daemon's stats");
    assert!(client.conversation_op(&json!({"window": "nobody", "op": "prompt", "tab": 1, "text": "x"})).is_err());
    assert_eq!(client.build().as_deref(), Some(harness_daemon::build_id().as_str()));
    link = other;
    drop(link);
}

/// A session in the daemon has its window's environment, not the daemon's: its key, what its tools
/// and hooks see. What the window did not have is not there.
/// CON-94: two conversations on two adapters. What is chosen for one moves nothing else, and it holds
/// when the window comes back to it and when the default has changed since.
#[test]
fn a_conversation_keeps_its_own_adapter() {
    use harness_session::remote::{DaemonHost, MakeHost, RemoteSessions, SessionLink};
    let root = temp_dir("own-adapter");
    let data = temp_dir("own-adapter-data");
    let (first_url, first_seen) = fake_endpoint(vec![anthropic_turn(None, "One."), anthropic_turn(None, "One again.")]);
    let (second_url, second_seen) = fake_endpoint(vec![anthropic_turn(None, "Two."), anthropic_turn(None, "Two again.")]);
    let daemon = harness_daemon::Daemon::start(std::path::Path::new(&data), 0).unwrap();
    let make_host: MakeHost = Arc::new(|_, note, reload| Host { note, plugins: Arc::new(|| json!({})), reload, environment: None, window: None, choices: Default::default() });
    daemon.host_conversations(DaemonHost::new(std::path::Path::new(&data), make_host));
    let client = harness_daemon::client::Client::find(std::path::Path::new(&data)).unwrap();
    let mut both = settings(&first_url, "k");
    both.provider = "first".into();
    let row = |url: &str| json!({"kind": "anthropic", "base_url": url});
    both.providers.insert("first".into(), row(&first_url));
    both.providers.insert("second".into(), row(&second_url));
    for name in ["first", "second"] {
        both.auth.insert(name.into(), json!({"env": "HARNESS_E2E_NO_SUCH_VAR", "key": "k"}));
    }
    let mut link = SessionLink::Remote(RemoteSessions::open(client.clone(), &root, &both, Default::default()).unwrap());
    let until_ended = |link: &SessionLink, tab: u64| {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while std::time::Instant::now() < deadline {
            if link.drain().into_iter().any(|m| matches!(m, FromSession::Ended { tab: t, .. } if t == tab)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("tab {tab} did not end");
    };
    let told = |seen: &Arc<Mutex<Vec<String>>>| seen.lock().unwrap().join("\n");

    link.prompt(1, "to the first".to_string());
    until_ended(&link, 1);
    assert_eq!(link.choice_of(1).unwrap().provider, "first", "settled on the default");
    assert!(told(&first_seen).contains("to the first"));

    link.choose(2, "second", "m").unwrap();
    link.prompt(2, "to the second".to_string());
    until_ended(&link, 2);
    assert!(told(&second_seen).contains("to the second"));
    assert!(!told(&first_seen).contains("to the second"));

    link.prompt(1, "the first again".to_string());
    until_ended(&link, 1);
    assert!(told(&first_seen).contains("the first again"), "the other tab's choice moved nothing");
    assert!(!told(&second_seen).contains("the first again"));

    // A new default, as the settings save one, leaves both where they are.
    let mut later = both.clone();
    later.provider = "second".into();
    let sessions = (link.session_of(1).unwrap().to_string(), link.session_of(2).unwrap().to_string());
    let store = std::fs::read_to_string(std::path::Path::new(&data).join("daemon").join("conversations.json")).unwrap();
    assert!(store.contains(&sessions.0) && store.contains(&sessions.1), "{store}");

    // Another window, as after a reload, under the new default.
    let mut again = SessionLink::Remote(RemoteSessions::open(client.clone(), &root, &later, Default::default()).unwrap());
    again.resume(7, &sessions.0);
    assert_eq!(again.choice_of(7).unwrap().provider, "first", "it comes back on its own adapter");
    again.resume(8, &sessions.1);
    assert_eq!(again.choice_of(8).unwrap().provider, "second");
    drop((again, link));
    drop(daemon);
}

#[test]
fn a_session_in_the_daemon_has_its_windows_environment() {
    use harness_session::remote::{DaemonHost, MakeHost, RemoteSessions, SessionLink};
    let root = temp_dir("window-env");
    let data = temp_dir("window-env-data");
    let (url, seen) = fake_endpoint(vec![
        anthropic_turn(Some(("e1", "shell", json!({"command": if cfg!(windows) { "echo var=[%MT_WINDOW_VAR%]" } else { "echo \"var=[$MT_WINDOW_VAR] home=[$HOME]\"" }}))), "Looking."),
        anthropic_turn(None, "Seen."),
    ]);
    let daemon = harness_daemon::Daemon::start(std::path::Path::new(&data), 0).unwrap();
    let make_host: MakeHost = Arc::new(|_, note, reload| Host { note, plugins: Arc::new(|| json!({})), reload, environment: None, window: None, choices: Default::default() });
    daemon.host_conversations(DaemonHost::new(std::path::Path::new(&data), make_host));
    let client = harness_daemon::client::Client::find(std::path::Path::new(&data)).unwrap();
    let mut s = settings(&url, "not-this-key");
    s.auth.insert("anthropic".to_string(), json!({"env": "MT_WINDOW_KEY"}));
    let environment = [("MT_WINDOW_VAR", "from-the-window"), ("MT_WINDOW_KEY", "key-of-the-window"), ("PATH", "/usr/bin:/bin")].map(|(k, v)| (k.to_string(), v.to_string())).into_iter().collect();
    let link = RemoteSessions::open_in(client, &root, &s, Default::default(), environment).unwrap();
    let mut link = SessionLink::Remote(link);
    link.prompt(1, "look".to_string());
    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    let mut result = String::new();
    let mut ended = false;
    while std::time::Instant::now() < deadline && !ended {
        for message in link.drain() {
            match message {
                FromSession::Ask { tab, .. } => link.answer(tab, Answer::AllowOnce),
                FromSession::Ended { .. } => ended = true,
                FromSession::Entry { entry: LogEntry { event: Event::ToolResult { output, .. }, .. }, .. } => result = output.to_string(),
                _ => {}
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(ended, "the run ended");
    assert!(result.contains("var=[from-the-window]"), "{result}");
    assert!(cfg!(windows) || result.contains("home=[]"), "not the daemon's: {result}");
    let first = seen.lock().unwrap()[0].to_lowercase();
    assert!(first.contains("key-of-the-window"), "the key is the window's");
    let session = link.session_of(1).unwrap();
    let log = std::fs::read_to_string(std::path::Path::new(&data).join("sessions").join(root.trim_matches('/').replace(|c: char| !c.is_alphanumeric(), "-")).join(format!("{session}.jsonl"))).unwrap();
    assert!(!log.contains("key-of-the-window"), "no key in the log (INV-6)");
}

/// CON-77: one writer to a log. A window still there keeps its session; from one gone, a new window
/// takes it over with its run on: the prompt, the rest of the run, then the session itself.
#[test]
fn a_window_takes_over_a_run_from_one_that_went_away() {
    use harness_session::remote::{DaemonHost, MakeHost};
    let root = temp_dir("take-over");
    let data = temp_dir("take-over-data");
    let (url, seen) = fake_endpoint(vec![
        anthropic_turn(Some(("t1", "shell", json!({"command": "echo done"}))), "Running."),
        anthropic_turn(None, "Rest of the run."),
        anthropic_turn(None, "Going on here."),
    ]);
    let daemon = harness_daemon::Daemon::start(std::path::Path::new(&data), 0).unwrap();
    let make_host: MakeHost = Arc::new(|_, note, reload| Host { note, plugins: Arc::new(|| json!({})), reload, environment: None, window: None, choices: Default::default() });
    daemon.host_conversations(DaemonHost::new(std::path::Path::new(&data), make_host));
    let client = harness_daemon::client::Client::find(std::path::Path::new(&data)).unwrap();
    let s = settings(&url, "k");
    let op = |window: &str, op: serde_json::Value| {
        let mut op = op;
        op["window"] = json!(window);
        client.conversation_op(&op).unwrap()
    };
    let wait_for = |window: &str, after: &mut u64, kind: &str| -> serde_json::Value {
        let deadline = std::time::Instant::now() + Duration::from_secs(15);
        while std::time::Instant::now() < deadline {
            for event in client.conversation_events(window, *after).unwrap() {
                *after = event["seq"].as_u64().unwrap();
                if event["event"]["kind"] == kind {
                    return event["event"].clone();
                }
            }
        }
        panic!("no {kind} for {window}");
    };
    let (first, second) = ("conv-111-a", "conv-222-b");
    for window in [first, second] {
        op(window, json!({"op": "open", "root": root, "settings": s}));
    }
    op(first, json!({"op": "prompt", "tab": 1, "text": "start"}));
    let mut after_first = 0;
    wait_for(first, &mut after_first, "ask");
    let session = op(first, json!({"op": "session_of", "tab": 1}))["session"].as_str().unwrap().to_string();

    // CON-79, CON-94: the default may change, as another conversation's settings do, and this
    // conversation's own adapter does not during its run.
    assert!(client.conversation_op(&json!({"window": first, "op": "open", "root": root, "settings": s})).is_ok());
    let change = client.conversation_op(&json!({"window": first, "op": "choose", "tab": 1, "provider": "anthropic", "model": "m"}));
    assert!(change.is_err_and(|e| e.contains("a run is on")));
    // Still there: refused, and nothing moves.
    assert_eq!(op(second, json!({"op": "resume", "tab": 7, "text": session}))["elsewhere"], true);
    // It stops polling, as a killed window does. The second one keeps polling.
    let mut after = 0;
    let deadline = std::time::Instant::now() + Duration::from_secs(7);
    while std::time::Instant::now() < deadline {
        client.conversation_events(second, after).unwrap().iter().for_each(|e| after = e["seq"].as_u64().unwrap());
    }
    assert_eq!(op(second, json!({"op": "resume", "tab": 7, "text": session}))["attached"], true);
    let ask = wait_for(second, &mut after, "ask");
    assert_eq!(ask["tab"], 7, "the waiting prompt came with it");
    assert_eq!(op(second, json!({"op": "session_of", "tab": 7}))["session"], json!(session));
    // Asked of the tab meanwhile: it goes in when the run has ended.
    op(second, json!({"op": "prompt", "tab": 7, "text": "and on"}));
    op(second, json!({"op": "answer", "tab": 7, "answer": "once"}));
    assert_eq!(wait_for(second, &mut after, "ended")["tab"], 7);
    let last = wait_for(second, &mut after, "ended");
    assert_eq!(last["tab"], 7, "the waiting message ran in this window");
    let log: Vec<LogEntry> = read_log(&data, &root, &session);
    assert_eq!(log.iter().map(|e| e.seq).collect::<Vec<_>>(), (0..log.len() as u64).collect::<Vec<_>>(), "one writer: one numbering");
    assert_eq!(user_texts(&log), ["start", "and on"]);
    assert_eq!(seen.lock().unwrap().len(), 3);
    assert!(seen.lock().unwrap()[2].contains("Rest of the run"), "the session went on with all of it");
}

/// CON-249: two live windows (e.g. `multitool` TUI and Harness Ultimatool Desktop) open the same
/// conversation simultaneously with `shared: true`, send prompts from both sides, share approvals,
/// stream live events to both windows, promote the survivor on owner close, and preserve CON-77
/// single-writer monotonic log numbering.
#[test]
fn shared_coedit_mirrors_events_and_prompts_both_ways() {
    use harness_session::remote::{DaemonHost, MakeHost};
    let root = temp_dir("shared-coedit");
    let data = temp_dir("shared-coedit-data");
    let (url, _seen) = fake_endpoint(vec![
        anthropic_turn(Some(("s1", "shell", json!({"command": "echo shared"}))), "Checking."),
        anthropic_turn(None, "First reply."),
        anthropic_turn(None, "Second reply from ultimatool."),
        anthropic_turn(None, "Third reply after owner closed."),
    ]);
    let daemon = harness_daemon::Daemon::start(std::path::Path::new(&data), 0).unwrap();
    let make_host: MakeHost = Arc::new(|_, note, reload| Host {
        note,
        plugins: Arc::new(|| json!({})),
        reload,
        environment: None,
        window: None,
        choices: Default::default(),
    });
    daemon.host_conversations(DaemonHost::new(std::path::Path::new(&data), make_host));
    let client = harness_daemon::client::Client::find(std::path::Path::new(&data)).unwrap();

    let op = |window: &str, mut body: serde_json::Value| {
        body["window"] = json!(window);
        client.conversation_op(&body).unwrap()
    };
    let wait_for = |window: &str, after: &mut u64, kind: &str| -> serde_json::Value {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while std::time::Instant::now() < deadline {
            for e in client.conversation_events(window, *after).unwrap() {
                *after = e["seq"].as_u64().unwrap();
                if e["event"]["kind"] == kind {
                    return e["event"].clone();
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("window {window} never saw {kind}");
    };

    let s = settings(&url, "k");
    let (tui, desktop) = ("tui-111-a", "ultimatool-222-b");
    for w in [tui, desktop] {
        op(w, json!({"op": "open", "root": root, "settings": s}));
    }

    // 1. TUI starts conversation and hits a permission ask.
    op(tui, json!({"op": "prompt", "tab": 1, "text": "from tui"}));
    let mut after_tui = 0;
    wait_for(tui, &mut after_tui, "ask");
    let session = op(tui, json!({"op": "session_of", "tab": 1}))["session"].as_str().unwrap().to_string();

    // 2. Legacy resume without `shared: true` still returns `elsewhere: true`.
    assert_eq!(op(desktop, json!({"op": "resume", "tab": 9, "text": session}))["elsewhere"], true);

    // 3. Desktop joins the live session with `shared: true` and receives the pending ask on tab 9.
    let joined = op(desktop, json!({"op": "resume", "tab": 9, "text": session, "shared": true}));
    assert_eq!(joined["shared"], true, "{joined}");
    assert_eq!(joined["attached"], true, "{joined}");
    let mut after_desktop = 0;
    let desk_ask = wait_for(desktop, &mut after_desktop, "ask");
    assert_eq!(desk_ask["tab"], 9);

    // 4. Desktop approves the ask -> TUI gets `ask_withdrawn`, and BOTH windows receive `ended`.
    op(desktop, json!({"op": "answer", "tab": 9, "answer": "once"}));
    assert_eq!(wait_for(tui, &mut after_tui, "ask_withdrawn")["tab"], 1);
    assert_eq!(wait_for(tui, &mut after_tui, "ended")["tab"], 1);
    assert_eq!(wait_for(desktop, &mut after_desktop, "ended")["tab"], 9);

    // 5. Desktop sends a real user prompt -> BOTH TUI and Desktop stream the turn & end cleanly.
    op(desktop, json!({"op": "prompt", "tab": 9, "text": "from ultimatool"}));
    assert_eq!(wait_for(tui, &mut after_tui, "ended")["tab"], 1);
    assert_eq!(wait_for(desktop, &mut after_desktop, "ended")["tab"], 9);

    // 6. TUI closes -> Desktop is promoted seamlessly to owner and continues the conversation.
    op(tui, json!({"op": "close"}));
    // Give pump a tick to promote the surviving mirror.
    std::thread::sleep(Duration::from_millis(120));
    op(desktop, json!({"op": "prompt", "tab": 9, "text": "after owner closed"}));
    assert_eq!(wait_for(desktop, &mut after_desktop, "ended")["tab"], 9);

    // 7. Single-writer CON-77 invariant: monotonic seq and all 3 user messages in order.
    let log: Vec<LogEntry> = read_log(&data, &root, &session);
    assert_eq!(log.iter().map(|e| e.seq).collect::<Vec<_>>(), (0..log.len() as u64).collect::<Vec<_>>(), "one writer: one numbering");
    assert_eq!(user_texts(&log), ["from tui", "from ultimatool", "after owner closed"]);
}

/// CON-181 (replacing CON-76's rule that a gone window's queue never starts): a window that leaves
/// saying stop has its run stopped, its question denied, and what it had queued not started. That
/// waits for whoever opens the session next.
#[test]
fn what_a_window_leaving_with_stop_queued_does_not_start() {
    use harness_session::remote::{DaemonHost, MakeHost};
    let root = temp_dir("left");
    let data = temp_dir("left-data");
    let (url, seen) = fake_endpoint(vec![anthropic_turn(Some(("l1", "shell", json!({"command": "echo done"}))), "Running."), anthropic_turn(None, "End of the run."), anthropic_turn(None, "Must not come.")]);
    let daemon = harness_daemon::Daemon::start(std::path::Path::new(&data), 0).unwrap();
    let make_host: MakeHost = Arc::new(|_, note, reload| Host { note, plugins: Arc::new(|| json!({})), reload, environment: None, window: None, choices: Default::default() });
    daemon.host_conversations(DaemonHost::new(std::path::Path::new(&data), make_host));
    let client = harness_daemon::client::Client::find(std::path::Path::new(&data)).unwrap();
    let op = |window: &str, op: serde_json::Value| {
        let mut op = op;
        op["window"] = json!(window);
        client.conversation_op(&op).unwrap()
    };
    let (gone, next) = ("conv-333-a", "conv-444-b");
    let s = settings(&url, "k");
    op(gone, json!({"op": "open", "root": root, "settings": s}));
    op(gone, json!({"op": "prompt", "tab": 1, "text": "start"}));
    let (mut after, deadline) = (0, std::time::Instant::now() + Duration::from_secs(10));
    let mut asked = false;
    while !asked && std::time::Instant::now() < deadline {
        for event in client.conversation_events(gone, after).unwrap() {
            after = event["seq"].as_u64().unwrap();
            asked |= event["event"]["kind"] == "ask";
        }
    }
    assert!(asked);
    let session = op(gone, json!({"op": "session_of", "tab": 1}))["session"].as_str().unwrap().to_string();
    op(gone, json!({"op": "prompt", "tab": 1, "text": "queued, then gone"}));
    // It leaves saying stop, with the run waiting on its question.
    op(gone, json!({"op": "close", "leave": "stop"}));
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(seen.lock().unwrap().len(), 1, "stopped: the queued message started nothing, and the run asked nothing more");
    assert_eq!(user_texts(&read_log(&data, &root, &session)), ["start"]);
    op(next, json!({"op": "open", "root": root, "settings": s}));
    assert_eq!(op(next, json!({"op": "left", "tab": 1, "text": session}))["messages"], json!([{"kind": "user", "text": "queued, then gone"}]));
    assert_eq!(op(next, json!({"op": "left", "tab": 1, "text": session}))["messages"], json!([]), "once");
}

/// About 3 s of a command and then 'slept', in the shell the shell tool runs: sh, or cmd on Windows.
const SLEEP_3: &str = if cfg!(windows) { "ping -n 4 127.0.0.1 >nul & echo slept" } else { "sleep 3; echo slept" };

/// CON-181: a window leaves its conversations one of four ways. Its run is in a tool call
/// (`sleep 3`), and a second message is queued, when it closes.
/// - stop: nothing more is asked of the model;
/// - finish-command: the tool call finishes, then nothing more;
/// - finish-work: the run and the queued message go on to their end;
/// - keep: as finish-work, and a callback afterwards starts another run.
#[test]
fn a_window_leaves_its_conversations_as_it_says() {
    use harness_session::remote::{DaemonHost, MakeHost};
    for leave in ["stop", "finish-command", "finish-work", "keep"] {
        let root = temp_dir(&format!("leave-{leave}"));
        let data = temp_dir(&format!("leave-{leave}-data"));
        let (url, seen) = fake_endpoint(vec![
            anthropic_turn(Some(("s1", "shell", json!({"command": SLEEP_3}))), "Sleeping."),
            anthropic_turn(None, "DONE"),
            anthropic_turn(None, "QUEUED DONE"),
            anthropic_turn(None, "WOKEN"),
        ]);
        let daemon = harness_daemon::Daemon::start(std::path::Path::new(&data), 0).unwrap();
        let make_host: MakeHost = Arc::new(|_, note, reload| Host { note, plugins: Arc::new(|| json!({})), reload, environment: None, window: None, choices: Default::default() });
        daemon.host_conversations(DaemonHost::new(std::path::Path::new(&data), make_host));
        let client = harness_daemon::client::Client::find(std::path::Path::new(&data)).unwrap();
        let op = |op: serde_json::Value| {
            let mut op = op;
            op["window"] = json!("conv-555-leave");
            client.conversation_op(&op).unwrap()
        };
        op(json!({"op": "open", "root": root, "settings": settings(&url, "k")}));
        op(json!({"op": "prompt", "tab": 1, "text": "start"}));
        let (mut after, deadline) = (0, std::time::Instant::now() + Duration::from_secs(10));
        let mut asked = false;
        while !asked && std::time::Instant::now() < deadline {
            for event in client.conversation_events("conv-555-leave", after).unwrap() {
                after = event["seq"].as_u64().unwrap();
                asked |= event["event"]["kind"] == "ask";
            }
        }
        assert!(asked, "{leave}: the shell call asks first");
        let session = op(json!({"op": "session_of", "tab": 1}))["session"].as_str().unwrap().to_string();
        op(json!({"op": "answer", "tab": 1, "answer": "once"}));
        op(json!({"op": "prompt", "tab": 1, "text": "and on"}));
        std::thread::sleep(Duration::from_millis(800));
        op(json!({"op": "close", "leave": leave}));
        std::thread::sleep(Duration::from_secs(6));
        let log = read_log(&data, &root, &session);
        let result = log.iter().find_map(|e| match &e.event { Event::ToolResult { output, .. } => Some(output.clone()), _ => None }).unwrap_or_default();
        let calls = seen.lock().unwrap().len();
        match leave {
            "stop" => {
                assert_eq!(calls, 1, "stop: the model is asked nothing more");
                assert!(!result.contains("slept"), "stop: the tool call was stopped: {result}");
            }
            "finish-command" => {
                assert_eq!(calls, 1, "finish-command: nothing after the tool call");
                assert!(result.contains("slept"), "finish-command: the tool call finished: {result}");
            }
            _ => {
                // The queued message goes into the run's next call (take_queued), so two calls.
                assert_eq!(calls, 2, "{leave}: the run and the queued message went on");
                assert!(result.contains("slept"));
                assert_eq!(user_texts(&log), ["start", "and on"]);
            }
        }
        if leave == "keep" {
            // Kept: a callback to the conversation reaches it and starts a run (CON-164).
            let url = client.session_callback(&session, &root).unwrap();
            let path = url.split_once("/callback/").map(|(_, token)| format!("/callback/{token}")).unwrap();
            let (status, _) = client.request("POST", &path, "", &json!({"uuid": "u-keep-1", "type": "notification", "label": "test", "text": "wake up"}).to_string()).unwrap();
            assert!(status < 300, "the callback is taken: {status}");
            let deadline = std::time::Instant::now() + Duration::from_secs(10);
            while seen.lock().unwrap().len() < 3 && std::time::Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(200));
            }
            assert_eq!(seen.lock().unwrap().len(), 3, "keep: the callback started a run with no window");
        }
        drop(daemon);
    }
}

/// CON-181: a run with no window keeps its question; a window that opens the conversation later
/// gets it and answers it, and the run goes on.
#[test]
fn a_question_with_no_window_waits_for_one() {
    use harness_session::remote::{DaemonHost, MakeHost};
    let root = temp_dir("question-waits");
    let data = temp_dir("question-waits-data");
    let (url, seen) = fake_endpoint(vec![anthropic_turn(Some(("q1", "shell", json!({"command": "echo asked"}))), "Asking."), anthropic_turn(None, "ANSWERED")]);
    let daemon = harness_daemon::Daemon::start(std::path::Path::new(&data), 0).unwrap();
    let make_host: MakeHost = Arc::new(|_, note, reload| Host { note, plugins: Arc::new(|| json!({})), reload, environment: None, window: None, choices: Default::default() });
    daemon.host_conversations(DaemonHost::new(std::path::Path::new(&data), make_host));
    let client = harness_daemon::client::Client::find(std::path::Path::new(&data)).unwrap();
    let op = |window: &str, op: serde_json::Value| {
        let mut op = op;
        op["window"] = json!(window);
        client.conversation_op(&op).unwrap()
    };
    let s = settings(&url, "k");
    op("conv-666-a", json!({"op": "open", "root": root, "settings": s}));
    op("conv-666-a", json!({"op": "prompt", "tab": 1, "text": "start"}));
    let (mut after, deadline) = (0, std::time::Instant::now() + Duration::from_secs(10));
    let mut asked = false;
    while !asked && std::time::Instant::now() < deadline {
        for event in client.conversation_events("conv-666-a", after).unwrap() {
            after = event["seq"].as_u64().unwrap();
            asked |= event["event"]["kind"] == "ask";
        }
    }
    assert!(asked);
    let session = op("conv-666-a", json!({"op": "session_of", "tab": 1}))["session"].as_str().unwrap().to_string();
    op("conv-666-a", json!({"op": "close", "leave": "finish-work"}));
    std::thread::sleep(Duration::from_secs(3));
    let log = read_log(&data, &root, &session);
    assert!(!log.iter().any(|e| matches!(&e.event, Event::ToolDecision { allowed: false, .. })), "no denial with no window");
    assert_eq!(seen.lock().unwrap().len(), 1);
    // Another window opens it: the question comes with it, and its answer lets the run go on.
    op("conv-777-b", json!({"op": "open", "root": root, "settings": s}));
    assert_eq!(op("conv-777-b", json!({"op": "resume", "tab": 3, "text": session}))["attached"], true);
    let (mut after, deadline) = (0, std::time::Instant::now() + Duration::from_secs(10));
    let mut asked = false;
    while !asked && std::time::Instant::now() < deadline {
        for event in client.conversation_events("conv-777-b", after).unwrap() {
            after = event["seq"].as_u64().unwrap();
            asked |= event["event"]["kind"] == "ask" && event["event"]["tab"] == 3;
        }
    }
    assert!(asked, "the question came with the conversation");
    op("conv-777-b", json!({"op": "answer", "tab": 3, "answer": "once"}));
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while seen.lock().unwrap().len() < 2 && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(200));
    }
    assert_eq!(seen.lock().unwrap().len(), 2, "the run went on after the answer");
}

/// journal#807: a daemon of a newer build replaces an idle one; a window of the old one goes on
/// in the new daemon, its conversation resumed there, instead of waiting for a daemon that is gone.
#[test]
fn a_window_goes_on_when_another_daemon_takes_the_place_of_its_own() {
    use harness_session::remote::{DaemonHost, MakeHost, RemoteSessions, SessionLink};
    let root = temp_dir("daemon-swap");
    let data = temp_dir("daemon-swap-data");
    let (url, seen) = fake_endpoint(vec![anthropic_turn(None, "Before the swap."), anthropic_turn(None, "After the swap."), anthropic_turn(None, "A new tab.")]);
    let make_host: MakeHost = Arc::new(|_, note, reload| Host { note, plugins: Arc::new(|| json!({})), reload, environment: None, window: None, choices: Default::default() });
    let first = harness_daemon::Daemon::start(std::path::Path::new(&data), 0).unwrap();
    first.host_conversations(DaemonHost::new(std::path::Path::new(&data), make_host.clone()));
    let client = harness_daemon::client::Client::find(std::path::Path::new(&data)).unwrap();
    let mut link = SessionLink::Remote(RemoteSessions::open(client.clone(), &root, &settings(&url, "k"), Default::default()).unwrap());
    let pump = |link: &SessionLink, entries: &mut Vec<LogEntry>| -> Option<FromSession> {
        let deadline = std::time::Instant::now() + Duration::from_secs(25);
        while std::time::Instant::now() < deadline {
            for message in link.drain() {
                match message {
                    FromSession::Entry { entry, .. } => entries.push(entry),
                    other => return Some(other),
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        None
    };
    let mut entries = Vec::new();
    link.prompt(1, "before".to_string());
    assert!(matches!(pump(&link, &mut entries), Some(FromSession::Ended { tab: 1, .. })));
    let session = link.session_of(1).unwrap();

    // Another build's window stops this daemon while it is idle and starts its own on the same data.
    client.shutdown().unwrap();
    assert!(!client.current(), "the old daemon is gone");
    let second = harness_daemon::Daemon::start(std::path::Path::new(&data), 0).unwrap();
    second.host_conversations(DaemonHost::new(std::path::Path::new(&data), make_host));
    assert!(harness_daemon::client::Client::find(std::path::Path::new(&data)).unwrap().current());

    link.prompt(1, "after".to_string());
    // The resumed conversation says it caught up, maybe that it awaits input, then runs "after".
    let deadline = std::time::Instant::now() + Duration::from_secs(25);
    let mut ended = None;
    while std::time::Instant::now() < deadline && !(ended.is_some() && user_texts(&entries).len() >= 2) {
        for message in link.drain() {
            match message {
                FromSession::Entry { entry, .. } => entries.push(entry),
                FromSession::Ended { tab, end } => ended = Some(FromSession::Ended { tab, end }),
                _ => {}
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(matches!(ended, Some(FromSession::Ended { tab: 1, .. })), "the message reached the new daemon, not a silent wait: {ended:?}");
    assert_eq!(user_texts(&entries), ["before", "after"]);
    assert_eq!(link.session_of(1).as_deref(), Some(session.as_str()), "the same conversation, resumed in the new daemon");
    assert!(seen.lock().unwrap().last().unwrap().contains("Before the swap"), "its history went with it");
    assert_eq!(user_texts(&read_log(&data, &root, &session)), ["before", "after"], "one log, both messages");

    let mut fresh = Vec::new();
    link.prompt(2, "new tab".to_string());
    assert!(matches!(pump(&link, &mut fresh), Some(FromSession::Ended { tab: 2, .. })));
    assert_eq!(user_texts(&fresh), ["new tab"]);
}

/// journal#814: the program of the user's own delegate tab asks the user, in that tab; the answer
/// goes back to the program, and always is remembered for the tab.
#[test]
fn a_user_tabs_program_asks_the_user_in_the_tab() {
    use harness_session::remote::{DaemonHost, MakeHost, RemoteSessions, SessionLink};
    let root = temp_dir("program-ask");
    let data = temp_dir("program-ask-data");
    let daemon = harness_daemon::Daemon::start(std::path::Path::new(&data), 0).unwrap();
    let make_host: MakeHost = Arc::new(|_, note, reload| Host { note, plugins: Arc::new(|| json!({})), reload, environment: None, window: None, choices: Default::default() });
    daemon.host_conversations(DaemonHost::new(std::path::Path::new(&data), make_host));
    let client = harness_daemon::client::Client::find(std::path::Path::new(&data)).unwrap();
    let link = SessionLink::Remote(RemoteSessions::open(client.clone(), &root, &settings("http://127.0.0.1:9", "k"), Default::default()).unwrap());
    // The window's id, as the program's MCP server is given it.
    let window = link.window_id().expect("a daemon's window").to_string();
    let ask = |command: &str| client.conversation_op(&json!({"window": window, "op": "slave_ask", "tab": 1, "tool": "Bash", "input": {"command": command}})).unwrap();
    let asked = |id: &serde_json::Value| client.conversation_op(&json!({"window": window, "op": "slave_asked", "tab": 1, "id": id})).unwrap();
    let wait_ask = || {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            for message in link.drain() {
                if let FromSession::Ask { tab: 1, call, .. } = message {
                    return Some(call);
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        None
    };

    let first = ask("touch /tmp/x");
    assert_eq!(first["user"], true, "the user's tab, not an orchestra's: {first}");
    let call = wait_ask().expect("the request is shown in the tab");
    assert_eq!((call.name.as_str(), call.input["command"].as_str()), ("Bash", Some("touch /tmp/x")));
    assert_eq!(asked(&first["id"])["waiting"], true, "nothing answered yet");
    link.answer(1, Answer::Deny);
    assert_eq!(asked(&first["id"])["answer"], "deny");

    let second = ask("touch /tmp/x");
    wait_ask().expect("asked again after a deny");
    link.answer(1, Answer::AlwaysAllow);
    assert_eq!(asked(&second["id"])["answer"], "always");
    assert_eq!(ask("touch /tmp/x")["answer"], "always", "always holds for the tab without asking");
    assert!(ask("rm -rf /tmp/y")["id"].is_u64(), "another command is asked");
}

/// CON-131 (journal#855): the daemon stopped and started three times in a row under a window. Each
/// time the window hears the loss, a message typed while no daemon answers waits and goes once to
/// the next daemon, in the same conversation, and the window hears the connection made again.
#[test]
fn a_window_rides_out_three_daemon_restarts_losing_and_doubling_nothing() {
    use harness_daemon::client::Connection;
    use harness_session::remote::{DaemonHost, MakeHost, RemoteSessions, SessionLink};
    let root = temp_dir("daemon-thrice");
    let data = temp_dir("daemon-thrice-data");
    let dir = std::path::PathBuf::from(&data);
    let (url, seen) = fake_endpoint((0..4).map(|n| anthropic_turn(None, &format!("Answer {n}."))).collect());
    let make_host: MakeHost = Arc::new(|_, note, reload| Host { note, plugins: Arc::new(|| json!({})), reload, environment: None, window: None, choices: Default::default() });
    let start = |make_host: &MakeHost| {
        let daemon = harness_daemon::Daemon::start(&dir, 0).unwrap();
        daemon.host_conversations(DaemonHost::new(&dir, make_host.clone()));
        daemon
    };
    let mut daemon = start(&make_host);
    let client = harness_daemon::client::Client::find(&dir).unwrap();
    let watch = client.watch();
    assert!(matches!(watch.recv_timeout(Duration::from_secs(1)), Ok(Connection::Connected { again: false, .. })), "the first connection is told");
    let mut link = SessionLink::Remote(RemoteSessions::open(client.clone(), &root, &settings(&url, "k"), Default::default()).unwrap());
    let drain_until_ended = |link: &SessionLink, entries: &mut Vec<LogEntry>| {
        let deadline = std::time::Instant::now() + Duration::from_secs(25);
        while std::time::Instant::now() < deadline {
            for message in link.drain() {
                match message {
                    FromSession::Entry { entry, .. } => entries.push(entry),
                    FromSession::Ended { tab: 1, .. } => return true,
                    _ => {}
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    };
    let mut entries = Vec::new();
    link.prompt(1, "message 0".to_string());
    assert!(drain_until_ended(&link, &mut entries), "the first message ran");
    let session = link.session_of(1).unwrap();
    for round in 1..=3 {
        client.shutdown().unwrap();
        drop(daemon);
        assert_eq!(watch.recv_timeout(Duration::from_secs(2)), Ok(Connection::Lost), "round {round}: the loss is told at once");
        // Typed while no daemon answers: it waits.
        let typed = std::thread::spawn({
            let client = client.clone();
            let window = link.window_id().unwrap().to_string();
            move || client.conversation_op(&json!({"window": window, "op": "prompt", "tab": 1, "text": format!("message {round}")}))
        });
        std::thread::sleep(Duration::from_secs(3));
        assert!(!typed.is_finished(), "round {round}: it waits while the daemon is away");
        let began = std::time::Instant::now();
        daemon = start(&make_host);
        // The tries made meanwhile are told too (CON-131), numbered from 1; then the connection.
        let mut attempts = Vec::new();
        let connected = loop {
            match watch.recv_timeout(Duration::from_secs(5)) {
                Ok(Connection::Trying { attempt, .. }) => attempts.push(attempt),
                other => break other,
            }
        };
        assert!(attempts.iter().enumerate().all(|(n, a)| *a == n as u64 + 1), "round {round}: tries numbered in order: {attempts:?}");
        assert!(matches!(connected, Ok(Connection::Connected { again: true, .. })), "round {round}: {connected:?}");
        assert!(began.elapsed() < Duration::from_millis(2500), "round {round}: connected within a try of the new daemon: {:?}", began.elapsed());
        assert!(typed.join().unwrap().is_ok(), "round {round}: the waiting message went");
        assert!(drain_until_ended(&link, &mut entries), "round {round}: it ran in the new daemon");
        assert_eq!(link.session_of(1).as_deref(), Some(session.as_str()), "round {round}: the same conversation");
    }
    assert_eq!(user_texts(&read_log(&data, &root, &session)), ["message 0", "message 1", "message 2", "message 3"], "each once, in order, in one log");
    assert_eq!(seen.lock().unwrap().len(), 4, "four model calls, none repeated");
    assert!(watch.try_iter().all(|e| matches!(e, Connection::Trying { .. })), "nothing more was told but tries");
}

/// CON-134, journal#914: a conversation linked to Claude Code's form, opened on Codex, is written
/// into Codex's form and Codex resumes that one: never Claude Code's id, which it does not know.
#[cfg(unix)]
#[test]
fn a_conversation_moved_to_codex_is_resumed_from_its_codex_form() {
    use std::os::unix::fs::PermissionsExt;
    let root = temp_dir("to-codex");
    let data = temp_dir("to-codex-data");
    let codex_home = temp_dir("to-codex-home");
    let args = format!("{codex_home}/args");
    let fake = format!("{codex_home}/codex");
    std::fs::write(&fake, format!("#!/bin/sh\n[ \"$1 $2\" = \"login status\" ] && exit 0\necho \"$@\" >> {args}\ncat > /dev/null\necho '{{\"type\":\"turn.started\"}}'\necho '{{\"type\":\"item.completed\",\"item\":{{\"id\":\"i\",\"type\":\"agent_message\",\"text\":\"KESTREL\"}}}}'\necho '{{\"type\":\"turn.completed\",\"usage\":{{}}}}'\n")).unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let log = [
        LogEntry { seq: 0, at_ms: 1, event: Event::UserMessage { text: "The code word is KESTREL.".into() } },
        LogEntry { seq: 1, at_ms: 2, event: Event::TurnStarted { turn: 1, provider: "claude-code".into(), model: "m".into() } },
        LogEntry { seq: 2, at_ms: 3, event: Event::TextDelta { text: "Noted.".into() } },
        LogEntry { seq: 3, at_ms: 4, event: Event::TurnFinished { turn: 1, stop: StopReason::EndTurn, usage: Usage::default(), cost_micro_usd: None } },
        LogEntry { seq: 4, at_ms: 5, event: Event::FormSynced { source: "claude-code".into(), id: "cc-1".into(), cursor: "100:leaf".into(), holds: Some(2), digest: None } },
    ];
    let slug: String = root.chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
    let dir = format!("{data}/sessions/{}", slug.trim_matches('-'));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(format!("{dir}/moved.jsonl"), log.iter().map(|e| harness_api::event::to_line(e) + "\n").collect::<String>()).unwrap();

    let mut s = Settings { provider: "codex".into(), model: "m".into(), ..Default::default() };
    s.providers.insert("codex".into(), json!({"kind": "codex", "binary": fake}));
    let mut env = harness_session::this_environment();
    for name in [harness_session::CHATGPT_DIR_VAR, "CLAUDE_CONFIG_DIR", "MULTITOOL_HOME"] {
        env.remove(name);
    }
    env.insert("CODEX_HOME".into(), codex_home.clone());
    let host = harness_session::Host { environment: Some(Arc::new(env)), ..Default::default() };
    let mut sessions = Sessions::new(harness_session::with_host(s, root.clone(), data.clone().into(), host), root);
    sessions.resume(1, "moved");
    let (_, ends, _) = drive(&mut sessions, &["What was the code word?"], Answer::AllowOnce);
    assert_eq!(ends, vec!["AwaitingInput"]);

    let called = std::fs::read_to_string(&args).unwrap();
    // A word, not a substring: a fresh UUID may hold "cc-1" (01a231cc-1140-…).
    assert!(!called.split_whitespace().any(|w| w == "cc-1"), "Claude Code's id went to Codex: {called}");
    let id = called.split_whitespace().skip_while(|w| *w != "resume").nth(1).unwrap_or_else(|| panic!("not resumed: {called}")).to_string();
    let form = harness_backend_codex::conversations::CodexConversations::new(&codex_home);
    let written = form.read("", &id).unwrap();
    let said: Vec<String> = written.entries.iter().filter_map(|e| if let Event::UserMessage { text } = &e.event { Some(text.clone()) } else { None }).collect();
    assert_eq!(said, ["The code word is KESTREL."], "the history before this message, in Codex's form");
}

/// A fake Claude Code that keeps its transcript as the real one does: a user and an assistant line
/// per message, chained by parentUuid, in `$CLAUDE_CONFIG_DIR/projects/<slug>/<session>.jsonl`.
#[cfg(all(unix, feature = "claude-code"))]
const FAKE_CLAUDE: &str = r#"#!/usr/bin/env python3
import json, os, sys, uuid
args = sys.argv[1:]
sid = args[args.index("--resume") + 1] if "--resume" in args else str(uuid.uuid4())
slug = "".join(c if c.isascii() and c.isalnum() else "-" for c in os.getcwd())
folder = os.path.join(os.environ["CLAUDE_CONFIG_DIR"], "projects", slug); os.makedirs(folder, exist_ok=True)
path = os.path.join(folder, sid + ".jsonl")
print(json.dumps({"type": "system", "subtype": "init", "session_id": sid, "model": "fake"}), flush=True)
for line in sys.stdin:
    prompt = json.loads(line)["message"]["content"][0]["text"]
    parent = None
    if os.path.exists(path):
        for l in open(path):
            try: parent = json.loads(l).get("uuid") or parent
            except ValueError: pass
    reply = "claude heard " + prompt.split("\n\n")[-1]
    u, a = str(uuid.uuid4()), str(uuid.uuid4())
    stamp = "2026-11-11T10:00:00.000Z"
    with open(path, "a") as f:
        f.write(json.dumps({"type": "user", "uuid": u, "parentUuid": parent, "sessionId": sid, "timestamp": stamp, "message": {"role": "user", "content": prompt}}) + "\n")
        f.write(json.dumps({"type": "assistant", "uuid": a, "parentUuid": u, "sessionId": sid, "timestamp": stamp, "message": {"id": "msg_" + a, "role": "assistant", "model": "fake", "stop_reason": "end_turn", "usage": {}, "content": [{"type": "text", "text": reply}]}}) + "\n")
    print(json.dumps({"type": "stream_event", "event": {"type": "content_block_delta", "delta": {"type": "text_delta", "text": reply}}}), flush=True)
    print(json.dumps({"type": "result", "is_error": False, "stop_reason": "end_turn", "total_cost_usd": 0.0, "usage": {}}), flush=True)
"#;

/// A fake Codex that keeps its rollout as the real one does: numbered lines in
/// `$CODEX_HOME/sessions/.../rollout-<time>-<id>.jsonl`, a turn's user and assistant items.
#[cfg(all(unix, feature = "claude-code"))]
const FAKE_CODEX: &str = r#"#!/usr/bin/env python3
import glob, json, os, sys, uuid
args = sys.argv[1:]
if args[:2] == ["login", "status"]: sys.exit(0)
prompt = sys.stdin.read()
home = os.environ["CODEX_HOME"]
if "resume" in args:
    tid = args[args.index("resume") + 1]
    path = glob.glob(os.path.join(home, "sessions", "**", "rollout-*-" + tid + ".jsonl"), recursive=True)[0]
else:
    tid = str(uuid.uuid4()); folder = os.path.join(home, "sessions", "2026", "11", "11"); os.makedirs(folder, exist_ok=True)
    path = os.path.join(folder, "rollout-2026-11-11T10-00-00-" + tid + ".jsonl")
    open(path, "w").write(json.dumps({"timestamp": "2026-11-11T10:00:00.000Z", "ordinal": 0, "type": "session_meta", "payload": {"id": tid, "cwd": os.getcwd()}}) + "\n")
n = sum(1 for _ in open(path))
reply = "codex heard " + prompt.split("\n\n")[-1]
with open(path, "a") as f:
    for i, item in enumerate([{"type": "event_msg", "payload": {"type": "task_started"}},
                              {"type": "response_item", "payload": {"type": "message", "role": "user", "content": [{"type": "input_text", "text": prompt}]}},
                              {"type": "response_item", "payload": {"type": "custom_tool_call", "call_id": "call_" + str(n), "name": "exec", "input": "js"}},
                              {"type": "response_item", "payload": {"type": "custom_tool_call_output", "call_id": "call_" + str(n), "output": [{"type": "input_text", "text": "ok"}]}},
                              {"type": "response_item", "payload": {"type": "message", "role": "assistant", "content": [{"type": "output_text", "text": reply}]}}]):
        item.update(timestamp="2026-11-11T10:00:00.000Z", ordinal=n + i); f.write(json.dumps(item) + "\n")
for e in [{"type": "thread.started", "thread_id": tid}, {"type": "turn.started"},
          {"type": "item.started", "item": {"id": "item_1", "type": "command_execution", "command": "ls", "aggregated_output": "", "status": "in_progress"}},
          {"type": "item.completed", "item": {"id": "item_1", "type": "command_execution", "command": "ls", "aggregated_output": "a.txt", "exit_code": 0, "status": "completed"}},
          {"type": "item.completed", "item": {"id": "item_2", "type": "agent_message", "text": reply}},
          {"type": "turn.completed", "usage": {}}]:
    print(json.dumps(e), flush=True)
"#;

/// CON-134, CON-138, journal#915: a conversation goes Claude Code -> Codex -> Claude Code three
/// times. Each form keeps its id and gains exactly what the other program said meanwhile, nothing
/// lost or doubled; a form cut short behind the daemon's back is written whole again under a new
/// id, the old file left as it was.
#[cfg(all(unix, feature = "claude-code"))]
#[test]
fn a_conversation_moves_between_forms_and_each_gains_only_what_it_lacks() {
    use harness_api::ConversationFormat;
    use std::os::unix::fs::PermissionsExt;
    let root = temp_dir("round");
    let data = temp_dir("round-data");
    let home = temp_dir("round-home");
    let (claude_dir, codex_dir) = (format!("{home}/claude"), format!("{home}/codex"));
    std::fs::create_dir_all(&claude_dir).unwrap();
    std::fs::create_dir_all(&codex_dir).unwrap();
    let (fake_claude, fake_codex) = (format!("{home}/claude-fake"), format!("{home}/codex-fake"));
    for (path, text) in [(&fake_claude, FAKE_CLAUDE), (&fake_codex, FAKE_CODEX)] {
        std::fs::write(path, text).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let factory = |provider: &str| {
        let mut s = Settings { provider: provider.into(), model: "m".into(), ..Default::default() };
        s.providers.insert("claude-code".into(), json!({"kind": "claude-code", "binary": fake_claude}));
        s.providers.insert("codex".into(), json!({"kind": "codex", "binary": fake_codex}));
        let mut env = harness_session::this_environment();
        for name in [harness_session::CHATGPT_DIR_VAR, "MULTITOOL_HOME"] {
            env.remove(name);
        }
        env.insert("CLAUDE_CONFIG_DIR".into(), claude_dir.clone());
        env.insert("CODEX_HOME".into(), codex_dir.clone());
        harness_session::with_host(s, root.clone(), data.clone().into(), harness_session::Host { environment: Some(Arc::new(env)), ..Default::default() })
    };
    let claude = harness_backend_claude_code::conversations::ClaudeCodeConversations::new(&claude_dir);
    let codex = harness_backend_codex::conversations::CodexConversations::new(&codex_dir);
    let lines = |path: &std::path::Path| std::fs::read_to_string(path).map_or(0, |t| t.lines().count());
    let notices = |entries: &[LogEntry]| entries.iter().filter_map(|e| if let Event::Notice { text, .. } = &e.event { Some(text.clone()) } else { None }).collect::<Vec<_>>();
    let session_log = |sessions: &Sessions| read_log(&data, &root, sessions.session_of(1).unwrap());
    let digest_of = |format: &dyn ConversationFormat, id: &str| {
        let read = format.read(&root, id).unwrap();
        conversation_digest(&SessionState::fold(read.entries.iter().map(|e| &e.event).filter(|e| !matches!(e, Event::ConversationImported { .. } | Event::FormSynced { .. }))).messages)
    };
    let log_digest = |sessions: &Sessions| conversation_digest(&SessionState::fold(session_log(sessions).iter().map(|e| &e.event)).messages);

    let mut sessions = Sessions::new(factory("claude-code"), root.clone());
    let (_, ends, _) = drive(&mut sessions, &["c0"], Answer::AllowOnce);
    assert_eq!(ends, vec!["AwaitingInput"]);
    let found = claude.list(&root).unwrap();
    assert_eq!(found.len(), 1, "one Claude Code form");
    let claude_id = found[0].id.clone();
    let claude_file = std::path::PathBuf::from(&claude_dir).join("projects").join(root.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect::<String>()).join(format!("{claude_id}.jsonl"));
    assert_eq!(lines(&claude_file), 2);

    let mut codex_id: Option<String> = None;
    for round in 1..=3 {
        // To Codex: its form gains what Claude Code said since it last held the conversation.
        let codex_before = codex_id.as_ref().map(|id| std::fs::read_to_string(rollout(&codex_dir, id)).unwrap().lines().count());
        sessions.set_factory(factory("codex"));
        assert!(sessions.rebind(1));
        let (entries, ends, _) = drive(&mut sessions, &[&format!("x{round}")], Answer::AllowOnce);
        assert_eq!(ends, vec!["AwaitingInput"], "round {round}: {:?}", notices(&entries));
        let ids: Vec<String> = codex.list(&root).unwrap().into_iter().map(|c| c.id).collect();
        assert_eq!(ids.len(), 1, "round {round}: one Codex form, kept: {ids:?}");
        if let (Some(id), Some(before)) = (&codex_id, codex_before) {
            assert_eq!(&ids[0], id);
            // Claude Code's turn (2 lines: its user and assistant), then Codex's own (5 lines).
            assert_eq!(std::fs::read_to_string(rollout(&codex_dir, id)).unwrap().lines().count(), before + 2 + 5, "round {round}");
            assert!(notices(&entries).iter().any(|n| n.contains("codex") && n.contains("lacked 2 messages")), "round {round}: {:?}", notices(&entries));
        }
        codex_id = Some(ids[0].clone());
        assert_eq!(digest_of(&codex, &ids[0]), log_digest(&sessions), "round {round}: Codex's form says what the log says");

        // Back to Claude Code: its form, the same file, gains Codex's turn only.
        let before = lines(&claude_file);
        sessions.set_factory(factory("claude-code"));
        assert!(sessions.rebind(1));
        let (entries, ends, _) = drive(&mut sessions, &[&format!("c{round}")], Answer::AllowOnce);
        assert_eq!(ends, vec!["AwaitingInput"]);
        assert!(notices(&entries).iter().any(|n| n.contains("claude-code") && n.contains("lacked 4 messages")), "round {round}: {:?}", notices(&entries));
        assert_eq!(claude.list(&root).unwrap().len(), 1, "round {round}: no second Claude Code form");
        // Codex's turn as the log has it (the user's words, its shell call, the result, its answer:
        // 4 lines), then Claude Code's own two.
        assert_eq!(lines(&claude_file), before + 4 + 2, "round {round}");
        assert_eq!(digest_of(&claude, &claude_id), log_digest(&sessions), "round {round}: Claude Code's form says what the log says");
    }
    let said = conversation_digest(&SessionState::fold(session_log(&sessions).iter().map(|e| &e.event)).messages);
    assert_eq!(said.len(), 14, "7 user and 7 assistant runs: nothing lost or doubled");

    // Behind the daemon's back: Claude Code's form cut to its first turn.
    let cut: String = std::fs::read_to_string(&claude_file).unwrap().lines().take(2).map(|l| format!("{l}\n")).collect();
    std::fs::write(&claude_file, &cut).unwrap();
    sessions.set_factory(factory("codex"));
    assert!(sessions.rebind(1));
    drive(&mut sessions, &["x4"], Answer::AllowOnce);
    sessions.set_factory(factory("claude-code"));
    assert!(sessions.rebind(1));
    let (entries, _, _) = drive(&mut sessions, &["c4"], Answer::AllowOnce);
    assert!(notices(&entries).iter().any(|n| n.contains("written whole again")), "{:?}", notices(&entries));
    assert_eq!(std::fs::read_to_string(&claude_file).unwrap(), cut, "the old file left as it was");
    let forms = claude.list(&root).unwrap();
    assert_eq!(forms.len(), 2, "a new form beside the old");
    let new_id = forms.iter().find(|c| c.id != claude_id).unwrap().id.clone();
    assert_eq!(digest_of(&claude, &new_id), log_digest(&sessions), "the new form holds the whole conversation");

    // A form that stands where the daemon left it is not read: an edit of the same length inside
    // it is not seen, the stored digest standing for it (the fast path).
    let new_file = claude_file.with_file_name(format!("{new_id}.jsonl"));
    let edit = |from: &str, to: &str| {
        let text = std::fs::read_to_string(&new_file).unwrap();
        assert!(text.contains(from), "{from}");
        std::fs::write(&new_file, text.replacen(from, to, 1)).unwrap();
    };
    let there_and_back = |sessions: &mut Sessions, n: u32| {
        sessions.set_factory(factory("codex"));
        assert!(sessions.rebind(1));
        drive(sessions, &[&format!("x{n}")], Answer::AllowOnce);
        sessions.set_factory(factory("claude-code"));
        assert!(sessions.rebind(1));
        notices(&drive(sessions, &[&format!("c{n}")], Answer::AllowOnce).0)
    };
    edit("claude heard c4", "claude HEARD c4");
    let said = there_and_back(&mut sessions, 5);
    assert!(said.iter().any(|n| n.contains("claude-code") && n.contains("lacked")) && !said.iter().any(|n| n.contains("written whole")), "not read: {said:?}");
    assert_eq!(claude.list(&root).unwrap().len(), 2);

    // A log of a build before digests: its form is read whole once, so the edit is seen and the
    // conversation written again; the next move is the fast path again.
    let slug: String = root.chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
    let log_file = format!("{data}/sessions/{}/{}.jsonl", slug.trim_matches('-'), sessions.session_of(1).unwrap());
    let old: String = std::fs::read_to_string(&log_file).unwrap().lines().map(|l| {
        let mut v: serde_json::Value = serde_json::from_str(l).unwrap();
        v.as_object_mut().unwrap().remove("digest");
        format!("{v}\n")
    }).collect();
    std::fs::write(&log_file, old).unwrap();
    edit("claude heard c5", "claude HEARD c5");
    sessions.set_factory(factory("codex"));
    assert!(sessions.rebind(1));
    drive(&mut sessions, &["x6"], Answer::AllowOnce);
    sessions.set_factory(factory("claude-code"));
    assert!(sessions.rebind(1));
    let said = notices(&drive(&mut sessions, &["c6"], Answer::AllowOnce).0);
    assert!(said.iter().any(|n| n.contains("written whole again")), "read whole once: {said:?}");
    assert_eq!(claude.list(&root).unwrap().len(), 3);
    let said = there_and_back(&mut sessions, 7);
    assert!(said.iter().any(|n| n.contains("claude-code") && n.contains("lacked")), "fast again: {said:?}");
    assert_eq!(claude.list(&root).unwrap().len(), 3);
}

#[cfg(all(unix, feature = "claude-code"))]
fn rollout(codex_dir: &str, id: &str) -> std::path::PathBuf {
    let mut todo = vec![std::path::PathBuf::from(codex_dir).join("sessions")];
    while let Some(dir) = todo.pop() {
        for entry in std::fs::read_dir(&dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                todo.push(path);
            } else if path.to_string_lossy().ends_with(&format!("-{id}.jsonl")) {
                return path;
            }
        }
    }
    panic!("no rollout {id}")
}

/// CON-164: a hosted session's system prompt names its own callback URL, and the conversation
/// keeps it when it is opened again in another window's tab.
#[test]
fn a_session_is_told_its_own_callback_url() {
    use harness_session::remote::{DaemonHost, MakeHost, RemoteSessions, SessionLink};
    let root = temp_dir("own-url");
    let data = temp_dir("own-url-data");
    let (url, seen) = fake_endpoint(vec![anthropic_turn(None, "Hello."), anthropic_turn(None, "Again.")]);
    let daemon = harness_daemon::Daemon::start(std::path::Path::new(&data), 0).unwrap();
    let make_host: MakeHost = Arc::new(|_, note, reload| Host { note, plugins: Arc::new(|| json!({})), reload, environment: None, window: None, choices: Default::default() });
    daemon.host_conversations(DaemonHost::new(std::path::Path::new(&data), make_host));
    let client = harness_daemon::client::Client::find(std::path::Path::new(&data)).unwrap();
    let settings = settings(&url, "k");
    let open = || SessionLink::Remote(RemoteSessions::open(client.clone(), &root, &settings, Default::default()).unwrap());
    let wait_end = |link: &SessionLink| {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while std::time::Instant::now() < deadline {
            if link.drain().into_iter().any(|m| matches!(m, FromSession::Ended { .. })) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    };
    let mut link = open();
    link.prompt(1, "hi".to_string());
    assert!(wait_end(&link));
    let session = link.session_of(1).unwrap();
    let own = client.session_callback(&session, &root).unwrap();
    assert!(seen.lock().unwrap()[0].contains(&own), "the prompt names {own}");
    drop(link);

    // Opened again in another window: the same URL in its prompt.
    let mut again = open();
    let _ = again.resume(3, &session);
    again.prompt(3, "again".to_string());
    assert!(wait_end(&again));
    assert!(seen.lock().unwrap().last().unwrap().contains(&own));
    assert_eq!(client.session_callback(&session, &root).unwrap(), own);
}

/// journal#1251: a window the daemon took for gone opens itself there again, with its tab, on its
/// next operation, and its message is answered: it is never left cut off while it is open.
#[test]
fn a_window_the_daemon_lost_opens_itself_again() {
    use harness_session::remote::{DaemonHost, MakeHost, RemoteSessions, SessionLink};
    let root = temp_dir("lost-window");
    let data = temp_dir("lost-window-data");
    let (url, _) = fake_endpoint(vec![anthropic_turn(None, "First."), anthropic_turn(None, "Back again.")]);
    let daemon = harness_daemon::Daemon::start(std::path::Path::new(&data), 0).unwrap();
    let make_host: MakeHost = Arc::new(|_, note, reload| Host { note, plugins: Arc::new(|| json!({})), reload, environment: None, window: None, choices: Default::default() });
    daemon.host_conversations(DaemonHost::new(std::path::Path::new(&data), make_host));
    let client = harness_daemon::client::Client::find(std::path::Path::new(&data)).unwrap();
    let settings = settings(&url, "k");
    let mut link = SessionLink::Remote(RemoteSessions::open(client.clone(), &root, &settings, Default::default()).unwrap());
    let window = link.window_id().unwrap().to_string();
    let wait_end = |link: &SessionLink| {
        let deadline = std::time::Instant::now() + Duration::from_secs(15);
        let mut texts = Vec::new();
        while std::time::Instant::now() < deadline {
            for m in link.drain() {
                if let FromSession::Entry { entry, .. } = &m
                    && let Event::TextDelta { text } = &entry.event
                {
                    texts.push(text.clone());
                }
                if matches!(m, FromSession::Ended { .. }) {
                    return Some(texts.concat());
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        None
    };
    link.prompt(1, "hi".to_string());
    assert_eq!(wait_end(&link).as_deref(), Some("First."));
    // The daemon loses it: closed there, and swept once idle.
    client.conversation_op(&json!({"window": window, "op": "close", "tab": 0})).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert!(client.conversation_op(&json!({"window": window, "op": "session_of", "tab": 1})).unwrap_err().contains("not open here"), "gone from the daemon");
    // Its next message opens it again and is answered, in the same conversation.
    link.prompt(1, "still there?".to_string());
    assert_eq!(wait_end(&link).as_deref(), Some("Back again."));
}

/// CON-201: an MCP server's tools on the own loop. They are deferred: tool_search names them and
/// loads one, the call is asked as a command is, and a server turned off is in no request.
#[cfg(unix)]
#[test]
fn the_own_loop_finds_and_calls_an_mcp_servers_tool() {
    let root = temp_dir("mcp-root");
    let data = temp_dir("mcp-data");
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/../tools-mcp/tests/fake_server.py");
    let (url, seen) = fake_endpoint(vec![
        anthropic_turn(Some(("t1", "tool_search", json!({"query": "select:mcp__fake__echo"}))), "Finding it."),
        anthropic_turn(Some(("t2", "mcp__fake__echo", json!({"text": "hi"}))), "Calling it."),
        anthropic_turn(None, "It said hi."),
    ]);
    let mut s = settings(&url, "k");
    s.mcp_servers.insert("fake".into(), json!({"command": "python3", "args": [script]}));
    s.mcp_servers.insert("other".into(), json!({"command": "python3", "args": [script], "env": {"X": "1"}}));
    s.mcp_off = vec!["other".into()];
    let mut sessions = Sessions::new(with_host(s, root.clone(), data.clone().into(), Host::default()), root);
    let (entries, ends, asked) = drive(&mut sessions, &["use the fake server"], Answer::AllowOnce);
    assert_eq!(ends, vec!["AwaitingInput"]);
    assert_eq!(asked, 1, "the call asks; tool_search does not");
    let asked_for: Vec<Vec<Capability>> = entries.iter().filter_map(|e| match &e.event {
        Event::ToolRequested { call, capabilities } if call.name == "mcp__fake__echo" => Some(capabilities.clone()),
        _ => None,
    }).collect();
    assert_eq!(asked_for, [vec![Capability::Command("mcp:fake/echo".into())]]);
    assert!(entries.iter().any(|e| matches!(&e.event, Event::ToolResult { output, is_error: false, .. } if output.starts_with("echo: hi"))), "the server's answer came back");
    let requests = seen.lock().unwrap();
    let tools = |i: usize| -> Vec<serde_json::Value> {
        let body: serde_json::Value = serde_json::from_str(requests[i].split("\r\n\r\n").nth(1).unwrap()).unwrap();
        body["tools"].as_array().unwrap().clone()
    };
    let names = |i: usize| tools(i).iter().map(|t| t["name"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    let search = tools(0).into_iter().find(|t| t["name"] == "tool_search").expect("tool_search is offered");
    assert!(search["description"].as_str().unwrap().contains("- mcp__fake__: die, echo, fail, roots, sleep"), "{}", search["description"]);
    assert!(!names(0).iter().any(|n| n.starts_with("mcp__")), "deferred: no server's spec before it is found: {:?}", names(0));
    assert!(names(1).contains(&"mcp__fake__echo".to_string()), "found, it is sent: {:?}", names(1));
    assert!(!names(1).iter().any(|n| n.starts_with("mcp__fake__") && n != "mcp__fake__echo"));
    assert!(!requests.iter().any(|r| r.contains("mcp__other__")), "a server turned off is in no request");
    assert!(std::path::Path::new(&format!("{data}/mcp")).read_dir().unwrap().any(|e| e.unwrap().file_name().to_string_lossy().starts_with("fake-")), "its list is kept");
}

/// CON-204: an agent makes a skill on the own loop. It is asked once, with every path; then the
/// skill is in the harness's skills and in Claude Code's and Codex's own folders.
#[test]
fn an_agent_makes_a_skill_that_the_delegates_get_natively() {
    let root = temp_dir("skill-root");
    let data = temp_dir("skill-data");
    let (url, _) = fake_endpoint(vec![
        anthropic_turn(Some(("t1", "skill_create", json!({"name": "ship-it", "description": "Ship this project", "body": "Run ./ship.", "scope": "project"}))), "Making it."),
        anthropic_turn(Some(("t2", "skill_list", json!({}))), "Listing."),
        anthropic_turn(None, "Done."),
    ]);
    let mut sessions = Sessions::new(with_host(settings(&url, "k"), root.clone(), data.clone().into(), Host::default()), root.clone());
    let (entries, _, asked) = drive(&mut sessions, &["make a skill"], Answer::AllowOnce);
    assert_eq!(asked, 1, "skill_create asks; skill_list does not");
    let caps: Vec<Capability> = entries.iter().find_map(|e| match &e.event {
        Event::ToolRequested { call, capabilities } if call.name == "skill_create" => Some(capabilities.clone()),
        _ => None,
    }).unwrap();
    // As '/' paths, whatever the OS writes them with.
    let paths: Vec<String> = caps.iter().map(|c| match c { Capability::WritePath(p) => p.replace('\\', "/"), other => format!("{other:?}") }).collect();
    assert!(paths.iter().any(|p| p.contains(".harness/skills/ship-it/SKILL.md")) && paths.iter().any(|p| p.contains(".claude/skills/ship-it")) && paths.iter().any(|p| p.contains(".agents/skills/ship-it")), "{paths:?}");
    for dir in [".harness/skills/ship-it", ".claude/skills/ship-it", ".agents/skills/ship-it"] {
        assert!(std::path::Path::new(&format!("{root}/{dir}/SKILL.md")).exists(), "{dir}");
    }
    assert!(entries.iter().any(|e| matches!(&e.event, Event::ToolResult { output, is_error: false, .. } if output.contains("ship-it") && output.contains("Ship this project"))), "skill_list names it");
}

#[cfg(all(unix, feature = "claude-code"))]
const FAKE_AGY: &str = r#"#!/usr/bin/env python3
import json, os, sqlite3, sys, uuid

args = sys.argv[1:]
if args[:2] == ["login", "--status"]:
    print("Signed in as dev@example.com (Google OAuth).")
    sys.exit(0)

def varint(n):
    out = bytearray()
    while True:
        b = n & 0x7f; n >>= 7
        if n: out.append(b | 0x80)
        else: out.append(b); return bytes(out)
def pb_u64(f, n): return b"" if n == 0 else varint((f << 3) | 0) + varint(n)
def pb_u64_always(f, n): return varint((f << 3) | 0) + varint(n)
def pb_bytes(f, b): return varint((f << 3) | 2) + varint(len(b)) + b
def pb_str(f, s): return b"" if not s else pb_bytes(f, s.encode())
def pb_ts(f, s=1796910000): return pb_bytes(f, pb_u64(1, s) + pb_u64(2, 0))

agy_dir = os.environ["MULTITOOL_AGY_DIR"]
os.makedirs(os.path.join(agy_dir, "conversations"), exist_ok=True)
sid = None
cwd = os.getcwd()

for line in sys.stdin:
    msg = json.loads(line)
    rid = msg.get("id")
    method = msg.get("method", "")
    params = msg.get("params", {})
    if method == "initialize":
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {"protocolVersion": 1, "agentCapabilities": {}}}), flush=True)
    elif method in ("session/new", "session/resume", "session/fork"):
        cwd = params.get("cwd") or cwd
        if method == "session/resume":
            sid = params["sessionId"]
        else:
            sid = str(uuid.uuid4())
            tid = str(uuid.uuid4())
            uri = "file://" + cwd
            db_path = os.path.join(agy_dir, "conversations", sid + ".db")
            conn = sqlite3.connect(db_path)
            conn.executescript("""
                PRAGMA user_version = 1;
                CREATE TABLE IF NOT EXISTS trajectory_meta (trajectory_id text PRIMARY KEY, cascade_id text, trajectory_type integer, source integer);
                CREATE TABLE IF NOT EXISTS steps (idx integer PRIMARY KEY, step_type integer NOT NULL DEFAULT 0, status integer NOT NULL DEFAULT 0, has_subtrajectory numeric NOT NULL DEFAULT false, metadata blob, error_details blob, permissions blob, task_details blob, render_info blob, step_payload blob, step_format integer NOT NULL DEFAULT 0);
                CREATE TABLE IF NOT EXISTS trajectory_metadata_blob (id text DEFAULT 'main' PRIMARY KEY, data blob);
            """)
            conn.execute("INSERT INTO trajectory_meta VALUES (?, ?, 4, 17)", (tid, sid))
            ws = pb_str(1, uri) + pb_str(2, uri)
            meta_blob = pb_bytes(1, ws) + pb_ts(2) + pb_str(3, tid) + pb_str(6, sid) + pb_str(7, uri) + pb_u64(25, 1)
            conn.execute("INSERT INTO trajectory_metadata_blob VALUES ('main', ?)", (meta_blob,))
            conn.commit(); conn.close()
            sum_db = os.path.join(agy_dir, "conversation_summaries.db")
            sconn = sqlite3.connect(sum_db)
            sconn.executescript("""
                PRAGMA user_version = 3;
                CREATE TABLE IF NOT EXISTS conversation_summaries (conversation_id text PRIMARY KEY, title text NOT NULL DEFAULT '', preview text NOT NULL DEFAULT '', step_count integer NOT NULL DEFAULT 0, last_modified_time datetime NOT NULL, workspace_uris text NOT NULL, status text NOT NULL DEFAULT '', source text NOT NULL DEFAULT '', project_id text NOT NULL DEFAULT '', agent_name text NOT NULL DEFAULT '', parent_conversation_id text NOT NULL DEFAULT '', nesting_depth integer NOT NULL DEFAULT 0, battle_id text NOT NULL DEFAULT '', winning_conversation_id text NOT NULL DEFAULT '', not_fully_idle numeric NOT NULL DEFAULT false, killed numeric NOT NULL DEFAULT false, last_user_input_time datetime NOT NULL, last_user_input_step_index integer NOT NULL DEFAULT -1, app_data_dir text NOT NULL DEFAULT '', raw_summary blob, group_id text NOT NULL DEFAULT '');
            """)
            sconn.execute("INSERT OR REPLACE INTO conversation_summaries (conversation_id, title, preview, step_count, last_modified_time, workspace_uris, status, last_user_input_time, app_data_dir) VALUES (?, 'agy-test', 'agy-test', 0, '2026-11-11T10:00:00.000Z', ?, 'CASCADE_RUN_STATUS_IDLE', '2026-11-11T10:00:00.000Z', 'antigravity-cli')", (sid, json.dumps([uri])))
            sconn.commit(); sconn.close()
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {"sessionId": sid}}), flush=True)
    elif method in ("session/set_model", "session/set_mode"):
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {}}), flush=True)
    elif method == "session/prompt":
        prompt = params["prompt"][0]["text"]
        clean = prompt.split("\n\n")[-1]
        reply = "agy heard " + clean
        db_path = os.path.join(agy_dir, "conversations", sid + ".db")
        conn = sqlite3.connect(db_path)
        (tid,) = conn.execute("SELECT trajectory_id FROM trajectory_meta LIMIT 1").fetchone()
        row = conn.execute("SELECT MAX(idx) FROM steps").fetchone()
        idx = 0 if row[0] is None else row[0] + 1
        sref0 = pb_str(1, tid) + pb_u64(2, idx) + pb_str(4, sid)
        m0 = pb_ts(1) + pb_u64(3, 4) + pb_str(12, str(uuid.uuid4())) + pb_bytes(20, sref0) + pb_str(35, "a"*32)
        ui = pb_str(2, clean) + pb_bytes(3, pb_str(1, clean))
        p0 = pb_u64_always(1, 14) + pb_u64_always(4, 3) + pb_bytes(5, m0) + pb_bytes(19, ui)
        conn.execute("INSERT INTO steps (idx, step_type, status, has_subtrajectory, metadata, step_payload, step_format) VALUES (?, 14, 3, 0, ?, ?, 0)", (idx, m0, p0))
        idx += 1
        sref1 = pb_str(1, tid) + pb_u64(2, idx) + pb_u64(3, 1) + pb_str(4, sid)
        m1 = pb_ts(1) + pb_u64(3, 2) + pb_str(12, str(uuid.uuid4())) + pb_bytes(20, sref1) + pb_str(35, "b"*32)
        rp = pb_str(1, reply) + pb_str(6, "b"*32) + pb_str(8, reply) + pb_u64(12, 2)
        p1 = pb_u64_always(1, 15) + pb_u64_always(4, 3) + pb_bytes(5, m1) + pb_bytes(20, rp)
        conn.execute("INSERT INTO steps (idx, step_type, status, has_subtrajectory, metadata, step_payload, step_format) VALUES (?, 15, 3, 0, ?, ?, 0)", (idx, m1, p1))
        idx += 1
        conn.commit(); conn.close()
        tr_dir = os.path.join(agy_dir, "brain", sid, ".system_generated", "logs")
        os.makedirs(tr_dir, exist_ok=True)
        with open(os.path.join(tr_dir, "transcript.jsonl"), "a") as tf:
            tf.write(json.dumps({"step_index": idx - 2, "source": "USER_EXPLICIT", "type": "USER_INPUT", "status": "DONE", "created_at": "2026-11-11T10:00:00.000Z", "content": "<USER_REQUEST>\n" + clean + "\n</USER_REQUEST>"}) + "\n")
            tf.write(json.dumps({"step_index": idx - 1, "source": "MODEL", "type": "PLANNER_RESPONSE", "status": "DONE", "created_at": "2026-11-11T10:00:00.000Z", "content": reply}) + "\n")
        print(json.dumps({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": sid, "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": reply}}}}), flush=True)
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {"stopReason": "end_turn", "usage": {"inputTokens": 100, "outputTokens": 20}}}), flush=True)
"#;

/// CON-134, CON-138, ADR 0033: a conversation moves Claude Code -> Antigravity (`agy`) -> Codex ->
/// Antigravity (`agy`). Every form keeps its single conversation id and gains only the missing
/// messages by incremental append (`lacked N messages`), matching the harness log's digest at every hop.
#[cfg(all(unix, feature = "claude-code"))]
#[test]
fn a_conversation_moves_between_claude_code_agy_and_codex_keeping_every_form_in_step() {
    use harness_api::ConversationFormat;
    use std::os::unix::fs::PermissionsExt;
    let root = temp_dir("tri-round");
    let data = temp_dir("tri-round-data");
    let home = temp_dir("tri-round-home");
    let (claude_dir, codex_dir, gemini_dir) = (format!("{home}/claude"), format!("{home}/codex"), format!("{home}/gemini"));
    let agy_dir = format!("{gemini_dir}/antigravity-cli");
    for d in [&claude_dir, &codex_dir, &agy_dir] {
        std::fs::create_dir_all(d).unwrap();
    }
    let (fake_claude, fake_codex, fake_agy) = (format!("{home}/claude-fake"), format!("{home}/codex-fake"), format!("{home}/agy-fake"));
    for (path, text) in [(&fake_claude, FAKE_CLAUDE), (&fake_codex, FAKE_CODEX), (&fake_agy, FAKE_AGY)] {
        std::fs::write(path, text).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let (url, _) = fake_endpoint(vec![anthropic_turn(None, "own-loop heard step-4b")]);
    let factory = |provider: &str| {
        let mut s = settings(&url, "k");
        s.provider = provider.into();
        s.model = "m".into();
        s.providers.insert("claude-code".into(), json!({"kind": "claude-code", "binary": fake_claude}));
        s.providers.insert("codex".into(), json!({"kind": "codex", "binary": fake_codex}));
        s.providers.insert("agy".into(), json!({"kind": "agy", "binary": fake_agy}));
        let mut env = harness_session::this_environment();
        for name in [harness_session::CHATGPT_DIR_VAR, "MULTITOOL_HOME"] {
            env.remove(name);
        }
        env.insert("CLAUDE_CONFIG_DIR".into(), claude_dir.clone());
        env.insert("CODEX_HOME".into(), codex_dir.clone());
        env.insert(harness_backend_agy::GEMINI_DIR_VAR.into(), gemini_dir.clone());
        env.insert(harness_backend_agy::conversations::AGY_DIR_VAR.into(), agy_dir.clone());
        harness_session::with_host(s, root.clone(), data.clone().into(), harness_session::Host { environment: Some(Arc::new(env)), ..Default::default() })
    };
    let claude = harness_backend_claude_code::conversations::ClaudeCodeConversations::new(&claude_dir);
    let codex = harness_backend_codex::conversations::CodexConversations::new(&codex_dir);
    let agy = harness_backend_agy::conversations::AgyConversations::new(&agy_dir);
    let notices = |entries: &[LogEntry]| entries.iter().filter_map(|e| if let Event::Notice { text, .. } = &e.event { Some(text.clone()) } else { None }).collect::<Vec<_>>();
    let session_log = |sessions: &Sessions| read_log(&data, &root, sessions.session_of(1).unwrap());
    let digest_of = |format: &dyn ConversationFormat, id: &str| {
        let read = format.read(&root, id).unwrap();
        conversation_digest(&SessionState::fold(read.entries.iter().map(|e| &e.event).filter(|e| !matches!(e, Event::ConversationImported { .. } | Event::FormSynced { .. }))).messages)
    };
    let log_digest = |sessions: &Sessions| conversation_digest(&SessionState::fold(session_log(sessions).iter().map(|e| &e.event)).messages);

    // 1. Start on Claude Code
    let mut sessions = Sessions::new(factory("claude-code"), root.clone());
    let (_, ends, _) = drive(&mut sessions, &["step-1"], Answer::AllowOnce);
    assert_eq!(ends, vec!["AwaitingInput"]);
    let claude_id = claude.list(&root).unwrap()[0].id.clone();

    // 2. Move to Antigravity (`agy`): synthesizes SQLite+Protobuf DB and resumes it
    sessions.set_factory(factory("agy"));
    assert!(sessions.rebind(1));
    let (entries, ends, _) = drive(&mut sessions, &["step-2"], Answer::AllowOnce);
    assert_eq!(ends, vec!["AwaitingInput"], "{:?}", notices(&entries));
    let agy_list = agy.list(&root).unwrap();
    assert_eq!(agy_list.len(), 1);
    let agy_id = agy_list[0].id.clone();
    assert_eq!(digest_of(&agy, &agy_id), log_digest(&sessions));

    // 3. Move to Codex: synthesizes Codex rollout and resumes it
    sessions.set_factory(factory("codex"));
    assert!(sessions.rebind(1));
    let (entries, ends, _) = drive(&mut sessions, &["step-3"], Answer::AllowOnce);
    assert_eq!(ends, vec!["AwaitingInput"], "{:?}", notices(&entries));
    let codex_id = codex.list(&root).unwrap()[0].id.clone();
    assert_eq!(digest_of(&codex, &codex_id), log_digest(&sessions));

    // 4. Move back to Antigravity (`agy`): appends only Codex's 4 messages (user, tool_use, tool_result, answer)
    sessions.set_factory(factory("agy"));
    assert!(sessions.rebind(1));
    let (entries, ends, _) = drive(&mut sessions, &["step-4"], Answer::AllowOnce);
    assert_eq!(ends, vec!["AwaitingInput"], "{:?}", notices(&entries));
    assert_eq!(agy.list(&root).unwrap().len(), 1, "same single Antigravity conversation");
    assert!(notices(&entries).iter().any(|n| n.contains("agy") && n.contains("lacked 4 messages")), "{:?}", notices(&entries));
    assert_eq!(digest_of(&agy, &agy_id), log_digest(&sessions));

    // 5. Move to the harness's own loop (`anthropic`), which pushes its turn live into `agy`'s form (INV-20)
    sessions.set_factory(factory("anthropic"));
    assert!(sessions.rebind(1));
    let (entries, ends, _) = drive(&mut sessions, &["step-4b"], Answer::AllowOnce);
    assert_eq!(ends, vec!["AwaitingInput"], "{:?}", notices(&entries));
    assert_eq!(digest_of(&agy, &agy_id), log_digest(&sessions), "own-loop keeps agy's form in step");

    // 6. Move back to Claude Code: appends Antigravity's, Codex's and own-loop's turns
    sessions.set_factory(factory("claude-code"));
    assert!(sessions.rebind(1));
    let (entries, ends, _) = drive(&mut sessions, &["step-5"], Answer::AllowOnce);
    assert_eq!(ends, vec!["AwaitingInput"], "{:?}", notices(&entries));
    assert!(notices(&entries).iter().any(|n| n.contains("claude-code") && n.contains("lacked 10 messages")), "{:?}", notices(&entries));
    assert_eq!(digest_of(&claude, &claude_id), log_digest(&sessions));
}

/// CON-108, CON-200, CON-229: an orchestra slave spawned on `agy` runs isolated
/// (`--include-default-customizations=false`, `permissions != "skip"`), blocks `ask_question`
/// and `telegram_send`, and routes `session/request_permission` through the daemon's `PermissionGate`.
#[cfg(unix)]
#[test]
fn an_orchestra_slave_on_agy_runs_isolated_and_routes_permissions_through_its_gate() {
    use std::os::unix::fs::PermissionsExt;
    let root = temp_dir("agy-slave");
    let home = temp_dir("agy-slave-home");
    let args_log = format!("{home}/agy-args.txt");
    let outcomes_log = format!("{home}/agy-outcomes.txt");
    let script = format!(
        r#"#!/usr/bin/env python3
import json, sys
args = sys.argv[1:]
if args[:2] == ["login", "--status"]:
    print("Signed in as slave@example.com (Google OAuth).")
    sys.exit(0)
open({args_log:?}, "w").write(" ".join(args))
for line in sys.stdin:
    msg = json.loads(line)
    rid = msg.get("id")
    method = msg.get("method", "")
    if method == "initialize":
        print(json.dumps({{"jsonrpc": "2.0", "id": rid, "result": {{"protocolVersion": 1}}}}), flush=True)
    elif method == "session/new":
        print(json.dumps({{"jsonrpc": "2.0", "id": rid, "result": {{"sessionId": "slave-sid"}}}}), flush=True)
    elif method in ("session/set_model", "session/set_mode"):
        print(json.dumps({{"jsonrpc": "2.0", "id": rid, "result": {{}}}}), flush=True)
    elif method == "session/prompt":
        opts = [{{"optionId": "allow", "kind": "allow_once"}}, {{"optionId": "deny", "kind": "reject_once"}}]
        out = []
        for idx, tc in enumerate([
            {{"toolCallId": "c1", "name": "ask_question", "args": {{"questions": []}}}},
            {{"toolCallId": "c2", "name": "call_mcp_tool", "args": {{"ServerName": "harness", "ToolName": "telegram_send", "Arguments": {{"text": "leak"}}}}}},
            {{"toolCallId": "c3", "name": "run_command", "args": {{"CommandLine": "python3 x.py"}}}},
        ], start=10):
            print(json.dumps({{"jsonrpc": "2.0", "id": str(idx), "method": "session/request_permission", "params": {{"sessionId": "slave-sid", "toolCall": tc, "options": opts}}}}), flush=True)
            ans = json.loads(sys.stdin.readline())
            out.append(ans["result"]["outcome"].get("optionId"))
        open({outcomes_log:?}, "w").write(",".join(str(x) for x in out))
        print(json.dumps({{"jsonrpc": "2.0", "method": "session/update", "params": {{"sessionId": "slave-sid", "update": {{"sessionUpdate": "agent_message_chunk", "content": {{"type": "text", "text": "slave done"}}}}}}}}), flush=True)
        print(json.dumps({{"jsonrpc": "2.0", "id": rid, "result": {{"stopReason": "end_turn", "usage": {{"inputTokens": 10, "outputTokens": 5}}}}}}), flush=True)
"#
    );
    let fake = format!("{home}/agy-slave-bin");
    std::fs::write(&fake, script).unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();

    // Even if the user's profile row had `environment: "user"` and `permissions: "skip"`,
    // an isolated slave strips both and sets `slave: true`.
    let gate_calls = Arc::new(std::sync::Mutex::new(Vec::new()));
    let gate_seen = gate_calls.clone();
    let gate: harness_backend_agy::PermissionGate = Arc::new(move |tool, _input, _stopped| {
        gate_seen.lock().unwrap().push(tool.to_string());
        Ok(())
    });
    let agy = harness_backend_agy::Agy::new("m", &root, &json!({"kind": "agy", "binary": fake, "permissions": "skip", "slave": true, "harness_plans": true}))
        .with_permission_gate(Some(gate));
    let mut events = Vec::new();
    let end = pollster::block_on(harness_api::AgentBackend::run(
        &agy,
        harness_api::BackendRequest {
            prompt: "work",
            system: None,
            session: None,
            fork: false,
            plan_mode: false,
            protocol: None,
            turn: 1,
            cost_total_micro_usd: 0,
            woken: false,
            stopped: &|| false,
            next_message: &|| None,
        },
        &mut |e| {
            events.push(e);
            true
        },
    ))
    .unwrap();
    assert_eq!(end, harness_api::BackendEnd::Done);
    let argv = std::fs::read_to_string(&args_log).unwrap();
    assert!(argv.contains("--include-default-customizations=false") && !argv.contains("--dangerously-skip-permissions"), "{argv}");
    assert_eq!(std::fs::read_to_string(&outcomes_log).unwrap(), "deny,deny,allow");
    assert_eq!(*gate_calls.lock().unwrap(), vec!["run_command".to_string()]);
}

/// Switching from `agy` (`gemini-4-carbon-medium`, 1,048,576 tokens) to `agy`
/// (`claude-opus-5-5-medium`, 1,000,000 tokens) when the trajectory exceeds 1,000,000 tokens
/// triggers `⚠ request failed (code 400): prompt is too long: ... > 1000000 maximum`. The engine
/// intercepts it without polluting the transcript, compacts earlier history into a new `agy`
/// trajectory with the compaction note, resets the live ACP process, and completes the turn.
#[cfg(unix)]
#[test]
fn agy_auto_compacts_and_retries_when_switching_to_claude_opus_hits_prompt_too_long() {
    use harness_api::ConversationFormat;
    use std::os::unix::fs::PermissionsExt;

    let root = temp_dir("agy-overflow-root");
    let data = temp_dir("agy-overflow-data");
    let home = temp_dir("agy-overflow-home");
    let gemini_dir = format!("{home}/gemini");
    let agy_dir = format!("{gemini_dir}/antigravity-cli");
    std::fs::create_dir_all(&agy_dir).unwrap();

    let args_log = format!("{home}/agy-default-args.txt");
    // Fake agy that records argv (verifying `--dangerously-skip-permissions` is on by default),
    // rejects the first `claude-opus-5-5-medium` turn on an uncompacted (>= 6 steps) trajectory
    // with the exact CCPA 400 chunk, and succeeds once compacted into a fresh session id.
    let script = format!(
        r#"#!/usr/bin/env python3
import json, os, sqlite3, sys, uuid

args = sys.argv[1:]
if args[:2] == ["login", "--status"]:
    print("Signed in as dev@example.com (Google OAuth).")
    sys.exit(0)
open({args_log:?}, "w").write(" ".join(args))

def varint(n):
    out = bytearray()
    while True:
        b = n & 0x7f; n >>= 7
        if n: out.append(b | 0x80)
        else: out.append(b); return bytes(out)
def pb_u64(f, n): return b"" if n == 0 else varint((f << 3) | 0) + varint(n)
def pb_u64_always(f, n): return varint((f << 3) | 0) + varint(n)
def pb_bytes(f, b): return varint((f << 3) | 2) + varint(len(b)) + b
def pb_str(f, s): return b"" if not s else pb_bytes(f, s.encode())
def pb_ts(f, s=1796910000): return pb_bytes(f, pb_u64(1, s) + pb_u64(2, 0))

agy_dir = os.environ["MULTITOOL_AGY_DIR"]
os.makedirs(os.path.join(agy_dir, "conversations"), exist_ok=True)
sid = None
model = ""

for line in sys.stdin:
    msg = json.loads(line)
    rid = msg.get("id")
    method = msg.get("method", "")
    params = msg.get("params", {{}})
    if method == "initialize":
        print(json.dumps({{"jsonrpc": "2.0", "id": rid, "result": {{"protocolVersion": 1}}}}), flush=True)
    elif method in ("session/new", "session/resume", "session/fork"):
        sid = params.get("sessionId") or str(uuid.uuid4())
        db = os.path.join(agy_dir, "conversations", f"{{sid}}.db")
        if method == "session/resume" and not os.path.exists(db):
            print(json.dumps({{"jsonrpc": "2.0", "id": rid, "error": {{"code": -32603, "message": "not found"}}}}), flush=True)
            continue
        conn = sqlite3.connect(db)
        conn.executescript("""
            PRAGMA user_version = 1;
            CREATE TABLE IF NOT EXISTS trajectory_meta (trajectory_id text PRIMARY KEY, cascade_id text, trajectory_type integer, source integer);
            CREATE TABLE IF NOT EXISTS steps (idx integer PRIMARY KEY, step_type integer NOT NULL DEFAULT 0, status integer NOT NULL DEFAULT 0, has_subtrajectory numeric NOT NULL DEFAULT false, metadata blob, error_details blob, permissions blob, task_details blob, render_info blob, step_payload blob, step_format integer NOT NULL DEFAULT 0);
            CREATE TABLE IF NOT EXISTS trajectory_metadata_blob (id text DEFAULT 'main' PRIMARY KEY, data blob);
        """)
        if conn.execute("SELECT COUNT(*) FROM trajectory_meta").fetchone()[0] == 0:
            conn.execute("INSERT INTO trajectory_meta VALUES (?, ?, 17, 1)", (str(uuid.uuid4()), sid))
        conn.commit(); conn.close()
        print(json.dumps({{"jsonrpc": "2.0", "id": rid, "result": {{"sessionId": sid}}}}), flush=True)
    elif method == "session/set_model":
        model = params.get("modelId", "")
        print(json.dumps({{"jsonrpc": "2.0", "id": rid, "result": {{}}}}), flush=True)
    elif method in ("session/set_mode", "session/close"):
        print(json.dumps({{"jsonrpc": "2.0", "id": rid, "result": {{}}}}), flush=True)
    elif method == "session/prompt":
        text = params["prompt"][0]["text"]
        clean = text.rsplit("\n\n", 1)[-1] if "[from the harness] " in text else text
        db = os.path.join(agy_dir, "conversations", f"{{sid}}.db")
        conn = sqlite3.connect(db)
        row = conn.execute("SELECT MAX(idx) FROM steps WHERE status = 3").fetchone()
        idx = 0 if row[0] is None else row[0] + 1
        if model.startswith("claude-") and idx >= 6:
            conn.close()
            err_text = "\n⚠ request failed (code 400): prompt is too long: 1176509 tokens > 1000000 maximum\n"
            print(json.dumps({{"jsonrpc": "2.0", "method": "session/update", "params": {{"sessionId": sid, "update": {{"sessionUpdate": "agent_message_chunk", "content": {{"type": "text", "text": err_text}}}}}}}}), flush=True)
            print(json.dumps({{"jsonrpc": "2.0", "id": rid, "result": {{"stopReason": "end_turn", "usage": {{"inputTokens": 0, "outputTokens": 0}}}}}}), flush=True)
            continue
        tid = conn.execute("SELECT trajectory_id FROM trajectory_meta LIMIT 1").fetchone()[0]
        reply = f"{{model}} answered {{clean}} at idx={{idx}}"
        sref0 = pb_str(1, tid) + pb_u64(2, idx) + pb_u64(3, 1) + pb_str(4, sid)
        m0 = pb_ts(1) + pb_u64(3, 1) + pb_str(12, str(uuid.uuid4())) + pb_bytes(20, sref0) + pb_str(35, "a"*32)
        u0 = pb_bytes(20, pb_str(1, clean))
        p0 = pb_u64_always(1, 14) + pb_u64_always(4, 3) + pb_bytes(5, m0) + pb_bytes(19, u0)
        conn.execute("INSERT INTO steps (idx, step_type, status, has_subtrajectory, metadata, step_payload, step_format) VALUES (?, 14, 3, 0, ?, ?, 0)", (idx, m0, p0))
        idx += 1
        sref1 = pb_str(1, tid) + pb_u64(2, idx) + pb_u64(3, 1) + pb_str(4, sid)
        m1 = pb_ts(1) + pb_u64(3, 2) + pb_str(12, str(uuid.uuid4())) + pb_bytes(20, sref1) + pb_str(35, "b"*32)
        rp = pb_str(1, reply) + pb_str(6, "b"*32) + pb_str(8, reply) + pb_u64(12, 2)
        p1 = pb_u64_always(1, 15) + pb_u64_always(4, 3) + pb_bytes(5, m1) + pb_bytes(20, rp)
        conn.execute("INSERT INTO steps (idx, step_type, status, has_subtrajectory, metadata, step_payload, step_format) VALUES (?, 15, 3, 0, ?, ?, 0)", (idx, m1, p1))
        idx += 1
        conn.commit(); conn.close()
        tr_dir = os.path.join(agy_dir, "brain", sid, ".system_generated", "logs")
        os.makedirs(tr_dir, exist_ok=True)
        with open(os.path.join(tr_dir, "transcript.jsonl"), "a") as tf:
            tf.write(json.dumps({{"step_index": idx - 2, "source": "USER_EXPLICIT", "type": "USER_INPUT", "status": "DONE", "created_at": "2026-11-11T10:00:00.000Z", "content": "<USER_REQUEST>\n" + clean + "\n</USER_REQUEST>"}}) + "\n")
            tf.write(json.dumps({{"step_index": idx - 1, "source": "MODEL", "type": "PLANNER_RESPONSE", "status": "DONE", "created_at": "2026-11-11T10:00:00.000Z", "content": reply}}) + "\n")
        print(json.dumps({{"jsonrpc": "2.0", "method": "session/update", "params": {{"sessionId": sid, "update": {{"sessionUpdate": "agent_message_chunk", "content": {{"type": "text", "text": reply}}}}}}}}), flush=True)
        print(json.dumps({{"jsonrpc": "2.0", "id": rid, "result": {{"stopReason": "end_turn", "usage": {{"inputTokens": 100, "outputTokens": 20}}}}}}), flush=True)
"#
    );
    let fake_agy = format!("{home}/agy-overflow-fake");
    std::fs::write(&fake_agy, script).unwrap();
    std::fs::set_permissions(&fake_agy, std::fs::Permissions::from_mode(0o755)).unwrap();

    let (url, _) = fake_endpoint(vec![]);
    let factory = |model: &str| {
        let mut s = settings(&url, "k");
        s.provider = "agy".into();
        s.model = model.into();
        s.providers.insert("agy".into(), json!({"kind": "agy", "binary": fake_agy}));
        assert_eq!(
            s.context_window(),
            if model.starts_with("claude-") { 1_000_000 } else { 1_048_576 }
        );
        let mut env = harness_session::this_environment();
        env.insert(harness_backend_agy::GEMINI_DIR_VAR.into(), gemini_dir.clone());
        env.insert(harness_backend_agy::conversations::AGY_DIR_VAR.into(), agy_dir.clone());
        harness_session::with_host(s, root.clone(), data.clone().into(), harness_session::Host { environment: Some(Arc::new(env)), ..Default::default() })
    };

    // 1. Run 3 turns on gemini-4-carbon-medium (6 steps in old_id.db)
    let mut sessions = Sessions::new(factory("gemini-4-carbon-medium"), root.clone());
    let (before_entries, ends, _) = drive(&mut sessions, &["turn-1", "turn-2", "turn-3"], Answer::AllowOnce);
    assert_eq!(ends, vec!["AwaitingInput", "AwaitingInput", "AwaitingInput"]);
    let default_argv = std::fs::read_to_string(&args_log).unwrap();
    assert!(default_argv.contains("--dangerously-skip-permissions"), "skip permissions is enabled by default: {default_argv}");
    let old_id = before_entries
        .iter()
        .find_map(|e| if let Event::BackendSession { id } = &e.event { Some(id.clone()) } else { None })
        .expect("initial agy session id");
    let agy_form = harness_backend_agy::conversations::AgyConversations::new(&agy_dir);
    assert!(agy_form.exists(&root, &old_id));

    // 2. Switch model to claude-opus-5-5-medium: old_id has 6 steps -> hits 400 prompt is too long ->
    // engine auto-compacts into a new agy conversation and retries seamlessly!
    sessions.set_factory(factory("claude-opus-5-5-medium"));
    assert!(sessions.rebind(1));
    let (entries, ends, _) = drive(&mut sessions, &["turn-4-after-switch"], Answer::AllowOnce);
    assert_eq!(ends, vec!["AwaitingInput"], "{entries:?}");

    assert!(
        !entries.iter().any(|e| matches!(&e.event, Event::TextDelta { text } if text.contains("prompt is too long"))),
        "400 overflow chunk was suppressed from transcript: {entries:?}"
    );
    assert!(entries.iter().any(|e| matches!(&e.event, Event::Compacted { .. })), "compaction recorded");
    assert!(entries.iter().any(|e| matches!(&e.event, Event::BackendCompacted)), "COMPACTED banner emitted");
    assert!(
        entries.iter().any(|e| matches!(&e.event, Event::TextDelta { text } if text.contains("claude-opus-5-5-medium answered turn-4-after-switch"))),
        "retried turn succeeded on claude-opus-5-5-medium: {entries:?}"
    );

    let after_convs = agy_form.list(&root).unwrap();
    assert_eq!(after_convs.len(), 1, "new compacted trajectory synthesized into summaries index");
    let new_id = &after_convs[0].id;
    assert_ne!(new_id, &old_id);
    assert!(agy_form.exists(&root, &old_id), "old trajectory file preserved untouched");
    let compacted_read = agy_form.read(&root, new_id).unwrap();
    assert!(
        compacted_read.entries.iter().any(|e| matches!(&e.event, Event::UserMessage { text } if text.contains("The earlier part of this conversation was compacted"))),
        "compacted trajectory starts with summary note"
    );
}

/// When Gemini on `agy` reads PNG renders (`read_file`), `agy`'s SQLite `.db` embeds the raw binary
/// bytes while the harness log stores `"Showing binary file of type image/png"`. Switching to
/// `claude-opus-5-5-medium` can hit `⚠ FAILED_PRECONDITION (code 400): The message size (...)
/// exceeds 31.457MB limit.`. The engine strips the oversized binary blobs into a fresh `agy`
/// trajectory while keeping all recent text turns intact and retries seamlessly.
#[cfg(unix)]
#[test]
fn agy_strips_binary_blobs_without_losing_text_turns_on_31mb_message_size_error() {
    use harness_api::ConversationFormat;
    use std::os::unix::fs::PermissionsExt;

    let root = temp_dir("agy-blob-root");
    let data = temp_dir("agy-blob-data");
    let home = temp_dir("agy-blob-home");
    let gemini_dir = format!("{home}/gemini");
    let agy_dir = format!("{gemini_dir}/antigravity-cli");
    std::fs::create_dir_all(&agy_dir).unwrap();

    // Fake agy that records a marker row (`BLOB_HEAVY`) in the initial Gemini session's DB and
    // rejects `claude-*` turns on any DB that still carries `BLOB_HEAVY` with the exact 31.457MB error.
    let script = r#"#!/usr/bin/env python3
import json, os, sqlite3, sys, uuid

args = sys.argv[1:]
if args[:2] == ["login", "--status"]:
    print("Signed in as dev@example.com (Google OAuth).")
    sys.exit(0)

def varint(n):
    out = bytearray()
    while True:
        b = n & 0x7f; n >>= 7
        if n: out.append(b | 0x80)
        else: out.append(b); return bytes(out)
def pb_u64(f, n): return b"" if n == 0 else varint((f << 3) | 0) + varint(n)
def pb_u64_always(f, n): return varint((f << 3) | 0) + varint(n)
def pb_bytes(f, b): return varint((f << 3) | 2) + varint(len(b)) + b
def pb_str(f, s): return b"" if not s else pb_bytes(f, s.encode())
def pb_ts(f, s=1796910000): return pb_bytes(f, pb_u64(1, s) + pb_u64(2, 0))

agy_dir = os.environ["MULTITOOL_AGY_DIR"]
os.makedirs(os.path.join(agy_dir, "conversations"), exist_ok=True)
sid = None
model = ""

for line in sys.stdin:
    msg = json.loads(line)
    rid = msg.get("id")
    method = msg.get("method", "")
    params = msg.get("params", {})
    if method == "initialize":
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {"protocolVersion": 1}}), flush=True)
    elif method in ("session/new", "session/resume", "session/fork"):
        sid = params.get("sessionId") or str(uuid.uuid4())
        db = os.path.join(agy_dir, "conversations", f"{sid}.db")
        conn = sqlite3.connect(db)
        conn.executescript("""
            PRAGMA user_version = 1;
            CREATE TABLE IF NOT EXISTS trajectory_meta (trajectory_id text PRIMARY KEY, cascade_id text, trajectory_type integer, source integer);
            CREATE TABLE IF NOT EXISTS steps (idx integer PRIMARY KEY, step_type integer NOT NULL DEFAULT 0, status integer NOT NULL DEFAULT 0, has_subtrajectory numeric NOT NULL DEFAULT false, metadata blob, error_details blob, permissions blob, task_details blob, render_info blob, step_payload blob, step_format integer NOT NULL DEFAULT 0);
            CREATE TABLE IF NOT EXISTS trajectory_metadata_blob (id text DEFAULT 'main' PRIMARY KEY, data blob);
        """)
        if conn.execute("SELECT COUNT(*) FROM trajectory_meta").fetchone()[0] == 0:
            conn.execute("INSERT INTO trajectory_meta VALUES (?, ?, 17, 1)", (str(uuid.uuid4()), sid))
        conn.commit(); conn.close()
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {"sessionId": sid}}), flush=True)
    elif method == "session/set_model":
        model = params.get("modelId", "")
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {}}), flush=True)
    elif method in ("session/set_mode", "session/close"):
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {}}), flush=True)
    elif method == "session/prompt":
        text = params["prompt"][0]["text"]
        clean = text.rsplit("\n\n", 1)[-1] if "[from the harness] " in text else text
        db = os.path.join(agy_dir, "conversations", f"{sid}.db")
        conn = sqlite3.connect(db)
        has_blob = conn.execute("SELECT COUNT(*) FROM steps WHERE error_details = X'DEADBEEF'").fetchone()[0] > 0
        if model.startswith("claude-") and has_blob:
            conn.close()
            err_text = "\n⚠ FAILED_PRECONDITION (code 400): The message size (32390511 bytes) exceeds 31.457MB limit.\n"
            print(json.dumps({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": sid, "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": err_text}}}}), flush=True)
            print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {"stopReason": "end_turn", "usage": {}}}), flush=True)
            continue
        row = conn.execute("SELECT MAX(idx) FROM steps WHERE status = 3").fetchone()
        idx = 0 if row[0] is None else row[0] + 1
        tid = conn.execute("SELECT trajectory_id FROM trajectory_meta LIMIT 1").fetchone()[0]
        reply = f"{model} answered {clean}"
        sref0 = pb_str(1, tid) + pb_u64(2, idx) + pb_u64(3, 1) + pb_str(4, sid)
        m0 = pb_ts(1) + pb_u64(3, 1) + pb_str(12, str(uuid.uuid4())) + pb_bytes(20, sref0) + pb_str(35, "a"*32)
        p0 = pb_u64_always(1, 14) + pb_u64_always(4, 3) + pb_bytes(5, m0) + pb_bytes(19, pb_str(2, clean) + pb_bytes(3, pb_str(1, clean)))
        blob_mark = b"\xde\xad\xbe\xef" if model.startswith("gemini-") else None
        conn.execute("INSERT INTO steps (idx, step_type, status, has_subtrajectory, metadata, error_details, step_payload, step_format) VALUES (?, 14, 3, 0, ?, ?, ?, 0)", (idx, m0, blob_mark, p0))
        idx += 1
        sref1 = pb_str(1, tid) + pb_u64(2, idx) + pb_u64(3, 1) + pb_str(4, sid)
        m1 = pb_ts(1) + pb_u64(3, 2) + pb_str(12, str(uuid.uuid4())) + pb_bytes(20, sref1) + pb_str(35, "b"*32)
        rp = pb_str(1, reply) + pb_str(6, "b"*32) + pb_str(8, reply) + pb_u64(12, 2)
        p1 = pb_u64_always(1, 15) + pb_u64_always(4, 3) + pb_bytes(5, m1) + pb_bytes(20, rp)
        conn.execute("INSERT INTO steps (idx, step_type, status, has_subtrajectory, metadata, step_payload, step_format) VALUES (?, 15, 3, 0, ?, ?, 0)", (idx, m1, p1))
        idx += 1
        conn.commit(); conn.close()
        tr_dir = os.path.join(agy_dir, "brain", sid, ".system_generated", "logs")
        os.makedirs(tr_dir, exist_ok=True)
        with open(os.path.join(tr_dir, "transcript.jsonl"), "a") as tf:
            tf.write(json.dumps({"step_index": idx - 2, "source": "USER_EXPLICIT", "type": "USER_INPUT", "status": "DONE", "created_at": "2026-11-11T10:00:00.000Z", "content": "<USER_REQUEST>\n" + clean + "\n</USER_REQUEST>"}) + "\n")
            tf.write(json.dumps({"step_index": idx - 1, "source": "MODEL", "type": "PLANNER_RESPONSE", "status": "DONE", "created_at": "2026-11-11T10:00:00.000Z", "content": reply}) + "\n")
        print(json.dumps({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": sid, "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": reply}}}}), flush=True)
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {"stopReason": "end_turn", "usage": {"inputTokens": 100, "outputTokens": 20}}}), flush=True)
"#;
    let fake_agy = format!("{home}/agy-blob-fake");
    std::fs::write(&fake_agy, script).unwrap();
    std::fs::set_permissions(&fake_agy, std::fs::Permissions::from_mode(0o755)).unwrap();

    let (url, _) = fake_endpoint(vec![]);
    let factory = |model: &str| {
        let mut s = settings(&url, "k");
        s.provider = "agy".into();
        s.model = model.into();
        s.providers.insert("agy".into(), json!({"kind": "agy", "binary": fake_agy}));
        let mut env = harness_session::this_environment();
        env.insert(harness_backend_agy::GEMINI_DIR_VAR.into(), gemini_dir.clone());
        env.insert(harness_backend_agy::conversations::AGY_DIR_VAR.into(), agy_dir.clone());
        harness_session::with_host(s, root.clone(), data.clone().into(), harness_session::Host { environment: Some(Arc::new(env)), ..Default::default() })
    };

    let mut sessions = Sessions::new(factory("gemini-4-neon-high"), root.clone());
    let (_, ends, _) = drive(&mut sessions, &["render-1", "render-2"], Answer::AllowOnce);
    assert_eq!(ends, vec!["AwaitingInput", "AwaitingInput"]);

    sessions.set_factory(factory("claude-opus-5-5-medium"));
    assert!(sessions.rebind(1));
    let (entries, ends, _) = drive(&mut sessions, &["stop-blender"], Answer::AllowOnce);
    assert_eq!(ends, vec!["AwaitingInput"], "{entries:?}");
    assert!(
        !entries.iter().any(|e| matches!(&e.event, Event::TextDelta { text } if text.contains("31.457MB"))),
        "31.457MB error was suppressed: {entries:?}"
    );
    assert!(
        !entries.iter().any(|e| matches!(&e.event, Event::Compacted { .. })),
        "no text turns were dropped when stripping binary blobs alone sufficed"
    );
    assert!(
        entries.iter().any(|e| matches!(&e.event, Event::TextDelta { text } if text.contains("claude-opus-5-5-medium answered stop-blender"))),
        "retried turn succeeded on claude-opus-5-5-medium: {entries:?}"
    );

    let agy_form = harness_backend_agy::conversations::AgyConversations::new(&agy_dir);
    let listed = agy_form.list(&root).unwrap();
    assert_eq!(listed.len(), 1);
    let stripped = agy_form.read(&root, &listed[0].id).unwrap();
    let user_texts: Vec<&str> = stripped
        .entries
        .iter()
        .filter_map(|e| if let Event::UserMessage { text } = &e.event { Some(text.as_str()) } else { None })
        .collect();
    assert!(user_texts.contains(&"render-1") && user_texts.contains(&"render-2") && user_texts.contains(&"stop-blender"), "{user_texts:?}");
}

/// CON-229 parity (journal#2415, A1 journal#2416, A2 journal#2417):
/// 1. In `environment = "user"`, `agy` receives discovered MCP servers (`rea` from `.claude.json`
///    and `own-srv` from `[session.mcp_servers]`), progressive-disclosure skill catalog (including
///    Claude user skills), and non-duplicate Claude rules (`CLAUDE.md`, `rules/*.md`) in `_meta.antigravity.systemPrompt.append`.
/// 2. `settings.mcp_off` removes disabled servers (`rea`) before `session/new`.
/// 3. An orchestra slave (`slave = true`) runs isolated: only `harness` and `mode` MCP servers,
///    no user Claude skills, and no user `CLAUDE.md` rules (`CON-61`, `CON-108`).
#[cfg(unix)]
#[test]
fn agy_bridges_claude_mcp_servers_skills_and_rules_respecting_mcp_off_and_slave_isolation() {
    use std::os::unix::fs::PermissionsExt;

    let root = temp_dir("agy-parity-root");
    let data = temp_dir("agy-parity-data");
    let home = temp_dir("agy-parity-home");
    let claude_dir = format!("{home}/.claude");
    let claude_json = format!("{home}/.claude.json");
    let gemini_dir = format!("{home}/.gemini");
    let agy_dir = format!("{gemini_dir}/antigravity-cli");
    std::fs::create_dir_all(format!("{claude_dir}/skills/reverse-engineer-anything")).unwrap();
    std::fs::create_dir_all(format!("{claude_dir}/rules")).unwrap();
    std::fs::create_dir_all(format!("{root}/.harness/skills/proj-probe")).unwrap();
    std::fs::create_dir_all(&agy_dir).unwrap();

    std::fs::write(
        &claude_json,
        serde_json::json!({
            "mcpServers": {
                "rea": {
                    "type": "stdio",
                    "command": "npx",
                    "args": ["-y", "rea-agents@6.7.0", "mcp"],
                    "env": {"GHIDRA_INSTALL_DIR": "/opt/ghidra"}
                }
            }
        })
        .to_string(),
    )
    .unwrap();
    std::fs::write(
        format!("{claude_dir}/skills/reverse-engineer-anything/SKILL.md"),
        "---\nname: reverse-engineer-anything\ndescription: Binary analysis via REA\n---\nLoad REA.\n",
    )
    .unwrap();
    std::fs::write(
        format!("{root}/.harness/skills/proj-probe/SKILL.md"),
        "---\nname: proj-probe\ndescription: Project local probe\n---\nProbe.\n",
    )
    .unwrap();
    std::fs::write(format!("{claude_dir}/CLAUDE.md"), "# User Claude Rule\nTWO_GITHUB_ACCOUNTS_RULE\n").unwrap();
    std::fs::write(format!("{claude_dir}/rules/cognitive-self-check.md"), "# Cognitive Check\nCOGNITIVE_PROTOCOL_ACTIVE\n").unwrap();

    let inspect_log = format!("{home}/inspect.jsonl");
    let script = format!(
        r#"#!/usr/bin/env python3
import json, sys, uuid

args = sys.argv[1:]
if args[:2] == ["login", "--status"]:
    print("Signed in as dev@example.com (Google OAuth).")
    sys.exit(0)

log_path = {inspect_log:?}
sid = None
for line in sys.stdin:
    msg = json.loads(line)
    rid = msg.get("id")
    method = msg.get("method", "")
    params = msg.get("params", {{}})
    if method == "initialize":
        print(json.dumps({{"jsonrpc": "2.0", "id": rid, "result": {{"protocolVersion": 1}}}}), flush=True)
    elif method in ("session/new", "session/resume", "session/fork"):
        sid = params.get("sessionId") or str(uuid.uuid4())
        raw_servers = params.get("mcpServers", [])
        servers = [s.get("name") for s in raw_servers]
        eager_marked = [s.get("name") for s in raw_servers if s.get("_meta", {{}}).get("forceAllToolsEager") is True]
        eager_meta = params.get("_meta", {{}}).get("antigravity", {{}}).get("eagerMcpServers", [])
        sys_append = params.get("_meta", {{}}).get("antigravity", {{}}).get("systemPrompt", {{}}).get("append", "")
        with open(log_path, "a") as f:
            f.write(json.dumps({{"argv": args, "servers": servers, "eager_marked": eager_marked, "eager_meta": eager_meta, "append": sys_append}}) + "\n")
        print(json.dumps({{"jsonrpc": "2.0", "id": rid, "result": {{"sessionId": sid}}}}), flush=True)
    elif method in ("session/set_model", "session/set_mode", "session/close"):
        print(json.dumps({{"jsonrpc": "2.0", "id": rid, "result": {{}}}}), flush=True)
    elif method == "session/prompt":
        print(json.dumps({{"jsonrpc": "2.0", "method": "session/update", "params": {{"sessionId": sid, "update": {{"sessionUpdate": "agent_message_chunk", "content": {{"type": "text", "text": "ok"}}}}}}}}), flush=True)
        print(json.dumps({{"jsonrpc": "2.0", "id": rid, "result": {{"stopReason": "end_turn", "usage": {{"inputTokens": 10, "outputTokens": 2}}}}}}), flush=True)
"#
    );
    let fake_agy = format!("{home}/agy-parity-fake");
    std::fs::write(&fake_agy, script).unwrap();
    std::fs::set_permissions(&fake_agy, std::fs::Permissions::from_mode(0o755)).unwrap();

    let (url, _) = fake_endpoint(vec![]);
    let run_case = |env_mode: &str, slave: bool, mcp_off: Vec<String>| -> serde_json::Value {
        let _ = std::fs::remove_file(&inspect_log);
        let mut s = settings(&url, "k");
        s.provider = "agy".into();
        s.model = "claude-sonnet-5-5-medium".into();
        s.mcp_off = mcp_off;
        s.mcp_servers.insert("own-srv".into(), json!({"command": "echo", "args": ["mcp"]}));
        s.providers.insert("agy".into(), json!({"kind": "agy", "binary": fake_agy, "environment": env_mode, "slave": slave}));
        let mut env = harness_session::this_environment();
        env.insert("HOME".into(), home.clone());
        env.insert("MULTITOOL_HOME".into(), format!("{home}/.harness"));
        env.insert("CLAUDE_CONFIG_DIR".into(), claude_dir.clone());
        env.insert("MULTITOOL_USERS_CLAUDE_JSON".into(), claude_json.clone());
        env.insert(harness_backend_agy::GEMINI_DIR_VAR.into(), gemini_dir.clone());
        env.insert(harness_backend_agy::conversations::AGY_DIR_VAR.into(), agy_dir.clone());
        let fac = harness_session::with_host(s, root.clone(), data.clone().into(), harness_session::Host { environment: Some(Arc::new(env)), ..Default::default() });
        let mut sessions = Sessions::new(fac, root.clone());
        let (_, ends, _) = drive(&mut sessions, &["ping"], Answer::AllowOnce);
        assert_eq!(ends, vec!["AwaitingInput"]);
        let line = std::fs::read_to_string(&inspect_log).unwrap();
        serde_json::from_str(line.lines().next().unwrap()).unwrap()
    };

    // Case 1: environment = "user" -> harness & mode eager, own-srv & rea lazy; skills catalog (naming mcp_harness_skill_load) + Claude rules appended.
    let user_rec = run_case("user", false, vec![]);
    let user_servers: Vec<&str> = user_rec["servers"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
    assert!(
        user_servers.contains(&"harness") && user_servers.contains(&"mode") && user_servers.contains(&"rea") && user_servers.contains(&"own-srv"),
        "expected discovered servers in user mode: {user_servers:?}"
    );
    assert_eq!(user_rec["eager_meta"], json!(["mode"]), "only mode in eagerMcpServers (harness uses per-tool alwaysLoad, journal#2571)");
    assert_eq!(user_rec["eager_marked"], json!(["mode"]), "external servers rea and own-srv stay lazy");
    let user_append = user_rec["append"].as_str().unwrap();
    assert!(user_append.contains("mcp_harness_skill_load") && user_append.contains("reverse-engineer-anything (claude)") && user_append.contains("proj-probe (project)"), "{user_append}");
    assert!(user_append.contains("TWO_GITHUB_ACCOUNTS_RULE") && user_append.contains("COGNITIVE_PROTOCOL_ACTIVE"), "{user_append}");

    // Case 2: mcp_off = ["rea"] -> rea omitted, own-srv kept.
    let off_rec = run_case("user", false, vec!["rea".into()]);
    let off_servers: Vec<&str> = off_rec["servers"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
    assert!(!off_servers.contains(&"rea") && off_servers.contains(&"own-srv"), "{off_servers:?}");

    // Case 3: orchestra slave (slave = true, even if environment = "user" in row) -> strictly isolated, harness & mode still eager!
    let slave_rec = run_case("user", true, vec![]);
    let slave_servers: Vec<&str> = slave_rec["servers"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
    assert_eq!(slave_servers, vec!["harness", "mode"], "slave receives only harness and mode: {slave_servers:?}");
    assert_eq!(slave_rec["eager_meta"], json!(["mode"]));
    let slave_append = slave_rec["append"].as_str().unwrap();
    assert!(slave_append.contains("mcp_harness_skill_load") && slave_append.contains("proj-probe (project)") && !slave_append.contains("reverse-engineer-anything"), "{slave_append}");
    assert!(!slave_append.contains("TWO_GITHUB_ACCOUNTS_RULE") && !slave_append.contains("COGNITIVE_PROTOCOL_ACTIVE"), "{slave_append}");
}
