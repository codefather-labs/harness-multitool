//! Native Chrome extension bridge in `multitool-daemon` (CON-233, IF-29).
//!
//! `multitool chrome native-host` (launched by Chrome via Native Messaging) registers here with
//! `POST /chrome/hello`, long-polls `POST /chrome/next` for commands queued by any agent's
//! `chrome_*` tool (`POST /chrome/call`), and posts results back to `POST /chrome/reply`.
//! Every route is local-admin-only so remote team members never reach another user's browser.

use std::collections::{HashMap, VecDeque};
use std::sync::mpsc::{self, Sender};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

/// A host that has not polled or replied within this window is treated as gone.
const HOST_TTL: Duration = Duration::from_secs(45);
/// Maximum long-poll wait per `POST /chrome/next` request.
const MAX_POLL_MS: u64 = 25_000;
/// Default timeout for a single `chrome_*` RPC call.
pub const DEFAULT_CALL_TIMEOUT_MS: u64 = 30_000;
/// Maximum timeout for a single `chrome_*` RPC call.
const MAX_CALL_TIMEOUT_MS: u64 = 120_000;

struct ChromeRequest {
    id: String,
    op: String,
    params: Value,
}

#[derive(Default)]
struct BridgeState {
    host_id: Option<String>,
    extension_version: Option<String>,
    browser: Option<String>,
    tabs_count: Option<u64>,
    last_seen: Option<Instant>,
    next_id: u64,
    queue: VecDeque<ChromeRequest>,
    pending: HashMap<String, Sender<Result<Value, String>>>,
}

impl BridgeState {
    fn is_connected(&self) -> bool {
        self.host_id.is_some() && self.last_seen.is_some_and(|t| t.elapsed() < HOST_TTL)
    }

    fn fail_pending(&mut self, reason: &str) {
        for (_, tx) in self.pending.drain() {
            let _ = tx.send(Err(reason.to_string()));
        }
        self.queue.clear();
    }
}

/// Coordinates the local Chrome Native Messaging host and agent `chrome_*` tool calls.
#[derive(Default)]
pub struct ChromeBridge {
    state: Mutex<BridgeState>,
    wake: Condvar,
}

impl ChromeBridge {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers an active `multitool chrome native-host` session.
    pub fn hello(&self, host_id: String, extension_version: Option<String>, browser: Option<String>, tabs_count: Option<u64>) -> Value {
        let mut s = self.state.lock().expect("chrome bridge");
        if s.host_id.as_deref() != Some(host_id.as_str()) {
            s.fail_pending("Chrome extension reconnected");
        }
        s.host_id = Some(host_id);
        if extension_version.is_some() {
            s.extension_version = extension_version;
        }
        if browser.is_some() {
            s.browser = browser;
        }
        if tabs_count.is_some() {
            s.tabs_count = tabs_count;
        }
        s.last_seen = Some(Instant::now());
        self.wake.notify_all();
        json!({"ok": true})
    }

    /// Unregisters a disconnecting `multitool chrome native-host`.
    pub fn bye(&self, host_id: &str) -> Value {
        let mut s = self.state.lock().expect("chrome bridge");
        if s.host_id.as_deref() == Some(host_id) {
            s.host_id = None;
            s.last_seen = None;
            s.fail_pending("Chrome extension disconnected");
            self.wake.notify_all();
        }
        json!({"ok": true})
    }

    /// Long-polls for queued commands from agents. Returns immediately when commands are ready
    /// or when a newer host replaces this `host_id`.
    pub fn next(&self, host_id: &str, wait_ms: u64, tabs_count: Option<u64>) -> Value {
        let deadline = Instant::now() + Duration::from_millis(wait_ms.min(MAX_POLL_MS));
        let mut s = self.state.lock().expect("chrome bridge");
        if s.host_id.is_none() || s.host_id.as_deref() == Some(host_id) {
            s.host_id = Some(host_id.to_string());
            s.last_seen = Some(Instant::now());
            if tabs_count.is_some() {
                s.tabs_count = tabs_count;
            }
        }
        while s.queue.is_empty() && s.host_id.as_deref() == Some(host_id) {
            let now = Instant::now();
            if now >= deadline {
                break;
            }
            let (guard, _) = self.wake.wait_timeout(s, deadline.saturating_duration_since(now)).expect("chrome bridge");
            s = guard;
        }
        if s.host_id.as_deref() != Some(host_id) {
            return json!({"commands": [], "replaced": true});
        }
        s.last_seen = Some(Instant::now());
        let commands: Vec<Value> = s.queue.drain(..).map(|req| json!({"id": req.id, "op": req.op, "params": req.params})).collect();
        json!({"commands": commands})
    }

    /// Delivers the Chrome extension's reply for a pending call.
    pub fn reply(&self, id: &str, ok: bool, result: Value, error: Option<String>, tabs_count: Option<u64>) -> Value {
        let mut s = self.state.lock().expect("chrome bridge");
        s.last_seen = Some(Instant::now());
        if tabs_count.is_some() {
            s.tabs_count = tabs_count;
        }
        if let Some(tx) = s.pending.remove(id) {
            let outcome = if ok {
                Ok(result)
            } else {
                Err(error.unwrap_or_else(|| "Chrome extension command failed".to_string()))
            };
            let _ = tx.send(outcome);
        }
        json!({"ok": true})
    }

    /// Current connection status of the native Chrome extension.
    pub fn status(&self) -> Value {
        let s = self.state.lock().expect("chrome bridge");
        let connected = s.is_connected();
        json!({
            "connected": connected,
            "extension_version": if connected { s.extension_version.clone() } else { None },
            "browser": if connected { s.browser.clone() } else { None },
            "tabs_count": if connected { s.tabs_count } else { None },
        })
    }

    /// Dispatches one RPC command to the connected Chrome extension and waits for its answer.
    pub fn call(&self, op: &str, params: Value, timeout_ms: Option<u64>) -> Result<Value, String> {
        let timeout = Duration::from_millis(timeout_ms.unwrap_or(DEFAULT_CALL_TIMEOUT_MS).clamp(1_000, MAX_CALL_TIMEOUT_MS));
        let (id, rx) = {
            let mut s = self.state.lock().expect("chrome bridge");
            if !s.is_connected() {
                return Err(
                    "Chrome extension is not connected to multitool-daemon. Run `multitool chrome install`, load the unpacked extension in chrome://extensions, and verify with `multitool chrome status`."
                        .to_string(),
                );
            }
            s.next_id += 1;
            let id = format!("ch-{}", s.next_id);
            let (tx, rx) = mpsc::channel();
            s.pending.insert(id.clone(), tx);
            s.queue.push_back(ChromeRequest { id: id.clone(), op: op.to_string(), params });
            self.wake.notify_all();
            (id, rx)
        };
        match rx.recv_timeout(timeout) {
            Ok(res) => res,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                let mut s = self.state.lock().expect("chrome bridge");
                s.pending.remove(&id);
                s.queue.retain(|q| q.id != id);
                Err(format!("Chrome extension timed out after {} ms on `{op}`", timeout.as_millis()))
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => Err("Chrome extension disconnected while handling request".to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn call_fails_clearly_when_disconnected() {
        let bridge = ChromeBridge::new();
        assert_eq!(bridge.status()["connected"], false);
        let err = bridge.call("tabs", json!({"action": "list"}), Some(1_000)).unwrap_err();
        assert!(err.contains("multitool chrome install"), "{err}");
    }

    #[test]
    fn round_trip_hello_call_next_reply() {
        let bridge = Arc::new(ChromeBridge::new());
        bridge.hello("host-1".into(), Some("0.1.0".into()), Some("chrome".into()), Some(3));
        assert_eq!(bridge.status()["connected"], true);
        assert_eq!(bridge.status()["tabs_count"], 3);

        let b = bridge.clone();
        let caller = std::thread::spawn(move || b.call("tabs", json!({"action": "list"}), Some(5_000)));

        let polled = bridge.next("host-1", 2_000, None);
        let cmds = polled["commands"].as_array().expect("commands");
        assert_eq!(cmds.len(), 1);
        assert_eq!(cmds[0]["op"], "tabs");
        let id = cmds[0]["id"].as_str().unwrap().to_string();

        bridge.reply(&id, true, json!({"tabs": [{"id": 7, "title": "Example"}]}), None, Some(4));
        let answer = caller.join().unwrap().unwrap();
        assert_eq!(answer["tabs"][0]["id"], 7);
        assert_eq!(bridge.status()["tabs_count"], 4);

        bridge.bye("host-1");
        assert_eq!(bridge.status()["connected"], false);
    }

    #[test]
    fn bye_fails_inflight_call() {
        let bridge = Arc::new(ChromeBridge::new());
        bridge.hello("host-1".into(), None, None, None);
        let b = bridge.clone();
        let caller = std::thread::spawn(move || b.call("read", json!({}), Some(5_000)));
        let _ = bridge.next("host-1", 1_000, None);
        bridge.bye("host-1");
        let err = caller.join().unwrap().unwrap_err();
        assert!(err.contains("disconnected"), "{err}");
    }
}
