//! ADR 0028, CON-139 to CON-143: journal todos go to the project's tracker through the daemon,
//! against a fake gh (GitHub) and local tiny_http mocks (ClickUp, Asana, Jira).

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use harness_api::*;
use harness_daemon::client::Client;
use harness_daemon::memory::DaemonMemory;
use harness_daemon::trackers::{self, Settings};
use harness_daemon::*;
use serde_json::{Value, json};

fn now<T>(mut future: BoxFuture<'_, T>) -> T {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    match future.as_mut().poll(&mut cx) {
        std::task::Poll::Ready(value) => value,
        std::task::Poll::Pending => panic!("a memory call should be ready"),
    }
}

fn entry(body: &str, flags: &[&str]) -> JournalEntry {
    JournalEntry {
        blocked_by: None,
        proofs: Vec::new(),
        body: body.into(),
        category: "todo".into(),
        tags: vec!["t".into()],
        flags: flags.iter().map(|f| f.to_string()).collect(),
        salience: None,
        feature: None,
    }
}

#[derive(Debug, Clone)]
struct RecordedRequest {
    method: String,
    url: String,
    auth: Option<String>,
    body: Value,
}

fn start_mock_server(handler: impl Fn(&str, &str, &Value) -> Value + Send + Sync + 'static) -> (String, Arc<Mutex<Vec<RecordedRequest>>>) {
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let addr = server.server_addr().to_ip().unwrap();
    let base_url = format!("http://{addr}");
    let log: Arc<Mutex<Vec<RecordedRequest>>> = Arc::new(Mutex::new(Vec::new()));
    let log_bg = Arc::clone(&log);
    std::thread::spawn(move || {
        for mut req in server.incoming_requests() {
            let method = req.method().as_str().to_string();
            let url = req.url().to_string();
            let auth = req
                .headers()
                .iter()
                .find(|h| h.field.as_str().as_str().eq_ignore_ascii_case("authorization"))
                .map(|h| h.value.as_str().to_string());
            let mut body_text = String::new();
            let _ = req.as_reader().read_to_string(&mut body_text);
            let body: Value = if body_text.trim().is_empty() {
                Value::Null
            } else {
                serde_json::from_str(&body_text).unwrap_or(Value::String(body_text))
            };
            log_bg.lock().unwrap().push(RecordedRequest {
                method: method.clone(),
                url: url.clone(),
                auth,
                body: body.clone(),
            });
            let reply = handler(&method, &url, &body);
            let header = tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..]).unwrap();
            let _ = req.respond(tiny_http::Response::from_string(reply.to_string()).with_header(header));
        }
    });
    (base_url, log)
}

fn wait_for(log: &Arc<Mutex<Vec<RecordedRequest>>>, what: &str, check: impl Fn(&[RecordedRequest]) -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while Instant::now() < end {
        let snap = log.lock().unwrap().clone();
        if check(&snap) {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let snap = log.lock().unwrap().clone();
    panic!("{what}:\n{snap:#?}");
}

#[cfg(unix)]
#[test]
fn a_todo_opens_an_issue_its_branch_comments_and_its_close_closes() {
    use std::os::unix::fs::PermissionsExt;
    let (data, root, bin) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let root_path = root.path().to_string_lossy().into_owned();
    let git = |args: &[&str]| assert!(std::process::Command::new("git").args(["-C", &root_path]).args(args).output().unwrap().status.success());
    git(&["init", "-q"]);
    git(&["remote", "add", "origin", "git@github.com:acme/widgets.git"]);
    let log = bin.path().join("gh.log");
    let fake = bin.path().join("gh");
    std::fs::write(&fake, format!(r#"#!/bin/sh
input=""
case "$*" in *--body-file*) input=$(cat);; esac
printf '%s|%s|%s\n' "$GH_CONFIG_DIR" "$*" "$input" | tr '\n' ' ' >> {log}
echo >> {log}
case "$1 $2" in
  "api user") echo tester;;
  "repo view") echo "PRIVATE WRITE";;
  "issue create") echo "https://github.com/acme/widgets/issues/7";;
esac
"#, log = log.display())).unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();

    let daemon = Daemon::start(data.path(), 0).unwrap();
    let folder = daemon.tracker_folder(&root_path);
    let gh_dir = bin.path().join("gh-config");
    trackers::write_settings(
        &folder,
        &Settings {
            enabled: true,
            tracker: None,
            gh_config_dir: Some(gh_dir.clone()),
            gh_binary: Some(fake.to_string_lossy().into_owned()),
            public_ok: false,
            ..Default::default()
        },
    )
    .unwrap();
    let client = Client::find(data.path()).unwrap();
    let memory = DaemonMemory::new(client, data.path().to_path_buf(), &root_path, "s");
    let calls = || std::fs::read_to_string(&log).unwrap_or_default();
    let until = |what: &str, check: &dyn Fn(&str) -> bool| {
        let end = Instant::now() + Duration::from_secs(20);
        while Instant::now() < end && !check(&calls()) {
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(check(&calls()), "{what}:\n{}", calls());
    };

    let todo = now(memory.journal_add(entry("Ship the widget\nmore words", &["todo"]))).unwrap();
    until("the todo opened an issue", &|c| c.contains("issue create --repo acme/widgets --title journal#1: Ship the widget"));
    // gh logs the call before it answers; the map is written after the answer: wait for it.
    let end = Instant::now() + Duration::from_secs(10);
    while Instant::now() < end && !trackers::issues(&folder).contains_key(&todo.id) {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(trackers::issues(&folder).get(&todo.id).map(String::as_str), Some("7"));
    let built = now(memory.journal_add(entry(&format!("Implements journal#{}: the widget is built", todo.id), &["unverified"]))).unwrap();
    until("the implementation commented on it", &|c| c.contains(&format!("issue comment 7 --repo acme/widgets --body-file -|**journal#{}**", built.id)));
    // The verification names the implementation only: its todo is found through its branch.
    let mut verifies = entry(&format!("Verifies journal#{}: ran the widget's test three times on this machine, all passed with the expected output", built.id), &["verified"]);
    verifies.proofs = vec!["cargo test widget: 3 passed".into()];
    let verified = now(memory.journal_add(verifies)).unwrap();
    until("the verification commented on it, through its branch", &|c| c.contains(&format!("issue comment 7 --repo acme/widgets --body-file -|**journal#{}**", verified.id)));
    now(memory.journal_close(todo.id, "verified: the widget ships")).unwrap();
    until("the close closed it", &|c| c.contains("issue close 7 --repo acme/widgets --reason completed --comment Closed in the journal: verified: the widget ships"));
    // Every call named its gh folder (CON-141).
    assert!(calls().lines().all(|l| l.starts_with(&gh_dir.to_string_lossy().into_owned())), "{}", calls());

    // Off: nothing is queued, nothing is sent.
    trackers::write_settings(&folder, &Settings { enabled: false, ..trackers::read_settings(&folder) }).unwrap();
    let before = calls().lines().count();
    now(memory.journal_add(entry("Another todo", &["todo"]))).unwrap();
    std::thread::sleep(trackers::TICK * 2);
    assert_eq!(calls().lines().count(), before, "off sends nothing: {}", calls());
    assert!(std::fs::read_to_string(folder.join("queue.jsonl")).unwrap_or_default().trim().is_empty(), "nothing queued");
}

#[test]
fn clickup_lifecycle_mirrors_open_in_progress_blocked_done_reopen_failed() {
    let (base, log) = start_mock_server(|method, url, _body| match (method, url) {
        ("GET", "/user") => json!({ "user": { "username": "vlad" } }),
        ("GET", "/list/9001") => json!({ "id": "9001", "name": "Sprint 1" }),
        ("POST", "/list/9001/task") => json!({ "id": "cu_task_1" }),
        ("POST", "/task/cu_task_1/comment") => json!({ "id": "c1" }),
        ("PUT", "/task/cu_task_1") => json!({ "id": "cu_task_1" }),
        _ => json!({}),
    });

    let (data, root) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let root_path = root.path().to_string_lossy().into_owned();
    let daemon = Daemon::start(data.path(), 0).unwrap();
    let folder = daemon.tracker_folder(&root_path);
    trackers::write_token(&folder, "pk_test_clickup_123").unwrap();
    trackers::write_settings(
        &folder,
        &Settings {
            enabled: true,
            tracker: Some("clickup".into()),
            place: Some("9001".into()),
            api_base: Some(base),
            ..Default::default()
        },
    )
    .unwrap();

    let client = Client::find(data.path()).unwrap();
    let memory = DaemonMemory::new(client, data.path().to_path_buf(), &root_path, "s");

    let todo = now(memory.journal_add(entry("Build ClickUp sync", &["todo"]))).unwrap();
    wait_for(&log, "ClickUp task created", |reqs| {
        reqs.iter().any(|r| r.method == "POST" && r.url == "/list/9001/task" && r.auth.as_deref() == Some("pk_test_clickup_123"))
    });
    let end = Instant::now() + Duration::from_secs(10);
    while Instant::now() < end && !trackers::issues(&folder).contains_key(&todo.id) {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(trackers::issues(&folder).get(&todo.id).map(String::as_str), Some("cu_task_1"));

    // Implements -> comment + in progress
    let built = now(memory.journal_add(entry(&format!("Implements journal#{}: core adapter", todo.id), &["unverified"]))).unwrap();
    wait_for(&log, "ClickUp in progress after Implements", |reqs| {
        reqs.iter().any(|r| r.method == "PUT" && r.url == "/task/cu_task_1" && r.body["status"] == "in progress")
            && reqs.iter().any(|r| r.method == "POST" && r.url == "/task/cu_task_1/comment" && r.body["comment_text"].as_str().unwrap_or("").contains(&format!("journal#{}", built.id)))
    });

    // Mark problem -> blocked
    now(memory.more(MemoryOp::JournalMark { id: todo.id, flags: vec!["problem".into()] })).unwrap();
    wait_for(&log, "ClickUp blocked after JournalMark problem", |reqs| {
        reqs.iter().any(|r| r.method == "PUT" && r.url == "/task/cu_task_1" && r.body["status"] == "blocked")
    });

    // Verify & close -> complete
    let mut verifies = entry(&format!("Verifies journal#{}: ran ClickUp mocked HTTP integration test and confirmed all lifecycle calls succeeded", built.id), &["verified"]);
    verifies.proofs = vec!["cargo test trackers: pass".into()];
    now(memory.journal_add(verifies)).unwrap();
    now(memory.journal_close(todo.id, "verified")).unwrap();
    wait_for(&log, "ClickUp complete after close", |reqs| {
        reqs.iter().any(|r| r.method == "PUT" && r.url == "/task/cu_task_1" && r.body["status"] == "complete")
    });

    // Reopen -> to do
    now(memory.more(MemoryOp::JournalReopen { id: todo.id, flags: vec![] })).unwrap();
    wait_for(&log, "ClickUp to do after reopen", |reqs| {
        reqs.iter().any(|r| r.method == "PUT" && r.url == "/task/cu_task_1" && r.body["status"] == "to do")
    });

    // Abandon -> cancelled
    now(memory.more(MemoryOp::JournalAbandon { id: todo.id, resolution: "superseded".into() })).unwrap();
    wait_for(&log, "ClickUp cancelled after abandon", |reqs| {
        reqs.iter().any(|r| r.method == "PUT" && r.url == "/task/cu_task_1" && r.body["status"] == "cancelled")
    });
}

#[test]
fn asana_lifecycle_mirrors_open_comment_close_and_reopen() {
    let (base, log) = start_mock_server(|method, url, _body| match (method, url) {
        ("GET", "/users/me") => json!({ "data": { "gid": "u1", "name": "Vlad" } }),
        ("GET", "/projects/120001") => json!({ "data": { "gid": "120001", "name": "Roadmap" } }),
        ("POST", "/tasks") => json!({ "data": { "gid": "as_task_99" } }),
        ("POST", "/tasks/as_task_99/stories") => json!({ "data": { "gid": "st1" } }),
        ("PUT", "/tasks/as_task_99") => json!({ "data": { "gid": "as_task_99" } }),
        _ => json!({}),
    });

    let (data, root) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let root_path = root.path().to_string_lossy().into_owned();
    let daemon = Daemon::start(data.path(), 0).unwrap();
    let folder = daemon.tracker_folder(&root_path);
    trackers::write_token(&folder, "asana_pat_secret").unwrap();
    trackers::write_settings(
        &folder,
        &Settings {
            enabled: true,
            tracker: Some("asana".into()),
            place: Some("120001".into()),
            api_base: Some(base),
            ..Default::default()
        },
    )
    .unwrap();

    let client = Client::find(data.path()).unwrap();
    let memory = DaemonMemory::new(client, data.path().to_path_buf(), &root_path, "s");

    let todo = now(memory.journal_add(entry("Ship Asana adapter", &["todo"]))).unwrap();
    wait_for(&log, "Asana task created", |reqs| {
        reqs.iter().any(|r| r.method == "POST" && r.url == "/tasks" && r.auth.as_deref() == Some("Bearer asana_pat_secret"))
    });
    let end = Instant::now() + Duration::from_secs(10);
    while Instant::now() < end && !trackers::issues(&folder).contains_key(&todo.id) {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(trackers::issues(&folder).get(&todo.id).map(String::as_str), Some("as_task_99"));

    let built = now(memory.journal_add(entry(&format!("Implements journal#{}: done", todo.id), &["unverified"]))).unwrap();
    wait_for(&log, "Asana story commented", |reqs| {
        reqs.iter().any(|r| r.method == "POST" && r.url == "/tasks/as_task_99/stories" && r.body["data"]["text"].as_str().unwrap_or("").contains(&format!("journal#{}", built.id)))
    });

    let mut verifies = entry(&format!("Verifies journal#{}: ran Asana mocked HTTP integration test and confirmed all lifecycle calls succeeded", built.id), &["verified"]);
    verifies.proofs = vec!["test passed".into()];
    now(memory.journal_add(verifies)).unwrap();
    now(memory.journal_close(todo.id, "done")).unwrap();
    wait_for(&log, "Asana task completed", |reqs| {
        reqs.iter().any(|r| r.method == "PUT" && r.url == "/tasks/as_task_99" && r.body["data"]["completed"] == true)
    });

    now(memory.more(MemoryOp::JournalReopen { id: todo.id, flags: vec![] })).unwrap();
    wait_for(&log, "Asana task reopened", |reqs| {
        reqs.iter().filter(|r| r.method == "PUT" && r.url == "/tasks/as_task_99" && r.body["data"]["completed"] == false).count() >= 2
    });
}

#[test]
fn jira_lifecycle_mirrors_adf_open_comment_and_transitions() {
    let (base, log) = start_mock_server(|method, url, _body| match (method, url) {
        ("GET", "/myself") => json!({ "displayName": "Vlad" }),
        ("GET", "/project/MT") => json!({ "key": "MT", "name": "Multitool" }),
        ("POST", "/issue") => json!({ "id": "10001", "key": "MT-42" }),
        ("POST", "/issue/MT-42/comment") => json!({ "id": "20001" }),
        ("GET", "/issue/MT-42/transitions") => json!({
            "transitions": [
                { "id": "11", "name": "To Do", "to": { "name": "To Do" } },
                { "id": "21", "name": "In Progress", "to": { "name": "In Progress" } },
                { "id": "31", "name": "Done", "to": { "name": "Done" } }
            ]
        }),
        ("POST", "/issue/MT-42/transitions") => json!({}),
        _ => json!({}),
    });

    let (data, root) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let root_path = root.path().to_string_lossy().into_owned();
    let daemon = Daemon::start(data.path(), 0).unwrap();
    let folder = daemon.tracker_folder(&root_path);
    trackers::write_token(&folder, "jira_api_token_xyz").unwrap();
    trackers::write_settings(
        &folder,
        &Settings {
            enabled: true,
            tracker: Some("jira".into()),
            place: Some("MT".into()),
            email: Some("vlad@example.com".into()),
            api_base: Some(base),
            ..Default::default()
        },
    )
    .unwrap();

    let client = Client::find(data.path()).unwrap();
    let memory = DaemonMemory::new(client, data.path().to_path_buf(), &root_path, "s");

    let todo = now(memory.journal_add(entry("Ship Jira Cloud adapter", &["todo"]))).unwrap();
    wait_for(&log, "Jira issue created with ADF", |reqs| {
        reqs.iter().any(|r| {
            r.method == "POST"
                && r.url == "/issue"
                && r.auth.as_deref().is_some_and(|a| a.starts_with("Basic "))
                && r.body["fields"]["project"]["key"] == "MT"
                && r.body["fields"]["description"]["type"] == "doc"
        })
    });
    let end = Instant::now() + Duration::from_secs(10);
    while Instant::now() < end && !trackers::issues(&folder).contains_key(&todo.id) {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(trackers::issues(&folder).get(&todo.id).map(String::as_str), Some("MT-42"));

    let built = now(memory.journal_add(entry(&format!("Implements journal#{}: jira client", todo.id), &["unverified"]))).unwrap();
    wait_for(&log, "Jira transitioned to In Progress (21)", |reqs| {
        reqs.iter().any(|r| r.method == "POST" && r.url == "/issue/MT-42/comment" && r.body["body"]["type"] == "doc")
            && reqs.iter().any(|r| r.method == "POST" && r.url == "/issue/MT-42/transitions" && r.body["transition"]["id"] == "21")
    });

    let mut verifies = entry(&format!("Verifies journal#{}: ran Jira Cloud mocked HTTP integration test and confirmed all transitions succeeded", built.id), &["verified"]);
    verifies.proofs = vec!["cargo test trackers: pass".into()];
    now(memory.journal_add(verifies)).unwrap();
    now(memory.journal_close(todo.id, "verified")).unwrap();
    wait_for(&log, "Jira transitioned to Done (31)", |reqs| {
        reqs.iter().any(|r| r.method == "POST" && r.url == "/issue/MT-42/transitions" && r.body["transition"]["id"] == "31")
    });

    now(memory.more(MemoryOp::JournalReopen { id: todo.id, flags: vec![] })).unwrap();
    wait_for(&log, "Jira transitioned back to To Do (11)", |reqs| {
        reqs.iter().any(|r| r.method == "POST" && r.url == "/issue/MT-42/transitions" && r.body["transition"]["id"] == "11")
    });
}

/// The trackers not built yet say so (CON-143).
#[test]
fn the_other_trackers_say_they_are_not_built_yet() {
    let folder = tempfile::tempdir().unwrap();
    let t = trackers::tracker(folder.path(), &Settings { tracker: Some("gitlab".into()), ..Default::default() });
    assert_eq!(t.name(), "gitlab");
    assert!(t.connected().unwrap_err().contains("not implemented yet"));
    assert!(t.open("x/y", "t", "b").is_err());
}
