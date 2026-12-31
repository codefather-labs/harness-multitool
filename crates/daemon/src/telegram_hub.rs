//! Master-Slave Daemon Hub (CON-239, CON-240):
//! - Telegram fan-out (CON-239): one Master daemon runs instant Telegram long-poll (`getUpdates`)
//!   and broadcasts every raw `Update` JSON over an authenticated WebSocket (`/telegram/hub`) to
//!   connected Slave peer daemons.
//! - Cross-machine Agent Mesh (CON-240): over the same authenticated WebSocket, Peers sync their
//!   open agent roster (`agents_sync`), Master broadcasts the live cluster roster (`mesh_agents`),
//!   and any daemon routes `agent_send` / `agent_send_result` RPCs across machines (Master -> Slave,
//!   Slave -> Master, Slave A -> Master -> Slave B).

use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use harness_api::Secret;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::ws;

/// WebSocket path served by the Master Hub.
pub const PATH: &str = "/telegram/hub";
/// Default TCP port for the Master Hub WebSocket server (CON-239, CON-241).
pub const DEFAULT_PORT: u16 = 40726;
/// Default listen address when promoting to Master Hub (CON-241).
pub const DEFAULT_LISTEN: &str = "0.0.0.0:40726";
/// Keepalive ping interval to prevent idle NAT/proxy disconnects.
const PING_EVERY: Duration = Duration::from_secs(25);
/// Per-peer bounded queue so a slow or dead peer never stalls the Master's poll loop.
const PEER_QUEUE: usize = 256;
/// Maximum inbound WebSocket message size on `/telegram/hub`.
const MAX_FRAME_BYTES: u64 = 4 << 20;
/// Timeout waiting for a remote daemon's `agent_send_result`.
const RPC_TIMEOUT: Duration = Duration::from_secs(5);
/// Interval between local agent roster diff checks.
const SYNC_EVERY: Duration = Duration::from_secs(1);

/// One node in the Master-Slave failover mesh (CON-241).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeshPeer {
    pub node: String,
    pub url: String,
    #[serde(default)]
    pub started_at_ms: u64,
}

/// Persisted and broadcast cluster topology (CON-241).
/// `peers` is deterministically sorted by `started_at_ms` DESC, `node` ASC so every surviving
/// Slave agrees on Candidate #1 (the most recently started Slave).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeshTopology {
    #[serde(default)]
    pub epoch: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub master: Option<MeshPeer>,
    #[serde(default)]
    pub peers: Vec<MeshPeer>,
}

/// Sorts and deduplicates peers deterministically: highest `started_at_ms` first, tie-broken by
/// lowercase `node` ascending.
pub fn sort_failover_peers(peers: &mut Vec<MeshPeer>) {
    let mut by_node: HashMap<String, MeshPeer> = HashMap::new();
    for p in peers.drain(..) {
        let key = p.node.to_ascii_lowercase();
        match by_node.get(&key) {
            Some(existing) if existing.started_at_ms > p.started_at_ms => {}
            _ => {
                by_node.insert(key, p);
            }
        }
    }
    *peers = by_node.into_values().collect();
    peers.sort_by(|a, b| {
        b.started_at_ms
            .cmp(&a.started_at_ms)
            .then_with(|| a.node.to_ascii_lowercase().cmp(&b.node.to_ascii_lowercase()))
    });
}

/// Loads `<dir>/mesh_peers.json` if present; returns empty topology on missing/invalid file.
pub fn load_topology(dir: &Path) -> MeshTopology {
    std::fs::read_to_string(dir.join("mesh_peers.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<MeshTopology>(&s).ok())
        .unwrap_or_default()
}

/// Atomically persists `<dir>/mesh_peers.json`.
pub fn save_topology(dir: &Path, topo: &MeshTopology) {
    let _ = std::fs::create_dir_all(dir);
    let path = dir.join("mesh_peers.json");
    let tmp = dir.join(format!("mesh_peers.json.{}.tmp", std::process::id()));
    if let Ok(text) = serde_json::to_string_pretty(topo)
        && std::fs::write(&tmp, text).is_ok()
    {
        let _ = std::fs::rename(&tmp, &path);
    }
}

/// Detects a LAN-reachable WebSocket URL (`ws://<ip>:<port>/telegram/hub`) for `listen`.
/// Uses the UDP route-lookup trick (zero packets sent) when `listen` binds `0.0.0.0` / `::`.
pub fn detect_local_advertise_url(listen: &str) -> String {
    let parsed: Option<SocketAddr> = listen.parse().ok();
    let port = parsed.map(|a| a.port()).filter(|&p| p > 0).unwrap_or(DEFAULT_PORT);
    let ip = match parsed {
        Some(addr) if !addr.ip().is_unspecified() => addr.ip().to_string(),
        _ => UdpSocket::bind("0.0.0.0:0")
            .and_then(|sock| {
                sock.connect("8.8.8.8:80")?;
                sock.local_addr()
            })
            .map(|a| a.ip().to_string())
            .unwrap_or_else(|_| "127.0.0.1".to_string()),
    };
    format!("ws://{ip}:{port}{PATH}")
}

/// Timing and persistence parameters for `run_peer_loop_with_failover` (CON-241).
#[derive(Debug, Clone)]
pub struct FailoverConfig {
    pub advertise_url: String,
    pub started_at_ms: u64,
    pub data_dir: Option<PathBuf>,
    pub grace_retries: u32,
    pub retry_delay: Duration,
    pub candidate_stagger: Duration,
    pub probe_timeout: Duration,
}

impl FailoverConfig {
    pub fn production(advertise_url: String, started_at_ms: u64, data_dir: Option<PathBuf>) -> Self {
        Self {
            advertise_url,
            started_at_ms,
            data_dir,
            grace_retries: 2,
            retry_delay: Duration::from_millis(1500),
            candidate_stagger: Duration::from_millis(1200),
            probe_timeout: Duration::from_secs(2),
        }
    }
}

/// Outcome returned when `run_peer_loop_with_failover` exits (CON-241).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PeerOutcome {
    Stopped,
    PromoteToMaster { epoch: u64 },
    SwitchMaster { url: String, epoch: u64 },
}

/// Callback invoked when a remote daemon routes an `agent_send` to this daemon.
pub type DeliverFn = Arc<dyn Fn(&str, &str, &str) -> Result<Value, String> + Send + Sync>;
/// Callback returning this daemon's current local open agents (same JSON shape as `agent_list`).
pub type ListAgentsFn = Arc<dyn Fn() -> Vec<Value> + Send + Sync>;
/// Callback returning this daemon's newest known conversations (`known.json`) for unified `/open`.
pub type ListKnownFn = Arc<dyn Fn() -> Vec<crate::known::Known> + Send + Sync>;

/// Derives the LAN bearer token from the Telegram bot token so the raw bot token is never sent
/// over the LAN WebSocket handshake.
pub fn hub_auth_token(bot_token: &str) -> String {
    let mut h = Sha256::new();
    h.update(b"multitool-telegram-hub:");
    h.update(bot_token.as_bytes());
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

fn eq_const_time(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn with_node(mut agents: Vec<Value>, node: &str) -> Vec<Value> {
    for a in &mut agents {
        if let Some(obj) = a.as_object_mut() {
            obj.insert("node".into(), json!(node));
        }
    }
    agents
}

/// Local Bot API server upstream served by Master Hub over `/bot-api/...` (CON-207 + CON-239).
#[derive(Clone)]
pub struct BotApiUpstream {
    pub base_url: String,
    pub work_dir: PathBuf,
    pub bot_token: Secret,
}

/// Converts a Hub WebSocket URL (`ws://host:port/telegram/hub`) into its authenticated Bot API
/// reverse-proxy base URL (`http://host:port/bot-api`).
pub fn ws_to_bot_api_proxy_url(ws_url: &str) -> Option<String> {
    let (scheme, rest) = if let Some(r) = ws_url.strip_prefix("ws://") {
        ("http://", r)
    } else {
        ("https://", ws_url.strip_prefix("wss://")?)
    };
    let authority = rest.split('/').next()?.trim();
    if authority.is_empty() {
        return None;
    }
    Some(format!("{scheme}{authority}/bot-api"))
}

struct PeerConn {
    id: u64,
    node: Option<String>,
    tx: SyncSender<String>,
}

type PendingRpc = Arc<Mutex<HashMap<String, SyncSender<Result<Value, String>>>>>;

struct HubShared {
    local_node: String,
    master_peer: MeshPeer,
    epoch: u64,
    data_dir: Option<PathBuf>,
    stopped: Arc<AtomicBool>,
    peers: Mutex<Vec<PeerConn>>,
    peer_meta: Mutex<HashMap<u64, MeshPeer>>,
    topology: Mutex<MeshTopology>,
    step_down_to: Mutex<Option<MeshPeer>>,
    local_agents: Mutex<Vec<Value>>,
    remote_agents: Mutex<BTreeMap<String, Vec<Value>>>,
    remote_known: Mutex<BTreeMap<String, Vec<crate::known::Known>>>,
    pending_rpc: PendingRpc,
    /// Maps `req_id` -> origin `peer_id` for Slave A -> Master -> Slave B forwarding.
    forward_rpc: Mutex<HashMap<String, u64>>,
    /// Master's local Bot API server upstream, when CON-207 local mode is active.
    bot_api_upstream: Mutex<Option<BotApiUpstream>>,
    deliver: DeliverFn,
    list_agents: ListAgentsFn,
}

impl HubShared {
    fn broadcast_raw(&self, text: String) {
        let mut peers = self.peers.lock().expect("hub peers");
        peers.retain(|p| match p.tx.try_send(text.clone()) {
            Ok(()) | Err(TrySendError::Full(_)) => true,
            Err(TrySendError::Disconnected(_)) => false,
        });
    }

    fn send_to_peer_id(&self, peer_id: u64, text: String) -> bool {
        let peers = self.peers.lock().expect("hub peers");
        peers.iter().find(|p| p.id == peer_id).is_some_and(|p| p.tx.try_send(text).is_ok())
    }

    fn send_to_peer_node(&self, node: &str, text: String) -> bool {
        let peers = self.peers.lock().expect("hub peers");
        peers.iter().find(|p| p.node.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(node))).is_some_and(|p| p.tx.try_send(text).is_ok())
    }

    fn broadcast_mesh_agents(&self) {
        let mut nodes = serde_json::Map::new();
        let local = self.local_agents.lock().expect("local agents").clone();
        nodes.insert(self.local_node.clone(), Value::Array(local));
        for (node, agents) in self.remote_agents.lock().expect("remote agents").iter() {
            nodes.insert(node.clone(), Value::Array(agents.clone()));
        }
        let frame = json!({"type": "mesh_agents", "nodes": Value::Object(nodes)}).to_string();
        self.broadcast_raw(frame);
    }

    fn rebuild_and_broadcast_topology(&self) {
        let mut peers: Vec<MeshPeer> = self
            .peer_meta
            .lock()
            .expect("peer meta")
            .values()
            .filter(|p| !p.node.eq_ignore_ascii_case(&self.local_node))
            .cloned()
            .collect();
        sort_failover_peers(&mut peers);
        let topo = MeshTopology {
            epoch: self.epoch,
            master: Some(self.master_peer.clone()),
            peers,
        };
        *self.topology.lock().expect("hub topology") = topo.clone();
        if let Some(dir) = &self.data_dir {
            save_topology(dir, &topo);
        }
        let bot_api_proxy = self.bot_api_upstream.lock().expect("bot_api_upstream").is_some();
        let frame = json!({
            "type": "mesh_topology",
            "epoch": topo.epoch,
            "master": topo.master,
            "peers": topo.peers,
            "bot_api_proxy": bot_api_proxy,
        })
        .to_string();
        self.broadcast_raw(frame);
    }

    fn handle_peer_message(self: &Arc<Self>, peer_id: u64, text: &str) {
        let Ok(msg) = serde_json::from_str::<Value>(text) else { return };
        match msg["type"].as_str() {
            Some("agents_sync") => {
                let Some(node) = msg["node"].as_str().map(str::trim).filter(|n| !n.is_empty()).map(str::to_string) else { return };
                let agents = msg["agents"].as_array().cloned().unwrap_or_default();
                let known: Vec<crate::known::Known> = msg.get("known").and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default();
                let advertise_url = msg["advertise_url"].as_str().map(str::trim).filter(|u| !u.is_empty()).map(str::to_string);
                let started_at_ms = msg["started_at_ms"].as_u64().unwrap_or(0);
                {
                    let mut peers = self.peers.lock().expect("hub peers");
                    if let Some(p) = peers.iter_mut().find(|p| p.id == peer_id) {
                        p.node = Some(node.clone());
                    }
                }
                let mut topo_changed = false;
                if let Some(url) = advertise_url {
                    let meta = MeshPeer { node: node.clone(), url, started_at_ms };
                    let mut pm = self.peer_meta.lock().expect("peer meta");
                    if pm.get(&peer_id) != Some(&meta) {
                        pm.insert(peer_id, meta);
                        topo_changed = true;
                    }
                }
                {
                    let mut remote = self.remote_agents.lock().expect("remote agents");
                    remote.insert(node.clone(), agents);
                }
                {
                    let mut rk = self.remote_known.lock().expect("remote known");
                    rk.insert(node, known);
                }
                self.broadcast_mesh_agents();
                if topo_changed {
                    self.rebuild_and_broadcast_topology();
                } else {
                    let topo = self.topology.lock().expect("hub topology").clone();
                    let bot_api_proxy = self.bot_api_upstream.lock().expect("bot_api_upstream").is_some();
                    let frame = json!({
                        "type": "mesh_topology",
                        "epoch": topo.epoch,
                        "master": topo.master,
                        "peers": topo.peers,
                        "bot_api_proxy": bot_api_proxy,
                    })
                    .to_string();
                    let _ = self.send_to_peer_id(peer_id, frame);
                }
            }
            Some("step_down") => {
                if let Some(new_master) = msg.get("new_master").and_then(|v| serde_json::from_value::<MeshPeer>(v.clone()).ok())
                    && !new_master.url.trim().is_empty()
                {
                    *self.step_down_to.lock().expect("step down") = Some(new_master);
                    self.stopped.store(true, Ordering::SeqCst);
                }
            }
            Some("agent_send") => {
                let req_id = msg["req_id"].as_str().unwrap_or_default().to_string();
                let from_node = msg["from_node"].as_str().unwrap_or("peer").to_string();
                let from_name = msg["from_name"].as_str().unwrap_or("agent").to_string();
                let to_node = msg["to_node"].as_str().unwrap_or_default().to_string();
                let to = msg["to"].as_str().unwrap_or_default().to_string();
                let body = msg["text"].as_str().unwrap_or_default().to_string();

                if to_node.eq_ignore_ascii_case(&self.local_node) {
                    let shared = self.clone();
                    std::thread::spawn(move || {
                        let from_label = format!("{from_name}@{from_node}");
                        let reply = match (shared.deliver)(&to, &from_label, &body) {
                            Ok(val) => json!({
                                "type": "agent_send_result",
                                "req_id": req_id,
                                "ok": true,
                                "delivered_to": val["delivered_to"],
                                "queued": val["queued"],
                            }),
                            Err(why) => json!({
                                "type": "agent_send_result",
                                "req_id": req_id,
                                "ok": false,
                                "error": why,
                            }),
                        };
                        let _ = shared.send_to_peer_id(peer_id, reply.to_string());
                    });
                } else {
                    self.forward_rpc.lock().expect("forward rpc").insert(req_id.clone(), peer_id);
                    if !self.send_to_peer_node(&to_node, text.to_string()) {
                        self.forward_rpc.lock().expect("forward rpc").remove(&req_id);
                        let reply = json!({
                            "type": "agent_send_result",
                            "req_id": req_id,
                            "ok": false,
                            "error": format!("node {to_node} is not connected"),
                        });
                        let _ = self.send_to_peer_id(peer_id, reply.to_string());
                    }
                }
            }
            Some("agent_send_result") => {
                let Some(req_id) = msg["req_id"].as_str() else { return };
                if let Some(tx) = self.pending_rpc.lock().expect("pending rpc").remove(req_id) {
                    let res = parse_send_result(&msg);
                    let _ = tx.try_send(res);
                    return;
                }
                if let Some(origin_peer) = self.forward_rpc.lock().expect("forward rpc").remove(req_id) {
                    let _ = self.send_to_peer_id(origin_peer, text.to_string());
                }
            }
            _ => {}
        }
    }
}

fn parse_send_result(msg: &Value) -> Result<Value, String> {
    if msg["ok"] == true {
        Ok(json!({
            "delivered_to": msg["delivered_to"],
            "queued": msg["queued"],
        }))
    } else {
        Err(msg["error"].as_str().unwrap_or("remote delivery failed").to_string())
    }
}

/// Running Master Hub WebSocket server, held by `telegram::run` while the channel is active.
pub struct HubServer {
    pub addr: SocketAddr,
    shared: Arc<HubShared>,
}

impl HubServer {
    /// Binds `listen` (e.g. `"0.0.0.0:40726"` or `"127.0.0.1:0"`) and accepts authenticated peer
    /// WebSocket connections on `/telegram/hub`.
    pub fn start(listen: &str, bot_token: &Secret, local_node: String, list_agents: ListAgentsFn, deliver: DeliverFn) -> Result<Self, String> {
        let advertise = detect_local_advertise_url(listen);
        Self::start_with_topology(listen, bot_token, local_node, advertise, 0, 1, None, list_agents, deliver)
    }

    /// Starts `HubServer` with full failover topology metadata (CON-241).
    #[allow(clippy::too_many_arguments)]
    pub fn start_with_topology(
        listen: &str,
        bot_token: &Secret,
        local_node: String,
        advertise_url: String,
        started_at_ms: u64,
        epoch: u64,
        data_dir: Option<PathBuf>,
        list_agents: ListAgentsFn,
        deliver: DeliverFn,
    ) -> Result<Self, String> {
        let ephemeral = listen.ends_with(":0");
        let end = Instant::now() + Duration::from_secs(if ephemeral { 0 } else { 5 });
        let listener = loop {
            match TcpListener::bind(listen) {
                Ok(l) => break l,
                Err(_) if Instant::now() < end => std::thread::sleep(Duration::from_millis(100)),
                Err(e) => return Err(format!("binding Telegram hub at {listen}: {e}")),
            }
        };
        let addr = listener.local_addr().map_err(|e| e.to_string())?;
        let effective_advertise = if advertise_url.contains(":0/") || advertise_url.trim().is_empty() {
            detect_local_advertise_url(&addr.to_string())
        } else {
            advertise_url
        };
        let master_peer = MeshPeer {
            node: local_node.clone(),
            url: effective_advertise,
            started_at_ms,
        };
        let initial_topology = MeshTopology {
            epoch: epoch.max(1),
            master: Some(master_peer.clone()),
            peers: Vec::new(),
        };
        if let Some(dir) = &data_dir {
            // Preserve previously known peers on disk while updating master + epoch.
            let mut merged = load_topology(dir);
            merged.epoch = merged.epoch.max(initial_topology.epoch);
            merged.master = Some(master_peer.clone());
            merged.peers.retain(|p| !p.node.eq_ignore_ascii_case(&local_node));
            sort_failover_peers(&mut merged.peers);
            save_topology(dir, &merged);
        }
        let stopped = Arc::new(AtomicBool::new(false));
        let expected = hub_auth_token(bot_token.expose());
        let next_id = Arc::new(AtomicU64::new(1));
        let initial_local = (list_agents)();
        let shared = Arc::new(HubShared {
            local_node,
            master_peer,
            epoch: epoch.max(1),
            data_dir,
            stopped: stopped.clone(),
            peers: Mutex::new(Vec::new()),
            peer_meta: Mutex::new(HashMap::new()),
            topology: Mutex::new(initial_topology),
            step_down_to: Mutex::new(None),
            local_agents: Mutex::new(initial_local),
            remote_agents: Mutex::new(BTreeMap::new()),
            remote_known: Mutex::new(BTreeMap::new()),
            pending_rpc: Arc::new(Mutex::new(HashMap::new())),
            forward_rpc: Mutex::new(HashMap::new()),
            bot_api_upstream: Mutex::new(None),
            deliver,
            list_agents,
        });

        // Background thread: keeps Master's own agent roster synced to all connected peers.
        let shared_sync = shared.clone();
        std::thread::spawn(move || {
            while !shared_sync.stopped.load(Ordering::SeqCst) {
                let current = (shared_sync.list_agents)();
                let changed = {
                    let mut prev = shared_sync.local_agents.lock().expect("local agents");
                    if *prev != current {
                        *prev = current;
                        true
                    } else {
                        false
                    }
                };
                if changed {
                    shared_sync.broadcast_mesh_agents();
                }
                let end = Instant::now() + SYNC_EVERY;
                while !shared_sync.stopped.load(Ordering::SeqCst) && Instant::now() < end {
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
        });

        let shared_accept = shared.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                if shared_accept.stopped.load(Ordering::SeqCst) {
                    break;
                }
                let expected = expected.clone();
                let shared = shared_accept.clone();
                let id = next_id.fetch_add(1, Ordering::Relaxed);
                std::thread::spawn(move || {
                    let _ = serve_peer(stream, &expected, shared, id);
                });
            }
        });

        Ok(Self { addr, shared })
    }

    /// Enables or clears the Master's authenticated `/bot-api/...` reverse proxy to its local
    /// Bot API server (CON-207 + CON-239), broadcasting the updated capability to all Slaves.
    pub fn set_bot_api_upstream(&self, upstream: Option<BotApiUpstream>) {
        *self.shared.bot_api_upstream.lock().expect("bot_api_upstream") = upstream;
        self.shared.rebuild_and_broadcast_topology();
    }

    pub fn port(&self) -> u16 {
        self.addr.port()
    }

    pub fn peer_count(&self) -> usize {
        self.shared.peers.lock().expect("hub peers").len()
    }

    pub fn advertise_url(&self) -> String {
        self.shared.master_peer.url.clone()
    }

    pub fn topology(&self) -> MeshTopology {
        self.shared.topology.lock().expect("hub topology").clone()
    }

    /// If another node explicitly took over via `--master` (`step_down`), returns its peer descriptor.
    pub fn step_down_target(&self) -> Option<MeshPeer> {
        self.shared.step_down_to.lock().expect("step down").clone()
    }

    /// Fans out a raw Telegram `Update` JSON to all connected peers without blocking.
    pub fn broadcast(&self, update: &Value) {
        let frame = json!({"type": "telegram_update", "update": update}).to_string();
        self.shared.broadcast_raw(frame);
    }

    /// All currently known remote agents across connected Slave peers, each tagged with `"node"`.
    pub fn remote_agents(&self) -> Vec<Value> {
        let mut out = Vec::new();
        for (node, agents) in self.shared.remote_agents.lock().expect("remote agents").iter() {
            out.extend(with_node(agents.clone(), node));
        }
        out
    }

    /// All known conversations synced from connected Slave peers, paired with their node name.
    pub fn remote_known(&self) -> Vec<(String, crate::known::Known)> {
        let mut out = Vec::new();
        for (node, list) in self.shared.remote_known.lock().expect("remote known").iter() {
            for k in list {
                out.push((node.clone(), k.clone()));
            }
        }
        out
    }

    /// Sends an `agent_send` RPC from Master to a connected Slave peer and awaits its reply.
    pub fn send_to_remote(&self, to_node: &str, to: &str, from_name: &str, text: &str) -> Result<Value, String> {
        let req_id = uuid::Uuid::new_v4().to_string();
        let (tx, rx) = mpsc::sync_channel(1);
        self.shared.pending_rpc.lock().expect("pending rpc").insert(req_id.clone(), tx);
        let frame = json!({
            "type": "agent_send",
            "req_id": req_id,
            "from_node": self.shared.local_node,
            "from_name": from_name,
            "to_node": to_node,
            "to": to,
            "text": text,
        })
        .to_string();
        if !self.shared.send_to_peer_node(to_node, frame) {
            self.shared.pending_rpc.lock().expect("pending rpc").remove(&req_id);
            return Err(format!("node {to_node} is not connected"));
        }
        let result = match rx.recv_timeout(RPC_TIMEOUT) {
            Ok(res) => res,
            Err(_) => {
                self.shared.pending_rpc.lock().expect("pending rpc").remove(&req_id);
                Err(format!("timed out waiting for node {to_node} to deliver message"))
            }
        };
        result.map(|mut v| {
            if let Some(obj) = v.as_object_mut() {
                obj.insert("node".into(), json!(to_node));
            }
            v
        })
    }

    pub fn stop(&self) {
        if !self.shared.stopped.swap(true, Ordering::SeqCst) {
            self.shared.peers.lock().expect("hub peers").clear();
            self.shared.remote_agents.lock().expect("remote agents").clear();
            self.shared.remote_known.lock().expect("remote known").clear();
            self.shared.pending_rpc.lock().expect("pending rpc").clear();
            let wake = if self.addr.ip().is_unspecified() {
                SocketAddr::from(([127, 0, 0, 1], self.addr.port()))
            } else {
                self.addr
            };
            let _ = TcpStream::connect_timeout(&wake, Duration::from_millis(200));
        }
    }
}

impl Drop for HubServer {
    fn drop(&mut self) {
        self.stop();
    }
}

fn respond_http(mut stream: &TcpStream, status: &str, body: &str) -> std::io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 {status}\r\ncontent-type: text/plain\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    )
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok();
            if let Some(val) = hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(val);
                i += 3;
                continue;
            }
        } else if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn handle_bot_api_proxy(
    mut stream: TcpStream,
    method: &str,
    path: &str,
    query: &str,
    header: &dyn Fn(&str) -> Option<String>,
    upstream: &BotApiUpstream,
) -> std::io::Result<()> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(300)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(300)));

    if method == "GET" && path == "/bot-api/file" {
        let requested = query
            .split('&')
            .find_map(|kv| kv.split_once('=').filter(|(k, _)| *k == "path").map(|(_, v)| percent_decode(v)))
            .unwrap_or_default();
        if requested.is_empty() {
            return respond_http(&stream, "400 Bad Request", "missing path query parameter\n");
        }
        let Ok(canon_work) = std::fs::canonicalize(&upstream.work_dir) else {
            return respond_http(&stream, "500 Internal Server Error", "Master Bot API work dir missing\n");
        };
        let Ok(canon_file) = std::fs::canonicalize(&requested) else {
            return respond_http(&stream, "404 Not Found", "file not found\n");
        };
        if !canon_file.starts_with(&canon_work) || !canon_file.is_file() {
            return respond_http(&stream, "403 Forbidden", "path outside Bot API work directory\n");
        }
        let Ok(mut file) = std::fs::File::open(&canon_file) else {
            return respond_http(&stream, "404 Not Found", "could not open file\n");
        };
        let Ok(meta) = file.metadata() else {
            return respond_http(&stream, "500 Internal Server Error", "could not stat file\n");
        };
        write!(
            stream,
            "HTTP/1.1 200 OK\r\ncontent-type: application/octet-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
            meta.len()
        )?;
        let mut buf = [0u8; 64 * 1024];
        loop {
            let n = file.read(&mut buf)?;
            if n == 0 {
                break;
            }
            stream.write_all(&buf[..n])?;
        }
        stream.flush()?;
        return Ok(());
    }

    let bot_method = path.strip_prefix("/bot-api/").unwrap_or_default();
    if bot_method.is_empty() || bot_method.contains('/') || bot_method.contains("..") {
        return respond_http(&stream, "400 Bad Request", "invalid Bot API method\n");
    }
    let upstream_url = format!(
        "{}/bot{}/{bot_method}",
        upstream.base_url.trim_end_matches('/'),
        upstream.bot_token.expose()
    );
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .ip_family(ureq::config::IpFamily::Ipv4Only)
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_global(Some(Duration::from_secs(300)))
        .build()
        .into();

    let response = match method {
        "POST" => {
            let content_len: u64 = header("content-length").and_then(|v| v.parse().ok()).unwrap_or(0);
            let mut req = agent.post(&upstream_url);
            if let Some(ct) = header("content-type") {
                req = req.header("content-type", &ct);
            }
            if content_len > 0 {
                let mut limited = (&mut stream).take(content_len);
                req.send(ureq::SendBody::from_reader(&mut limited))
            } else {
                req.send_empty()
            }
        }
        "GET" => agent.get(&upstream_url).call(),
        _ => return respond_http(&stream, "405 Method Not Allowed", "only GET and POST are supported\n"),
    };

    let mut resp = match response {
        Ok(r) => r,
        Err(e) => {
            let msg = format!("upstream Bot API error: {}", e.to_string().replace(upstream.bot_token.expose(), "<token>"));
            return respond_http(&stream, "502 Bad Gateway", &msg);
        }
    };
    let status_code = resp.status().as_u16();
    let reason = resp.status().canonical_reason().unwrap_or("OK");
    let content_type = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("application/json")
        .to_string();
    let body = resp.body_mut().with_config().limit(16 * 1024 * 1024).read_to_vec().unwrap_or_default();
    write!(
        stream,
        "HTTP/1.1 {status_code} {reason}\r\ncontent-type: {content_type}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
        body.len()
    )?;
    stream.write_all(&body)?;
    stream.flush()
}

fn serve_peer(mut stream: TcpStream, expected_token: &str, shared: Arc<HubShared>, peer_id: u64) -> std::io::Result<()> {
    let _ = stream.set_nodelay(true);
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if stream.read(&mut byte)? == 0 || head.len() > 16 * 1024 {
            return Ok(());
        }
        head.push(byte[0]);
    }
    let text = String::from_utf8_lossy(&head);
    let request = text.split("\r\n").next().unwrap_or_default();
    let header = |name: &str| {
        text.split("\r\n")
            .skip(1)
            .find_map(|l| l.split_once(':').filter(|(k, _)| k.trim().eq_ignore_ascii_case(name)).map(|(_, v)| v.trim().to_string()))
    };
    let mut parts = request.split_whitespace();
    let method = parts.next().unwrap_or_default();
    let raw_target = parts.next().unwrap_or_default();
    let (path, query) = raw_target.split_once('?').unwrap_or((raw_target, ""));
    if path.starts_with("/bot-api/") {
        let bearer = header("authorization").and_then(|v| v.strip_prefix("Bearer ").map(|t| t.trim().to_string())).unwrap_or_default();
        if !eq_const_time(bearer.as_bytes(), expected_token.as_bytes()) {
            return respond_http(&stream, "401 Unauthorized", "invalid Telegram hub bearer token\n");
        }
        let Some(upstream) = shared.bot_api_upstream.lock().expect("bot_api_upstream").clone() else {
            return respond_http(&stream, "503 Service Unavailable", "local Bot API server is not active on Master\n");
        };
        return handle_bot_api_proxy(stream, method, path, query, &header, &upstream);
    }
    if method != "GET" || path != PATH {
        return respond_http(&stream, "404 Not Found", "Telegram hub WebSocket is at /telegram/hub\n");
    }
    let Some(ws_key) = header("sec-websocket-key") else {
        return respond_http(&stream, "400 Bad Request", "a WebSocket upgrade is expected\n");
    };
    let bearer = header("authorization").and_then(|v| v.strip_prefix("Bearer ").map(|t| t.trim().to_string())).unwrap_or_default();
    if !eq_const_time(bearer.as_bytes(), expected_token.as_bytes()) {
        return respond_http(&stream, "401 Unauthorized", "invalid Telegram hub bearer token\n");
    }

    let accept = ws::accept(&ws_key);
    write!(
        stream,
        "HTTP/1.1 101 Switching Protocols\r\nupgrade: websocket\r\nconnection: Upgrade\r\nsec-websocket-accept: {accept}\r\n\r\n"
    )?;
    stream.flush()?;

    let (tx, rx) = mpsc::sync_channel::<String>(PEER_QUEUE);
    shared.peers.lock().expect("hub peers").push(PeerConn { id: peer_id, node: None, tx });
    // Send current cluster roster immediately so the new peer sees Master's agents right away.
    shared.broadcast_mesh_agents();

    let _ = stream.set_read_timeout(Some(Duration::from_millis(50)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let mut last_ping = Instant::now();

    loop {
        if shared.stopped.load(Ordering::SeqCst) {
            let _ = stream.write_all(&ws::frame(0x8, &[]));
            break;
        }
        let mut closed = false;
        loop {
            match rx.try_recv() {
                Ok(msg) => {
                    if ws::send_text(&mut stream, &msg).is_err() {
                        closed = true;
                        break;
                    }
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    closed = true;
                    break;
                }
            }
        }
        if closed {
            break;
        }
        if last_ping.elapsed() >= PING_EVERY {
            if stream.write_all(&ws::frame(0x9, &[])).is_err() || stream.flush().is_err() {
                break;
            }
            last_ping = Instant::now();
        }
        match ws::read_message(&mut stream, MAX_FRAME_BYTES) {
            Ok(ws::Message::Text(text)) => shared.handle_peer_message(peer_id, &text),
            Ok(ws::Message::Close) => break,
            Ok(ws::Message::Ping(payload)) => {
                if stream.write_all(&ws::frame(0xA, &payload)).is_err() || stream.flush().is_err() {
                    break;
                }
            }
            Ok(ws::Message::Other) => {}
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
            Err(_) => break,
        }
    }

    let departed_node = {
        let mut peers = shared.peers.lock().expect("hub peers");
        let node = peers.iter().find(|p| p.id == peer_id).and_then(|p| p.node.clone());
        peers.retain(|p| p.id != peer_id);
        let still_present = node.as_ref().is_some_and(|n| peers.iter().any(|p| p.node.as_deref() == Some(n.as_str())));
        if still_present { None } else { node }
    };
    let meta_removed = shared.peer_meta.lock().expect("peer meta").remove(&peer_id).is_some();
    if let Some(node) = departed_node {
        shared.remote_agents.lock().expect("remote agents").remove(&node);
        shared.remote_known.lock().expect("remote known").remove(&node);
        shared.broadcast_mesh_agents();
    }
    if meta_removed {
        shared.rebuild_and_broadcast_topology();
    }
    Ok(())
}

/// Shared Slave Peer mesh state, held by `Channel` so `Daemon::remote_agents()` and
/// `Daemon::send_to_remote()` work symmetrically on Slaves.
pub struct PeerMesh {
    local_node: String,
    remote_agents: Mutex<BTreeMap<String, Vec<Value>>>,
    topology: Mutex<MeshTopology>,
    bot_api_proxy: Mutex<Option<String>>,
    outgoing: Mutex<Option<SyncSender<String>>>,
    pending_rpc: PendingRpc,
}

impl PeerMesh {
    pub fn new(local_node: String) -> Self {
        Self {
            local_node,
            remote_agents: Mutex::new(BTreeMap::new()),
            topology: Mutex::new(MeshTopology::default()),
            bot_api_proxy: Mutex::new(None),
            outgoing: Mutex::new(None),
            pending_rpc: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn bot_api_proxy_url(&self) -> Option<String> {
        self.bot_api_proxy.lock().expect("peer bot_api_proxy").clone()
    }

    pub fn set_bot_api_proxy_url(&self, url: Option<String>) {
        *self.bot_api_proxy.lock().expect("peer bot_api_proxy") = url;
    }

    pub fn topology(&self) -> MeshTopology {
        self.topology.lock().expect("peer topology").clone()
    }

    pub fn set_topology(&self, topo: MeshTopology) {
        *self.topology.lock().expect("peer topology") = topo;
    }

    pub fn remote_agents(&self) -> Vec<Value> {
        let mut out = Vec::new();
        for (node, agents) in self.remote_agents.lock().expect("peer remote agents").iter() {
            out.extend(with_node(agents.clone(), node));
        }
        out
    }

    pub fn send_to_remote(&self, to_node: &str, to: &str, from_name: &str, text: &str) -> Result<Value, String> {
        let out_tx = self.outgoing.lock().expect("peer outgoing").clone().ok_or_else(|| "not connected to Master hub".to_string())?;
        let req_id = uuid::Uuid::new_v4().to_string();
        let (tx, rx) = mpsc::sync_channel(1);
        self.pending_rpc.lock().expect("peer pending rpc").insert(req_id.clone(), tx);
        let frame = json!({
            "type": "agent_send",
            "req_id": req_id,
            "from_node": self.local_node,
            "from_name": from_name,
            "to_node": to_node,
            "to": to,
            "text": text,
        })
        .to_string();
        if out_tx.try_send(frame).is_err() {
            self.pending_rpc.lock().expect("peer pending rpc").remove(&req_id);
            return Err("Master hub send queue is full or disconnected".to_string());
        }
        let result = match rx.recv_timeout(RPC_TIMEOUT) {
            Ok(res) => res,
            Err(_) => {
                self.pending_rpc.lock().expect("peer pending rpc").remove(&req_id);
                Err(format!("timed out waiting for node {to_node} to deliver message"))
            }
        };
        result.map(|mut v| {
            if let Some(obj) = v.as_object_mut() {
                obj.insert("node".into(), json!(to_node));
            }
            v
        })
    }

    fn set_disconnected(&self) {
        *self.outgoing.lock().expect("peer outgoing") = None;
        *self.bot_api_proxy.lock().expect("peer bot_api_proxy") = None;
        self.remote_agents.lock().expect("peer remote agents").clear();
        for (_, tx) in self.pending_rpc.lock().expect("peer pending rpc").drain() {
            let _ = tx.try_send(Err("Master hub connection lost".to_string()));
        }
    }
}

fn set_ws_timeout(ws: &tungstenite::WebSocket<tungstenite::stream::MaybeTlsStream<TcpStream>>, timeout: Duration) {
    let _ = match ws.get_ref() {
        tungstenite::stream::MaybeTlsStream::Plain(s) => s.set_read_timeout(Some(timeout)),
        tungstenite::stream::MaybeTlsStream::Rustls(s) => s.sock.set_read_timeout(Some(timeout)),
        _ => Ok(()),
    };
}

fn connect_ws_timeout(url: &str, auth: &str, timeout: Duration) -> Result<tungstenite::WebSocket<tungstenite::stream::MaybeTlsStream<TcpStream>>, String> {
    use std::net::ToSocketAddrs;
    use tungstenite::client::IntoClientRequest;
    // Fast TCP connect with explicit timeout so dead LAN peers fail in ~2s instead of OS TCP SYN timeout (~60s).
    let stripped = url
        .strip_prefix("ws://")
        .or_else(|| url.strip_prefix("wss://"))
        .unwrap_or(url);
    let host_port = stripped.split('/').next().unwrap_or(stripped);
    let addr = host_port
        .to_socket_addrs()
        .map_err(|e| format!("resolving {host_port}: {e}"))?
        .next()
        .ok_or_else(|| format!("no address for {host_port}"))?;
    let tcp = TcpStream::connect_timeout(&addr, timeout).map_err(|e| e.to_string())?;
    let _ = tcp.set_read_timeout(Some(timeout));
    let _ = tcp.set_write_timeout(Some(timeout));
    let _ = tcp.set_nodelay(true);
    let mut request = url.into_client_request().map_err(|e| e.to_string())?;
    if let Ok(val) = format!("Bearer {auth}").parse() {
        request.headers_mut().insert("authorization", val);
    }
    let stream = tungstenite::stream::MaybeTlsStream::Plain(tcp);
    let (sock, _) = tungstenite::client(request, stream).map_err(|e| e.to_string())?;
    Ok(sock)
}

/// Returns `true` if a live, authenticated Master Hub answers on `url` within `timeout`.
pub fn probe_hub(url: &str, bot_token: &Secret, timeout: Duration) -> bool {
    let auth = hub_auth_token(bot_token.expose());
    match connect_ws_timeout(url, &auth, timeout) {
        Ok(mut sock) => {
            let _ = sock.close(None);
            true
        }
        Err(_) => false,
    }
}

/// Sends a graceful `step_down` control frame to an active Master Hub so it yields and reconnects
/// as a Slave to `new_master` (CON-241).
pub fn send_step_down(url: &str, bot_token: &Secret, new_master: &MeshPeer, timeout: Duration) -> bool {
    let auth = hub_auth_token(bot_token.expose());
    let Ok(mut sock) = connect_ws_timeout(url, &auth, timeout) else {
        return false;
    };
    let frame = json!({"type": "step_down", "new_master": new_master}).to_string();
    let ok = sock.send(tungstenite::Message::text(frame)).is_ok() && sock.flush().is_ok();
    let _ = sock.close(None);
    ok
}

/// Slave peer loop with deterministic Master failover (CON-239, CON-240, CON-241):
/// connects to `url`, syncs agents/known/`advertise_url`/`started_at_ms`, persists `mesh_topology`,
/// and when the Master is unreachable beyond `failover.grace_retries`, deterministically elects
/// either a surviving peer (`SwitchMaster`) or self (`PromoteToMaster`).
#[allow(clippy::too_many_arguments)]
pub fn run_peer_loop_with_failover(
    url: &str,
    bot_token: &Secret,
    connected: &AtomicBool,
    mesh: &Arc<PeerMesh>,
    failover: &FailoverConfig,
    list_agents: ListAgentsFn,
    list_known: ListKnownFn,
    deliver: DeliverFn,
    keep_running: impl Fn() -> bool,
    mut on_idle: impl FnMut(),
    mut on_update: impl FnMut(Value),
    mut on_error: impl FnMut(Option<String>),
) -> PeerOutcome {
    let auth = hub_auth_token(bot_token.expose());
    let mut consecutive_failures: u32 = 0;

    while keep_running() {
        on_idle();
        let mut socket = match connect_ws_timeout(url, &auth, failover.probe_timeout) {
            Ok(sock) => sock,
            Err(e) => {
                connected.store(false, Ordering::SeqCst);
                mesh.set_disconnected();
                consecutive_failures = consecutive_failures.saturating_add(1);
                on_error(Some(format!("Telegram hub at {url} unreachable: {e}")));
                if consecutive_failures > failover.grace_retries {
                    // Deterministic failover election across the sorted peer list.
                    let topo = mesh.topology();
                    let mut candidates = topo.peers.clone();
                    sort_failover_peers(&mut candidates);
                    for candidate in &candidates {
                        if !keep_running() {
                            return PeerOutcome::Stopped;
                        }
                        if candidate.node.eq_ignore_ascii_case(&mesh.local_node) {
                            return PeerOutcome::PromoteToMaster { epoch: topo.epoch.saturating_add(1) };
                        }
                        // Give higher-priority candidate a brief window to bind HubServer.
                        sleep_while(failover.candidate_stagger, &keep_running);
                        if !keep_running() {
                            return PeerOutcome::Stopped;
                        }
                        if probe_hub(&candidate.url, bot_token, failover.probe_timeout) {
                            return PeerOutcome::SwitchMaster {
                                url: candidate.url.clone(),
                                epoch: topo.epoch.saturating_add(1),
                            };
                        }
                    }
                    // Sole survivor or no other candidate answered: promote self to Master.
                    return PeerOutcome::PromoteToMaster { epoch: topo.epoch.saturating_add(1) };
                }
                sleep_while(failover.retry_delay, &keep_running);
                continue;
            }
        };
        set_ws_timeout(&socket, Duration::from_millis(50));
        let (out_tx, out_rx) = mpsc::sync_channel::<String>(PEER_QUEUE);
        *mesh.outgoing.lock().expect("peer outgoing") = Some(out_tx.clone());
        connected.store(true, Ordering::SeqCst);
        on_error(None);
        consecutive_failures = 0;

        // Immediately push our local agent roster, known conversations, and failover endpoint.
        let mut last_agents = (list_agents)();
        let mut last_known = (list_known)();
        let _ = out_tx.try_send(
            json!({
                "type": "agents_sync",
                "node": mesh.local_node,
                "agents": last_agents,
                "known": last_known,
                "advertise_url": failover.advertise_url,
                "started_at_ms": failover.started_at_ms,
            })
            .to_string(),
        );
        let mut last_sync = Instant::now();

        while keep_running() {
            on_idle();
            if last_sync.elapsed() >= SYNC_EVERY {
                let current = (list_agents)();
                let current_known = (list_known)();
                if current != last_agents || current_known != last_known {
                    last_agents = current;
                    last_known = current_known;
                    let _ = out_tx.try_send(
                        json!({
                            "type": "agents_sync",
                            "node": mesh.local_node,
                            "agents": last_agents,
                            "known": last_known,
                            "advertise_url": failover.advertise_url,
                            "started_at_ms": failover.started_at_ms,
                        })
                        .to_string(),
                    );
                }
                last_sync = Instant::now();
            }
            let mut send_failed = false;
            loop {
                match out_rx.try_recv() {
                    Ok(frame) => {
                        if socket.send(tungstenite::Message::text(frame)).is_err() {
                            send_failed = true;
                            break;
                        }
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        send_failed = true;
                        break;
                    }
                }
            }
            if send_failed {
                break;
            }
            match socket.read() {
                Ok(tungstenite::Message::Text(text)) => {
                    if let Ok(msg) = serde_json::from_str::<Value>(text.as_str()) {
                        match msg["type"].as_str() {
                            Some("telegram_update") => on_update(msg["update"].clone()),
                            Some("mesh_agents") => {
                                if let Some(nodes) = msg["nodes"].as_object() {
                                    let mut remote = mesh.remote_agents.lock().expect("peer remote agents");
                                    remote.clear();
                                    for (node, list) in nodes {
                                        if !node.eq_ignore_ascii_case(&mesh.local_node) {
                                            remote.insert(node.clone(), list.as_array().cloned().unwrap_or_default());
                                        }
                                    }
                                }
                            }
                            Some("mesh_topology") => {
                                let epoch = msg["epoch"].as_u64().unwrap_or(0);
                                let master = msg.get("master").and_then(|v| serde_json::from_value::<MeshPeer>(v.clone()).ok());
                                let mut peers: Vec<MeshPeer> = msg
                                    .get("peers")
                                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                                    .unwrap_or_default();
                                sort_failover_peers(&mut peers);
                                let topo = MeshTopology { epoch, master, peers };
                                mesh.set_topology(topo.clone());
                                let proxy_url = if msg["bot_api_proxy"].as_bool() == Some(true) {
                                    ws_to_bot_api_proxy_url(url)
                                } else {
                                    None
                                };
                                mesh.set_bot_api_proxy_url(proxy_url);
                                if let Some(dir) = &failover.data_dir {
                                    save_topology(dir, &topo);
                                }
                            }
                            Some("agent_send") => {
                                let req_id = msg["req_id"].as_str().unwrap_or_default().to_string();
                                let from_node = msg["from_node"].as_str().unwrap_or("master").to_string();
                                let from_name = msg["from_name"].as_str().unwrap_or("agent").to_string();
                                let to = msg["to"].as_str().unwrap_or_default().to_string();
                                let body = msg["text"].as_str().unwrap_or_default().to_string();
                                let deliver = deliver.clone();
                                let reply_tx = out_tx.clone();
                                std::thread::spawn(move || {
                                    let from_label = format!("{from_name}@{from_node}");
                                    let reply = match (deliver)(&to, &from_label, &body) {
                                        Ok(val) => json!({
                                            "type": "agent_send_result",
                                            "req_id": req_id,
                                            "ok": true,
                                            "delivered_to": val["delivered_to"],
                                            "queued": val["queued"],
                                        }),
                                        Err(why) => json!({
                                            "type": "agent_send_result",
                                            "req_id": req_id,
                                            "ok": false,
                                            "error": why,
                                        }),
                                    };
                                    let _ = reply_tx.try_send(reply.to_string());
                                });
                            }
                            Some("agent_send_result") => {
                                if let Some(req_id) = msg["req_id"].as_str()
                                    && let Some(tx) = mesh.pending_rpc.lock().expect("peer pending rpc").remove(req_id)
                                {
                                    let _ = tx.try_send(parse_send_result(&msg));
                                }
                            }
                            None if msg.get("update_id").is_some() => on_update(msg),
                            _ => {}
                        }
                    }
                }
                Ok(tungstenite::Message::Ping(payload)) => {
                    let _ = socket.send(tungstenite::Message::Pong(payload));
                }
                Ok(tungstenite::Message::Close(_)) => break,
                Ok(_) => {}
                Err(tungstenite::Error::Io(e)) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {
                    let _ = socket.flush();
                }
                Err(e) => {
                    on_error(Some(format!("Telegram hub connection lost: {e}")));
                    break;
                }
            }
        }
        connected.store(false, Ordering::SeqCst);
        mesh.set_disconnected();
        let _ = socket.close(None);
        if keep_running() {
            sleep_while(failover.retry_delay, &keep_running);
        }
    }
    connected.store(false, Ordering::SeqCst);
    mesh.set_disconnected();
    PeerOutcome::Stopped
}

fn sleep_while(duration: Duration, keep_running: &impl Fn() -> bool) {
    let end = Instant::now() + duration;
    while keep_running() && Instant::now() < end {
        let rem = end.saturating_duration_since(Instant::now());
        std::thread::sleep(rem.min(Duration::from_millis(100)));
    }
}

/// Resolves a remote `agent_send` target (`to`) against `remote_agents` (CON-240):
/// supports explicit `node:target` / `target@node`, or unique remote session id / nick match.
pub fn resolve_remote_target(to: &str, remote_agents: &[Value]) -> Result<(String, String), String> {
    let known_nodes: Vec<&str> = remote_agents.iter().filter_map(|a| a["node"].as_str()).collect();
    // Explicit `node:target`
    if let Some((left, right)) = to.split_once(':')
        && !right.is_empty()
        && let Some(&node) = known_nodes.iter().find(|n| n.eq_ignore_ascii_case(left))
    {
        return Ok((node.to_string(), right.to_string()));
    }
    // Explicit `target@node`
    if let Some((left, right)) = to.rsplit_once('@')
        && !left.is_empty()
        && let Some(&node) = known_nodes.iter().find(|n| n.eq_ignore_ascii_case(right))
    {
        return Ok((node.to_string(), left.to_string()));
    }
    // Exact session id match across remote nodes
    let id_matches: Vec<(&str, &str)> = remote_agents
        .iter()
        .filter_map(|a| Some((a["node"].as_str()?, a["id"].as_str()?)))
        .filter(|(_, id)| *id == to)
        .collect();
    if id_matches.len() == 1 {
        return Ok((id_matches[0].0.to_string(), id_matches[0].1.to_string()));
    }
    // Case-insensitive nick match across remote nodes
    let nick_matches: Vec<(&str, &str)> = remote_agents
        .iter()
        .filter_map(|a| Some((a["node"].as_str()?, a["id"].as_str()?, a["nick"].as_str()?)))
        .filter(|(_, _, nick)| nick.eq_ignore_ascii_case(to))
        .map(|(node, id, _)| (node, id))
        .collect();
    match nick_matches.as_slice() {
        [] => Err(format!("no open conversation goes by {to}: agent_list shows who is here")),
        [(node, id)] => Ok(((*node).to_string(), (*id).to_string())),
        many => Err(format!(
            "several remote agents go by {to}, so send by node:id: {}",
            many.iter().map(|(n, id)| format!("{n}:{id}")).collect::<Vec<_>>().join(", ")
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noop_list() -> ListAgentsFn {
        Arc::new(Vec::new)
    }

    fn noop_deliver() -> DeliverFn {
        Arc::new(|_, _, _| Err("noop".into()))
    }

    #[test]
    fn auth_token_is_deterministic_and_rejects_wrong_bearer_with_401() {
        let token = Secret::new("123456:TESTTOKEN");
        let a = hub_auth_token(token.expose());
        let b = hub_auth_token(token.expose());
        assert_eq!(a, b);
        assert_eq!(a.len(), 64);
        assert_ne!(a, hub_auth_token("123456:OTHER"));

        let hub = HubServer::start("127.0.0.1:0", &token, "linux".into(), noop_list(), noop_deliver()).unwrap();
        let url = format!("ws://127.0.0.1:{}{PATH}", hub.port());

        // Wrong token must be rejected with HTTP 401.
        use tungstenite::client::IntoClientRequest;
        let mut bad_req = url.as_str().into_client_request().unwrap();
        bad_req.headers_mut().insert("authorization", "Bearer wrong".parse().unwrap());
        let err = tungstenite::connect(bad_req).unwrap_err();
        match err {
            tungstenite::Error::Http(resp) => assert_eq!(resp.status().as_u16(), 401),
            other => panic!("expected HTTP 401, got {other:?}"),
        }

        // Valid token connects and receives broadcast updates immediately.
        let mut good_req = url.as_str().into_client_request().unwrap();
        good_req.headers_mut().insert("authorization", format!("Bearer {a}").parse().unwrap());
        let (mut ws, _) = tungstenite::connect(good_req).unwrap();
        let start = Instant::now();
        while hub.peer_count() != 1 && start.elapsed() < Duration::from_secs(2) {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(hub.peer_count(), 1);

        hub.broadcast(&json!({"update_id": 77, "message": {"text": "ping"}}));
        let parsed = loop {
            let msg = ws.read().unwrap();
            let text = msg.into_text().unwrap();
            let v: Value = serde_json::from_str(text.as_str()).unwrap();
            if v["type"] == "telegram_update" {
                break v["update"].clone();
            }
        };
        assert_eq!(parsed["update_id"], 77);
        assert_eq!(parsed["message"]["text"], "ping");
    }

    #[test]
    fn remote_target_parsing_handles_qualified_bare_and_ambiguous_names() {
        let remote = vec![
            json!({"node": "windows", "id": "s-skyrim", "nick": "skyrim"}),
            json!({"node": "windows", "id": "s-dup-1", "nick": "helper"}),
            json!({"node": "mac", "id": "s-dup-2", "nick": "helper"}),
        ];
        assert_eq!(resolve_remote_target("windows:skyrim", &remote).unwrap(), ("windows".into(), "skyrim".into()));
        assert_eq!(resolve_remote_target("skyrim@windows", &remote).unwrap(), ("windows".into(), "skyrim".into()));
        assert_eq!(resolve_remote_target("SKYRIM", &remote).unwrap(), ("windows".into(), "s-skyrim".into()));
        assert_eq!(resolve_remote_target("s-dup-2", &remote).unwrap(), ("mac".into(), "s-dup-2".into()));
        let err = resolve_remote_target("helper", &remote).unwrap_err();
        assert!(err.contains("windows:s-dup-1") && err.contains("mac:s-dup-2"), "{err}");
    }

    fn fast_failover(advertise_url: String, started_at_ms: u64, data_dir: Option<PathBuf>) -> FailoverConfig {
        FailoverConfig {
            advertise_url,
            started_at_ms,
            data_dir,
            grace_retries: 1,
            retry_delay: Duration::from_millis(60),
            candidate_stagger: Duration::from_millis(250),
            probe_timeout: Duration::from_millis(400),
        }
    }

    fn free_loopback_port() -> u16 {
        TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
    }

    /// CON-241 test 1: 3-node failover — Master + Slave A (older) + Slave B (newer).
    /// When Master stops, Slave B (highest started_at_ms) promotes to Master, Slave A switches to
    /// Slave B, and both exchange `telegram_update` and `agent_send`.
    #[test]
    fn three_node_failover_promotes_newest_slave_and_reconnects_sibling() {
        let token = Secret::new("999:FAILOVER");
        let master = HubServer::start_with_topology(
            "127.0.0.1:0",
            &token,
            "linux".into(),
            String::new(),
            1_000,
            1,
            None,
            noop_list(),
            noop_deliver(),
        )
        .unwrap();
        let master_url = format!("ws://127.0.0.1:{}{PATH}", master.port());

        let port_a = free_loopback_port();
        let port_b = free_loopback_port();
        let url_a = format!("ws://127.0.0.1:{port_a}{PATH}");
        let url_b = format!("ws://127.0.0.1:{port_b}{PATH}");

        let mesh_a = Arc::new(PeerMesh::new("win-old".into()));
        let mesh_b = Arc::new(PeerMesh::new("win-new".into()));
        let conn_a = Arc::new(AtomicBool::new(false));
        let conn_b = Arc::new(AtomicBool::new(false));
        let stop = Arc::new(AtomicBool::new(false));

        let received_a = Arc::new(Mutex::new(Vec::<Value>::new()));
        let delivered_b = Arc::new(Mutex::new(Vec::<String>::new()));

        // Thread for Slave B (newer: started_at_ms = 3_000) -> promotes to Master on failover.
        let tok_b = token.clone();
        let mesh_b_t = mesh_b.clone();
        let conn_b_t = conn_b.clone();
        let stop_b = stop.clone();
        let murl_b = master_url.clone();
        let url_b_t = url_b.clone();
        let del_b = delivered_b.clone();
        let handle_b = std::thread::spawn(move || {
            let cfg = fast_failover(url_b_t.clone(), 3_000, None);
            let outcome = run_peer_loop_with_failover(
                &murl_b,
                &tok_b,
                &conn_b_t,
                &mesh_b_t,
                &cfg,
                noop_list(),
                Arc::new(Vec::new),
                noop_deliver(),
                || !stop_b.load(Ordering::SeqCst),
                || {},
                |_| {},
                |_| {},
            );
            assert!(matches!(outcome, PeerOutcome::PromoteToMaster { .. }), "newest slave must promote, got {outcome:?}");
            let PeerOutcome::PromoteToMaster { epoch } = outcome else { unreachable!() };
            let new_master = HubServer::start_with_topology(
                &format!("127.0.0.1:{port_b}"),
                &tok_b,
                "win-new".into(),
                url_b_t,
                3_000,
                epoch,
                None,
                Arc::new(|| vec![json!({"id": "s-b", "nick": "agent-b"})]),
                Arc::new(move |to, from, text| {
                    del_b.lock().unwrap().push(format!("{from}->{to}:{text}"));
                    Ok(json!({"delivered_to": to, "queued": false}))
                }),
            )
            .unwrap();
            // Wait for Slave A to reconnect, then fan out a Telegram update.
            let deadline = Instant::now() + Duration::from_secs(4);
            while new_master.peer_count() == 0 && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
            assert_eq!(new_master.peer_count(), 1, "older slave must reconnect to promoted master");
            new_master.broadcast(&json!({"update_id": 505, "message": {"text": "after-failover"}}));
            while !stop_b.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(20));
            }
            new_master.stop();
        });

        // Thread for Slave A (older: started_at_ms = 2_000) -> switches to Slave B on failover.
        let tok_a = token.clone();
        let mesh_a_t = mesh_a.clone();
        let conn_a_t = conn_a.clone();
        let stop_a = stop.clone();
        let murl_a = master_url.clone();
        let rec_a = received_a.clone();
        let handle_a = std::thread::spawn(move || {
            let cfg = fast_failover(url_a, 2_000, None);
            let outcome = run_peer_loop_with_failover(
                &murl_a,
                &tok_a,
                &conn_a_t,
                &mesh_a_t,
                &cfg,
                noop_list(),
                Arc::new(Vec::new),
                noop_deliver(),
                || !stop_a.load(Ordering::SeqCst),
                || {},
                |_| {},
                |_| {},
            );
            assert_eq!(outcome, PeerOutcome::SwitchMaster { url: url_b.clone(), epoch: 2 });
            // Reconnect to the newly promoted Master (Slave B) and receive update + send agent RPC.
            let _ = run_peer_loop_with_failover(
                &url_b,
                &tok_a,
                &conn_a_t,
                &mesh_a_t,
                &cfg,
                noop_list(),
                Arc::new(Vec::new),
                noop_deliver(),
                || !stop_a.load(Ordering::SeqCst),
                || {},
                move |u| rec_a.lock().unwrap().push(u),
                |_| {},
            );
        });

        // Wait until both slaves are connected and have received mesh_topology with 2 peers.
        let deadline = Instant::now() + Duration::from_secs(4);
        while (master.peer_count() < 2 || mesh_a.topology().peers.len() < 2 || mesh_b.topology().peers.len() < 2)
            && Instant::now() < deadline
        {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(master.peer_count(), 2);
        assert_eq!(mesh_a.topology().peers[0].node, "win-new");
        assert_eq!(mesh_b.topology().peers[0].node, "win-new");

        // Kill Master!
        master.stop();

        // Wait until Slave A receives the post-failover Telegram update from Slave B.
        let deadline = Instant::now() + Duration::from_secs(5);
        while received_a.lock().unwrap().is_empty() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(received_a.lock().unwrap()[0]["update_id"], 505);

        // Verify cross-machine agent_send works through the newly promoted Master.
        let res = mesh_a.send_to_remote("win-new", "agent-b", "agent-a", "hello-new-master").unwrap();
        assert_eq!(res["delivered_to"], "agent-b");
        assert_eq!(delivered_b.lock().unwrap().as_slice(), &["agent-a@win-old->agent-b:hello-new-master"]);

        stop.store(true, Ordering::SeqCst);
        handle_a.join().unwrap();
        handle_b.join().unwrap();
    }

    /// CON-241 test 2: Cold-start auto-promotion when configured Master is unreachable (e.g. Windows
    /// opens while Linux Master is powered off).
    #[test]
    fn cold_start_with_unreachable_master_auto_promotes() {
        let token = Secret::new("999:COLDSTART");
        let dead_port = free_loopback_port();
        let dead_url = format!("ws://127.0.0.1:{dead_port}{PATH}");
        let mesh = Arc::new(PeerMesh::new("windows".into()));
        let conn = Arc::new(AtomicBool::new(false));
        let cfg = fast_failover(format!("ws://127.0.0.1:{}{PATH}", free_loopback_port()), 5_000, None);

        let outcome = run_peer_loop_with_failover(
            &dead_url,
            &token,
            &conn,
            &mesh,
            &cfg,
            noop_list(),
            Arc::new(Vec::new),
            noop_deliver(),
            || true,
            || {},
            |_| {},
            |_| {},
        );
        assert_eq!(outcome, PeerOutcome::PromoteToMaster { epoch: 1 });
    }

    /// CON-241 test 3: Sticky-master probe + graceful `step_down` handover when `--master` takes over.
    #[test]
    fn sticky_master_probe_and_graceful_step_down() {
        let token = Secret::new("999:STEPDOWN");
        let dir = tempfile::tempdir().unwrap();
        let win_master = HubServer::start_with_topology(
            "127.0.0.1:0",
            &token,
            "windows".into(),
            String::new(),
            5_000,
            2,
            Some(dir.path().to_path_buf()),
            noop_list(),
            noop_deliver(),
        )
        .unwrap();
        let win_url = format!("ws://127.0.0.1:{}{PATH}", win_master.port());

        // Returning Linux node probes Windows and sees a live Master (Sticky Master).
        assert!(probe_hub(&win_url, &token, Duration::from_secs(1)));
        let persisted = load_topology(dir.path());
        assert_eq!(persisted.master.as_ref().map(|m| m.node.as_str()), Some("windows"));

        // Explicit `--master` sends `step_down` so Windows yields cleanly.
        let new_master = MeshPeer {
            node: "linux".into(),
            url: format!("ws://127.0.0.1:{}{PATH}", free_loopback_port()),
            started_at_ms: 9_000,
        };
        assert!(send_step_down(&win_url, &token, &new_master, Duration::from_secs(1)));

        let deadline = Instant::now() + Duration::from_secs(2);
        while win_master.step_down_target().is_none() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(win_master.step_down_target(), Some(new_master));
    }
}
