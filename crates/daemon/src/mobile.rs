//! Mobile pairing URI, LAN discovery, transcript reader & connected Android callback fan-out (CON-254).

use std::collections::{HashMap, VecDeque};
use std::net::UdpSocket;
use std::path::Path;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

const MAX_MOBILE_EVENTS: usize = 200;
/// Consider an Android client active if it registered/polled within the last 10 minutes.
const CLIENT_TTL_MS: u64 = 10 * 60 * 1000;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MobileCallbackEvent {
    pub seq: u64,
    pub kind: String,
    pub session: String,
    pub title: String,
    pub body: String,
    pub timestamp_ms: u64,
}

#[derive(Default)]
struct MobileState {
    clients: HashMap<String, u64>,
    events: VecDeque<MobileCallbackEvent>,
    next_seq: u64,
}

#[derive(Default)]
pub struct MobileHub {
    state: Mutex<MobileState>,
}

impl MobileHub {
    pub fn register(&self, client_id: &str, now_ms: u64) -> usize {
        let mut st = self.state.lock().expect("mobile");
        st.clients.retain(|_, ts| now_ms.saturating_sub(*ts) < CLIENT_TTL_MS);
        st.clients.insert(client_id.to_string(), now_ms);
        st.clients.len()
    }

    pub fn connected_count(&self, now_ms: u64) -> usize {
        let mut st = self.state.lock().expect("mobile");
        st.clients.retain(|_, ts| now_ms.saturating_sub(*ts) < CLIENT_TTL_MS);
        st.clients.len()
    }

    /// Pushes a pipeline/plan/debug/turn callback event if at least one Android client is connected.
    pub fn push_if_connected(&self, kind: &str, session: &str, title: &str, body: &str, now_ms: u64) -> bool {
        let mut st = self.state.lock().expect("mobile");
        st.clients.retain(|_, ts| now_ms.saturating_sub(*ts) < CLIENT_TTL_MS);
        if st.clients.is_empty() {
            return false;
        }
        st.next_seq += 1;
        let seq = st.next_seq;
        st.events.push_back(MobileCallbackEvent {
            seq,
            kind: kind.to_string(),
            session: session.to_string(),
            title: title.to_string(),
            body: body.to_string(),
            timestamp_ms: now_ms,
        });
        while st.events.len() > MAX_MOBILE_EVENTS {
            st.events.pop_front();
        }
        true
    }

    pub fn poll(&self, client_id: &str, after_seq: u64, now_ms: u64) -> (u64, Vec<MobileCallbackEvent>) {
        let mut st = self.state.lock().expect("mobile");
        st.clients.retain(|_, ts| now_ms.saturating_sub(*ts) < CLIENT_TTL_MS);
        if !client_id.is_empty() {
            st.clients.insert(client_id.to_string(), now_ms);
        }
        let items: Vec<MobileCallbackEvent> = st.events.iter().filter(|e| e.seq > after_seq).cloned().collect();
        (st.next_seq, items)
    }
}

/// Best-effort primary LAN IPv4 address (no packet is actually transmitted).
pub fn detect_lan_ip() -> String {
    UdpSocket::bind("0.0.0.0:0")
        .and_then(|s| {
            s.connect("8.8.8.8:80")?;
            s.local_addr()
        })
        .map(|a| a.ip().to_string())
        .unwrap_or_else(|_| "127.0.0.1".to_string())
}

pub fn host_label() -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            std::fs::read_to_string("/etc/hostname")
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        })
        .unwrap_or_else(|| "Multitool PC".to_string())
}

pub fn url_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 2);
    for b in input.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

pub fn build_pair_uri(name: &str, url: &str, token: &str) -> String {
    format!(
        "ultimatool://pair?name={}&url={}&token={}",
        url_encode(name),
        url_encode(url),
        url_encode(token)
    )
}

/// Reads recent user/assistant/tool messages from `<root>/.harness/sessions/<session_id>.jsonl`.
pub fn read_session_transcript(root: &str, session_id: &str, max_messages: usize) -> Vec<Value> {
    let safe_id = session_id.replace(['/', '\\'], "_");
    let path = Path::new(root).join(".harness").join("sessions").join(format!("{safe_id}.jsonl"));
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for line in text.lines() {
        let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
        let kind = v.get("kind").or_else(|| v.get("type")).and_then(Value::as_str).unwrap_or("");
        let role = v.get("role").and_then(Value::as_str).unwrap_or("");
        let ts = v.get("ts").or_else(|| v.get("timestamp_ms")).and_then(Value::as_u64).unwrap_or(0);
        if role == "user" || kind == "user" || kind == "User" {
            let content = extract_text(&v);
            if !content.is_empty() {
                out.push(json!({"role": "user", "content": content, "timestampMs": ts}));
            }
        } else if role == "assistant" || kind == "assistant" || kind == "Assistant" || kind == "text" {
            let content = extract_text(&v);
            if !content.is_empty() {
                out.push(json!({"role": "assistant", "content": content, "timestampMs": ts}));
            }
        } else if role == "tool" || kind == "tool_result" || kind == "ToolResult" {
            let content = extract_text(&v);
            let tool_name = v.get("tool").or_else(|| v.get("name")).and_then(Value::as_str).unwrap_or("tool");
            let is_err = v.get("is_error").or_else(|| v.get("error")).and_then(Value::as_bool).unwrap_or(false);
            if !content.is_empty() {
                out.push(json!({"role": "tool", "toolName": tool_name, "content": content, "isError": is_err, "timestampMs": ts}));
            }
        }
    }
    if out.len() > max_messages {
        out.drain(..out.len() - max_messages);
    }
    out
}

fn extract_text(v: &Value) -> String {
    for key in ["text", "content", "output", "message", "body"] {
        if let Some(s) = v.get(key).and_then(Value::as_str)
            && !s.trim().is_empty()
        {
            return s.to_string();
        }
    }
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pair_uri_encodes_fields_cleanly() {
        let uri = build_pair_uri("Home Linux PC", "https://abc.ngrok-free.app", "tok+1/2");
        assert_eq!(
            uri,
            "ultimatool://pair?name=Home%20Linux%20PC&url=https%3A%2F%2Fabc.ngrok-free.app&token=tok%2B1%2F2"
        );
    }

    #[test]
    fn mobile_hub_fans_out_only_when_android_connected() {
        let hub = MobileHub::default();
        assert!(!hub.push_if_connected("plan_exit", "s1", "Plan ready", "Approve?", 1000));
        hub.register("android-1", 1000);
        assert!(hub.push_if_connected("plan_exit", "s1", "Plan ready", "Approve?", 1100));
        let (seq, evs) = hub.poll("android-1", 0, 1200);
        assert_eq!(seq, 1);
        assert_eq!(evs.len(), 1);
        assert_eq!(evs[0].kind, "plan_exit");
        let (_, evs2) = hub.poll("android-1", seq, 1300);
        assert!(evs2.is_empty());
    }
}
