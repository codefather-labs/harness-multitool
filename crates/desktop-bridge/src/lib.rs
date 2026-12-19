//! Pure-Rust IPC bridge for **Harness Ultimatool** (`apps/ultimatool`, CON-243).
//!
//! Keeps 100% of daemon communication, Native Project Dashboard aggregation, Knowledge Graph
//! queries, Message Hooks CRUD, Protocol discovery, and the env-gated debug router
//! (`MULTITOOL_DEBUG_MODE=1`) in a GTK/WebKit-free workspace crate so every command is unit- and
//! integration-tested against a real loopback `harness_daemon::Daemon` on any host.

use std::io::{Read, Seek, SeekFrom, Write};
use std::net::{SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use harness_api::JournalFilter;
use harness_daemon::client::Client;
use harness_daemon::memory::{Call, Request};
use harness_session::message_hooks::{HookEventKind, HookPlaces, HookScope, MessageHook, validate_name};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Target context passed by the Harness Ultimatool frontend to bridge commands.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BridgeContext {
    pub data_dir: PathBuf,
    pub root: PathBuf,
    #[serde(default)]
    pub session_id: Option<String>,
}

/// Request payload for creating/updating a message hook from the desktop UI (CON-242).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateHookRequest {
    pub name: String,
    pub event: String,
    pub scope: String,
    #[serde(default)]
    pub protocol: Option<String>,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub continue_turn: bool,
}

fn hook_places(ctx: &BridgeContext) -> HookPlaces {
    let sid = ctx.session_id.clone();
    HookPlaces::from_env(
        &|name| std::env::var(name).ok(),
        &ctx.root.to_string_lossy(),
        ctx.data_dir.clone(),
        None,
        Arc::new(move || sid.clone()),
    )
}

fn memory_call(client: &Client, root: &Path, call: Call) -> Result<Value, String> {
    let req = Request {
        root: root.to_string_lossy().into_owned(),
        owner: "ultimatool".to_string(),
        call,
        window: None,
        tab: None,
    };
    client.memory(&req).map_err(|e| format!("{e:?}"))
}

/// Live daemon status + Telegram/Failover Mesh topology (CON-241).
pub fn daemon_status(data_dir: &Path) -> Value {
    let Some(client) = Client::find(data_dir) else {
        return json!({
            "connected": false,
            "error": "multitool-daemon is not running"
        });
    };
    match client.stats() {
        Ok(stats) => json!({
            "connected": true,
            "port": client.port(),
            "pid": stats["pid"],
            "telegram": stats["telegram"],
            "conversations": stats["conversations"],
            "stats": stats,
        }),
        Err(err) => json!({
            "connected": false,
            "port": client.port(),
            "error": err,
        }),
    }
}

/// Aggregates all data for the **Built-In Native Project Dashboard** (CON-243, no external Chrome tab).
pub fn project_dashboard_snapshot(ctx: &BridgeContext) -> Value {
    let daemon = daemon_status(&ctx.data_dir);
    let Some(client) = Client::find(&ctx.data_dir) else {
        return json!({
            "connected": false,
            "root": ctx.root,
            "daemon": daemon,
            "kpis": { "open_todos": 0, "verified_count": 0, "maps_count": 0, "active_monitors": 0 },
            "kanban": { "pending": [], "in_progress": [], "verified": [] },
            "maps": [],
            "monitors": [],
            "recent_journal": [],
        });
    };

    let journal_entries = memory_call(
        &client,
        &ctx.root,
        Call::JournalList {
            filter: JournalFilter {
                category: None,
                flags: Vec::new(),
                open: None,
                limit: 60,
            },
        },
    )
    .ok()
    .and_then(|v| v.as_array().cloned())
    .unwrap_or_default();

    let mut pending = Vec::new();
    let mut in_progress = Vec::new();
    let mut verified = Vec::new();
    for entry in &journal_entries {
        let flags: Vec<&str> = entry["flags"]
            .as_array()
            .map(|a| a.iter().filter_map(|v| v.as_str()).collect())
            .unwrap_or_default();
        let is_open = entry["open"].as_bool().unwrap_or(false);
        if flags.contains(&"verified") {
            verified.push(entry.clone());
        } else if is_open && flags.contains(&"todo") {
            if entry["status"].as_str() == Some("in_progress") {
                in_progress.push(entry.clone());
            } else {
                pending.push(entry.clone());
            }
        }
    }

    let maps = memory_call(&client, &ctx.root, Call::MapList)
        .ok()
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default();

    let monitors = client
        .monitor_list(None)
        .ok()
        .and_then(|v| v["monitors"].as_array().cloned())
        .unwrap_or_default();

    let verifier_gate = verifier_gate_status(ctx);
    json!({
        "connected": true,
        "root": ctx.root,
        "daemon": daemon,
        "verifier_gate": verifier_gate,
        "kpis": {
            "open_todos": pending.len() + in_progress.len(),
            "verified_count": verified.len(),
            "maps_count": maps.len(),
            "active_monitors": monitors.iter().filter(|m| m["status"] == "running").count(),
        },
        "kanban": {
            "pending": pending,
            "in_progress": in_progress,
            "verified": verified,
        },
        "maps": maps,
        "monitors": monitors,
        "recent_journal": journal_entries,
    })
}

/// Queries the Knowledge Graph (maps list, optional active map nodes/edges, and synonym journal search).
pub fn graph_snapshot(ctx: &BridgeContext, map_id: Option<u64>, query: Option<&str>, also: Vec<String>) -> Value {
    let Some(client) = Client::find(&ctx.data_dir) else {
        return json!({ "connected": false, "maps": [], "active_map": null, "journal_hits": [] });
    };
    let maps = memory_call(&client, &ctx.root, Call::MapList)
        .ok()
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default();
    let target_id = map_id.or_else(|| maps.first().and_then(|m| m["id"].as_u64()));
    let active_map = target_id.and_then(|id| memory_call(&client, &ctx.root, Call::MapRead { map: id }).ok());
    let journal_hits = match query.map(str::trim).filter(|q| !q.is_empty()) {
        Some(q) => memory_call(&client, &ctx.root, Call::JournalSearch { query: q.to_string(), also })
            .ok()
            .and_then(|v| v["entries"].as_array().cloned().or_else(|| v.as_array().cloned()))
            .unwrap_or_default(),
        None => Vec::new(),
    };
    json!({
        "connected": true,
        "maps": maps,
        "active_map": active_map,
        "journal_hits": journal_hits,
    })
}

/// Lists all active behavioral-protocol and text-instruction message hooks (CON-242).
pub fn hooks_list(ctx: &BridgeContext) -> Value {
    let places = hook_places(ctx);
    let items: Vec<Value> = places
        .load_all()
        .into_iter()
        .map(|(scope, h)| {
            json!({
                "name": h.name,
                "scope": scope.as_str(),
                "event": h.event.as_str(),
                "protocol": h.protocol,
                "text": h.text,
                "continue_turn": h.continue_turn,
            })
        })
        .collect();
    json!({ "hooks": items })
}

/// Creates or updates a message hook in `session`, `project`, or `global` scope (CON-242).
pub fn hooks_create(ctx: &BridgeContext, req: CreateHookRequest) -> Result<Value, String> {
    let name = validate_name(&req.name)?;
    let event = HookEventKind::parse(&req.event)?;
    let scope = HookScope::parse(&req.scope)?;
    let protocol = req.protocol.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let text = req.text.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    if protocol.is_none() && text.is_none() {
        return Err("provide at least one of protocol or text".to_string());
    }
    let places = hook_places(ctx);
    let mut hooks = places.load_scope(scope);
    let entry = MessageHook {
        name: name.clone(),
        event,
        protocol,
        text,
        continue_turn: req.continue_turn && event == HookEventKind::PostMessage,
    };
    if let Some(slot) = hooks.iter_mut().find(|h| h.name == name) {
        *slot = entry;
    } else {
        hooks.push(entry);
    }
    let path = places.save_scope(scope, &hooks)?;
    Ok(json!({ "ok": true, "path": path, "hooks": hooks_list(ctx)["hooks"] }))
}

/// Deletes a named message hook from `session`, `project`, or `global` scope (CON-242).
pub fn hooks_delete(ctx: &BridgeContext, name: &str, scope_raw: &str) -> Result<Value, String> {
    let name = validate_name(name)?;
    let scope = HookScope::parse(scope_raw)?;
    let places = hook_places(ctx);
    let mut hooks = places.load_scope(scope);
    let before = hooks.len();
    hooks.retain(|h| h.name != name);
    if hooks.len() == before {
        return Err(format!("no hook named {name:?} in {} scope", scope.as_str()));
    }
    let path = places.save_scope(scope, &hooks)?;
    Ok(json!({ "ok": true, "path": path, "hooks": hooks_list(ctx)["hooks"] }))
}

/// Lists available behavioral protocols across project, user, and built-in sources (CON-223).
pub fn protocols_list(ctx: &BridgeContext) -> Value {
    let places = harness_session::protocols::Places::from_env(&|k| std::env::var(k).ok(), &ctx.root.to_string_lossy(), None);
    let list = harness_session::protocols::list_with_remote(&ctx.root.to_string_lossy(), places.users.as_deref(), None);
    json!({ "protocols": list })
}

/// Forwards a live session operation (`prompt`, `plan`, `step_debug`, `protocol`, `answer`, `stop`,
/// `nick`, `room_user`, etc.) directly to `multitool-daemon` (zero duplicated business logic).
pub fn session_op(data_dir: &Path, op: &Value) -> Result<Value, String> {
    let client = Client::find(data_dir).ok_or_else(|| "multitool-daemon is not running".to_string())?;
    client.conversation_op(op)
}

/// Queries Multitool Chrome Extension Bridge status from the daemon (CON-233).
pub fn chrome_status(data_dir: &Path) -> Value {
    let Some(client) = Client::find(data_dir) else {
        return json!({ "connected": false });
    };
    client.chrome_status().unwrap_or_else(|e| json!({ "connected": false, "error": e }))
}

/// Queries active daemon-hosted background monitors (CON-235).
pub fn monitors_list(data_dir: &Path) -> Value {
    let Some(client) = Client::find(data_dir) else {
        return json!({ "monitors": [] });
    };
    client.monitor_list(None).unwrap_or_else(|e| json!({ "monitors": [], "error": e }))
}

/// Returns the standard `harness-multitool` data directory for the current OS so the desktop
/// shell connects to the user's live daemon without hardcoding paths (CON-246).
pub fn default_data_dir() -> PathBuf {
    if let Ok(explicit) = std::env::var("MULTITOOL_DATA_DIR")
        && !explicit.trim().is_empty()
    {
        return PathBuf::from(explicit);
    }
    #[cfg(target_os = "windows")]
    {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            return PathBuf::from(local).join("harness-multitool");
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home).join("Library/Application Support/harness-multitool");
        }
    }
    if let Ok(xdg) = std::env::var("XDG_DATA_HOME")
        && !xdg.trim().is_empty()
    {
        return PathBuf::from(xdg).join("harness-multitool");
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home).join(".local/share/harness-multitool");
    }
    PathBuf::from(".harness-multitool")
}

/// Inspects a user-selected directory for the shared `.harness` project contract (CON-246).
/// Never auto-scans or opens any directory the user did not explicitly select.
pub fn inspect_project(root: &Path) -> Value {
    let exists = root.is_dir();
    let name = root
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| root.to_string_lossy().into_owned());
    let harness_dir = root.join(".harness");
    let has_harness = harness_dir.is_dir();
    let has_journal = harness_dir.join("journal.sqlite").is_file()
        || harness_dir.join("journal.db").is_file()
        || root.join("project-journal.md").is_file();
    let has_maps = harness_dir.join("maps").is_dir() || has_journal;
    let has_hooks = harness_dir.join("hooks.toml").is_file() || harness_dir.join("hooks.json").is_file();
    let has_protocols = harness_dir.join("protocols").is_dir() || root.join("protocols").is_dir();
    json!({
        "root": root.to_string_lossy(),
        "name": name,
        "exists": exists,
        "has_harness": has_harness,
        "has_journal": has_journal,
        "has_maps": has_maps,
        "has_hooks": has_hooks,
        "has_protocols": has_protocols,
    })
}

fn read_head_and_tail_lines(path: &Path, head_bytes: u64, tail_bytes: u64) -> Vec<String> {
    let Ok(mut file) = std::fs::File::open(path) else {
        return Vec::new();
    };
    let len = file.metadata().map_or(0, |m| m.len());
    if len == 0 {
        return Vec::new();
    }
    if len <= head_bytes.saturating_add(tail_bytes) {
        let mut buf = Vec::with_capacity(len as usize);
        if file.read_to_end(&mut buf).is_err() {
            return Vec::new();
        }
        return String::from_utf8_lossy(&buf).lines().map(str::to_string).collect();
    }
    let mut lines = Vec::new();
    let mut head = vec![0u8; head_bytes as usize];
    if let Ok(n) = file.read(&mut head) {
        head.truncate(n);
        if let Some(end) = head.iter().rposition(|b| *b == b'\n') {
            lines.extend(String::from_utf8_lossy(&head[..end]).lines().map(str::to_string));
        }
    }
    let start = len.saturating_sub(tail_bytes);
    if file.seek(SeekFrom::Start(start)).is_ok() {
        let mut tail = Vec::with_capacity(tail_bytes as usize);
        if file.read_to_end(&mut tail).is_ok() {
            let slice = match tail.iter().position(|b| *b == b'\n') {
                Some(first_nl) => &tail[first_nl + 1..],
                None => &tail[..],
            };
            lines.extend(String::from_utf8_lossy(slice).lines().map(str::to_string));
        }
    }
    lines
}

fn read_tail_lines(path: &Path, tail_bytes: u64) -> (Vec<String>, bool) {
    let Ok(mut file) = std::fs::File::open(path) else {
        return (Vec::new(), false);
    };
    let len = file.metadata().map_or(0, |m| m.len());
    if len == 0 {
        return (Vec::new(), false);
    }
    let truncated = len > tail_bytes;
    let start = len.saturating_sub(tail_bytes);
    if start > 0 && file.seek(SeekFrom::Start(start)).is_err() {
        return (Vec::new(), false);
    }
    let mut buf = Vec::with_capacity((len - start) as usize);
    if file.read_to_end(&mut buf).is_err() {
        return (Vec::new(), false);
    }
    let slice = if truncated {
        match buf.iter().position(|b| *b == b'\n') {
            Some(first_nl) => &buf[first_nl + 1..],
            None => &buf[..],
        }
    } else {
        &buf[..]
    };
    (String::from_utf8_lossy(slice).lines().map(str::to_string).collect(), truncated)
}

/// Lists real `multitool` conversations stored for `ctx.root` (CON-246 amended), using bounded
/// head+tail reads so 100+ MB session logs load instantaneously without blocking the UI.
pub fn project_sessions(ctx: &BridgeContext) -> Value {
    use harness_api::event::Event;

    let root_s = ctx.root.to_string_lossy();
    let dir = harness_daemon::project_dash::sessions_dir(&ctx.data_dir, &root_s);

    #[derive(Default)]
    struct Summary {
        id: String,
        first: Option<String>,
        named: Option<String>,
        imported: Option<String>,
        imported_title: Option<String>,
        linked: bool,
        model: Option<String>,
        nick: Option<String>,
        last_ms: u64,
        size_bytes: u64,
    }

    let mut summaries: Vec<Summary> = Vec::new();
    for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(id) = name.strip_suffix(".jsonl") else {
            continue;
        };
        let path = entry.path();
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        let mtime_ms = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_millis() as u64);

        let mut s = Summary {
            id: id.to_string(),
            last_ms: mtime_ms,
            size_bytes: meta.len(),
            ..Default::default()
        };
        for line in read_head_and_tail_lines(&path, 128 * 1024, 128 * 1024) {
            let Ok(log_entry) = harness_api::event::from_line(&line) else {
                continue;
            };
            if log_entry.at_ms > s.last_ms {
                s.last_ms = log_entry.at_ms;
            }
            match log_entry.event {
                Event::UserMessage { text } => {
                    if s.first.is_none() {
                        let candidate = harness_api::event::telling_words(&text)
                            .unwrap_or_else(|| text.lines().next().unwrap_or_default().to_string());
                        if !candidate.trim().is_empty() {
                            s.first = Some(candidate);
                        }
                    }
                }
                Event::Edited { title, .. } if !title.is_empty() => s.named = Some(title),
                Event::ConversationImported { id: imp_id, title, .. } => {
                    if s.imported.is_none() {
                        s.imported = Some(imp_id.clone());
                        if !title.is_empty() && title != imp_id {
                            s.imported_title = Some(title);
                        }
                    }
                }
                Event::FormSynced { .. } => s.linked = true,
                Event::TurnStarted { model, .. } => s.model = Some(model),
                Event::AgentName { name, .. } => s.nick = Some(name),
                _ => {}
            }
        }
        summaries.push(s);
    }

    let linked_imports: Vec<String> = summaries
        .iter()
        .filter(|s| s.linked)
        .filter_map(|s| s.imported.clone())
        .collect();

    let mut sessions: Vec<Value> = summaries
        .into_iter()
        .filter(|s| s.linked || s.imported.as_ref().is_none_or(|i| !linked_imports.contains(i)))
        .filter_map(|s| {
            let raw_title = s
                .named
                .or(s.imported_title)
                .or(s.first)
                .or_else(|| s.nick.clone())?;
            let compact = raw_title.split_whitespace().collect::<Vec<_>>().join(" ");
            let cut: String = compact.chars().take(80).collect();
            let title = if cut.chars().count() < compact.chars().count() {
                format!("{cut}…")
            } else {
                cut
            };
            Some(json!({
                "id": s.id,
                "title": title,
                "nick": s.nick,
                "model": s.model,
                "last_ms": s.last_ms,
                "size_bytes": s.size_bytes,
            }))
        })
        .collect();

    sessions.sort_by(|a, b| {
        let am = a["last_ms"].as_u64().unwrap_or(0);
        let bm = b["last_ms"].as_u64().unwrap_or(0);
        bm.cmp(&am)
    });

    json!({
        "sessions": sessions,
        "sessions_dir": dir.to_string_lossy(),
    })
}

/// Reads the recent conversation transcript for a specific `session_id` of `ctx.root` (CON-246
/// amended), reusing `harness_daemon::project_dash::conversation_items` with a bounded tail read.
pub fn project_session_messages(ctx: &BridgeContext, session_id: &str, limit: usize) -> Value {
    if session_id.is_empty() || session_id.contains(['/', '\\']) || session_id.contains("..") {
        return json!({ "session_id": session_id, "messages": [], "truncated": false });
    }
    let root_s = ctx.root.to_string_lossy();
    let path = harness_daemon::project_dash::sessions_dir(&ctx.data_dir, &root_s)
        .join(format!("{session_id}.jsonl"));
    if !path.is_file() {
        return json!({ "session_id": session_id, "messages": [], "truncated": false });
    }

    let (lines, file_truncated) = read_tail_lines(&path, 2 * 1024 * 1024);
    let items = harness_daemon::project_dash::conversation_items(&lines);
    let cap = limit.clamp(1, 500);

    let mut messages: Vec<Value> = Vec::new();
    for (idx, item) in items.into_iter().enumerate() {
        let kind = item["k"].as_str().unwrap_or_default();
        match kind {
            "user" => {
                let text = item["t"].as_str().unwrap_or_default().trim();
                if !text.is_empty() {
                    messages.push(json!({
                        "id": format!("u-{idx}"),
                        "role": "user",
                        "content": text,
                        "at_ms": item["at"].as_u64().unwrap_or(0),
                    }));
                }
            }
            "text" => {
                let text = item["t"].as_str().unwrap_or_default().trim();
                if !text.is_empty() {
                    messages.push(json!({
                        "id": format!("a-{idx}"),
                        "role": "assistant",
                        "content": text,
                        "at_ms": 0,
                    }));
                }
            }
            "inbound" | "notice" => {
                let text = item["t"].as_str().unwrap_or_default().trim();
                let label = item["label"].as_str().unwrap_or(kind);
                if !text.is_empty() {
                    messages.push(json!({
                        "id": format!("s-{idx}"),
                        "role": "system",
                        "label": label,
                        "content": format!("[{label}] {text}"),
                        "at_ms": item["at"].as_u64().unwrap_or(0),
                    }));
                }
            }
            "error" => {
                let text = item["t"].as_str().unwrap_or_default().trim();
                if !text.is_empty() {
                    messages.push(json!({
                        "id": format!("e-{idx}"),
                        "role": "system",
                        "label": "error",
                        "content": format!("[error] {text}"),
                        "at_ms": 0,
                    }));
                }
            }
            _ => {}
        }
    }

    let extra_truncated = messages.len() > cap;
    if extra_truncated {
        let drop_n = messages.len() - cap;
        messages.drain(..drop_n);
    }

    json!({
        "session_id": session_id,
        "messages": messages,
        "truncated": file_truncated || extra_truncated,
    })
}

/// Live terminal Verifier-Subagent Gate status for the project (CON-244), queried directly from
/// `multitool-daemon`'s `plan_pipeline_status` (`all_project: true`).
pub fn verifier_gate_status(ctx: &BridgeContext) -> Value {
    let Some(client) = Client::find(&ctx.data_dir) else {
        return json!({
            "connected": false,
            "active": false,
            "phase": "pending",
            "round": 0,
        });
    };
    let reply = client.conversation_op(&json!({
        "op": "plan_pipeline_status",
        "window": "ultimatool",
        "root": ctx.root.to_string_lossy(),
        "all_project": true,
    }));
    let Ok(body) = reply else {
        return json!({
            "connected": true,
            "active": false,
            "phase": "pending",
            "round": 0,
        });
    };
    let pipelines = body["pipelines"].as_array().cloned().unwrap_or_default();
    let active_pipe = pipelines
        .into_iter()
        .find(|p| p["verifier"].is_object() && p["state"]["state"] != "done")
        .or_else(|| body["pipelines"].as_array().and_then(|arr| arr.iter().find(|p| p["verifier"].is_object()).cloned()));
    let Some(p) = active_pipe else {
        return json!({
            "connected": true,
            "active": false,
            "phase": "pending",
            "round": 0,
        });
    };
    let v = &p["verifier"];
    let phase = v["phase"]["phase"].as_str().unwrap_or("pending");
    let round = v["phase"]["round"].as_u64().unwrap_or(0);
    let defects = v["phase"]["defects"].as_str().map(str::to_string);
    let proof = v["phase"]["proof"].as_str().map(str::to_string);
    json!({
        "connected": true,
        "active": p["state"]["state"] != "done",
        "flowchart": p["flowchart"],
        "implementer_session": p["session"],
        "todo": v["todo"],
        "node": v["node"],
        "phase": phase,
        "round": round,
        "verifier_nick": v["verifier_nick"],
        "verifier_session": v["verifier_session"],
        "protocol": v["protocol"],
        "criteria": v["criteria"],
        "defects": defects,
        "proof": proof,
    })
}

/// Env-gated anti-flood debug router (`MULTITOOL_DEBUG_MODE=1`, `debug_contract`) for Harness
/// Ultimatool automated verification (CON-226). Never binds unless `MULTITOOL_DEBUG_MODE=1`.
pub struct DebugRouterHandle {
    pub addr: SocketAddr,
    stop: Arc<AtomicBool>,
    approved: Arc<Mutex<u64>>,
}

impl DebugRouterHandle {
    pub fn approved_count(&self) -> u64 {
        *self.approved.lock().expect("approved")
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = std::net::TcpStream::connect(self.addr);
    }
}

impl Drop for DebugRouterHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Starts the debug router ONLY when `MULTITOOL_DEBUG_MODE=1` (returns `Ok(None)` in production).
pub fn start_debug_router_if_enabled(listen: &str, token: Option<String>) -> Result<Option<DebugRouterHandle>, String> {
    if std::env::var("MULTITOOL_DEBUG_MODE").ok().as_deref() != Some("1") {
        return Ok(None);
    }
    let expected = token
        .or_else(|| std::env::var("MULTITOOL_DEBUG_TOKEN").ok())
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| "dev-debug-token".to_string());
    start_debug_router(listen, expected).map(Some)
}

pub fn start_debug_router(listen: &str, expected_token: String) -> Result<DebugRouterHandle, String> {
    let listener = TcpListener::bind(listen).map_err(|e| format!("bind debug router {listen}: {e}"))?;
    let addr = listener.local_addr().map_err(|e| e.to_string())?;
    let stop = Arc::new(AtomicBool::new(false));
    let approved = Arc::new(Mutex::new(0u64));
    let stop_bg = stop.clone();
    let approved_bg = approved.clone();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            if stop_bg.load(Ordering::SeqCst) {
                break;
            }
            let mut buf = [0u8; 4096];
            let Ok(n) = stream.read(&mut buf) else { continue };
            let req = String::from_utf8_lossy(&buf[..n]);
            let first = req.lines().next().unwrap_or_default();
            let auth_ok = req.lines().any(|l| {
                l.to_ascii_lowercase().starts_with("authorization:")
                    && l.split_once(':').map(|(_, v)| v.trim()) == Some(format!("Bearer {expected_token}").as_str())
            });
            if !auth_ok {
                let body = r#"{"error":"unauthorized"}"#;
                let _ = write!(stream, "HTTP/1.1 401 Unauthorized\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
                continue;
            }
            let (status, body) = if first.starts_with("GET /debug/status") {
                let count = *approved_bg.lock().expect("approved");
                ("200 OK", json!({"ok": true, "app": "harness-ultimatool", "approved": count, "breakpoints": ["verifier_gate"]}).to_string())
            } else if first.starts_with("POST /debug/approve") {
                let mut count = approved_bg.lock().expect("approved");
                *count += 1;
                ("200 OK", json!({"ok": true, "approved": *count}).to_string())
            } else {
                ("404 Not Found", r#"{"error":"not found"}"#.to_string())
            };
            let _ = write!(stream, "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
        }
    });
    Ok(DebugRouterHandle { addr, stop, approved })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Live integration test against a real loopback `harness_daemon::Daemon` proving
    /// `daemon_status`, `project_dashboard_snapshot`, `graph_snapshot`, `hooks_list/create/delete`,
    /// and the bearer-authenticated debug router (`/debug/status`, `/debug/approve`).
    #[test]
    fn desktop_bridge_integrates_with_live_daemon_and_hooks_and_debug_router() {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("data");
        let root = dir.path().join("proj");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&root).unwrap();

        let daemon = harness_daemon::Daemon::start(&data_dir, 0).unwrap();
        let ctx = BridgeContext {
            data_dir: data_dir.clone(),
            root: root.clone(),
            session_id: Some("ultimatool-s1".into()),
        };

        // 1. Daemon status
        let st = daemon_status(&data_dir);
        assert_eq!(st["connected"], true, "{st}");

        // 2. Project Dashboard & Knowledge Graph snapshots over real daemon memory RPC
        let dash = project_dashboard_snapshot(&ctx);
        assert_eq!(dash["connected"], true, "{dash}");
        assert!(dash["kanban"]["pending"].is_array());
        assert_eq!(dash["verifier_gate"]["active"], false, "{dash}");
        let vg = verifier_gate_status(&ctx);
        assert_eq!(vg["connected"], true, "{vg}");
        assert_eq!(vg["active"], false, "{vg}");
        let graph = graph_snapshot(&ctx, None, None, vec![]);
        assert_eq!(graph["connected"], true, "{graph}");
        assert!(graph["maps"].is_array());

        // 3. Message Hooks CRUD in project & session scope
        let created = hooks_create(
            &ctx,
            CreateHookRequest {
                name: "captain-rule".into(),
                event: "pre-message".into(),
                scope: "session".into(),
                protocol: None,
                text: Some("Address user as Captain.".into()),
                continue_turn: false,
            },
        )
        .unwrap();
        assert_eq!(created["ok"], true);
        let listed = hooks_list(&ctx);
        assert!(listed["hooks"].as_array().unwrap().iter().any(|h| h["name"] == "captain-rule" && h["scope"] == "session"));
        let deleted = hooks_delete(&ctx, "captain-rule", "session").unwrap();
        assert_eq!(deleted["ok"], true);
        assert!(!hooks_list(&ctx)["hooks"].as_array().unwrap().iter().any(|h| h["name"] == "captain-rule"));

        // 4. Env-gated debug router (/debug/status & /debug/approve with bearer auth)
        let router = start_debug_router("127.0.0.1:0", "secret-tok".into()).unwrap();
        let mut s1 = std::net::TcpStream::connect(router.addr).unwrap();
        write!(s1, "GET /debug/status HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer secret-tok\r\n\r\n").unwrap();
        let mut resp1 = String::new();
        s1.read_to_string(&mut resp1).unwrap();
        assert!(resp1.contains("200 OK") && resp1.contains("harness-ultimatool"), "{resp1}");

        let mut s2 = std::net::TcpStream::connect(router.addr).unwrap();
        write!(s2, "POST /debug/approve HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer secret-tok\r\nContent-Length: 0\r\n\r\n").unwrap();
        let mut resp2 = String::new();
        s2.read_to_string(&mut resp2).unwrap();
        assert!(resp2.contains("200 OK") && router.approved_count() == 1, "{resp2}");

        drop(router);
        drop(daemon);
    }

    #[test]
    fn desktop_bridge_reads_live_verifier_gate_in_review_and_rework() {
        use std::time::Duration;
        use harness_api::{JournalEntry, MapKind, NewMapNode};
        use harness_daemon::ConversationHost;

        struct BridgeMockHost;
        impl ConversationHost for BridgeMockHost {
            fn op(&self, _id: &str, _op: &Value) -> Result<Value, String> { Ok(json!({})) }
            fn events(&self, _id: &str, _after: u64, _wait: Duration) -> Vec<Value> { Vec::new() }
            fn stats(&self) -> Value { json!({}) }
            fn close(&self, _only_if_idle: bool) -> bool { true }
            fn session_of(&self, _window: &str, tab: u64) -> Option<String> {
                match tab {
                    1 => Some("ult-impl".into()),
                    2 => Some("ult-verifier".into()),
                    _ => None,
                }
            }
            fn spawn_verifier(&self, _impl: &str, _nick: &str, _task: u64, _a: Option<&str>, _m: Option<&str>, _p: &str) -> Option<String> {
                Some("ult-verifier".into())
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("data");
        let root = dir.path().join("proj");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&root).unwrap();
        let root_s = root.to_string_lossy().into_owned();

        let daemon = harness_daemon::Daemon::start(&data_dir, 0).unwrap();
        daemon.host_conversations(Arc::new(BridgeMockHost));
        let client = Client::find(&data_dir).unwrap();

        let todo = client.memory(&Request {
            root: root_s.clone(),
            owner: "ult".into(),
            call: Call::JournalAdd {
                entry: JournalEntry { body: "Terminal verify gate".into(), category: "todo".into(), tags: vec!["verifier".into()], flags: vec!["todo".into()], ..Default::default() },
            },
            window: Some("w1".into()),
            tab: Some(1),
        }).unwrap()["id"].as_u64().unwrap();
        let map = client.memory(&Request {
            root: root_s.clone(),
            owner: "ult".into(),
            call: Call::MapNew { title: "VG plan".into(), kind: MapKind::Flowchart, direction: Some("right".into()) },
            window: Some("w1".into()),
            tab: Some(1),
        }).unwrap()["id"].as_u64().unwrap();
        let add = |kind: &str, text: &str, after: Option<u64>, refs: Vec<u64>| {
            let r = client.memory(&Request {
                root: root_s.clone(),
                owner: "ult".into(),
                call: Call::MapAdd { map, node: NewMapNode { parent: None, kind: kind.into(), text: text.into(), after, label: String::new(), refs } },
                window: Some("w1".into()),
                tab: Some(1),
            }).unwrap();
            r["nodes"].as_array().unwrap().iter().map(|n| n["id"].as_u64().unwrap()).max().unwrap()
        };
        let s = add("start", "Start", None, vec![]);
        let n1 = add("process", "Verify Gate", Some(s), vec![todo]);
        let _e = add("end", "End", Some(n1), vec![]);

        client.conversation_op(&json!({
            "op": "plan_pipeline_start",
            "window": "w1",
            "tab": 1,
            "root": root_s,
            "flowchart": map,
            "verifier": { "protocol": "desktop-qa", "criteria": "Dark + Light parity" }
        })).unwrap();

        let ctx = BridgeContext { data_dir: data_dir.clone(), root: root.clone(), session_id: Some("ult-impl".into()) };
        let vg1 = verifier_gate_status(&ctx);
        assert_eq!(vg1["active"], true, "{vg1}");
        assert_eq!(vg1["phase"], "in_review", "{vg1}");
        assert_eq!(vg1["round"], 1, "{vg1}");
        assert_eq!(vg1["protocol"], "desktop-qa", "{vg1}");

        client.conversation_op(&json!({
            "op": "pipeline_verify_reject",
            "window": "w1",
            "tab": 2,
            "root": root_s,
            "flowchart": map,
            "defects": "Contrast too low in Light theme"
        })).unwrap();

        let vg2 = verifier_gate_status(&ctx);
        assert_eq!(vg2["phase"], "rework_requested", "{vg2}");
        assert_eq!(vg2["defects"], "Contrast too low in Light theme", "{vg2}");

        drop(daemon);
    }

    #[test]
    fn inspect_project_detects_harness_contract_and_plain_folders() {
        let dir = tempfile::tempdir().unwrap();
        let plain = dir.path().join("plain-app");
        let harnessed = dir.path().join("my-harness-app");
        std::fs::create_dir_all(&plain).unwrap();
        std::fs::create_dir_all(harnessed.join(".harness/protocols")).unwrap();
        std::fs::write(harnessed.join(".harness/journal.sqlite"), b"").unwrap();
        std::fs::write(harnessed.join(".harness/hooks.toml"), b"").unwrap();

        let p = inspect_project(&plain);
        assert_eq!(p["exists"], true);
        assert_eq!(p["name"], "plain-app");
        assert_eq!(p["has_harness"], false);
        assert_eq!(p["has_journal"], false);

        let h = inspect_project(&harnessed);
        assert_eq!(h["exists"], true);
        assert_eq!(h["name"], "my-harness-app");
        assert_eq!(h["has_harness"], true);
        assert_eq!(h["has_journal"], true);
        assert_eq!(h["has_hooks"], true);
        assert_eq!(h["has_protocols"], true);

        assert!(!default_data_dir().to_string_lossy().is_empty());
    }

    #[test]
    fn project_sessions_and_messages_read_real_jsonl_logs() {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("data");
        let root = dir.path().join("my-project");
        std::fs::create_dir_all(&root).unwrap();

        let sdir = harness_daemon::project_dash::sessions_dir(&data_dir, &root.to_string_lossy());
        std::fs::create_dir_all(&sdir).unwrap();

        let log = [
            r#"{"seq":1,"at_ms":1700000001000,"event":"agent_name","name":"dev-agent","by":"agent"}"#,
            r#"{"seq":2,"at_ms":1700000002000,"event":"turn_started","turn":1,"provider":"anthropic","model":"claude-sonnet-4-5"}"#,
            r#"{"seq":3,"at_ms":1700000003000,"event":"user_message","text":"Build the auth module"}"#,
            r#"{"seq":4,"at_ms":1700000004000,"event":"text_delta","text":"Implementing auth module now."}"#,
            r#"{"seq":5,"at_ms":1700000005000,"event":"inbound","label":"ci","text":"tests passed"}"#,
        ]
        .join("\n")
            + "\n";
        std::fs::write(sdir.join("sess-1.jsonl"), log).unwrap();

        let ctx = BridgeContext {
            data_dir: data_dir.clone(),
            root: root.clone(),
            session_id: None,
        };
        let list = project_sessions(&ctx);
        let arr = list["sessions"].as_array().unwrap();
        assert_eq!(arr.len(), 1, "{list}");
        assert_eq!(arr[0]["id"], "sess-1");
        assert_eq!(arr[0]["nick"], "dev-agent");
        assert_eq!(arr[0]["model"], "claude-sonnet-4-5");
        assert!(arr[0]["title"].as_str().unwrap().contains("Build"));

        let transcript = project_session_messages(&ctx, "sess-1", 50);
        let msgs = transcript["messages"].as_array().unwrap();
        assert_eq!(msgs.len(), 3, "{transcript}");
        assert_eq!(msgs[0]["role"], "user");
        assert_eq!(msgs[0]["content"], "Build the auth module");
        assert_eq!(msgs[1]["role"], "assistant");
        assert_eq!(msgs[1]["content"], "Implementing auth module now.");
        assert_eq!(msgs[2]["role"], "system");
        assert!(msgs[2]["content"].as_str().unwrap().contains("tests passed"));

        // Path traversal must be rejected safely.
        let bad = project_session_messages(&ctx, "../evil", 50);
        assert!(bad["messages"].as_array().unwrap().is_empty());
    }
}
