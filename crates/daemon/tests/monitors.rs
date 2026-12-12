//! CON-235 / IF-30 (journal#2594, todo M1 journal#2595): daemon-hosted monitor tests.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use harness_daemon::monitors::{EventSink, MAX_MONITORS_PER_SESSION, Monitors, StartRequest};
use harness_daemon::{ConversationHost, Daemon};
use serde_json::json;

#[derive(Default)]
struct RecordingHost {
    events: Mutex<Vec<(String, String, String)>>,
}

impl ConversationHost for RecordingHost {
    fn op(&self, _: &str, _: &serde_json::Value) -> Result<serde_json::Value, String> {
        Ok(json!({}))
    }
    fn events(&self, _: &str, _: u64, _: Duration) -> Vec<serde_json::Value> {
        Vec::new()
    }
    fn stats(&self) -> serde_json::Value {
        json!({})
    }
    fn close(&self, _: bool) -> bool {
        true
    }
    fn deliver_to(&self, session: &str, label: &str, text: &str) -> bool {
        self.events.lock().unwrap().push((session.to_string(), label.to_string(), text.to_string()));
        true
    }
}

fn wait_until(secs: u64, mut cond: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + Duration::from_secs(secs);
    while !cond() {
        if Instant::now() >= end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    true
}

type EventLog = Arc<Mutex<Vec<(String, String, String)>>>;

fn sink_and_log() -> (EventSink, EventLog) {
    let log = Arc::new(Mutex::new(Vec::new()));
    let c = log.clone();
    let sink: EventSink = Arc::new(move |session, _root, label, text| {
        c.lock().unwrap().push((session.to_string(), label.to_string(), text.to_string()));
    });
    (sink, log)
}

#[test]
fn monitor_streams_stdout_and_reports_exit_and_stderr() {
    let dir = tempfile::tempdir().unwrap();
    let mgr = Monitors::with_timings(dir.path().to_path_buf(), Duration::from_millis(50), Duration::from_millis(50));
    let (sink, log) = sink_and_log();

    let cmd = if cfg!(windows) { "echo alpha & echo beta" } else { "echo alpha; echo beta" };
    let info = mgr
        .start(
            StartRequest {
                session: "s1".into(),
                root: dir.path().to_string_lossy().into_owned(),
                command: cmd.into(),
                description: "two lines".into(),
                name: Some("ci-watch".into()),
                timeout_secs: Some(15),
                persistent: false,
            },
            sink.clone(),
        )
        .unwrap();
    assert_eq!(info.name, "ci-watch");
    assert_eq!(info.status, "running");

    assert!(wait_until(10, || {
        let g = log.lock().unwrap();
        g.iter().any(|(_, l, t)| l == "monitor:ci-watch" && t.contains("alpha") && t.contains("beta"))
            && g.iter().any(|(_, l, t)| l == "monitor:ci-watch" && t.contains("exited (code 0)"))
    }), "events: {:?}", log.lock().unwrap());

    // Non-zero exit includes stderr tail.
    let fail_cmd = if cfg!(windows) { "echo boom 1>&2 & exit /b 3" } else { "echo boom >&2; exit 3" };
    mgr.start(
        StartRequest {
            session: "s1".into(),
            root: dir.path().to_string_lossy().into_owned(),
            command: fail_cmd.into(),
            description: "failing".into(),
            name: Some("fail-watch".into()),
            timeout_secs: Some(15),
            persistent: false,
        },
        sink,
    )
    .unwrap();

    assert!(wait_until(10, || {
        log.lock().unwrap().iter().any(|(_, l, t)| l == "monitor:fail-watch" && t.contains("exited (code 3)") && t.contains("boom"))
    }), "events: {:?}", log.lock().unwrap());
}

#[test]
fn monitor_coalesces_burst_output_with_omitted_summary() {
    let dir = tempfile::tempdir().unwrap();
    let mgr = Monitors::with_timings(dir.path().to_path_buf(), Duration::from_millis(120), Duration::from_millis(50));
    let (sink, log) = sink_and_log();

    let burst = if cfg!(windows) {
        "for /L %i in (1,1,80) do @echo line-%i"
    } else {
        "i=1; while [ $i -le 80 ]; do echo line-$i; i=$((i+1)); done"
    };
    mgr.start(
        StartRequest {
            session: "s-burst".into(),
            root: dir.path().to_string_lossy().into_owned(),
            command: burst.into(),
            description: "burst".into(),
            name: Some("burst".into()),
            timeout_secs: Some(15),
            persistent: false,
        },
        sink,
    )
    .unwrap();

    assert!(wait_until(10, || log.lock().unwrap().iter().any(|(_, _, t)| t.contains("exited (code 0)"))), "events: {:?}", log.lock().unwrap());
    let g = log.lock().unwrap();
    let stdout_events: Vec<&String> = g.iter().filter(|(_, _, t)| !t.starts_with("exited")).map(|(_, _, t)| t).collect();
    assert!(!stdout_events.is_empty(), "at least one stdout batch");
    assert!(stdout_events.len() <= 5, "burst coalesced into a few notifications, got {}: {stdout_events:?}", stdout_events.len());
    assert!(stdout_events.iter().any(|t| t.contains("lines omitted") || t.contains("line-80")), "coalesced summary or full lines: {stdout_events:?}");
}

#[test]
fn monitor_stop_enforces_ownership_and_timeout_kills_child() {
    let dir = tempfile::tempdir().unwrap();
    let mgr = Monitors::with_timings(dir.path().to_path_buf(), Duration::from_millis(50), Duration::from_millis(50));
    let (sink, log) = sink_and_log();

    let sleep_cmd = if cfg!(windows) { "ping -n 30 127.0.0.1 >nul" } else { "sleep 30" };
    let info = mgr
        .start(
            StartRequest {
                session: "owner-a".into(),
                root: dir.path().to_string_lossy().into_owned(),
                command: sleep_cmd.into(),
                description: "long sleep".into(),
                name: Some("sleeper".into()),
                timeout_secs: None,
                persistent: true,
            },
            sink.clone(),
        )
        .unwrap();

    // Another session cannot stop owner-a's monitor.
    let denied = mgr.stop(&info.id, Some("owner-b")).unwrap_err();
    assert!(denied.contains("another session"), "{denied}");

    // Owner stops it cleanly.
    let stopped = mgr.stop(&info.id, Some("owner-a")).unwrap();
    assert_eq!(stopped.status, "stopped");
    let listed = mgr.list(Some("owner-a"));
    assert_eq!(listed["active"].as_array().unwrap().len(), 0);
    assert_eq!(listed["recent"].as_array().unwrap().len(), 1);

    // Timeout kills bounded monitor and notifies.
    mgr.start(
        StartRequest {
            session: "owner-a".into(),
            root: dir.path().to_string_lossy().into_owned(),
            command: sleep_cmd.into(),
            description: "short timeout".into(),
            name: Some("to-watch".into()),
            timeout_secs: Some(1),
            persistent: false,
        },
        sink,
    )
    .unwrap();

    assert!(wait_until(10, || {
        log.lock().unwrap().iter().any(|(_, l, t)| l == "monitor:to-watch" && t.contains("timed out after 1s"))
    }), "events: {:?}", log.lock().unwrap());
}

#[test]
fn daemon_routes_limit_and_restart_interruption_notification() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_string_lossy().into_owned();
    let daemon = Daemon::start(dir.path(), 0).unwrap();
    let host = Arc::new(RecordingHost::default());
    daemon.host_conversations(host.clone());
    let client = harness_daemon::client::Client::find(dir.path()).unwrap();
    assert!(wait_until(5, || client.current()));

    let sleep_cmd = if cfg!(windows) { "ping -n 30 127.0.0.1 >nul" } else { "sleep 30" };
    // Start up to MAX_MONITORS_PER_SESSION; the 9th must be refused.
    for i in 0..MAX_MONITORS_PER_SESSION {
        let res = client
            .monitor_start(&json!({
                "session": "sess-1",
                "root": root,
                "command": sleep_cmd,
                "description": format!("watch {i}"),
                "name": format!("w{i}"),
                "persistent": true,
            }))
            .unwrap();
        assert_eq!(res["status"], "running");
    }
    let ninth = client
        .monitor_start(&json!({
            "session": "sess-1",
            "root": root,
            "command": sleep_cmd,
            "description": "overflow",
            "persistent": true,
        }))
        .unwrap_err();
    assert!(ninth.contains("at most 8"), "{ninth}");

    // Stop 7 of them, leaving 1 active across daemon shutdown.
    let listed = client.monitor_list(Some("sess-1")).unwrap();
    let active = listed["active"].as_array().unwrap();
    assert_eq!(active.len(), MAX_MONITORS_PER_SESSION);
    for item in active.iter().skip(1) {
        client.monitor_stop(item["id"].as_str().unwrap(), Some("sess-1")).unwrap();
    }

    // Shut down daemon with 1 monitor still running -> monitors.json preserves it for restart notice.
    daemon.shut_down();
    drop(daemon);

    // Start a fresh daemon on the same data_dir: interrupted monitor must notify `stopped (daemon restart)`.
    let daemon2 = Daemon::start(dir.path(), 0).unwrap();
    // Before a host attaches, the restart notification is queued in session_callbacks.json.
    let cb_store = harness_daemon::session_callbacks::Store::load(&dir.path().join("daemon"));
    let queued = cb_store.entries.get("sess-1").map(|e| e.queue.clone()).unwrap_or_default();
    assert!(
        queued.iter().any(|q| q.label.starts_with("monitor:") && q.text.contains("stopped (daemon restart)")),
        "expected restart notification in queue: {queued:?}"
    );
    daemon2.shut_down();
}
