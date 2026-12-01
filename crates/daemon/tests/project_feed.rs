//! CON-206: a project's dashboard feed. The whole project once, then only what changed, pushed at
//! once for the daemon's own journal calls and within a few seconds for anyone else's; and a
//! conversation's feed that sends what its log grows by.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::time::{Duration, Instant};

use harness_daemon::*;
use serde_json::{Value, json};

fn http(port: u16, path: &str) -> String {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    write!(s, "GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n").unwrap();
    // Bytes, not a string: a chunked body may split a character between two chunks.
    let mut bytes = Vec::new();
    let _ = s.read_to_end(&mut bytes);
    String::from_utf8_lossy(&bytes).into_owned()
}

fn handshake(port: u16, path: &str) -> (TcpStream, String) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    write!(s, "GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n").unwrap();
    let mut head = Vec::new();
    let mut b = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if s.read(&mut b).unwrap() == 0 {
            break;
        }
        head.push(b[0]);
    }
    (s, String::from_utf8_lossy(&head).into_owned())
}

/// The next text message, skipping pings.
fn next_text(s: &mut TcpStream) -> Value {
    loop {
        let mut h = [0u8; 2];
        s.read_exact(&mut h).unwrap();
        let mut len = u64::from(h[1] & 0x7f);
        if len == 126 {
            let mut b = [0u8; 2];
            s.read_exact(&mut b).unwrap();
            len = u64::from(u16::from_be_bytes(b));
        } else if len == 127 {
            let mut b = [0u8; 8];
            s.read_exact(&mut b).unwrap();
            len = u64::from_be_bytes(b);
        }
        let mut payload = vec![0u8; len as usize];
        s.read_exact(&mut payload).unwrap();
        if h[0] & 0x0f == 0x1 {
            return serde_json::from_slice(&payload).unwrap();
        }
    }
}

fn memory(data: &Path, root: &str, call: Value) -> Value {
    let client = client::Client::find(data).expect("the daemon");
    let (status, answer) = client.request("POST", "/memory", "", &json!({"root": root, "owner": "test", "call": call}).to_string()).unwrap();
    assert_eq!(status, 200, "{answer}");
    answer["result"].clone()
}

fn add_entry(data: &Path, root: &str, body: &str) -> u64 {
    let answer = memory(data, root, json!({"op": "journal_add", "entry": {"body": body, "category": "finding", "tags": ["dash"], "flags": [], "salience": null, "feature": null}}));
    answer["id"].as_u64().unwrap_or_else(|| panic!("{answer}"))
}

/// The newest node of a map's answer with this text.
fn newest(map: &Value, text: &str) -> u64 {
    map["nodes"].as_array().unwrap().iter().filter(|n| n["text"] == text).filter_map(|n| n["id"].as_u64()).max().unwrap_or_else(|| panic!("no {text} in {map}"))
}

fn project_path(data: &Path, root: &str) -> String {
    // The project's key follows its remote, as the daemon's does.
    let place = harness_memory_journal::project::place(data, Path::new(root), git_origin(root).as_deref());
    format!("/dashboard/project/{}", project_dash::project_id(&place.key))
}

fn log_line(seq: u64, event: Value) -> String {
    let mut v = json!({"seq": seq, "at_ms": 1_800_000_000_000u64 + seq});
    v.as_object_mut().unwrap().extend(event.as_object().unwrap().clone());
    format!("{v}\n")
}

#[test]
fn a_project_feed_sends_the_project_once_then_only_what_changed() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().to_string_lossy().into_owned();
    let daemon = Daemon::start(data.path(), 0).unwrap();
    let first = add_entry(data.path(), &root, "the first finding");
    let map = memory(data.path(), &root, json!({"op": "map_new", "kind": "mindmap", "title": "a plan", "direction": null}));
    let map_id = map["id"].as_u64().unwrap();
    let flow = memory(data.path(), &root, json!({"op": "map_new", "kind": "flowchart", "title": "a flow", "direction": "down"}));
    let flow_id = flow["id"].as_u64().unwrap();
    let sessions = project_dash::sessions_dir(data.path(), &root);
    std::fs::create_dir_all(&sessions).unwrap();
    std::fs::write(sessions.join("s-one.jsonl"), log_line(0, json!({"event": "user_message", "text": "build the dashboard"}))).unwrap();

    let path = project_path(data.path(), &root);
    let token = daemon.admin_token().to_string();
    // The page, and what is refused.
    let page = http(daemon.port(), &format!("{path}?token={token}"));
    assert!(page.starts_with("HTTP/1.1 200") && page.contains("Mind maps"), "{}", &page[..page.len().min(300)]);
    assert!(http(daemon.port(), &format!("{path}?token=wrong")).starts_with("HTTP/1.1 401"));
    assert!(http(daemon.port(), &format!("/dashboard/project/0000000000000000?token={token}")).starts_with("HTTP/1.1 404"));
    assert!(!path.contains(folder.path().file_name().unwrap().to_str().unwrap()), "no folder in the address: {path}");

    let (mut s, head) = handshake(daemon.port(), &format!("{path}/ws?token={token}"));
    assert!(head.starts_with("HTTP/1.1 101"), "{head}");
    let hello = next_text(&mut s);
    assert_eq!(hello["t"], "hello");
    assert_eq!(hello["project"]["root"], root.as_str());
    let state = next_text(&mut s);
    assert_eq!(state["t"], "state");
    let kinds: Vec<&str> = state["items"].as_array().unwrap().iter().map(|i| i["t"].as_str().unwrap()).collect();
    assert_eq!(kinds.iter().filter(|k| **k == "entry").count(), 1, "{kinds:?}");
    assert!(kinds.contains(&"map") && kinds.contains(&"flowchart") && kinds.contains(&"session"), "{kinds:?}");
    let flowchart = state["items"].as_array().unwrap().iter().find(|i| i["t"] == "flowchart").unwrap();
    assert!(flowchart["svg"].as_str().unwrap().starts_with("<svg"), "the daemon draws the chart");
    // A mind map is drawn by the page in 3D, so no drawing of it comes (CON-210 as amended).
    let map = state["items"].as_array().unwrap().iter().find(|i| i["t"] == "map").unwrap();
    assert!(map.get("svg").is_none(), "{map}");

    // The daemon's own journal call: pushed at once, and nothing else with it.
    let made = Instant::now();
    let second = add_entry(data.path(), &root, &format!("cites journal#{first}"));
    let delta = next_text(&mut s);
    assert!(made.elapsed() < Duration::from_millis(1500), "pushed in {:?}", made.elapsed());
    assert_eq!(delta["t"], "delta");
    let items = delta["items"].as_array().unwrap();
    // The cited entry changed too: it shows the new link.
    let ids: Vec<u64> = items.iter().filter(|i| i["t"] == "entry").map(|i| i["entry"]["id"].as_u64().unwrap()).collect();
    assert!(ids.contains(&second) && items.iter().all(|i| i["t"] == "entry"), "{delta}");

    // A node added to the mind map: one map, nothing else.
    memory(data.path(), &root, json!({"op": "map_add", "map": map_id, "node": {"text": "a task", "kind": "task", "parent": null, "after": null, "label": "", "refs": [first]}}));
    let delta = next_text(&mut s);
    let items = delta["items"].as_array().unwrap();
    assert_eq!(items.len(), 1, "{delta}");
    assert_eq!((items[0]["t"].as_str(), items[0]["map"]["id"].as_u64()), (Some("map"), Some(map_id)));

    // A symbol added to the flowchart: that chart, drawn again.
    memory(data.path(), &root, json!({"op": "map_add", "map": flow_id, "node": {"text": "Start", "kind": "start", "parent": null, "after": null, "label": "", "refs": []}}));
    let delta = next_text(&mut s);
    let items = delta["items"].as_array().unwrap();
    assert_eq!(items.len(), 1, "{delta}");
    assert_eq!(items[0]["t"], "flowchart");
    assert!(items[0]["svg"].as_str().unwrap().contains("Start"));

    // A writer outside the daemon, as a session with no daemon: seen within a few seconds.
    let place = harness_memory_journal::project::place(data.path(), Path::new(&root), None);
    let mut conn = harness_memory_journal::journal::open_at(&place.file, &place.key, false).unwrap().unwrap();
    let outside = harness_memory_journal::journal::NewEntry { body: "written outside".into(), category: "finding".into(), tags: vec!["dash".into()], salience: "medium".into(), ..Default::default() };
    let made = Instant::now();
    harness_memory_journal::journal::add(&mut conn, &outside, 10).unwrap();
    let delta = next_text(&mut s);
    assert!(made.elapsed() < Duration::from_secs(3), "seen in {:?}", made.elapsed());
    assert_eq!(delta["items"][0]["entry"]["body"], "written outside", "{delta}");

    // A session's log grows: its row changes.
    let mut log = std::fs::OpenOptions::new().append(true).open(sessions.join("s-one.jsonl")).unwrap();
    log.write_all(log_line(1, json!({"event": "turn_started", "turn": 1, "provider": "ollama", "model": "gemma"})).as_bytes()).unwrap();
    let delta = next_text(&mut s);
    assert_eq!(delta["items"][0]["t"], "session", "{delta}");
    assert_eq!(delta["items"][0]["session"]["model"], "gemma");
}

#[test]
fn a_conversation_feed_sends_its_items_then_what_it_grows_by() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().to_string_lossy().into_owned();
    let daemon = Daemon::start(data.path(), 0).unwrap();
    add_entry(data.path(), &root, "a project with a journal");
    let sessions = project_dash::sessions_dir(data.path(), &root);
    std::fs::create_dir_all(&sessions).unwrap();
    std::fs::write(sessions.join("s-a.jsonl"), log_line(0, json!({"event": "user_message", "text": "hello"}))).unwrap();
    std::fs::write(sessions.join("s-b.jsonl"), log_line(0, json!({"event": "user_message", "text": "other"}))).unwrap();
    let path = project_path(data.path(), &root);
    let token = daemon.admin_token();
    let (_, refused) = handshake(daemon.port(), &format!("{path}/log/..%2Fetc/ws?token={token}"));
    assert!(refused.starts_with("HTTP/1.1 404"), "{refused}");
    let (mut s, head) = handshake(daemon.port(), &format!("{path}/log/s-a/ws?token={token}"));
    assert!(head.starts_with("HTTP/1.1 101"), "{head}");
    let first = next_text(&mut s);
    assert_eq!((first["reset"].as_bool(), first["items"][0]["t"].as_str()), (Some(true), Some("hello")), "{first}");
    // The other session's growth is not this feed's.
    let mut other = std::fs::OpenOptions::new().append(true).open(sessions.join("s-b.jsonl")).unwrap();
    other.write_all(log_line(1, json!({"event": "text_delta", "text": "not yours"})).as_bytes()).unwrap();
    let mut log = std::fs::OpenOptions::new().append(true).open(sessions.join("s-a.jsonl")).unwrap();
    log.write_all(log_line(1, json!({"event": "text_delta", "text": "Hi "})).as_bytes()).unwrap();
    log.write_all(log_line(2, json!({"event": "text_delta", "text": "there"})).as_bytes()).unwrap();
    let more = next_text(&mut s);
    assert_eq!(more["items"], json!([{"k": "text", "t": "Hi there"}]), "{more}");
}

/// For a browser (CON-206): with MT_PROJECT_DASH_LIVE=<seconds> and MT_PROJECT_DASH_URL=<file>, a
/// daemon of its own serves a fixture project and writes the page's address to the file. After 25 s
/// it makes one change of each kind, 3 s apart, and says so in <file>.changes. Skipped otherwise.
/// `MT_PROJECT_DASH_SERVE=<data dir> MT_PROJECT_DASH_ROOT=<project folder> MT_PROJECT_DASH_URL=<file>
/// MT_PROJECT_DASH_LIVE=<seconds>`: a daemon of its own serves the dashboard of a real project's
/// journal, imported into <data dir> with `multitool journal import`, so a new page can be seen on
/// it before release (CON-211). Nothing else runs: no Telegram, no reap. Skipped otherwise.
#[test]
fn project_dashboard_of_an_imported_journal() {
    let (Some(secs), Some(out), Some(data), Some(root)) = (
        std::env::var("MT_PROJECT_DASH_LIVE").ok().and_then(|s| s.parse::<u64>().ok()),
        std::env::var_os("MT_PROJECT_DASH_URL"),
        std::env::var_os("MT_PROJECT_DASH_SERVE"),
        std::env::var("MT_PROJECT_DASH_ROOT").ok(),
    ) else {
        return;
    };
    let data = Path::new(&data);
    // On the port it had before, as the real daemon keeps it (journal#1054), so an open page
    // reconnects across a restart of this one (CON-212).
    let daemon = Daemon::start(data, last_port(data).unwrap_or(0)).unwrap();
    // A read makes the project known to the daemon.
    memory(data, &root, json!({"op": "map_list"}));
    std::fs::write(&out, format!("http://127.0.0.1:{}{}?token={}", daemon.port(), project_path(data, &root), dashboard_token(data).unwrap())).unwrap();
    std::thread::sleep(Duration::from_secs(secs));
}

#[test]
fn project_dashboard_live_demo() {
    let (Some(secs), Some(out)) = (std::env::var("MT_PROJECT_DASH_LIVE").ok().and_then(|s| s.parse::<u64>().ok()), std::env::var_os("MT_PROJECT_DASH_URL")) else { return };
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::Builder::new().prefix("demo-project").tempdir().unwrap();
    let root = folder.path().to_string_lossy().into_owned();
    let daemon = Daemon::start(data.path(), 0).unwrap();
    let d = data.path();
    // A repository from the start: its journal's place depends on it (CON-197).
    let fixture_git = |args: &[&str], date: Option<&str>| {
        let mut cmd = std::process::Command::new("git");
        cmd.arg("-C").arg(&root).args(args).env("GIT_AUTHOR_NAME", "Demo").env("GIT_AUTHOR_EMAIL", "demo@example.com").env("GIT_COMMITTER_NAME", "Demo").env("GIT_COMMITTER_EMAIL", "demo@example.com");
        if let Some(date) = date {
            cmd.env("GIT_AUTHOR_DATE", date).env("GIT_COMMITTER_DATE", date);
        }
        let out = cmd.output().unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    // MT_PROJECT_DASH_GIT_FROM=<repository>: a real history instead of the fixture's, for a
    // project's real size (CON-209).
    let real_git = std::env::var("MT_PROJECT_DASH_GIT_FROM").ok();
    match &real_git {
        Some(from) => {
            let out = std::process::Command::new("git").args(["clone", "-q", "--no-checkout", from]).arg(folder.path().join("clone")).output().unwrap();
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
            std::fs::rename(folder.path().join("clone").join(".git"), folder.path().join(".git")).unwrap();
        }
        None => {
            fixture_git(&["init", "-q", "-b", "main"], None);
            // A GitHub origin, for the SVG export's commit links (CON-210).
            fixture_git(&["remote", "add", "origin", "https://github.com/demo-owner/demo-project.git"], None);
        }
    }
    let mut ids = Vec::new();
    let categories = ["decision", "finding", "update", "bug", "todo", "lesson"];
    for i in 0..30u64 {
        let flags: Vec<&str> = match i % 6 { 0 => vec!["specification", "constraint"], 3 => vec!["todo"], 4 => vec!["unverified"], _ => vec![] };
        let cite = ids.last().map(|p: &u64| format!(" It cites journal#{p}.")).unwrap_or_default();
        let answer = memory(d, &root, json!({"op": "journal_add", "entry": {"body": format!("Entry {i}: a {} about part {} of the demo.{cite}\nIts second line says more about it.", categories[i as usize % 6], i % 5), "category": categories[i as usize % 6], "tags": [format!("part{}", i % 5), "demo"], "flags": flags, "salience": null, "feature": null}}));
        ids.push(answer["id"].as_u64().unwrap());
    }
    let node = |map: u64, text: &str, kind: &str, parent: Option<u64>, refs: Vec<u64>| -> u64 {
        let answer = memory(d, &root, json!({"op": "map_add", "map": map, "node": {"text": text, "kind": kind, "parent": parent, "after": null, "label": "", "refs": refs}}));
        newest(&answer, text)
    };
    let mut maps = Vec::new();
    for m in 0..8u64 {
        let made = memory(d, &root, json!({"op": "map_new", "kind": "mindmap", "title": format!("Plan {m}: part {}", m % 5), "direction": null}));
        let id = made["id"].as_u64().unwrap();
        let root_node = made["root"].as_u64().unwrap();
        let goal = node(id, "The goal", "goal", None, vec![ids[m as usize]]);
        let decision = node(id, "A decision", "decision", None, vec![ids[m as usize + 1], ids[m as usize + 2]]);
        for t in 0..3 {
            node(id, &format!("Task {t}"), "task", Some(decision), vec![ids[(m as usize * 3 + t) % 30]]);
        }
        node(id, "A question", "question", Some(goal), vec![]);
        maps.push((id, root_node, goal, decision));
    }
    let flow = memory(d, &root, json!({"op": "map_new", "kind": "flowchart", "title": "How a change reaches the page", "direction": "down"}));
    let flow_id = flow["id"].as_u64().unwrap();
    let mut after: Option<u64> = None;
    let mut flow_ids = Vec::new();
    // A decision with two labelled branches, refs on a symbol, and a loop back (CON-211).
    for (text, kind, label, refs) in [("A change", "start", "", vec![]), ("Through the daemon?", "decision", "", vec![ids[1]]), ("Wake at once", "process", "yes", vec![]), ("Send the delta", "io", "", vec![ids[4]]), ("Patched", "end", "", vec![])] {
        let answer = memory(d, &root, json!({"op": "map_add", "map": flow_id, "node": {"text": text, "kind": kind, "parent": null, "after": after, "label": label, "refs": refs}}));
        after = Some(newest(&answer, text));
        flow_ids.push(after.unwrap());
    }
    let answer = memory(d, &root, json!({"op": "map_add", "map": flow_id, "node": {"text": "Poll data_version", "kind": "process", "parent": null, "after": flow_ids[1], "label": "no", "refs": [ids[2]]}}));
    let poll = newest(&answer, "Poll data_version");
    let flow2 = memory(d, &root, json!({"op": "map_new", "kind": "flowchart", "title": "A second flow", "direction": "right"}));
    let flow2_id = flow2["id"].as_u64().unwrap();
    let mut after2: Option<u64> = None;
    for (text, kind) in [("Begin", "start"), ("Read", "io"), ("Done", "end")] {
        let answer = memory(d, &root, json!({"op": "map_add", "map": flow2_id, "node": {"text": text, "kind": kind, "parent": null, "after": after2, "label": "", "refs": []}}));
        after2 = Some(newest(&answer, text));
    }
    // Links: two mind maps, and a mind map's decision to the flowchart.
    let place = harness_memory_journal::project::place(d, Path::new(&root), git_origin(&root).as_deref());
    let mut conn = harness_memory_journal::journal::open_at(&place.file, &place.key, false).unwrap().unwrap();
    let flow_nodes = harness_memory_journal::mindmap::load(&conn, flow_id as i64).unwrap().unwrap();
    harness_memory_journal::mindmap::add_cross_link(&mut conn, maps[0].0 as i64, maps[0].3 as i64, maps[1].0 as i64, maps[1].2 as i64, "depends on", 1).unwrap();
    harness_memory_journal::mindmap::add_cross_link(&mut conn, maps[0].0 as i64, maps[0].3 as i64, flow_id as i64, flow_nodes.nodes[1].id, "the flow", 1).unwrap();
    harness_memory_journal::mindmap::add_edge(&mut conn, maps[2].0 as i64, maps[2].2 as i64, maps[2].3 as i64, "leads to", &[ids[5] as i64], 1).unwrap();
    harness_memory_journal::mindmap::add_edge(&mut conn, flow_id as i64, poll as i64, flow_ids[1] as i64, "again", &[], 1).unwrap();
    // A git history of 14 commits over two weeks, each with an update entry that names it and
    // implements a todo of the journal (CON-209).
    let subjects = ["Initial commit", "The journal and its search", "Mind maps", "Flowcharts", "The daemon", "Telegram", "Voice notes", "Plan mode", "Orchestration", "Rooms", "Skills", "The dashboard", "The Updates graph", "A fix"];
    if real_git.is_some() {
        // One update per real commit, naming it, implementing one of the todos.
        let log = fixture_git(&["log", "--reverse", "--format=%h %s"], None);
        for (i, line) in log.lines().enumerate() {
            let (hash, subject) = line.split_once(' ').unwrap_or((line, ""));
            let todo = ids[(i * 2) % ids.len()];
            memory(d, &root, json!({"op": "journal_add", "entry": {"body": format!("Implements journal#{todo}: {subject}, commit {hash}."), "category": "update", "tags": ["demo"], "flags": [], "salience": null, "feature": null}}));
        }
    }
    for (i, subject) in subjects.iter().enumerate().filter(|_| real_git.is_none()) {
        let file = format!("src/part{i}.rs");
        std::fs::create_dir_all(folder.path().join("src")).unwrap();
        std::fs::write(folder.path().join(&file), "fn x() {}\n".repeat(i + 1)).unwrap();
        fixture_git(&["add", &file], None);
        let date = format!("2026-11-{:02}T{:02}:00:00", 1 + i, 9 + i % 8);
        fixture_git(&["commit", "-q", "-m", subject], Some(&date));
        let hash = fixture_git(&["rev-parse", "HEAD"], None);
        let todo = ids[(i * 2) % ids.len()];
        memory(d, &root, json!({"op": "journal_add", "entry": {"body": format!("Implements journal#{todo}: {subject}, commit {}.", &hash[..7]), "category": "update", "tags": ["demo"], "flags": [], "salience": null, "feature": null}}));
    }
    // MT_PROJECT_DASH_SCALE=<n>: n times as much again, written straight to the journal, to see the
    // page at a real project's size.
    let scale: usize = std::env::var("MT_PROJECT_DASH_SCALE").ok().and_then(|s| s.parse().ok()).unwrap_or(0);
    let owner = harness_memory_journal::mindmap::Owner { nick: "demo".into(), host: None };
    for i in 0..scale * 60 {
        let body = format!("Bulk entry {i}: a decision about part {} with a body long enough to look like a real one. It weighs options, names files such as crates/daemon/src/lib.rs:{i}, and cites journal#{}.", i % 7, 1 + i % 30);
        harness_memory_journal::journal::add(&mut conn, &harness_memory_journal::journal::NewEntry { body, category: categories[i % 6].into(), tags: vec![format!("bulk{}", i % 9)], salience: "medium".into(), ..Default::default() }, 100 + i as i64).unwrap();
    }
    for m in 0..scale * 4 {
        let (id, root_node) = harness_memory_journal::mindmap::create(&mut conn, &format!("Bulk plan {m}"), &owner, 200).unwrap();
        let mut parent = root_node;
        for k in 0..8 {
            let n = harness_memory_journal::mindmap::add_node(&mut conn, id, Some(if k % 3 == 0 { root_node } else { parent }), ["task", "decision", "fact", "goal"][k % 4], &format!("Node {k} of plan {m}"), &[1 + (k as i64 % 30)], 200).unwrap();
            parent = n;
        }
        if m > 0 && m % 3 == 0 {
            let _ = harness_memory_journal::mindmap::add_cross_link(&mut conn, id, root_node, maps[m % maps.len()].0 as i64, maps[m % maps.len()].1 as i64, "relates", 200);
        }
    }
    let sessions = project_dash::sessions_dir(d, &root);
    std::fs::create_dir_all(&sessions).unwrap();
    let mut seq = 0;
    let mut lines = String::new();
    for event in [
        json!({"event": "user_message", "text": "Build the project dashboard, please."}),
        json!({"event": "turn_started", "turn": 1, "provider": "anthropic", "model": "claude-opus-5-5"}),
        json!({"event": "thinking_delta", "text": "The daemon already serves a page; "}),
        json!({"event": "thinking_delta", "text": "I will build on it."}),
        json!({"event": "text_delta", "text": "I will read the daemon first. "}),
        json!({"event": "model_tool_call", "call": {"id": "c1", "name": "read", "input": {"path": "crates/daemon/src/lib.rs"}}}),
        json!({"event": "tool_result", "id": "c1", "output": "pub struct Daemon { … }", "is_error": false}),
        json!({"event": "text_delta", "text": "It has a WebSocket already."}),
    ] {
        lines.push_str(&log_line(seq, event));
        seq += 1;
    }
    std::fs::write(sessions.join("s-builder.jsonl"), &lines).unwrap();
    std::fs::write(sessions.join("s-reviewer.jsonl"), log_line(0, json!({"event": "user_message", "text": "Review the dashboard's feed."}))).unwrap();
    // Games on, and a table of three that the end of the demo plays (CON-213).
    harness_daemon::games::write_settings(d, &harness_daemon::games::GameSettings { enabled: true, ..Default::default() }).unwrap();
    let players: Vec<harness_daemon::games::Player> = ["north", "east", "south"].iter().map(|n| harness_daemon::games::Player { session: format!("s-{n}"), nick: n.to_string() }).collect();
    let table = daemon.games().create("texas_holdem", players.clone(), &|_: &str, _: &str| true).unwrap();
    for p in &players {
        daemon.games().op(&p.session, "game_join", &json!({"table": table}), &|_: &str, _: &str| true).unwrap();
    }
    std::fs::write(&out, format!("http://127.0.0.1:{}{}?token={}", daemon.port(), project_path(d, &root), daemon.admin_token())).unwrap();
    let changes = Path::new(&out).with_extension("changes");
    let say = |what: &str| {
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&changes).unwrap();
        let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis();
        writeln!(f, "{what} at {ms}").unwrap();
    };
    std::thread::sleep(Duration::from_secs(25));
    let added = add_entry(d, &root, "A new entry, pushed live.");
    say(&format!("entry {added}"));
    std::thread::sleep(Duration::from_secs(3));
    let n = node(maps[3].0, "A node added live", "idea", Some(maps[3].2), vec![added]);
    say(&format!("node {} {n}", maps[3].0));
    std::thread::sleep(Duration::from_secs(3));
    memory(d, &root, json!({"op": "map_add", "map": flow2_id, "node": {"text": "Added live", "kind": "process", "parent": null, "after": after2, "label": "", "refs": []}}));
    say(&format!("flowchart {flow2_id}"));
    std::thread::sleep(Duration::from_secs(3));
    let mut log = std::fs::OpenOptions::new().append(true).open(sessions.join("s-builder.jsonl")).unwrap();
    log.write_all(log_line(seq, json!({"event": "text_delta", "text": " And now a line came live."})).as_bytes()).unwrap();
    say("log s-builder");
    std::thread::sleep(Duration::from_secs(3));
    std::fs::write(folder.path().join("live.rs"), "fn live() {}\n").unwrap();
    fixture_git(&["add", "live.rs"], None);
    fixture_git(&["commit", "-q", "-m", "A commit made live"], None);
    say("commit live");
    // A poker table between three agents, playing on through the rest of the demo (CON-213).
    let deliver = |_: &str, _: &str| true;
    let end = Instant::now() + Duration::from_secs(secs);
    let mut n = 0u64;
    while Instant::now() < end {
        std::thread::sleep(Duration::from_millis(1500));
        let t = daemon.games().table(&table).unwrap();
        let Some(to) = t["view"]["to_act"].as_str() else { continue };
        n += 1;
        let state = daemon.games().op(&format!("s-{to}"), "game_state", &json!({"table": table}), &deliver).unwrap();
        let legal: Vec<&str> = state["you"]["legal"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
        let min = state["you"]["min_raise_to"].as_u64().unwrap_or(40);
        let mut what = if n % 7 == 3 && legal.contains(&"raise") { json!({"do": "raise", "amount": min}) }
            else if n % 11 == 7 { json!({"do": "fold"}) }
            else if legal.contains(&"check") { json!({"do": "check"}) } else { json!({"do": "call"}) };
        what["table"] = json!(table);
        let _ = daemon.games().op(&format!("s-{to}"), "game_act", &what, &deliver);
    }
}

fn git(dir: &Path, args: &[&str]) {
    let out = std::process::Command::new("git").arg("-C").arg(dir).args(args).env("GIT_AUTHOR_NAME", "Ann").env("GIT_AUTHOR_EMAIL", "a@x").env("GIT_COMMITTER_NAME", "Ann").env("GIT_COMMITTER_EMAIL", "a@x").output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

/// CON-209: the project's commits are in the first state, an entry names the commit it cites, and a
/// commit made while the page is open arrives by itself.
#[test]
fn commits_come_with_the_project_and_as_they_are_made() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().to_string_lossy().into_owned();
    git(folder.path(), &["init", "-q", "-b", "main"]);
    std::fs::write(folder.path().join("a.txt"), "a").unwrap();
    git(folder.path(), &["add", "a.txt"]);
    git(folder.path(), &["commit", "-q", "-m", "first"]);
    let first = String::from_utf8(std::process::Command::new("git").arg("-C").arg(folder.path()).args(["rev-parse", "HEAD"]).output().unwrap().stdout).unwrap().trim().to_string();
    let daemon = Daemon::start(data.path(), 0).unwrap();
    add_entry(data.path(), &root, &format!("Implements it, commit {}.", &first[..7]));
    let path = project_path(data.path(), &root);
    let (mut s, _) = handshake(daemon.port(), &format!("{path}/ws?token={}", daemon.admin_token()));
    assert_eq!(next_text(&mut s)["t"], "hello");
    let state = next_text(&mut s);
    let items = state["items"].as_array().unwrap();
    let commits: Vec<&Value> = items.iter().filter(|i| i["t"] == "commit").collect();
    assert_eq!(commits.len(), 1);
    assert_eq!(commits[0]["commit"]["subject"], "first");
    let entry = items.iter().find(|i| i["t"] == "entry").unwrap();
    assert_eq!(entry["entry"]["commits"], json!([first]), "the entry names its commit");
    std::fs::write(folder.path().join("b.txt"), "b").unwrap();
    git(folder.path(), &["add", "b.txt"]);
    let made = Instant::now();
    git(folder.path(), &["commit", "-q", "-m", "second"]);
    let delta = next_text(&mut s);
    assert!(made.elapsed() < Duration::from_secs(3), "pushed in {:?}", made.elapsed());
    let items = delta["items"].as_array().unwrap();
    assert_eq!(items.len(), 1, "{delta}");
    assert_eq!((items[0]["t"].as_str(), items[0]["commit"]["subject"].as_str()), (Some("commit"), Some("second")));
}

/// CON-215 (journal#1866): hostile data everywhere the page shows data, for tools/dash_xss.mjs:
/// `MT_PROJECT_DASH_HOSTILE=<seconds> MT_PROJECT_DASH_URL=<file>`. Every payload, if it ever ran,
/// would set window.__pwned. Skipped otherwise.
#[test]
fn project_dashboard_hostile_demo() {
    let (Some(secs), Some(out)) = (std::env::var("MT_PROJECT_DASH_HOSTILE").ok().and_then(|s| s.parse::<u64>().ok()), std::env::var_os("MT_PROJECT_DASH_URL")) else { return };
    const P: [&str; 5] = [
        "<img src=x onerror=\"window.__pwned='img'\">",
        "<script>window.__pwned='script'</script>",
        "\"><svg onload=\"window.__pwned='svg'\">",
        "javascript:window.__pwned='href'",
        "'};window.__pwned='js';//</b><iframe srcdoc=\"<script>parent.__pwned='iframe'</script>\">",
    ];
    let all = P.join(" ");
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::Builder::new().prefix("hostile").tempdir().unwrap();
    let root = folder.path().to_string_lossy().into_owned();
    let d = data.path();
    let daemon = Daemon::start(d, 0).unwrap();
    git(folder.path(), &["init", "-q", "-b", "main"]);
    git(folder.path(), &["remote", "add", "origin", "https://github.com/demo-owner/hostile.git"]);
    let mut ids = Vec::new();
    for (i, p) in P.iter().enumerate() {
        let category = ["decision", "finding", "todo", "bug", "update"][i];
        let flags: Vec<&str> = if i == 2 { vec!["todo"] } else { vec![] };
        let answer = memory(d, &root, json!({"op": "journal_add", "entry": {"body": format!("Entry {i} {p}\nsecond line {all}"), "category": category, "tags": [format!("t{i}<b>x</b>"), p.to_string()], "flags": flags, "salience": null, "feature": p.to_string()}}));
        ids.push(answer["id"].as_u64().unwrap());
    }
    let made = memory(d, &root, json!({"op": "map_new", "kind": "mindmap", "title": format!("Map {}", P[0]), "direction": null}));
    let map = made["id"].as_u64().unwrap();
    let mut parent: Option<u64> = None;
    for p in P {
        let answer = memory(d, &root, json!({"op": "map_add", "map": map, "node": {"text": format!("node {p}"), "kind": "decision", "parent": parent, "after": null, "label": "", "refs": [ids[0]]}}));
        parent = Some(newest(&answer, &format!("node {p}")));
    }
    let flow = memory(d, &root, json!({"op": "map_new", "kind": "flowchart", "title": format!("Flow {}", P[1]), "direction": "down"}));
    let flow_id = flow["id"].as_u64().unwrap();
    let mut after: Option<u64> = None;
    for (k, p) in P.iter().enumerate() {
        let text = format!("step {p}");
        let kind = if k == 0 { "start" } else if k == 1 { "decision" } else { "process" };
        let label = P[(k + 2) % 5];
        let answer = memory(d, &root, json!({"op": "map_add", "map": flow_id, "node": {"text": text, "kind": kind, "parent": null, "after": after, "label": label, "refs": [ids[1]]}}));
        after = Some(newest(&answer, &text));
    }
    for (i, p) in P.iter().enumerate() {
        std::fs::write(folder.path().join(format!("f{i}.txt")), "x").unwrap();
        git(folder.path(), &["add", &format!("f{i}.txt")]);
        git(folder.path(), &["commit", "-q", "-m", &format!("commit {p}")]);
        let hash = String::from_utf8(std::process::Command::new("git").arg("-C").arg(folder.path()).args(["rev-parse", "--short", "HEAD"]).output().unwrap().stdout).unwrap();
        memory(d, &root, json!({"op": "journal_add", "entry": {"body": format!("Implements journal#{}: {p}, commit {}.", ids[2], hash.trim()), "category": "update", "tags": ["x"], "flags": [], "salience": null, "feature": null}}));
    }
    let sessions = project_dash::sessions_dir(d, &root);
    std::fs::create_dir_all(&sessions).unwrap();
    let mut lines = String::new();
    for (seq, event) in [
        json!({"event": "user_message", "text": format!("user says {all}")}),
        json!({"event": "turn_started", "turn": 1, "provider": P[0], "model": P[1]}),
        json!({"event": "thinking_delta", "text": format!("thinks {}", P[2])}),
        json!({"event": "text_delta", "text": format!("answers {all}")}),
        json!({"event": "model_tool_call", "call": {"id": "c1", "name": P[3], "input": {"path": P[4]}}}),
        json!({"event": "tool_result", "id": "c1", "output": all, "is_error": false}),
    ]
    .into_iter()
    .enumerate()
    {
        lines.push_str(&log_line(seq as u64, event));
    }
    std::fs::write(sessions.join(format!("s-{}.jsonl", "evil")), &lines).unwrap();
    harness_daemon::games::write_settings(d, &harness_daemon::games::GameSettings { enabled: true, ..Default::default() }).unwrap();
    let players: Vec<harness_daemon::games::Player> = P.iter().take(3).enumerate().map(|(i, p)| harness_daemon::games::Player { session: format!("s-{i}"), nick: p.to_string() }).collect();
    let table = daemon.games().create("texas_holdem", players.clone(), &|_: &str, _: &str| true).unwrap();
    for p in &players {
        daemon.games().op(&p.session, "game_join", &json!({"table": table}), &|_: &str, _: &str| true).unwrap();
    }
    std::fs::write(&out, format!("http://127.0.0.1:{}{}?token={}", daemon.port(), project_path(d, &root), daemon.admin_token())).unwrap();
    std::thread::sleep(Duration::from_secs(secs));
}

/// CON-217: a public snapshot holds the journal's entries and maps with every private string
/// marked, and none of the conversations.
#[test]
fn a_public_snapshot_marks_what_is_private() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().to_string_lossy().into_owned();
    let place = harness_memory_journal::project::place(data.path(), std::path::Path::new(&root), None);
    let mut conn = harness_memory_journal::journal::open_at(&place.file, &place.key, true).unwrap().unwrap();
    let body = "Deployed to root@95.179.242.74 by vlad@example.com from /home/vlad/site, bot 1234567890:AAH-abcdefghijklmnopqrstuvwxyz0123456, key 0123456789abcdef0123456789abcdef; local 127.0.0.1 stays.";
    harness_memory_journal::journal::add(&mut conn, &harness_memory_journal::journal::NewEntry { body: body.into(), category: "update".into(), tags: vec!["t".into()], salience: "medium".into(), ..Default::default() }, 1).unwrap();
    let sessions = project_dash::sessions_dir(data.path(), &root);
    std::fs::create_dir_all(&sessions).unwrap();
    std::fs::write(sessions.join("s-1.jsonl"), "{\"seq\":0,\"at_ms\":1,\"event\":\"user_message\",\"text\":\"a private chat\"}\n").unwrap();
    let snap = project_dash::snapshot(data.path(), &root, Some(&project_dash::Private::default()));
    let text = snap.to_string();
    for private in ["95.179.242.74", "vlad@example.com", "/home/vlad", "1234567890:AAH", "0123456789abcdef0123456789abcdef", &root, "a private chat"] {
        assert!(!text.contains(private), "{private} left in: {text}");
    }
    assert!(text.contains("127.0.0.1") && text.contains("‹ip›") && text.contains("‹email›") && text.contains("from ~/site") && text.contains("‹secret›"), "{text}");
    assert_eq!(snap["t"], "snapshot");
    assert!(snap["items"].as_array().unwrap().iter().any(|i| i["t"] == "entry"), "the entry is there");
    assert!(!snap["items"].as_array().unwrap().iter().any(|i| i["t"] == "session"), "no conversations");
    // Not public: the folder is named, and nothing is marked.
    let own = project_dash::snapshot(data.path(), &root, None);
    assert_eq!(own["project"]["root"], root.as_str());
    assert!(own.to_string().contains("95.179.242.74"));
}

/// CON-218: the dashboard's search answers what an agent's journal_search answers, from the same
/// function, with its depth, and only to the dashboard's token.
#[test]
fn the_dashboard_search_is_the_agents_search() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().to_string_lossy().into_owned();
    let daemon = Daemon::start(data.path(), 0).unwrap();
    let a = add_entry(data.path(), &root, "The zebra apparatus is chosen for the dashboard.");
    let b = add_entry(data.path(), &root, &format!("Builds on journal#{a}: the apparatus runs."));
    let c = add_entry(data.path(), &root, &format!("Follows journal#{b}, two hops away."));
    let token = dashboard_token(data.path()).unwrap();
    let path = project_path(data.path(), &root);
    let get = |query: &str| -> (u16, Value) {
        let text = http(daemon.port(), &format!("{path}/search?{query}&token={token}"));
        let status: u16 = text.split_whitespace().nth(1).unwrap().parse().unwrap();
        let body = text.split("\r\n\r\n").nth(1).unwrap_or("");
        // A chunked body: its JSON is between the first chunk's size line and the end.
        let json = body.find('{').map(|i| &body[i..body.rfind('}').unwrap() + 1]).unwrap_or("null");
        (status, serde_json::from_str(json).unwrap_or(Value::Null))
    };
    let ids = |v: &Value, key: &str| -> Vec<u64> { v[key].as_array().map_or(Vec::new(), |l| l.iter().filter_map(|e| e["id"].as_u64()).collect()) };
    let (status, two) = get("q=zebra");
    assert_eq!(status, 200, "{two}");
    assert_eq!(ids(&two, "entries"), vec![a], "{two}");
    assert_eq!(ids(&two, "linked"), vec![b, c], "depth 2 by default, nearest first: {two}");
    let (_, one) = get("q=zebra&depth=1");
    assert_eq!(ids(&one, "linked"), vec![b], "{one}");
    // The same answer as the tool's function, on the same store.
    let place = harness_memory_journal::project::place(data.path(), Path::new(&root), git_origin(&root).as_deref());
    let store = harness_memory_journal::plugin::JournalMemory::open_at(&place.file, &place.key, "test").unwrap();
    let direct = futures_lite_ready(harness_tools_memory::search_answer(&store, &json!({"query": "zebra"}), 100));
    assert_eq!(two, direct);
    // Words of SQL or FTS syntax are words; nothing at all is nothing.
    for hostile in ["q=%22%20OR%201%3D1%20--", "q=NEAR(", "q=*", "q=%E2%80%B9project%E2%80%BA"] {
        let (status, answer) = get(hostile);
        assert_eq!(status, 200, "{hostile}: {answer}");
        assert!(answer["entries"].is_array(), "{hostile}: {answer}");
    }
    assert_eq!(get("q=").1, json!({"entries": []}));
    // Only to the dashboard's token, and only for a project the daemon knows.
    let wrong = http(daemon.port(), &format!("{path}/search?q=zebra&token=not-it"));
    assert!(wrong.starts_with("HTTP/1.1 401"), "{wrong}");
    let none = http(daemon.port(), &format!("/dashboard/project/0000000000000000/search?q=zebra&token={token}"));
    assert!(none.starts_with("HTTP/1.1 404"), "{none}");
}

/// The journal store answers at once: no executor is needed to read its future.
fn futures_lite_ready<T>(future: impl std::future::Future<Output = harness_api::PluginResult<T>>) -> T {
    let mut future = std::pin::pin!(future);
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    match future.as_mut().poll(&mut cx) {
        std::task::Poll::Ready(value) => value.unwrap_or_else(|e| panic!("{e}")),
        std::task::Poll::Pending => panic!("the journal store answers at once"),
    }
}
