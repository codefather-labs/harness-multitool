//! Strict FIFO per-server GPU request queue for Ollama (CON-190 amended, journal#3007).
//!
//! Coordinates concurrent Ollama inference turns across TUI windows, Ultimatool desktop tabs,
//! Orchestra slaves, and standalone CLI runs so a single GPU (e.g. RTX 4060 8 GiB or RTX 3090)
//! is never oversubscribed by parallel `/api/chat` requests.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

pub const DEFAULT_MAX_CONCURRENT: usize = 1;
pub const DEFAULT_MAX_QUEUE_SIZE: usize = 100;
/// Lease TTL safety net so a crashed client never permanently leaks a GPU slot.
pub const DEFAULT_LEASE_TTL: Duration = Duration::from_secs(600);

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

fn next_id(prefix: &str) -> String {
    let n = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    format!("{prefix}-{n}")
}

#[derive(Debug, Clone)]
struct ActiveLease {
    lease_id: String,
    model: String,
    expires_at: Instant,
}

#[derive(Debug)]
struct Waiter {
    ticket_id: u64,
    model: String,
    granted_lease: Option<String>,
}

struct ServerQueue {
    max_concurrent: usize,
    active: Vec<ActiveLease>,
    waiters: VecDeque<Waiter>,
}

impl ServerQueue {
    fn new(max_concurrent: usize) -> Self {
        Self {
            max_concurrent: max_concurrent.max(1),
            active: Vec::new(),
            waiters: VecDeque::new(),
        }
    }

    /// Removes expired leases and promotes waiting FIFO tickets into freed slots.
    fn sweep_and_promote(&mut self, now: Instant, ttl: Duration) -> bool {
        let before = self.active.len();
        self.active.retain(|l| l.expires_at > now);
        let mut changed = self.active.len() != before;
        while self.active.len() < self.max_concurrent {
            if let Some(pos) = self.waiters.iter().position(|w| w.granted_lease.is_none()) {
                let lease_id = next_id("gpu");
                let model = self.waiters[pos].model.clone();
                self.waiters[pos].granted_lease = Some(lease_id.clone());
                self.active.push(ActiveLease { lease_id, model, expires_at: now + ttl });
                changed = true;
            } else {
                break;
            }
        }
        changed
    }
}

/// Daemon-hosted (and standalone fallback) strict FIFO per-`base_url` GPU queue.
pub struct OllamaQueue {
    state: Mutex<HashMap<String, ServerQueue>>,
    wake: Condvar,
    default_max_concurrent: usize,
    max_queue_size: usize,
    lease_ttl: Duration,
}

impl Default for OllamaQueue {
    fn default() -> Self {
        Self::new(DEFAULT_MAX_CONCURRENT, DEFAULT_MAX_QUEUE_SIZE, DEFAULT_LEASE_TTL)
    }
}

impl OllamaQueue {
    pub fn new(default_max_concurrent: usize, max_queue_size: usize, lease_ttl: Duration) -> Self {
        Self {
            state: Mutex::new(HashMap::new()),
            wake: Condvar::new(),
            default_max_concurrent: default_max_concurrent.max(1),
            max_queue_size: max_queue_size.max(1),
            lease_ttl,
        }
    }

    /// Acquires a strict FIFO GPU slot for `base_url` (blocking up to `timeout`).
    /// Returns the granted `lease_id` which MUST be released via [`Self::release`].
    pub fn acquire(
        &self,
        base_url: &str,
        model: &str,
        timeout: Duration,
        max_concurrent_override: Option<usize>,
    ) -> Result<String, String> {
        let key = base_url.trim().trim_end_matches('/').to_string();
        let deadline = Instant::now() + timeout;
        let mut map = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let server = map.entry(key.clone()).or_insert_with(|| {
            ServerQueue::new(max_concurrent_override.unwrap_or(self.default_max_concurrent))
        });
        if let Some(mc) = max_concurrent_override {
            server.max_concurrent = mc.max(1);
        }
        let now = Instant::now();
        server.sweep_and_promote(now, self.lease_ttl);

        // Fast path: slot available and no FIFO waiters ahead.
        if server.active.len() < server.max_concurrent && server.waiters.is_empty() {
            let lease_id = next_id("gpu");
            server.active.push(ActiveLease {
                lease_id: lease_id.clone(),
                model: model.to_string(),
                expires_at: now + self.lease_ttl,
            });
            return Ok(lease_id);
        }

        if server.waiters.len() >= self.max_queue_size {
            return Err(format!("Ollama GPU queue for {key} is full ({} waiting)", server.waiters.len()));
        }

        let ticket_id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        server.waiters.push_back(Waiter {
            ticket_id,
            model: model.to_string(),
            granted_lease: None,
        });

        loop {
            let now = Instant::now();
            if let Some(srv) = map.get_mut(&key) {
                srv.sweep_and_promote(now, self.lease_ttl);
                if let Some(idx) = srv.waiters.iter().position(|w| w.ticket_id == ticket_id)
                    && let Some(lease_id) = srv.waiters[idx].granted_lease.clone()
                {
                    srv.waiters.remove(idx);
                    return Ok(lease_id);
                }
            }

            if now >= deadline {
                // Clean cancel-while-queued: remove ticket, or release if granted right at wakeup.
                if let Some(srv) = map.get_mut(&key)
                    && let Some(idx) = srv.waiters.iter().position(|w| w.ticket_id == ticket_id)
                    && let Some(w) = srv.waiters.remove(idx)
                    && let Some(lease_id) = w.granted_lease
                {
                    srv.active.retain(|l| l.lease_id != lease_id);
                    srv.sweep_and_promote(Instant::now(), self.lease_ttl);
                    self.wake.notify_all();
                }
                return Err(format!("timed out waiting for Ollama GPU queue slot on {key}"));
            }

            let wait_for = deadline.saturating_duration_since(now).min(Duration::from_millis(250));
            let (guard, _) = self.wake.wait_timeout(map, wait_for).unwrap_or_else(|e| e.into_inner());
            map = guard;
        }
    }

    /// Releases a held `lease_id` on `base_url` and immediately promotes the next FIFO waiter.
    pub fn release(&self, base_url: &str, lease_id: &str) -> bool {
        let key = base_url.trim().trim_end_matches('/');
        let mut map = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let Some(srv) = map.get_mut(key) else { return false };
        let before = srv.active.len();
        srv.active.retain(|l| l.lease_id != lease_id);
        let removed = srv.active.len() != before;
        srv.sweep_and_promote(Instant::now(), self.lease_ttl);
        if removed {
            self.wake.notify_all();
        }
        removed
    }

    /// Current queue snapshot across all known Ollama servers.
    pub fn status(&self) -> Value {
        let mut map = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        let mut total_active = 0usize;
        let mut total_queued = 0usize;
        let mut servers = serde_json::Map::new();
        for (url, srv) in map.iter_mut() {
            srv.sweep_and_promote(now, self.lease_ttl);
            let active = srv.active.len();
            let queued = srv.waiters.iter().filter(|w| w.granted_lease.is_none()).count();
            total_active += active;
            total_queued += queued;
            let models: Vec<&str> = srv.active.iter().map(|l| l.model.as_str()).collect();
            servers.insert(
                url.clone(),
                json!({
                    "active": active,
                    "queued": queued,
                    "max_concurrent": srv.max_concurrent,
                    "models": models,
                }),
            );
        }
        json!({
            "active": total_active,
            "queued": total_queued,
            "max_concurrent": self.default_max_concurrent,
            "max_queue_size": self.max_queue_size,
            "servers": servers,
        })
    }
}

/// Process-local fallback queue used when running standalone without a daemon.
pub fn local_queue() -> &'static OllamaQueue {
    static LOCAL: OnceLock<OllamaQueue> = OnceLock::new();
    LOCAL.get_or_init(OllamaQueue::default)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::thread;

    #[test]
    fn strict_fifo_order_and_per_server_isolation() {
        let q = Arc::new(OllamaQueue::new(1, 10, Duration::from_secs(30)));
        let url_a = "http://127.0.0.1:11434";
        let url_b = "http://192.168.0.106:11434";

        // Hold slot on server A.
        let lease1 = q.acquire(url_a, "gemma4:e4b", Duration::from_secs(2), None).unwrap();
        // Server B is completely independent and acquires immediately.
        let lease_b = q.acquire(url_b, "qwen3.8:27b", Duration::from_millis(200), None).unwrap();
        assert_eq!(q.status()["active"], 2);
        assert!(q.release(url_b, &lease_b));

        let order = Arc::new(Mutex::new(Vec::<usize>::new()));
        let mut handles = Vec::new();
        for idx in 1..=3 {
            let q_c = q.clone();
            let order_c = order.clone();
            handles.push(thread::spawn(move || {
                let lease = q_c.acquire(url_a, "gemma4:e4b", Duration::from_secs(5), None).unwrap();
                order_c.lock().unwrap().push(idx);
                thread::sleep(Duration::from_millis(25));
                assert!(q_c.release(url_a, &lease));
            }));
            // Small stagger so enqueue order is deterministically 1 -> 2 -> 3.
            thread::sleep(Duration::from_millis(25));
        }

        assert_eq!(q.status()["servers"][url_a]["queued"], 3);
        assert!(q.release(url_a, &lease1));
        for h in handles {
            h.join().unwrap();
        }
        assert_eq!(*order.lock().unwrap(), vec![1, 2, 3], "waiters must be served in strict FIFO order");
        assert_eq!(q.status()["active"], 0);
        assert_eq!(q.status()["queued"], 0);
    }

    #[test]
    fn cancel_on_timeout_and_ttl_expiry_prevent_slot_leaks() {
        let q = OllamaQueue::new(1, 10, Duration::from_millis(400));
        let url = "http://127.0.0.1:11434";
        let _leaked = q.acquire(url, "m1", Duration::from_secs(1), None).unwrap();

        // Short timeout fails cleanly without leaving a ghost waiter.
        let err = q.acquire(url, "m2", Duration::from_millis(25), None).unwrap_err();
        assert!(err.contains("timed out"), "{err}");
        assert_eq!(q.status()["queued"], 0);

        // After TTL expires, the leaked lease is swept automatically and next caller succeeds.
        thread::sleep(Duration::from_millis(450));
        let lease2 = q.acquire(url, "m3", Duration::from_secs(1), None).unwrap();
        assert!(q.release(url, &lease2));
        assert_eq!(q.status()["active"], 0);
    }

    #[test]
    fn daemon_http_routes_acquire_status_and_release_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = crate::Daemon::start(dir.path(), 0).unwrap();
        let client = crate::client::Client::find(dir.path()).expect("client finds started daemon");
        let url = "http://127.0.0.1:11434";

        let lease = client.ollama_queue_acquire(url, "gemma4:e4b", 5_000, None).unwrap();
        assert!(!lease.is_empty());
        let st = client.ollama_queue_status().unwrap();
        assert_eq!(st["active"], 1);
        assert_eq!(st["servers"][url]["active"], 1);

        assert!(client.ollama_queue_release(url, &lease).unwrap());
        let st2 = client.ollama_queue_status().unwrap();
        assert_eq!(st2["active"], 0);
        assert_eq!(st2["queued"], 0);
        drop(daemon);
    }
}
