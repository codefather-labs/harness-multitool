//! Pure-Rust IPC bridge for **Harness Ultimatool** (`apps/ultimatool`, CON-243).
//!
//! Keeps 100% of daemon communication, Native Project Dashboard aggregation, Knowledge Graph
//! queries, Message Hooks CRUD, Protocol discovery, and the env-gated debug router
//! (`MULTITOOL_DEBUG_MODE=1`) in a GTK/WebKit-free workspace crate so every command is unit- and
//! integration-tested against a real loopback `harness_daemon::Daemon` on any host.

use std::collections::{HashMap, VecDeque};
use std::io::{Read, Seek, SeekFrom, Write};
use std::net::{SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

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
    pub matcher: Option<String>,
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

/// Returns QR pairing info (`ultimatool://pair?...`, LAN URL, public ngrok URL, token) from the daemon (CON-254).
pub fn daemon_pair_info(data_dir: &Path) -> Result<Value, String> {
    let client = Client::find(data_dir).ok_or_else(|| "multitool-daemon is not running".to_string())?;
    client.conversation_op(&json!({ "op": "pair_info" }))
}

/// Manages the daemon's built-in `ngrok` v3 installer and public HTTPS tunnel (CON-254).
pub fn daemon_ngrok_op(data_dir: &Path, op: &str, authtoken: Option<&str>) -> Result<Value, String> {
    let client = Client::find(data_dir).ok_or_else(|| "multitool-daemon is not running".to_string())?;
    let mut payload = json!({ "op": op });
    if let Some(tok) = authtoken.map(str::trim).filter(|s| !s.is_empty()) {
        payload["authtoken"] = json!(tok);
    }
    client.conversation_op(&payload)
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

/// Browses or searches project journal entries (e.g. `flag: "todo"` for Project Inspector Todos).
pub fn journal_browse(
    ctx: &BridgeContext,
    query: Option<&str>,
    flag: Option<&str>,
    open: Option<bool>,
    limit: usize,
) -> Value {
    let Some(client) = Client::find(&ctx.data_dir) else {
        return json!({ "connected": false, "total": 0, "entries": [] });
    };
    let cap = limit.clamp(1, 100);
    let q = query.unwrap_or("").trim();
    if !q.is_empty() {
        let mut entries = memory_call(
            &client,
            &ctx.root,
            Call::JournalSearch { query: q.to_string(), also: Vec::new() },
        )
        .ok()
        .and_then(|v| v["entries"].as_array().cloned().or_else(|| v.as_array().cloned()))
        .unwrap_or_default();
        if let Some(f) = flag.map(str::trim).filter(|s| !s.is_empty()) {
            entries.retain(|e| {
                e["flags"]
                    .as_array()
                    .is_some_and(|arr| arr.iter().any(|x| x.as_str() == Some(f) || x["flag"].as_str() == Some(f)))
            });
        }
        if let Some(want_open) = open {
            entries.retain(|e| {
                if let Some(b) = e["open"].as_bool() {
                    b == want_open
                } else if let Some(arr) = e["flags"].as_array() {
                    let any_open = arr.iter().any(|x| x["open"].as_bool().unwrap_or(false));
                    any_open == want_open
                } else {
                    !want_open
                }
            });
        }
        let total = entries.len();
        entries.truncate(cap);
        return json!({ "connected": true, "total": total, "entries": entries });
    }

    let flags = flag
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| vec![s.to_string()])
        .unwrap_or_default();
    match memory_call(
        &client,
        &ctx.root,
        Call::More {
            more: harness_api::MemoryOp::JournalList {
                category: None,
                tags: Vec::new(),
                flags,
                open,
                feature: None,
                offset: 0,
                limit: cap,
            },
        },
    ) {
        Ok(v) => {
            let entries = v["entries"].as_array().cloned().unwrap_or_default();
            let total = v["total"].as_u64().unwrap_or(entries.len() as u64);
            json!({ "connected": true, "total": total, "entries": entries })
        }
        Err(_) => json!({ "connected": true, "total": 0, "entries": [] }),
    }
}

/// Reads a single project journal entry in full by id.
pub fn journal_get_entry(ctx: &BridgeContext, id: u64) -> Result<Value, String> {
    let client = Client::find(&ctx.data_dir).ok_or_else(|| "multitool-daemon is not running".to_string())?;
    memory_call(&client, &ctx.root, Call::JournalGet { id })
}

/// Updates an existing project journal entry's body and optional tags via the daemon.
pub fn journal_edit_entry(
    ctx: &BridgeContext,
    id: u64,
    body: String,
    tags: Option<Vec<String>>,
) -> Result<Value, String> {
    let client = Client::find(&ctx.data_dir).ok_or_else(|| "multitool-daemon is not running".to_string())?;
    memory_call(
        &client,
        &ctx.root,
        Call::More { more: harness_api::MemoryOp::JournalEdit { id, body, tags } },
    )
}

/// Permanently deletes a project journal entry by id via the daemon.
pub fn journal_delete_entry(ctx: &BridgeContext, id: u64) -> Result<Value, String> {
    let client = Client::find(&ctx.data_dir).ok_or_else(|| "multitool-daemon is not running".to_string())?;
    memory_call(
        &client,
        &ctx.root,
        Call::More { more: harness_api::MemoryOp::JournalDelete { id } },
    )
}

/// Creates a new `todo` entry in the project journal via the daemon.
pub fn journal_add_todo(ctx: &BridgeContext, body: String, tags: Vec<String>) -> Result<Value, String> {
    let client = Client::find(&ctx.data_dir).ok_or_else(|| "multitool-daemon is not running".to_string())?;
    let clean_tags = if tags.is_empty() { vec!["todo".to_string()] } else { tags };
    let entry = harness_api::JournalEntry {
        category: "todo".to_string(),
        body,
        tags: clean_tags,
        flags: vec!["todo".to_string()],
        salience: Some("medium".to_string()),
        feature: None,
        proofs: Vec::new(),
        blocked_by: None,
    };
    memory_call(&client, &ctx.root, Call::JournalAdd { entry })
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

/// Unified Project Knowledge Graph search across Journal entries, Mind Maps, Flowcharts,
/// map node texts/refs, and linked graph neighbors for Harness Ultimatool's top search bar
/// (CON-248 amended, journal#3322).
pub fn project_graph_search(
    ctx: &BridgeContext,
    query: Option<&str>,
    scope: Option<&str>,
    limit: usize,
) -> Value {
    let started = std::time::Instant::now();
    let q = query.unwrap_or("").trim();
    let q_lower = q.to_lowercase();
    let scope_norm = scope.unwrap_or("all").trim().to_lowercase();
    let cap = limit.clamp(1, 50);

    let Some(client) = Client::find(&ctx.data_dir) else {
        return json!({
            "connected": false,
            "elapsed_ms": started.elapsed().as_millis() as u64,
            "query": q,
            "scope": scope_norm,
            "counts": { "graph": 0, "journal": 0, "mindmaps": 0, "flowcharts": 0 },
            "journal": [],
            "mindmaps": [],
            "flowcharts": [],
            "graph_nodes": [],
        });
    };

    let direct_id: Option<u64> = q.strip_prefix('#').unwrap_or(q).parse::<u64>().ok();

    fn extract_refs(text: &str, self_id: u64) -> Vec<u64> {
        let mut out = Vec::new();
        let bytes = text.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'#' {
                let start = i + 1;
                let mut end = start;
                while end < bytes.len() && bytes[end].is_ascii_digit() {
                    end += 1;
                }
                if end > start
                    && let Ok(n) = text[start..end].parse::<u64>()
                    && n > 0
                    && n != self_id
                    && !out.contains(&n)
                {
                    out.push(n);
                }
                i = end;
            } else {
                i += 1;
            }
        }
        out.truncate(12);
        out
    }

    fn make_snippet(body: &str, q_lower: &str) -> String {
        let compact = body.replace('\r', "");
        if q_lower.is_empty() {
            let line = compact.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
            return line.chars().take(160).collect();
        }
        let lower = compact.to_lowercase();
        if let Some(pos) = lower.find(q_lower) {
            // Find char-safe window around match.
            let mut start = pos.saturating_sub(48);
            while start > 0 && !compact.is_char_boundary(start) {
                start -= 1;
            }
            let mut end = (pos + q_lower.len() + 96).min(compact.len());
            while end < compact.len() && !compact.is_char_boundary(end) {
                end += 1;
            }
            let mut s = compact[start..end].replace('\n', " ").trim().to_string();
            if start > 0 {
                s = format!("…{s}");
            }
            if end < compact.len() {
                s.push('…');
            }
            s
        } else {
            let line = compact.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
            line.chars().take(160).collect()
        }
    }

    fn normalize_journal(raw: &Value, q_lower: &str) -> Option<Value> {
        let id = raw["id"].as_u64()?;
        let body = raw["body"].as_str().unwrap_or("");
        let title: String = body
            .lines()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("")
            .trim()
            .chars()
            .take(120)
            .collect();
        let flags: Vec<String> = raw["flags"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(|f| f.as_str().or_else(|| f["flag"].as_str()).map(String::from))
                    .collect()
            })
            .unwrap_or_default();
        let tags: Vec<String> = raw["tags"]
            .as_array()
            .map(|arr| arr.iter().filter_map(|t| t.as_str().map(String::from)).collect())
            .unwrap_or_default();
        let mut linked: Vec<Value> = raw["linked"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(|l| {
                        let lid = l["id"].as_u64()?;
                        Some(json!({
                            "id": lid,
                            "title": l["title"].as_str().unwrap_or(""),
                            "via": l["via"].as_str().unwrap_or("cites"),
                        }))
                    })
                    .take(8)
                    .collect()
            })
            .unwrap_or_default();
        if linked.is_empty() {
            for r in extract_refs(body, id) {
                linked.push(json!({ "id": r, "title": format!("journal#{r}"), "via": "cites" }));
            }
        }
        let open = raw["open"].as_bool().unwrap_or(false);
        Some(json!({
            "id": id,
            "category": raw["category"].as_str().unwrap_or("note"),
            "title": if title.is_empty() { format!("Entry #{id}") } else { title },
            "snippet": make_snippet(body, q_lower),
            "body": body.chars().take(1200).collect::<String>(),
            "flags": flags,
            "tags": tags,
            "open": open,
            "created": raw["created"].as_str().unwrap_or(""),
            "links_count": linked.len(),
            "linked": linked,
        }))
    }

    // 1. Journal search (empty -> recent list; #id -> direct get + text search).
    let mut journal_hits: Vec<Value> = Vec::new();
    let mut seen_journal: std::collections::HashSet<u64> = std::collections::HashSet::new();
    let mut search_linked_neighbors: Vec<Value> = Vec::new();

    if let Some(id) = direct_id
        && let Ok(entry) = memory_call(&client, &ctx.root, Call::JournalGet { id })
        && let Some(norm) = normalize_journal(&entry, &q_lower)
    {
        seen_journal.insert(id);
        journal_hits.push(norm);
    }

    if q.is_empty() {
        if let Ok(v) = memory_call(
            &client,
            &ctx.root,
            Call::More {
                more: harness_api::MemoryOp::JournalList {
                    category: None,
                    tags: Vec::new(),
                    flags: Vec::new(),
                    open: None,
                    feature: None,
                    offset: 0,
                    limit: cap,
                },
            },
        ) {
            for raw in v["entries"].as_array().into_iter().flatten() {
                if let Some(norm) = normalize_journal(raw, &q_lower) {
                    let id = norm["id"].as_u64().unwrap_or(0);
                    if seen_journal.insert(id) {
                        journal_hits.push(norm);
                    }
                }
            }
        }
    } else if let Ok(v) = memory_call(
        &client,
        &ctx.root,
        Call::JournalSearch { query: q.to_string(), also: Vec::new() },
    ) {
        let entries_arr = v["entries"].as_array().or_else(|| v.as_array());
        for raw in entries_arr.into_iter().flatten() {
            if let Some(norm) = normalize_journal(raw, &q_lower) {
                let id = norm["id"].as_u64().unwrap_or(0);
                if seen_journal.insert(id) {
                    journal_hits.push(norm);
                }
            }
        }
        if let Some(linked) = v["linked"].as_array() {
            search_linked_neighbors = linked.iter().take(12).cloned().collect();
        }
    }

    // 2. Maps (Mind Maps & Flowcharts) + Graph Nodes search.
    let raw_maps = memory_call(&client, &ctx.root, Call::MapList)
        .ok()
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default();

    let mut map_entries: Vec<(u64, String)> = raw_maps
        .iter()
        .filter_map(|m| {
            if let Some(arr) = m.as_array() {
                let id = arr.first()?.as_u64()?;
                let title = arr.get(1).and_then(Value::as_str).unwrap_or("").to_string();
                Some((id, title))
            } else {
                let id = m["id"].as_u64()?;
                let title = m["title"].as_str().unwrap_or("").to_string();
                Some((id, title))
            }
        })
        .collect();
    // Newest maps first.
    map_entries.sort_by_key(|b| std::cmp::Reverse(b.0));

    let mut to_inspect: Vec<u64> = Vec::new();
    let mut inspect_seen: std::collections::HashSet<u64> = std::collections::HashSet::new();

    if q.is_empty() {
        for (id, _) in map_entries.iter().take(24) {
            if inspect_seen.insert(*id) {
                to_inspect.push(*id);
            }
        }
    } else {
        // First: all direct ID or title matches across the entire project.
        for (id, title) in &map_entries {
            if direct_id == Some(*id) || title.to_lowercase().contains(&q_lower) {
                if inspect_seen.insert(*id) {
                    to_inspect.push(*id);
                }
                if to_inspect.len() >= 30 {
                    break;
                }
            }
        }
        // Second: also inspect recent maps for node-text and journal-ref matches.
        for (id, _) in map_entries.iter().take(40) {
            if inspect_seen.insert(*id) {
                to_inspect.push(*id);
            }
            if to_inspect.len() >= 55 {
                break;
            }
        }
    }

    let mut mindmaps: Vec<Value> = Vec::new();
    let mut flowcharts: Vec<Value> = Vec::new();
    let mut graph_nodes: Vec<Value> = Vec::new();

    for map_id in to_inspect {
        let Ok(val) = memory_call(&client, &ctx.root, Call::MapRead { map: map_id }) else {
            continue;
        };
        if !val.is_object() {
            continue;
        }
        let kind = val["kind"].as_str().unwrap_or("mindmap");
        let title = val["title"].as_str().unwrap_or("");
        let root = val["root"].as_u64().unwrap_or(0);
        let direction = val["direction"].as_str().unwrap_or("");
        let closed = val["closed"].as_bool().unwrap_or(false);
        let nodes = val["nodes"].as_array().cloned().unwrap_or_default();
        let edges = val["edges"].as_array().cloned().unwrap_or_default();

        let title_matches = q.is_empty()
            || direct_id == Some(map_id)
            || title.to_lowercase().contains(&q_lower);

        let mut matched_node_id: Option<u64> = None;
        let mut matched_snippet: String = String::new();
        let mut all_refs: Vec<u64> = Vec::new();

        for n in &nodes {
            let nid = n["id"].as_u64().unwrap_or(0);
            let ntext = n["text"].as_str().unwrap_or("");
            let nkind = n["kind"].as_str().unwrap_or("note");
            let nstate = n["state"].as_str().unwrap_or("open");
            let nrefs: Vec<u64> = n["refs"]
                .as_array()
                .map(|arr| arr.iter().filter_map(Value::as_u64).collect())
                .unwrap_or_default();
            for &r in &nrefs {
                if !all_refs.contains(&r) {
                    all_refs.push(r);
                }
            }
            let node_matches = if q.is_empty() {
                false
            } else {
                direct_id == Some(nid)
                    || ntext.to_lowercase().contains(&q_lower)
                    || direct_id.is_some_and(|did| nrefs.contains(&did))
                    || nrefs.iter().any(|r| seen_journal.contains(r))
            };
            if node_matches {
                if matched_node_id.is_none() {
                    matched_node_id = Some(nid);
                    matched_snippet = ntext.chars().take(120).collect();
                }
                if graph_nodes.len() < cap * 2 {
                    graph_nodes.push(json!({
                        "id": nid,
                        "map_id": map_id,
                        "map_kind": kind,
                        "map_title": title,
                        "kind": nkind,
                        "state": nstate,
                        "text": ntext,
                        "refs": nrefs,
                    }));
                }
            }
        }

        if title_matches || matched_node_id.is_some() {
            all_refs.truncate(12);
            let compact_nodes: Vec<Value> = nodes
                .iter()
                .take(24)
                .map(|n| {
                    json!({
                        "id": n["id"].as_u64().unwrap_or(0),
                        "kind": n["kind"].as_str().unwrap_or("note"),
                        "text": n["text"].as_str().unwrap_or(""),
                        "state": n["state"].as_str().unwrap_or("open"),
                        "parent": n["parent"].as_u64(),
                        "refs": n["refs"].as_array().cloned().unwrap_or_default(),
                    })
                })
                .collect();
            let compact_edges: Vec<Value> = edges
                .iter()
                .take(36)
                .map(|e| {
                    json!({
                        "from": e["from"].as_u64().unwrap_or(0),
                        "to": e["to"].as_u64().unwrap_or(0),
                        "label": e["label"].as_str().unwrap_or(""),
                    })
                })
                .collect();

            let hit = json!({
                "id": map_id,
                "kind": kind,
                "title": title,
                "direction": direction,
                "closed": closed,
                "root": root,
                "nodes_count": nodes.len(),
                "matched_node_id": matched_node_id,
                "matched_snippet": matched_snippet,
                "refs": all_refs,
                "nodes": compact_nodes,
                "edges": compact_edges,
            });
            if kind == "flowchart" {
                flowcharts.push(hit);
            } else {
                mindmaps.push(hit);
            }
        }
    }

    // Include linked journal neighbors in graph_nodes when present and not already shown.
    for ln in search_linked_neighbors {
        if graph_nodes.len() >= cap * 2 {
            break;
        }
        if let Some(lid) = ln["id"].as_u64()
            && !seen_journal.contains(&lid)
        {
            graph_nodes.push(json!({
                "id": lid,
                "map_id": Value::Null,
                "map_kind": "journal",
                "map_title": ln["via"].as_str().unwrap_or("linked"),
                "kind": "journal_link",
                "state": "open",
                "text": ln["title"].as_str().unwrap_or(""),
                "refs": [lid],
            }));
        }
    }

    let counts = json!({
        "graph": graph_nodes.len(),
        "journal": journal_hits.len(),
        "mindmaps": mindmaps.len(),
        "flowcharts": flowcharts.len(),
    });

    journal_hits.truncate(cap);
    mindmaps.truncate(cap);
    flowcharts.truncate(cap);
    graph_nodes.truncate(cap);

    json!({
        "connected": true,
        "elapsed_ms": started.elapsed().as_millis() as u64,
        "query": q,
        "scope": scope_norm,
        "counts": counts,
        "journal": journal_hits,
        "mindmaps": mindmaps,
        "flowcharts": flowcharts,
        "graph_nodes": graph_nodes,
    })
}

/// Returns a structured live preview (`{ id, kind, title, direction, root, nodes, edges, links }`)
/// for a single Flowchart or Mind Map from `multitool-daemon` so Harness Ultimatool v2 can render
/// inline SVG Flowcharts & radial Mind Maps directly inside chat threads (CON-248).
pub fn project_map_preview(ctx: &BridgeContext, map_id: u64) -> Value {
    let Some(client) = Client::find(&ctx.data_dir) else {
        return json!({
            "connected": false,
            "found": false,
            "id": map_id,
            "kind": "flowchart",
            "title": "",
            "direction": "right",
            "root": 0,
            "nodes": [],
            "edges": [],
            "links": [],
        });
    };
    match memory_call(&client, &ctx.root, Call::MapRead { map: map_id }) {
        Ok(val) if val.is_object() => json!({
            "connected": true,
            "found": true,
            "id": val["id"].as_u64().unwrap_or(map_id),
            "kind": val["kind"].as_str().unwrap_or("flowchart"),
            "title": val["title"].as_str().unwrap_or(""),
            "direction": val["direction"].as_str().unwrap_or(""),
            "root": val["root"].as_u64().unwrap_or(0),
            "nodes": val["nodes"].as_array().cloned().unwrap_or_default(),
            "edges": val["edges"].as_array().cloned().unwrap_or_default(),
            "links": val["links"].as_array().cloned().unwrap_or_default(),
        }),
        Ok(_) | Err(_) => json!({
            "connected": true,
            "found": false,
            "id": map_id,
            "kind": "flowchart",
            "title": "",
            "direction": "",
            "root": 0,
            "nodes": [],
            "edges": [],
            "links": [],
        }),
    }
}

/// Lists all active behavioral-protocol and text-instruction message hooks (CON-242).
fn disabled_hooks_path(data_dir: &Path) -> PathBuf {
    data_dir.join("disabled_hooks.json")
}

fn load_disabled_hooks(data_dir: &Path) -> std::collections::HashSet<String> {
    std::fs::read_to_string(disabled_hooks_path(data_dir))
        .ok()
        .and_then(|s| serde_json::from_str::<Vec<String>>(&s).ok())
        .map(|v| v.into_iter().collect())
        .unwrap_or_default()
}

pub fn hooks_list(ctx: &BridgeContext) -> Value {
    let places = hook_places(ctx);
    let legacy_disabled = load_disabled_hooks(&ctx.data_dir);
    let items: Vec<Value> = places
        .load_all()
        .into_iter()
        .map(|(scope, h)| {
            let key = format!("{}:{}", scope.as_str(), h.name);
            json!({
                "name": h.name,
                "scope": scope.as_str(),
                "event": h.event.as_str(),
                "protocol": h.protocol,
                "text": h.text,
                "matcher": h.matcher,
                "continue_turn": h.continue_turn,
                "enabled": h.enabled && !legacy_disabled.contains(&key),
            })
        })
        .collect();
    json!({ "hooks": items })
}

/// Persists enabled/disabled state of a named hook directly on disk (`MessageHook.enabled`, CON-242 amended).
pub fn hooks_toggle(ctx: &BridgeContext, name: &str, scope_raw: &str, enabled: bool) -> Result<Value, String> {
    let name = validate_name(name)?;
    let scope = HookScope::parse(scope_raw)?;
    let places = hook_places(ctx);
    places.set_enabled(scope, &name, enabled)?;
    // Also keep legacy `disabled_hooks.json` cleared for this key so it never masks `MessageHook.enabled`.
    let key = format!("{}:{}", scope.as_str(), name);
    let mut legacy = load_disabled_hooks(&ctx.data_dir);
    if legacy.remove(&key) {
        let path = disabled_hooks_path(&ctx.data_dir);
        let mut sorted: Vec<String> = legacy.into_iter().collect();
        sorted.sort();
        let _ = std::fs::write(&path, serde_json::to_string_pretty(&sorted).unwrap_or_else(|_| "[]".into()));
    }
    Ok(json!({ "ok": true, "hooks": hooks_list(ctx)["hooks"] }))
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
        matcher: if matches!(event, HookEventKind::PreToolCall | HookEventKind::PostToolCall) {
            req.matcher.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
        } else {
            None
        },
        continue_turn: req.continue_turn && event.is_post_turn(),
        enabled: true,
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

/// Queries native Cross-Platform Computer Use status from the daemon (CON-250).
pub fn computer_status(data_dir: &Path) -> Value {
    let Some(client) = Client::find(data_dir) else {
        return json!({ "available": false, "stopped": false });
    };
    client.computer_status().unwrap_or_else(|e| json!({ "available": false, "stopped": false, "error": e }))
}

/// Emergency Kill-Switch: pauses all `computer_act` mutations on the daemon (CON-250).
pub fn computer_stop(data_dir: &Path) -> Result<Value, String> {
    let client = Client::find(data_dir).ok_or_else(|| "multitool-daemon is not running".to_string())?;
    client.computer_stop()
}

/// Resumes `computer_act` mutations on the daemon after an emergency stop (CON-250).
pub fn computer_resume(data_dir: &Path) -> Result<Value, String> {
    let client = Client::find(data_dir).ok_or_else(|| "multitool-daemon is not running".to_string())?;
    client.computer_resume()
}

/// Queries active daemon-hosted background monitors (CON-235).
pub fn monitors_list(data_dir: &Path) -> Value {
    let Some(client) = Client::find(data_dir) else {
        return json!({ "monitors": [] });
    };
    client.monitor_list(None).unwrap_or_else(|e| json!({ "monitors": [], "error": e }))
}

/// Stops an active daemon-hosted background monitor by its ID (CON-235).
pub fn monitor_stop(data_dir: &Path, id: &str) -> Result<Value, String> {
    let trimmed = id.trim();
    if trimmed.is_empty() {
        return Err("monitor id is required".to_string());
    }
    let client = Client::find(data_dir).ok_or_else(|| "multitool-daemon is not running".to_string())?;
    client.monitor_stop(trimmed, None)
}

/// Lists harness skills discovered in `.harness/skills` (project) and `~/.harness/skills` (user).
pub fn skills_list(ctx: &BridgeContext) -> Value {
    let mut out: Vec<Value> = Vec::new();
    let scan_dir = |dir: &Path, scope: &str, out: &mut Vec<Value>| {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let skill_md = path.join("SKILL.md");
            if !skill_md.is_file() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            let raw = std::fs::read_to_string(&skill_md).unwrap_or_default();
            let mut description = String::new();
            for line in raw.lines().take(24) {
                let t = line.trim();
                if let Some(rest) = t.strip_prefix("description:") {
                    description = rest.trim().trim_matches('"').trim_matches('\'').to_string();
                    break;
                }
            }
            if description.is_empty() {
                description = raw
                    .lines()
                    .map(str::trim)
                    .find(|l| !l.is_empty() && !l.starts_with("---") && !l.starts_with('#'))
                    .unwrap_or("")
                    .chars()
                    .take(160)
                    .collect();
            }
            out.push(json!({
                "name": name,
                "scope": scope,
                "description": description,
                "path": skill_md.to_string_lossy(),
            }));
        }
    };

    scan_dir(&ctx.root.join(".harness").join("skills"), "project", &mut out);
    if let Ok(home) = std::env::var("HOME") {
        scan_dir(&PathBuf::from(home).join(".harness").join("skills"), "user", &mut out);
    }
    out.sort_by(|a, b| {
        a["name"]
            .as_str()
            .unwrap_or("")
            .cmp(b["name"].as_str().unwrap_or(""))
    });
    json!({ "skills": out })
}

/// Scaffolds `.harness/` and `docs/` in the project root without overwriting existing files (`/init`).
pub fn project_init(ctx: &BridgeContext) -> Result<Value, String> {
    let mut created: Vec<String> = Vec::new();
    for rel in [".harness", ".harness/skills", ".harness/protocols", ".harness/hooks", "docs"] {
        let p = ctx.root.join(rel);
        if !p.exists() {
            std::fs::create_dir_all(&p)
                .map_err(|e| format!("failed to create {}: {e}", p.display()))?;
            created.push(rel.to_string());
        }
    }
    Ok(json!({
        "ok": true,
        "root": ctx.root.to_string_lossy(),
        "created": created,
    }))
}

/// Sends a live session control operation (`/plan`, `/stepdebug`, `/nick`, `/protocol`) to the daemon.
pub fn session_control_op(
    ctx: &BridgeContext,
    tab_id: u64,
    op: &str,
    payload: Value,
) -> Result<Value, String> {
    let client = Client::find(&ctx.data_dir).ok_or_else(|| "multitool-daemon is not running".to_string())?;
    let mut body = match payload {
        Value::Object(map) => map,
        _ => serde_json::Map::new(),
    };
    body.insert("op".into(), json!(op));
    body.insert("window".into(), json!("ultimatool"));
    body.insert("tab".into(), json!(tab_id));
    body.insert("root".into(), json!(ctx.root.to_string_lossy()));
    if let Some(sid) = ctx.session_id.as_deref() {
        body.insert("session".into(), json!(sid));
    }
    client.conversation_op(&Value::Object(body))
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

fn is_system_noise_message(text: &str) -> bool {
    let t = text.trim_start();
    t.is_empty()
        || t.starts_with("[from the harness]")
        || t.starts_with("[callback:")
        || t.starts_with("[agent:")
        || t.starts_with("[system]")
        || t.starts_with("<CONTEXT_SUMMARY>")
        || t.starts_with("<USER_REQUEST>")
}

fn clean_session_title(raw: &str) -> Option<String> {
    let mut trimmed = raw.trim();
    for prefix in [
        "[telegram_voice_message]:",
        "[telegram_message]:",
        "[ultimatool]:",
    ] {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            trimmed = rest.trim();
        }
    }
    if is_system_noise_message(trimmed) {
        return None;
    }
    let compact = trimmed.split_whitespace().collect::<Vec<_>>().join(" ");
    if compact.is_empty() {
        return None;
    }
    let cut: String = compact.chars().take(72).collect();
    if cut.chars().count() < compact.chars().count() {
        Some(format!("{cut}…"))
    } else {
        Some(cut)
    }
}

/// Lists all currently open live sessions across all windows of `multitool-daemon` (CON-247).
pub fn live_sessions(data_dir: &Path) -> Value {
    let Some(client) = Client::find(data_dir) else {
        return json!({ "connected": false, "sessions": [] });
    };
    match client.conversation_op(&json!({ "op": "live_sessions" })) {
        Ok(reply) => json!({
            "connected": true,
            "sessions": reply["sessions"].as_array().cloned().unwrap_or_default(),
        }),
        Err(err) => json!({
            "connected": true,
            "sessions": [],
            "error": err,
        }),
    }
}

/// Lists live sessions, falling back to `agent_list` on older daemons that predate `live_sessions`.
fn live_sessions_for_ctx(ctx: &BridgeContext) -> Vec<Value> {
    let direct = live_sessions(&ctx.data_dir);
    if direct.get("error").is_none()
        && let Some(arr) = direct["sessions"].as_array()
    {
        return arr.clone();
    }
    if let Ok((_, _, reply)) = window_op_with_reopen(ctx, |w| json!({
        "window": w,
        "op": "agent_list",
        "tab": 0,
    })) {
        return reply["agents"].as_array().cloned().unwrap_or_default();
    }
    Vec::new()
}

/// Delivers a user message to a session currently live in another window (e.g. TUI), using
/// `deliver_user` on new daemons and automatically falling back to `agent_send` on older daemons.
fn deliver_to_live_session(ctx: &BridgeContext, client: &Client, sid: &str, text: &str) -> Result<Value, String> {
    match client.conversation_op(&json!({
        "op": "deliver_user",
        "session": sid,
        "label": "ultimatool",
        "text": text,
    })) {
        Ok(delivered) => Ok(json!({
            "ok": true,
            "mode": "live_elsewhere",
            "session_id": sid,
            "delivered": delivered["delivered"].as_bool().unwrap_or(true),
        })),
        Err(err) if err.contains("window is required") => {
            let (_, _, reply) = window_op_with_reopen(ctx, |w| json!({
                "window": w,
                "op": "agent_send",
                "tab": 0,
                "to": sid,
                "text": text,
            }))?;
            Ok(json!({
                "ok": true,
                "mode": "live_elsewhere",
                "session_id": sid,
                "delivered": reply["delivered"].as_bool().unwrap_or(true),
            }))
        }
        Err(err) => Err(err),
    }
}

/// Lists real `multitool` conversations stored for `ctx.root` (CON-246 amended, CON-247), using
/// bounded head+tail reads so 100+ MB session logs load instantaneously without blocking the UI,
/// enriched with live/running status from `multitool-daemon` and clean human titles.
pub fn project_sessions(ctx: &BridgeContext) -> Value {
    use harness_api::event::Event;

    let root_s = ctx.root.to_string_lossy();
    let dir = harness_daemon::project_dash::sessions_dir(&ctx.data_dir, &root_s);

    struct LiveSessionInfo {
        running: bool,
        adapter: Option<String>,
        model: Option<String>,
        nick: Option<String>,
    }

    // Query currently live sessions from the daemon to mark active/running chats.
    let live_map: HashMap<String, LiveSessionInfo> = live_sessions_for_ctx(ctx)
        .into_iter()
        .filter_map(|s| {
            let id = s["id"].as_str()?.to_string();
            let running = s["running"].as_bool().unwrap_or(false);
            let adapter = s["adapter"].as_str().map(str::to_string);
            let model = s["model"].as_str().map(str::to_string);
            let nick = s["nick"].as_str().map(str::to_string);
            Some((id, LiveSessionInfo { running, adapter, model, nick }))
        })
        .collect();

    #[derive(Default)]
    struct Summary {
        id: String,
        first: Option<String>,
        fallback_first: Option<String>,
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
                    if s.first.is_none()
                        && let Some(clean) = clean_session_title(&text)
                    {
                        s.first = Some(clean);
                    }
                    if s.fallback_first.is_none() {
                        let candidate = harness_api::event::telling_words(&text)
                            .unwrap_or_else(|| text.lines().next().unwrap_or_default().to_string());
                        if !candidate.trim().is_empty() && !is_system_noise_message(&candidate) {
                            s.fallback_first = Some(candidate);
                        }
                    }
                }
                Event::Edited { title, .. } if !title.is_empty() => s.named = Some(title),
                Event::ConversationImported { id: imp_id, title, .. } => {
                    if s.imported.is_none() {
                        s.imported = Some(imp_id.clone());
                        if !title.is_empty() && title != imp_id && !is_system_noise_message(&title) {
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
            let live_info = live_map.get(&s.id);
            let is_live = live_info.is_some();
            let running = live_info.is_some_and(|i| i.running);
            let adapter = live_info.and_then(|i| i.adapter.clone());
            let model = live_info.and_then(|i| i.model.clone()).or(s.model);
            let nick = live_info.and_then(|i| i.nick.clone()).or(s.nick);

            let raw_title = s
                .named
                .or(s.imported_title)
                .or(s.first)
                .or(s.fallback_first)
                .or_else(|| nick.clone())
                .or_else(|| is_live.then(|| format!("Session {}", &s.id[..s.id.len().min(8)])))?;
            let compact = raw_title.split_whitespace().collect::<Vec<_>>().join(" ");
            let cut: String = compact.chars().take(72).collect();
            let title = if cut.chars().count() < compact.chars().count() {
                format!("{cut}…")
            } else {
                cut
            };
            Some(json!({
                "id": s.id,
                "title": title,
                "nick": nick,
                "adapter": adapter,
                "model": model,
                "live": is_live,
                "running": running,
                "last_ms": s.last_ms,
                "size_bytes": s.size_bytes,
            }))
        })
        .collect();

    sessions.sort_by(|a, b| {
        let al = a["live"].as_bool().unwrap_or(false);
        let bl = b["live"].as_bool().unwrap_or(false);
        bl.cmp(&al).then_with(|| {
            let am = a["last_ms"].as_u64().unwrap_or(0);
            let bm = b["last_ms"].as_u64().unwrap_or(0);
            bm.cmp(&am)
        })
    });

    json!({
        "sessions": sessions,
        "sessions_dir": dir.to_string_lossy(),
    })
}

fn classify_inbound_kind(label: &str) -> &'static str {
    match label {
        "telegram" => "telegram",
        "telegram_voice" => "voice",
        l if l.starts_with("agent:") => "agent",
        l if l.starts_with("pipeline:") => "pipeline",
        l if l.starts_with("monitor:") => "monitor",
        _ => "callback",
    }
}

fn truncate_chars(s: &str, max: usize) -> String {
    let trimmed = s.trim();
    let cut: String = trimmed.chars().take(max).collect();
    if cut.chars().count() < trimmed.chars().count() {
        format!("{cut}…")
    } else {
        cut
    }
}

fn compact_tool_summary(input: &Value) -> String {
    if let Some(obj) = input.as_object() {
        for key in [
            "Path",
            "path",
            "CommandLine",
            "command",
            "cmd",
            "query",
            "url",
            "title",
            "text",
            "toolSummary",
            "name",
            "id",
            "map",
        ] {
            if let Some(v) = obj.get(key) {
                if let Some(s) = v.as_str().filter(|s| !s.trim().is_empty()) {
                    return truncate_chars(&s.split_whitespace().collect::<Vec<_>>().join(" "), 120);
                }
                if let Some(n) = v.as_u64() {
                    return format!("{key}={n}");
                }
            }
        }
    }
    let raw = input.to_string();
    if raw == "{}" || raw == "null" {
        String::new()
    } else {
        truncate_chars(&raw, 120)
    }
}

fn extract_map_target(tool_name: &str, input: &Value) -> Option<(&'static str, Option<u64>)> {
    let lower = tool_name.to_ascii_lowercase();
    if lower.contains("mindmap") {
        Some(("mindmaps", input.get("map").and_then(Value::as_u64)))
    } else if lower.contains("flowchart") {
        Some(("flowcharts", input.get("map").and_then(Value::as_u64)))
    } else if lower.contains("map_") {
        Some(("mindmaps", input.get("map").and_then(Value::as_u64)))
    } else {
        None
    }
}

/// Reads the rich conversation transcript for a specific `session_id` of `ctx.root` (CON-246
/// amended, CON-247 amended), parsing real JSONL `Event` entries (user, assistant with collapsible
/// thinking, expandable tool calls with Input/Output/Decision, framed hook cards, color-coded
/// callback/monitor/agent/telegram/pipeline cards, verification & compaction notices) plus live
/// `activity` telemetry (`running`, `phase`, `active_tool`, `live_thinking`, `live_text`).
pub fn project_session_messages(ctx: &BridgeContext, session_id: &str, limit: usize) -> Value {
    use harness_api::event::{Event, HookOutcome};
    use harness_api::state::TaskState;

    if session_id.is_empty() || session_id.contains(['/', '\\']) || session_id.contains("..") {
        return json!({
            "session_id": session_id,
            "messages": [],
            "truncated": false,
            "activity": { "running": false, "phase": "idle" }
        });
    }
    let root_s = ctx.root.to_string_lossy();
    let path = harness_daemon::project_dash::sessions_dir(&ctx.data_dir, &root_s)
        .join(format!("{session_id}.jsonl"));
    if !path.is_file() {
        return json!({
            "session_id": session_id,
            "messages": [],
            "truncated": false,
            "activity": { "running": false, "phase": "idle" }
        });
    }

    let (lines, file_truncated) = read_tail_lines(&path, 2 * 1024 * 1024);
    let cap = limit.clamp(1, 500);

    let mut messages: Vec<Value> = Vec::new();
    let mut tool_index_by_id: HashMap<String, usize> = HashMap::new();
    let mut pending_text = String::new();
    let mut pending_thinking = String::new();
    let mut pending_text_at: u64 = 0;

    let mut state_running = false;
    let mut active_tool: Option<String> = None;
    let mut last_activity_kind: &str = "idle";
    let mut last_usage: Option<Value> = None;

    let flush_assistant = |messages: &mut Vec<Value>,
                           pending_text: &mut String,
                           pending_thinking: &mut String,
                           pending_text_at: &mut u64| {
        let text = pending_text.trim().to_string();
        let thinking = pending_thinking.trim().to_string();
        pending_text.clear();
        pending_thinking.clear();
        if text.is_empty() && thinking.is_empty() {
            return;
        }
        let idx = messages.len();
        let mut msg = json!({
            "id": format!("a-{idx}"),
            "role": "assistant",
            "content": text,
            "at_ms": *pending_text_at,
        });
        if !thinking.is_empty() {
            msg["thinking"] = json!(thinking);
        }
        messages.push(msg);
        *pending_text_at = 0;
    };

    for (line_idx, line) in lines.iter().enumerate() {
        let Ok(entry) = harness_api::event::from_line(line) else {
            continue;
        };
        let at_ms = entry.at_ms;
        match entry.event {
            Event::UserMessage { text } => {
                flush_assistant(&mut messages, &mut pending_text, &mut pending_thinking, &mut pending_text_at);
                let trimmed = text.trim();
                if !trimmed.is_empty() {
                    messages.push(json!({
                        "id": format!("u-{line_idx}"),
                        "role": "user",
                        "content": trimmed,
                        "at_ms": at_ms,
                    }));
                }
            }
            Event::Inbound { label, text } => {
                flush_assistant(&mut messages, &mut pending_text, &mut pending_thinking, &mut pending_text_at);
                let trimmed = text.trim();
                if !trimmed.is_empty() {
                    if label == "ultimatool" {
                        messages.push(json!({
                            "id": format!("u-{line_idx}"),
                            "role": "user",
                            "label": label,
                            "content": trimmed,
                            "at_ms": at_ms,
                        }));
                    } else {
                        messages.push(json!({
                            "id": format!("cb-{line_idx}"),
                            "role": "callback",
                            "kind": classify_inbound_kind(&label),
                            "label": label,
                            "content": trimmed,
                            "at_ms": at_ms,
                        }));
                    }
                }
            }
            Event::Notice { label, text } => {
                flush_assistant(&mut messages, &mut pending_text, &mut pending_thinking, &mut pending_text_at);
                let trimmed = text.trim();
                if !trimmed.is_empty() {
                    messages.push(json!({
                        "id": format!("n-{line_idx}"),
                        "role": "callback",
                        "kind": "notice",
                        "label": label,
                        "content": trimmed,
                        "at_ms": at_ms,
                    }));
                }
            }
            Event::TaskState { to, .. } => {
                state_running = matches!(to, TaskState::Running | TaskState::Verifying);
                if !state_running {
                    active_tool = None;
                    last_activity_kind = "idle";
                    flush_assistant(&mut messages, &mut pending_text, &mut pending_thinking, &mut pending_text_at);
                } else if last_activity_kind == "idle" {
                    last_activity_kind = "waiting";
                }
            }
            Event::TurnStarted { .. } => {
                state_running = true;
                last_activity_kind = "waiting";
            }
            Event::ThinkingDelta { text } => {
                if pending_text_at == 0 {
                    pending_text_at = at_ms;
                }
                pending_thinking.push_str(&text);
                state_running = true;
                last_activity_kind = "thinking";
            }
            Event::TextDelta { text } => {
                if pending_text_at == 0 {
                    pending_text_at = at_ms;
                }
                pending_text.push_str(&text);
                state_running = true;
                last_activity_kind = "typing";
            }
            Event::ModelToolCall { call } | Event::ToolRequested { call, .. } => {
                flush_assistant(&mut messages, &mut pending_text, &mut pending_thinking, &mut pending_text_at);
                active_tool = Some(call.name.clone());
                last_activity_kind = "tool";
                state_running = true;

                if let Some(&existing_idx) = tool_index_by_id.get(&call.id) {
                    if let Some(existing) = messages.get_mut(existing_idx) {
                        if existing["input"].is_null() && !call.input.is_null() {
                            existing["input"] = call.input.clone();
                        }
                        if existing["content"].as_str().unwrap_or_default().is_empty() {
                            existing["content"] = json!(compact_tool_summary(&call.input));
                        }
                    }
                } else {
                    let summary = compact_tool_summary(&call.input);
                    let input_preview = truncate_chars(
                        &serde_json::to_string_pretty(&call.input).unwrap_or_else(|_| call.input.to_string()),
                        4096,
                    );
                    let mut item = json!({
                        "id": format!("t-{}", call.id),
                        "call_id": call.id,
                        "role": "tool",
                        "label": call.name,
                        "content": summary,
                        "input": input_preview,
                        "status": "running",
                        "at_ms": at_ms,
                    });
                    if let Some((tab, map_id)) = extract_map_target(&call.name, &call.input) {
                        item["map_tab"] = json!(tab);
                        if let Some(mid) = map_id {
                            item["map_id"] = json!(mid);
                        }
                    }
                    let pos = messages.len();
                    tool_index_by_id.insert(call.id, pos);
                    messages.push(item);
                }
            }
            Event::ToolDecision { id, allowed, by, reason } => {
                if let Some(&pos) = tool_index_by_id.get(&id)
                    && let Some(item) = messages.get_mut(pos)
                {
                    item["decided_by"] = json!(format!("{by:?}").to_ascii_lowercase());
                    if !allowed {
                        item["status"] = json!("denied");
                        if let Some(r) = reason {
                            item["output"] = json!(r);
                        }
                        active_tool = None;
                    }
                }
            }
            Event::ToolResult { id, output, is_error } => {
                if let Some(&pos) = tool_index_by_id.get(&id)
                    && let Some(item) = messages.get_mut(pos)
                {
                    item["status"] = json!(if is_error { "error" } else { "done" });
                    item["output"] = json!(truncate_chars(&output, 4096));
                }
                active_tool = None;
                if state_running {
                    last_activity_kind = "thinking";
                }
            }
            Event::HookRan { point, hook, outcome, .. } => {
                let (outcome_kind, body) = match outcome {
                    HookOutcome::Ok => continue,
                    HookOutcome::Context { lines } => ("context", lines.join("\n")),
                    HookOutcome::Reminder { lines } => ("reminder", lines.join("\n")),
                    HookOutcome::Continue { lines } => ("continue", lines.join("\n")),
                    HookOutcome::Blocked { reason } => ("blocked", reason),
                    HookOutcome::Failed { message } => ("failed", message),
                };
                flush_assistant(&mut messages, &mut pending_text, &mut pending_thinking, &mut pending_text_at);
                messages.push(json!({
                    "id": format!("h-{line_idx}"),
                    "role": "hook",
                    "point": format!("{point:?}"),
                    "label": hook,
                    "outcome": outcome_kind,
                    "content": truncate_chars(&body, 2048),
                    "at_ms": at_ms,
                }));
            }
            Event::TurnFinished { usage, cost_micro_usd, .. } => {
                flush_assistant(&mut messages, &mut pending_text, &mut pending_thinking, &mut pending_text_at);
                state_running = false;
                active_tool = None;
                last_activity_kind = "idle";
                last_usage = Some(json!({
                    "input": usage.input,
                    "output": usage.output,
                    "cache_read": usage.cache_read,
                    "cost_micro_usd": cost_micro_usd,
                }));
            }
            Event::Verification { pass, evidence } => {
                flush_assistant(&mut messages, &mut pending_text, &mut pending_thinking, &mut pending_text_at);
                messages.push(json!({
                    "id": format!("v-{line_idx}"),
                    "role": "callback",
                    "kind": if pass { "verification_pass" } else { "error" },
                    "label": if pass { "Verification Passed" } else { "Verification Failed" },
                    "content": truncate_chars(&evidence, 2048),
                    "at_ms": at_ms,
                }));
            }
            Event::ContextSummary { text } => {
                flush_assistant(&mut messages, &mut pending_text, &mut pending_thinking, &mut pending_text_at);
                messages.push(json!({
                    "id": format!("c-{line_idx}"),
                    "role": "callback",
                    "kind": "compaction",
                    "label": "Context Compacted",
                    "content": truncate_chars(&text, 600),
                    "at_ms": at_ms,
                }));
            }
            Event::BackendCompacted => {
                flush_assistant(&mut messages, &mut pending_text, &mut pending_thinking, &mut pending_text_at);
                messages.push(json!({
                    "id": format!("c-{line_idx}"),
                    "role": "callback",
                    "kind": "compaction",
                    "label": "Context Compacted",
                    "content": "Conversation context was compacted.",
                    "at_ms": at_ms,
                }));
            }
            Event::Error { source, message } => {
                flush_assistant(&mut messages, &mut pending_text, &mut pending_thinking, &mut pending_text_at);
                state_running = false;
                active_tool = None;
                last_activity_kind = "idle";
                messages.push(json!({
                    "id": format!("e-{line_idx}"),
                    "role": "callback",
                    "kind": "error",
                    "label": source,
                    "content": message,
                    "at_ms": at_ms,
                }));
            }
            _ => {}
        }
    }

    // Check daemon's live_sessions_for_ctx to confirm whether the session is currently running.
    // When a real daemon is reachable, its live-session table is authoritative (a session not
    // listed as running by the daemon is idle even if its JSONL ended mid-turn). Only fall back
    // to transcript-derived `state_running` when no daemon is reachable (e.g. offline/unit tests).
    let daemon_connected = Client::find(&ctx.data_dir).is_some();
    let daemon_running = live_sessions_for_ctx(ctx)
        .iter()
        .find(|s| s["id"].as_str() == Some(session_id))
        .and_then(|s| s["running"].as_bool());
    let is_running = if daemon_connected {
        daemon_running.unwrap_or(false)
    } else {
        daemon_running.unwrap_or(state_running)
    };

    let live_thinking = if is_running && !pending_thinking.trim().is_empty() {
        Some(truncate_chars(&pending_thinking, 2000))
    } else {
        None
    };
    let live_text = if is_running && !pending_text.trim().is_empty() {
        Some(pending_text.clone())
    } else {
        None
    };

    // If not currently running, flush any remaining partial assistant text into messages.
    if !is_running {
        flush_assistant(&mut messages, &mut pending_text, &mut pending_thinking, &mut pending_text_at);
    }

    let phase = if !is_running {
        "idle"
    } else if active_tool.is_some() {
        "tool"
    } else if live_text.is_some() {
        "typing"
    } else if live_thinking.is_some() || last_activity_kind == "thinking" {
        "thinking"
    } else {
        "waiting"
    };

    let extra_truncated = messages.len() > cap;
    if extra_truncated {
        let drop_n = messages.len() - cap;
        messages.drain(..drop_n);
    }

    json!({
        "session_id": session_id,
        "messages": messages,
        "truncated": file_truncated || extra_truncated,
        "activity": {
            "running": is_running,
            "phase": phase,
            "active_tool": active_tool,
            "live_thinking": live_thinking,
            "live_text": live_text,
            "usage": last_usage,
        },
    })
}

/// Request payload for sending a chat message from Harness Ultimatool (CON-247).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatSendRequest {
    pub tab_id: u64,
    #[serde(default)]
    pub session_id: Option<String>,
    pub text: String,
    #[serde(default)]
    pub adapter: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default)]
    pub attachments: Vec<String>,
}

const MAX_BUFFERED_EVENTS: usize = 1000;

struct DesktopWindowState {
    window: String,
    _client: Client,
    events: Arc<Mutex<VecDeque<(u64, Value)>>>,
    next_seq: Arc<AtomicU64>,
    tab_sessions: Mutex<HashMap<u64, String>>,
    tab_choices: Mutex<HashMap<u64, (String, String)>>,
    tab_modes: Mutex<HashMap<u64, String>>,
}

type WindowRegistry = HashMap<(PathBuf, PathBuf), Arc<DesktopWindowState>>;

static DESKTOP_WINDOWS: OnceLock<Mutex<WindowRegistry>> = OnceLock::new();
static WINDOW_COUNTER: AtomicU64 = AtomicU64::new(1);

fn desktop_windows() -> &'static Mutex<WindowRegistry> {
    DESKTOP_WINDOWS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn config_candidates() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(explicit) = std::env::var("MULTITOOL_CONFIG")
        && !explicit.trim().is_empty()
    {
        out.push(PathBuf::from(explicit));
    }
    // Primary profile store shared with `multitool` CLI (CON-120, ADR 0026).
    if let Ok(multitool_home) = std::env::var("MULTITOOL_HOME")
        && !multitool_home.trim().is_empty()
    {
        out.push(PathBuf::from(multitool_home).join("profiles/default/profile.toml"));
    }
    if let Ok(home) = std::env::var("HOME")
        && !home.trim().is_empty()
    {
        out.push(PathBuf::from(&home).join(".harness/profiles/default/profile.toml"));
    }
    #[cfg(target_os = "windows")]
    if let Ok(profile) = std::env::var("USERPROFILE")
        && !profile.trim().is_empty()
    {
        out.push(PathBuf::from(profile).join(".harness/profiles/default/profile.toml"));
    }
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME")
        && !xdg.trim().is_empty()
    {
        let base = PathBuf::from(xdg).join("harness-multitool");
        out.push(base.join("profiles/default/config.toml"));
        out.push(base.join("config.toml"));
    }
    if let Ok(home) = std::env::var("HOME") {
        let base = PathBuf::from(&home).join(".config/harness-multitool");
        out.push(base.join("profiles/default/config.toml"));
        out.push(base.join("config.toml"));
        #[cfg(target_os = "macos")]
        {
            let mac = PathBuf::from(&home).join("Library/Application Support/harness-multitool");
            out.push(mac.join("profiles/default/config.toml"));
            out.push(mac.join("config.toml"));
        }
    }
    #[cfg(target_os = "windows")]
    if let Ok(appdata) = std::env::var("APPDATA") {
        let base = PathBuf::from(appdata).join("harness-multitool");
        out.push(base.join("profiles/default/config.toml"));
        out.push(base.join("config.toml"));
    }
    out
}

/// Parses `harness_session::Settings` from a `profile.toml` / `config.toml` document, preserving
/// every field (`delegate_skip`, `zero_trust`, `prompt_load`, `hooks_off`, `plan_first`, etc.)
/// and giving `[session.*]` tables precedence over legacy top-level `[providers]`/`[auth]`/`[mcp_servers]`
/// (CON-190 amended, journal#3285).
fn load_user_settings_from_toml(raw: &str) -> Option<harness_session::Settings> {
    let val = toml::from_str::<Value>(raw).ok()?;
    let src = val.get("session").unwrap_or(&val);
    let mut settings = serde_json::from_value::<harness_session::Settings>(src.clone())
        .unwrap_or_else(|_| {
            let mut fallback = harness_session::Settings::default();
            if let Some(p) = src.get("provider").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                fallback.provider = p.to_string();
            }
            if let Some(m) = src.get("model").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                fallback.model = m.to_string();
            }
            if let Some(mt) = src.get("max_tokens").and_then(Value::as_u64) {
                fallback.max_tokens = mt as u32;
            }
            if let Some(skip) = src.get("delegate_skip").and_then(Value::as_bool) {
                fallback.delegate_skip = skip;
            }
            if let Some(zt) = src.get("zero_trust").and_then(|v| serde_json::from_value(v.clone()).ok()) {
                fallback.zero_trust = zt;
            }
            if let Some(obj) = src.get("providers").and_then(Value::as_object) {
                for (k, v) in obj {
                    fallback.providers.insert(k.clone(), v.clone());
                }
            }
            if let Some(obj) = src.get("auth").and_then(Value::as_object) {
                for (k, v) in obj {
                    fallback.auth.insert(k.clone(), v.clone());
                }
            }
            if let Some(obj) = src.get("mcp_servers").and_then(Value::as_object) {
                for (k, v) in obj {
                    fallback.mcp_servers.insert(k.clone(), v.clone());
                }
            }
            fallback
        });

    // Merge legacy top-level `[providers]`, `[auth]`, `[mcp_servers]` underneath `[session.*]` so
    // explicit `[session.providers.ollama].permissions = "skip"` is never shadowed by top-level tables.
    if val.get("session").is_some() {
        if let Some(obj) = val.get("providers").and_then(Value::as_object) {
            for (k, v) in obj {
                match settings.providers.get_mut(k) {
                    Some(Value::Object(existing)) => {
                        if let Some(top_map) = v.as_object() {
                            for (fk, fv) in top_map {
                                existing.entry(fk.clone()).or_insert_with(|| fv.clone());
                            }
                        }
                    }
                    None => {
                        settings.providers.insert(k.clone(), v.clone());
                    }
                    _ => {}
                }
            }
        }
        if let Some(obj) = val.get("auth").and_then(Value::as_object) {
            for (k, v) in obj {
                settings.auth.entry(k.clone()).or_insert_with(|| v.clone());
            }
        }
        if let Some(obj) = val.get("mcp_servers").and_then(Value::as_object) {
            for (k, v) in obj {
                settings.mcp_servers.entry(k.clone()).or_insert_with(|| v.clone());
            }
        }
    }

    // Seed standard native delegate adapters so `authorized_models` & `choose` discover every
    // installed delegate (`agy`, `claude-code`, `codex`, `opencode`, `ollama`) while preserving
    // any explicit overrides from the user's config (CON-247).
    for (name, kind) in [
        ("agy", "agy"),
        ("claude-code", "claude-code"),
        ("codex", "codex"),
        ("opencode", "opencode"),
        ("ollama", "ollama"),
    ] {
        let entry = settings
            .providers
            .entry(name.to_string())
            .or_insert_with(|| json!({ "kind": kind }));
        if let Some(obj) = entry.as_object_mut() {
            obj.entry("kind".to_string()).or_insert_with(|| json!(kind));
        }
    }
    Some(settings)
}

/// Loads the user's real `harness_session::Settings` from `profile.toml` / `config.toml` when
/// present, falling back cleanly to `Settings::default()`.
fn load_user_settings() -> harness_session::Settings {
    for path in config_candidates() {
        let Ok(raw) = std::fs::read_to_string(&path) else {
            continue;
        };
        if let Some(settings) = load_user_settings_from_toml(&raw) {
            return settings;
        }
    }
    load_user_settings_from_toml("").unwrap_or_default()
}

/// Normalizes raw `multitool-daemon` conversation subscription payloads into flat desktop events
/// (`turn_started`, `text`, `thinking`, `tool_call`, `ask`, `ask_withdrawn`, `error`, `turn_finished`).
fn normalize_daemon_event(payload: Value) -> Vec<Value> {
    let kind = payload["kind"].as_str().unwrap_or_default();
    let tab = payload["tab"].as_u64().unwrap_or(0);
    match kind {
        "entry" => {
            let Some(line) = payload["line"].as_str() else {
                return Vec::new();
            };
            let Ok(entry) = serde_json::from_str::<Value>(line) else {
                return Vec::new();
            };
            match entry["event"].as_str().unwrap_or_default() {
                "user_message" => vec![json!({
                    "kind": "user_message",
                    "tab": tab,
                    "text": entry["text"].as_str().unwrap_or_default(),
                })],
                "turn_started" => vec![json!({
                    "kind": "turn_started",
                    "tab": tab,
                    "provider": entry["provider"],
                    "model": entry["model"],
                })],
                "text_delta" => vec![json!({
                    "kind": "text",
                    "tab": tab,
                    "text": entry["text"].as_str().unwrap_or_default(),
                })],
                "thinking_delta" => vec![json!({
                    "kind": "thinking",
                    "tab": tab,
                    "text": entry["text"].as_str().unwrap_or_default(),
                })],
                "tool_call" => vec![json!({
                    "kind": "tool_call",
                    "tab": tab,
                    "id": entry["id"].as_str().unwrap_or_default(),
                    "name": entry["name"].as_str().unwrap_or("tool"),
                    "summary": compact_tool_summary(&entry["input"]),
                    "input": truncate_chars(&serde_json::to_string_pretty(&entry["input"]).unwrap_or_default(), 4096),
                })],
                "model_tool_call" | "tool_requested" => {
                    let call = &entry["call"];
                    let name = call["name"].as_str().unwrap_or("tool");
                    let mut ev = json!({
                        "kind": "tool_call",
                        "tab": tab,
                        "id": call["id"].as_str().unwrap_or_default(),
                        "name": name,
                        "summary": compact_tool_summary(&call["input"]),
                        "input": truncate_chars(&serde_json::to_string_pretty(&call["input"]).unwrap_or_default(), 4096),
                    });
                    if let Some((map_tab, map_id)) = extract_map_target(name, &call["input"]) {
                        ev["map_tab"] = json!(map_tab);
                        if let Some(mid) = map_id {
                            ev["map_id"] = json!(mid);
                        }
                    }
                    vec![ev]
                }
                "tool_decision" => vec![json!({
                    "kind": "tool_decision",
                    "tab": tab,
                    "id": entry["id"].as_str().unwrap_or_default(),
                    "allowed": entry["allowed"].as_bool().unwrap_or(true),
                    "by": entry["by"].as_str().unwrap_or_default(),
                    "reason": entry["reason"],
                })],
                "tool_result" => vec![json!({
                    "kind": "tool_result",
                    "tab": tab,
                    "id": entry["id"].as_str().unwrap_or_default(),
                    "is_error": entry["is_error"].as_bool().unwrap_or(false),
                    "output": truncate_chars(entry["output"].as_str().unwrap_or_default(), 4096),
                })],
                "turn_prompt" => vec![json!({
                    "kind": "turn_prompt",
                    "tab": tab,
                    "turn": entry["turn"].as_u64().unwrap_or(0),
                    "provider": entry["provider"].as_str().unwrap_or_default(),
                    "model": entry["model"].as_str().unwrap_or_default(),
                    "system": entry["system"].as_str().unwrap_or_default(),
                    "system_tokens": entry["system_tokens"].as_u64().unwrap_or(0),
                    "tools_count": entry["tools_count"].as_u64().unwrap_or(0),
                    "tool_names": entry["tool_names"],
                    "messages_count": entry["messages_count"].as_u64().unwrap_or(0),
                    "hook_injections": entry["hook_injections"],
                    "raw_messages": entry["raw_messages"],
                })],
                "hook_ran" => {
                    let outcome = &entry["outcome"];
                    let kind_str = outcome["kind"].as_str().unwrap_or("ok");
                    if kind_str == "ok" {
                        Vec::new()
                    } else {
                        let body = outcome["lines"]
                            .as_array()
                            .map(|arr| {
                                arr.iter()
                                    .filter_map(Value::as_str)
                                    .collect::<Vec<_>>()
                                    .join("\n")
                            })
                            .or_else(|| outcome["reason"].as_str().map(str::to_string))
                            .or_else(|| outcome["message"].as_str().map(str::to_string))
                            .unwrap_or_default();
                        vec![json!({
                            "kind": "hook",
                            "tab": tab,
                            "point": entry["point"].as_str().unwrap_or_default(),
                            "hook": entry["hook"].as_str().unwrap_or("hook"),
                            "outcome": kind_str,
                            "text": truncate_chars(&body, 2048),
                        })]
                    }
                }
                "inbound" => {
                    let label = entry["label"].as_str().unwrap_or("callback");
                    vec![json!({
                        "kind": "inbound",
                        "tab": tab,
                        "inbound_kind": classify_inbound_kind(label),
                        "label": label,
                        "text": entry["text"].as_str().unwrap_or_default(),
                    })]
                }
                "notice" => vec![json!({
                    "kind": "inbound",
                    "tab": tab,
                    "inbound_kind": "notice",
                    "label": entry["label"].as_str().unwrap_or("notice"),
                    "text": entry["text"].as_str().unwrap_or_default(),
                })],
                "research_mode" => vec![json!({
                    "kind": "research_mode",
                    "tab": tab,
                    "on": entry["on"].as_bool().unwrap_or(false),
                    "by": entry["by"].as_str().unwrap_or_default(),
                })],
                "plan_mode" => vec![json!({
                    "kind": "plan_mode",
                    "tab": tab,
                    "on": entry["on"].as_bool().unwrap_or(false),
                    "by": entry["by"].as_str().unwrap_or_default(),
                })],
                "step_debug" => vec![json!({
                    "kind": "step_debug",
                    "tab": tab,
                    "on": entry["on"].as_bool().unwrap_or(false),
                    "by": entry["by"].as_str().unwrap_or_default(),
                })],
                "task_state" => vec![json!({
                    "kind": "task_state",
                    "tab": tab,
                    "to": entry["to"].as_str().unwrap_or_default(),
                })],
                "error" => vec![json!({
                    "kind": "error",
                    "tab": tab,
                    "message": entry["message"].as_str().unwrap_or("Unknown error"),
                })],
                "turn_finished" => vec![json!({
                    "kind": "turn_finished",
                    "tab": tab,
                    "usage": entry["usage"],
                    "cost_micro_usd": entry["cost_micro_usd"],
                })],
                _ => Vec::new(),
            }
        }
        "ended" => {
            let mut out = Vec::new();
            if let Some(failed) = payload["end"]["failed"].as_str() {
                out.push(json!({
                    "kind": "error",
                    "tab": tab,
                    "message": failed,
                }));
            }
            out.push(json!({
                "kind": "turn_finished",
                "tab": tab,
            }));
            out
        }
        "user_message" | "turn_started" | "text" | "text_delta" | "thinking" | "thinking_delta" | "tool_call" | "tool" | "ask" | "ask_withdrawn" | "error" | "turn_finished" | "done" | "progress" | "research_mode" | "plan_mode" | "step_debug" => {
            vec![payload]
        }
        _ => Vec::new(),
    }
}

fn normalize_provider(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "antigravity" | "agy" => "agy".to_string(),
        "claude code" | "claude-code" | "claudecode" => "claude-code".to_string(),
        "codex" | "codex cli" => "codex".to_string(),
        "opencode" | "open code" => "opencode".to_string(),
        "ollama" => "ollama".to_string(),
        "anthropic" => "anthropic".to_string(),
        "openai" => "openai".to_string(),
        "chatgpt" => "chatgpt".to_string(),
        other => other.to_string(),
    }
}

fn open_desktop_window(client: &Client, ctx: &BridgeContext) -> Result<Arc<DesktopWindowState>, String> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let seq = WINDOW_COUNTER.fetch_add(1, Ordering::SeqCst);
    let window = format!("ultimatool-{}-{now}-{seq}", std::process::id());
    let settings = load_user_settings();
    let env = harness_session::this_environment();
    let root_s = ctx.root.to_string_lossy().into_owned();
    client.conversation_op(&json!({
        "window": window,
        "op": "open",
        "root": root_s,
        "settings": settings,
        "env": env,
    }))?;

    let events = Arc::new(Mutex::new(VecDeque::with_capacity(256)));
    let next_seq = Arc::new(AtomicU64::new(1));
    let events_bg = events.clone();
    let next_seq_bg = next_seq.clone();
    let rx = client.subscribe("conversations", &window, 0);
    std::thread::spawn(move || {
        while let Ok(batch) = rx.recv() {
            let mut guard = events_bg.lock().expect("desktop events");
            for item in batch {
                let raw = item.get("event").cloned().unwrap_or(item);
                for normalized in normalize_daemon_event(raw) {
                    let seq_num = next_seq_bg.fetch_add(1, Ordering::SeqCst);
                    guard.push_back((seq_num, normalized));
                    while guard.len() > MAX_BUFFERED_EVENTS {
                        guard.pop_front();
                    }
                }
            }
        }
    });

    Ok(Arc::new(DesktopWindowState {
        window,
        _client: client.clone(),
        events,
        next_seq,
        tab_sessions: Mutex::new(HashMap::new()),
        tab_choices: Mutex::new(HashMap::new()),
        tab_modes: Mutex::new(HashMap::new()),
    }))
}

fn ensure_desktop_window(ctx: &BridgeContext) -> Result<(Client, Arc<DesktopWindowState>), String> {
    let client = Client::find(&ctx.data_dir).ok_or_else(|| "multitool-daemon is not running".to_string())?;
    let key = (ctx.data_dir.clone(), ctx.root.clone());
    if let Some(existing) = desktop_windows().lock().expect("desktop windows").get(&key).cloned() {
        return Ok((client, existing));
    }
    let opened = open_desktop_window(&client, ctx)?;
    desktop_windows().lock().expect("desktop windows").insert(key, opened.clone());
    Ok((client, opened))
}

fn reset_desktop_window(ctx: &BridgeContext) {
    let key = (ctx.data_dir.clone(), ctx.root.clone());
    desktop_windows().lock().expect("desktop windows").remove(&key);
}

fn window_op_with_reopen(ctx: &BridgeContext, build_op: impl Fn(&str) -> Value) -> Result<(Client, Arc<DesktopWindowState>, Value), String> {
    let (client, state) = ensure_desktop_window(ctx)?;
    let op = build_op(&state.window);
    match client.conversation_op(&op) {
        Ok(reply) => Ok((client, state, reply)),
        Err(err) if err.contains("not open here") || err.contains("no such window") => {
            reset_desktop_window(ctx);
            let (client2, state2) = ensure_desktop_window(ctx)?;
            let op2 = build_op(&state2.window);
            let reply = client2.conversation_op(&op2)?;
            Ok((client2, state2, reply))
        }
        Err(err) => Err(err),
    }
}

/// Lists all authorized adapters and models for this machine/profile from `multitool-daemon` (CON-247).
pub fn authorized_models(ctx: &BridgeContext) -> Value {
    match window_op_with_reopen(ctx, |w| json!({ "window": w, "op": "model_list", "tab": 0 })) {
        Ok((_, _, reply)) => json!({
            "connected": true,
            "current": reply["current"],
            "adapters": reply["adapters"].as_array().cloned().unwrap_or_default(),
        }),
        Err(err) => json!({
            "connected": false,
            "adapters": [],
            "error": err,
        }),
    }
}

fn compose_message_with_attachments(raw_text: &str, attachments: &[String]) -> String {
    let mut parts: Vec<String> = Vec::new();
    for p in attachments {
        let trimmed = p.trim();
        if !trimmed.is_empty() {
            parts.push(format!("'{trimmed}'"));
        }
    }
    let body = raw_text.trim();
    if !body.is_empty() {
        parts.push(body.to_string());
    }
    parts.join("\n")
}

fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 { TABLE[((n >> 6) & 63) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[(n & 63) as usize] as char } else { '=' });
    }
    out
}

fn base64_decode(input: &str) -> Result<Vec<u8>, String> {
    let cleaned: Vec<u8> = input
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    if !cleaned.len().is_multiple_of(4) {
        return Err("invalid base64 length".to_string());
    }
    let val = |c: u8| -> Result<u32, String> {
        match c {
            b'A'..=b'Z' => Ok((c - b'A') as u32),
            b'a'..=b'z' => Ok((c - b'a' + 26) as u32),
            b'0'..=b'9' => Ok((c - b'0' + 52) as u32),
            b'+' => Ok(62),
            b'/' => Ok(63),
            _ => Err(format!("invalid base64 byte: {}", c as char)),
        }
    };
    let mut out = Vec::with_capacity(cleaned.len() / 4 * 3);
    for chunk in cleaned.as_chunks::<4>().0 {
        let v0 = val(chunk[0])?;
        let v1 = val(chunk[1])?;
        let pad2 = chunk[2] == b'=';
        let pad3 = chunk[3] == b'=';
        let v2 = if pad2 { 0 } else { val(chunk[2])? };
        let v3 = if pad3 { 0 } else { val(chunk[3])? };
        let n = (v0 << 18) | (v1 << 12) | (v2 << 6) | v3;
        out.push(((n >> 16) & 0xff) as u8);
        if !pad2 {
            out.push(((n >> 8) & 0xff) as u8);
        }
        if !pad3 {
            out.push((n & 0xff) as u8);
        }
    }
    Ok(out)
}

/// Inspects a local file selected or pasted as a chat attachment, returning metadata and an
/// inline `preview_url` data URI for raster images up to 4 MB (CON-247 amended).
pub fn inspect_attachment(path: &Path) -> Value {
    let name = path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string_lossy().into_owned());
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let mime = match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "pdf" => "application/pdf",
        "json" => "application/json",
        "md" => "text/markdown",
        "txt" | "log" | "rs" | "ts" | "tsx" | "js" | "py" | "toml" | "yaml" | "yml" => "text/plain",
        _ => "application/octet-stream",
    };
    let is_image = mime.starts_with("image/");
    let size_bytes = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    let preview_url = if is_image && size_bytes > 0 && size_bytes <= 4 * 1024 * 1024 {
        std::fs::read(path)
            .ok()
            .map(|bytes| format!("data:{mime};base64,{}", base64_encode(&bytes)))
    } else {
        None
    };
    json!({
        "path": path.to_string_lossy(),
        "name": name,
        "size_bytes": size_bytes,
        "is_image": is_image,
        "mime": mime,
        "preview_url": preview_url,
    })
}

/// Saves a pasted/dropped image (base64 payload) into `<data_dir>/attachments/paste-<ts>.<ext>`
/// and returns its `inspect_attachment` metadata so agents can read it natively via `read_file`.
pub fn save_clipboard_image(data_dir: &Path, base64_data: &str, ext: &str) -> Result<Value, String> {
    let safe_ext = match ext.trim().trim_start_matches('.').to_ascii_lowercase().as_str() {
        "jpg" | "jpeg" => "jpg",
        "webp" => "webp",
        "gif" => "gif",
        _ => "png",
    };
    let stripped = base64_data
        .split_once(',')
        .map(|(_, b64)| b64)
        .unwrap_or(base64_data);
    let bytes = base64_decode(stripped)?;
    if bytes.is_empty() || bytes.len() > 20 * 1024 * 1024 {
        return Err("image attachment must be between 1 byte and 20 MB".to_string());
    }
    let dir = data_dir.join("attachments");
    std::fs::create_dir_all(&dir).map_err(|e| format!("create attachments dir: {e}"))?;
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let seq = WINDOW_COUNTER.fetch_add(1, Ordering::SeqCst);
    let file_path = dir.join(format!("paste-{ts}-{seq}.{safe_ext}"));
    std::fs::write(&file_path, &bytes).map_err(|e| format!("write attachment: {e}"))?;
    Ok(inspect_attachment(&file_path))
}

/// One-shot handoff payload written by `multitool desktop reload` and consumed atomically by
/// Harness Ultimatool on startup so a rebuilt desktop binary reopens the exact project, attaches
/// the active session, restores tab/theme, and wakes the agent via `callback_url` (CON-251).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RelaunchState {
    #[serde(default)]
    pub project_root: Option<String>,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub active_tab: Option<String>,
    #[serde(default)]
    pub theme: Option<String>,
    #[serde(default)]
    pub callback_url: Option<String>,
    pub created_at_ms: u64,
}

const RELAUNCH_FILE: &str = "ultimatool-relaunch.json";
const RELAUNCH_TTL_MS: u64 = 120_000;

fn now_unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// Atomically writes `<data_dir>/ultimatool-relaunch.json` for a single upcoming launch (CON-251).
pub fn write_relaunch_state(data_dir: &Path, state: &RelaunchState) -> Result<PathBuf, String> {
    std::fs::create_dir_all(data_dir).map_err(|e| format!("create data_dir: {e}"))?;
    let path = data_dir.join(RELAUNCH_FILE);
    let tmp = data_dir.join(format!("{RELAUNCH_FILE}.tmp"));
    let body = serde_json::to_vec_pretty(state).map_err(|e| format!("encode relaunch state: {e}"))?;
    std::fs::write(&tmp, &body).map_err(|e| format!("write relaunch temp file: {e}"))?;
    std::fs::rename(&tmp, &path).map_err(|e| format!("commit relaunch file: {e}"))?;
    Ok(path)
}

/// Atomically reads and removes `<data_dir>/ultimatool-relaunch.json` (CON-251).
/// Returns `None` if absent, invalid, or older than 120 seconds so normal cold starts remain
/// 100% zero-auto-scan (CON-246).
pub fn take_relaunch_state(data_dir: &Path) -> Option<RelaunchState> {
    let path = data_dir.join(RELAUNCH_FILE);
    let raw = std::fs::read_to_string(&path).ok()?;
    let _ = std::fs::remove_file(&path);
    let state: RelaunchState = serde_json::from_str(&raw).ok()?;
    if state.created_at_ms == 0 {
        return None;
    }
    let age_ms = now_unix_ms().saturating_sub(state.created_at_ms);
    if age_ms > RELAUNCH_TTL_MS {
        return None;
    }
    Some(state)
}

/// Posts a JSON notification (`{"uuid", "type": "notification", "label", "text"}`) to a
/// harness session `callback_url` over HTTP/1.1 without external HTTP client dependencies (CON-251).
pub fn notify_relaunch_callback(callback_url: &str, label: &str, text: &str) -> Result<Value, String> {
    let url = callback_url.trim();
    let rest = url
        .strip_prefix("http://")
        .ok_or_else(|| format!("unsupported callback_url scheme (expected http://): {url}"))?;
    let (authority, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    let addr = authority
        .to_socket_addrs()
        .map_err(|e| format!("resolve callback host {authority}: {e}"))?
        .next()
        .ok_or_else(|| format!("no address for callback host {authority}"))?;
    let seq = WINDOW_COUNTER.fetch_add(1, Ordering::SeqCst);
    let uuid = format!("ultimatool-reload-{}-{seq}", now_unix_ms());
    let payload = serde_json::to_string(&json!({
        "uuid": uuid,
        "type": "notification",
        "label": label,
        "text": text,
    }))
    .map_err(|e| format!("encode callback payload: {e}"))?;
    let req = format!(
        "POST {path} HTTP/1.1\r\nHost: {authority}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
        payload.len()
    );
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(2))
        .map_err(|e| format!("connect callback {authority}: {e}"))?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    stream
        .write_all(req.as_bytes())
        .map_err(|e| format!("write callback request: {e}"))?;
    let mut resp = String::new();
    let _ = stream.read_to_string(&mut resp);
    let status_line = resp.lines().next().unwrap_or_default().to_string();
    let ok = status_line.contains(" 200 ") || status_line.contains(" 201 ") || status_line.contains(" 202 ");
    Ok(json!({
        "ok": ok,
        "status": status_line,
    }))
}

/// Attaches Ultimatool's persistent daemon window to `session_id` on `tab_id` with
/// `shared: true` (CON-249) so both `multitool` (TUI) and Harness Ultimatool stream live events
/// and co-edit the same conversation simultaneously. Falls back gracefully to `live_elsewhere` on
/// older daemons that predate CON-249.
pub fn chat_attach(ctx: &BridgeContext, tab_id: u64, session_id: &str) -> Result<Value, String> {
    let sid = session_id.trim();
    if sid.is_empty() {
        return Err("session_id is required".to_string());
    }
    let (client, state) = ensure_desktop_window(ctx)?;
    let res = client.conversation_op(&json!({
        "window": state.window,
        "op": "resume",
        "tab": tab_id,
        "text": sid,
        "shared": true,
    }))?;
    if res["elsewhere"] == true {
        return Ok(json!({
            "ok": true,
            "mode": "live_elsewhere",
            "attached": false,
            "window": state.window,
            "tab_id": tab_id,
            "session_id": sid,
        }));
    }
    let shared = res["shared"] == true;
    state.tab_sessions.lock().expect("tab_sessions").insert(tab_id, sid.to_string());
    Ok(json!({
        "ok": true,
        "mode": if shared { "shared" } else { "owned" },
        "attached": res["attached"] == true,
        "window": state.window,
        "tab_id": tab_id,
        "session_id": sid,
    }))
}

/// Sends a user chat message through `multitool-daemon` (CON-247, CON-249).
/// - Attaches with `shared: true` when `req.session_id` is open in another live window (e.g. TUI)
///   so `op: "prompt"` runs as a real `Event::UserMessage` mirrored in both TUI and Ultimatool.
/// - Gracefully falls back to `deliver_user` (`mode: "live_elsewhere"`) on older daemons that
///   return `{"elsewhere": true}`.
pub fn chat_send(ctx: &BridgeContext, req: ChatSendRequest) -> Result<Value, String> {
    let text = compose_message_with_attachments(&req.text, &req.attachments);
    if text.is_empty() {
        return Err("message text or attachment is required".to_string());
    }
    let (client, state) = ensure_desktop_window(ctx)?;
    let tab = req.tab_id;
    let mut mode = "owned";

    // Resume or attach to an existing session into this tab if not yet bound.
    if let Some(sid) = req.session_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let already = state.tab_sessions.lock().expect("tab_sessions").get(&tab).cloned();
        if already.as_deref() != Some(sid) {
            let res = client.conversation_op(&json!({
                "window": state.window,
                "op": "resume",
                "tab": tab,
                "text": sid,
                "shared": true,
            }))?;
            if res["elsewhere"] == true {
                return deliver_to_live_session(ctx, &client, sid, &text);
            }
            if res["shared"] == true {
                mode = "shared";
            }
            state.tab_sessions.lock().expect("tab_sessions").insert(tab, sid.to_string());
        }
    }

    // Apply adapter/model choice if provided and changed (only on owned tabs).
    if mode == "owned"
        && let (Some(raw_adapter), Some(model)) = (
            req.adapter.as_deref().map(str::trim).filter(|s| !s.is_empty()),
            req.model.as_deref().map(str::trim).filter(|s| !s.is_empty()),
        )
    {
        let provider = normalize_provider(raw_adapter);
        let desired = (provider.clone(), model.to_string());
        let same = state.tab_choices.lock().expect("tab_choices").get(&tab) == Some(&desired);
        if !same {
            let _ = client.conversation_op(&json!({
                "window": state.window,
                "op": "choose",
                "tab": tab,
                "provider": provider,
                "model": model,
            }));
            state.tab_choices.lock().expect("tab_choices").insert(tab, desired);
        }
    }

    // Sync plan/debug mode if changed (only on owned tabs).
    if mode == "owned"
        && let Some(desired_mode) = req.mode.as_deref().map(str::trim).filter(|s| !s.is_empty())
    {
        let prev = state.tab_modes.lock().expect("tab_modes").get(&tab).cloned();
        if prev.as_deref() != Some(desired_mode) {
            let _ = client.conversation_op(&json!({
                "window": state.window,
                "op": "research",
                "tab": tab,
                "on": desired_mode == "research",
            }));
            let _ = client.conversation_op(&json!({
                "window": state.window,
                "op": "plan",
                "tab": tab,
                "on": desired_mode == "plan",
            }));
            let _ = client.conversation_op(&json!({
                "window": state.window,
                "op": "step_debug",
                "tab": tab,
                "on": desired_mode == "debug",
            }));
            state.tab_modes.lock().expect("tab_modes").insert(tab, desired_mode.to_string());
        }
    }

    // Dispatch the actual prompt!
    client.conversation_op(&json!({
        "window": state.window,
        "op": "prompt",
        "tab": tab,
        "text": text,
    }))?;

    let session_id = client
        .conversation_op(&json!({
            "window": state.window,
            "op": "session_of",
            "tab": tab,
        }))
        .ok()
        .and_then(|v| v["session"].as_str().map(str::to_string))
        .or(req.session_id);
    if let Some(sid) = &session_id {
        state.tab_sessions.lock().expect("tab_sessions").insert(tab, sid.clone());
    }

    Ok(json!({
        "ok": true,
        "mode": mode,
        "window": state.window,
        "tab_id": tab,
        "session_id": session_id,
    }))
}

/// Stops/cancels an in-flight turn on `tab_id` (CON-247).
pub fn chat_stop(ctx: &BridgeContext, tab_id: u64) -> Result<Value, String> {
    let (_, _, reply) = window_op_with_reopen(ctx, |w| json!({
        "window": w,
        "op": "stop",
        "tab": tab_id,
    }))?;
    Ok(reply)
}

/// Answers a pending Permission / Plan / Protocol card on `tab_id` (`once` | `always` | `deny`, CON-247).
pub fn chat_answer(ctx: &BridgeContext, tab_id: u64, answer: &str) -> Result<Value, String> {
    let normalized = match answer.trim().to_ascii_lowercase().as_str() {
        "once" | "allow" | "allow_once" | "yes" => "once",
        "always" | "always_allow" => "always",
        _ => "deny",
    };
    let (_, _, reply) = window_op_with_reopen(ctx, |w| json!({
        "window": w,
        "op": "answer",
        "tab": tab_id,
        "answer": normalized,
    }))?;
    Ok(reply)
}

/// Polls buffered live conversation events for `(ctx.data_dir, ctx.root)` after `after_seq` (CON-247).
pub fn chat_poll_events(ctx: &BridgeContext, after_seq: u64) -> Value {
    chat_poll_events_wait(ctx, after_seq, 0)
}

/// Polls buffered live conversation events with optional bounded long-poll (`wait_ms`, capped at
/// 500 ms) so streaming clients receive `thinking` and `text` deltas with ~20 ms latency instead of
/// burning empty polling rounds. Automatically recovers when `after_seq > current_head` (e.g.
/// after a bridge or window restart) so live events are never silently dropped.
pub fn chat_poll_events_wait(ctx: &BridgeContext, after_seq: u64, wait_ms: u64) -> Value {
    let key = (ctx.data_dir.clone(), ctx.root.clone());
    let wait = std::time::Duration::from_millis(wait_ms.min(500));
    let deadline = std::time::Instant::now() + wait;

    loop {
        let state = desktop_windows().lock().expect("desktop windows").get(&key).cloned();
        if let Some(state) = state {
            let current_head = state.next_seq.load(Ordering::SeqCst).saturating_sub(1);
            let effective_after = if after_seq > current_head { 0 } else { after_seq };
            let guard = state.events.lock().expect("desktop events");
            let mut out = Vec::new();
            let mut last_seq = effective_after;
            for (seq, ev) in guard.iter() {
                if *seq > effective_after {
                    last_seq = (*seq).max(last_seq);
                    out.push(json!({ "seq": seq, "event": ev }));
                }
            }
            drop(guard);
            if !out.is_empty() || std::time::Instant::now() >= deadline {
                return json!({
                    "events": out,
                    "last_seq": last_seq.max(current_head),
                });
            }
        } else if std::time::Instant::now() >= deadline {
            return json!({ "events": [], "last_seq": 0 });
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// Aggregates real configuration and live daemon state for all 16 `multitool` Settings sections
/// (`Provider`, `Tools`, `Policy`, `Memory`, `Router`, `Frontend`, `Callbacks`, `Telegram`,
/// `Voice`, `Profiles`, `Theme`, `Behaviour`, `Journal`, `Chats`, `Games`, `Pipelines`) with
/// zero hardcoded mocks.
/// Patch payload for editing Settings defaults cleanly in `config.toml` (journal#2946, journal#2951).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SettingsDefaultsPatch {
    #[serde(default)]
    pub provider: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub prompt_load: Option<String>,
    #[serde(default)]
    pub plan_first: Option<String>,
    #[serde(default)]
    pub ollama_url: Option<String>,
    #[serde(default)]
    pub kv_cache_type: Option<String>,
    #[serde(default)]
    pub auto_tune: Option<bool>,
    #[serde(default)]
    pub context_window: Option<u64>,
    #[serde(default)]
    pub delegate_own: Option<bool>,
    #[serde(default)]
    pub delegate_skip: Option<bool>,
    #[serde(default)]
    pub max_tokens: Option<u64>,
    #[serde(default)]
    pub max_turns: Option<u64>,
    #[serde(default)]
    pub max_cost_usd: Option<f64>,
    #[serde(default)]
    pub compact_at_tokens: Option<u64>,
    #[serde(default)]
    pub map_max_nodes: Option<u64>,
    #[serde(default)]
    pub search_max_linked: Option<u64>,
    #[serde(default)]
    pub mcp_toggle: Option<(String, bool)>,
    #[serde(default)]
    pub hooks_off: Option<Vec<String>>,
    #[serde(default)]
    pub zero_trust_mode: Option<String>,
    #[serde(default)]
    pub zero_trust_on_danger: Option<String>,
    #[serde(default)]
    pub reviewer_provider: Option<String>,
    #[serde(default)]
    pub reviewer_model: Option<String>,
}

/// Lists every prompt file & dynamic augmentation for the active project (CON-234 / journal#3035).
pub fn prompts_list(ctx: &BridgeContext) -> Value {
    let place = harness_memory_journal::project::place(&ctx.data_dir, &ctx.root, None);
    let project = harness_daemon::project_dash::Project {
        root: ctx.root.to_string_lossy().into_owned(),
        file: place.file,
        key: place.key,
        data_dir: ctx.data_dir.clone(),
    };
    harness_daemon::project_dash::list_prompts(&project)
}

/// Saves an edited prompt file for the active project (path-validated).
pub fn prompt_save(ctx: &BridgeContext, input: &Value) -> Result<Value, String> {
    let place = harness_memory_journal::project::place(&ctx.data_dir, &ctx.root, None);
    let project = harness_daemon::project_dash::Project {
        root: ctx.root.to_string_lossy().into_owned(),
        file: place.file,
        key: place.key,
        data_dir: ctx.data_dir.clone(),
    };
    harness_daemon::project_dash::save_prompt(&project, input)
}

/// Resets a tier prompt file back to its bundled default.
pub fn prompt_reset(ctx: &BridgeContext, input: &Value) -> Result<Value, String> {
    let place = harness_memory_journal::project::place(&ctx.data_dir, &ctx.root, None);
    let project = harness_daemon::project_dash::Project {
        root: ctx.root.to_string_lossy().into_owned(),
        file: place.file,
        key: place.key,
        data_dir: ctx.data_dir.clone(),
    };
    harness_daemon::project_dash::reset_prompt(&project, input)
}

/// Safely updates targeted default keys in `config.toml` while preserving all other sections/keys.
pub fn save_settings_defaults_at(path: &Path, patch: &SettingsDefaultsPatch) -> Result<(), String> {
    let existing = std::fs::read_to_string(path).unwrap_or_default();
    let mut doc: toml::Table = if existing.trim().is_empty() {
        toml::Table::new()
    } else {
        toml::from_str(&existing).map_err(|e| format!("parse {}: {e}", path.display()))?
    };

    // Determine whether keys live under `[session]` or at top-level.
    let target = if let Some(toml::Value::Table(sess)) = doc.get_mut("session") {
        sess
    } else {
        &mut doc
    };

    if let Some(p) = patch.provider.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        target.insert("provider".to_string(), toml::Value::String(p.to_string()));
    }
    if let Some(m) = patch.model.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        target.insert("model".to_string(), toml::Value::String(m.to_string()));
    }
    if let Some(pl) = patch.prompt_load.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        target.insert("prompt_load".to_string(), toml::Value::String(pl.to_string()));
    }
    if let Some(off) = &patch.hooks_off {
        if off.is_empty() {
            target.remove("hooks_off");
        } else {
            target.insert(
                "hooks_off".to_string(),
                toml::Value::Array(off.iter().map(|s| toml::Value::String(s.clone())).collect()),
            );
        }
    }
    if let Some(pf) = patch.plan_first.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        target.insert("plan_first".to_string(), toml::Value::String(pf.to_string()));
    }
    if patch.zero_trust_mode.is_some()
        || patch.zero_trust_on_danger.is_some()
        || patch.reviewer_provider.is_some()
        || patch.reviewer_model.is_some()
    {
        let zt_tbl = target
            .entry("zero_trust".to_string())
            .or_insert_with(|| toml::Value::Table(toml::Table::new()));
        if let toml::Value::Table(zt) = zt_tbl {
            if let Some(mode) = patch.zero_trust_mode.as_deref().map(str::trim) {
                let norm = match mode.to_ascii_lowercase().as_str() {
                    "human" => "human",
                    "reviewer" | "subagent" => "reviewer",
                    _ => "off",
                };
                zt.insert("mode".to_string(), toml::Value::String(norm.to_string()));
            }
            if let Some(od) = patch.zero_trust_on_danger.as_deref().map(str::trim) {
                let norm = match od.to_ascii_lowercase().as_str() {
                    "deny" => "deny",
                    _ => "escalate",
                };
                zt.insert("on_danger".to_string(), toml::Value::String(norm.to_string()));
            }
            if let Some(rp) = patch.reviewer_provider.as_deref().map(str::trim) {
                if rp.is_empty() {
                    zt.remove("reviewer_provider");
                } else {
                    zt.insert("reviewer_provider".to_string(), toml::Value::String(rp.to_string()));
                }
            }
            if let Some(rm) = patch.reviewer_model.as_deref().map(str::trim) {
                if rm.is_empty() {
                    zt.remove("reviewer_model");
                } else {
                    zt.insert("reviewer_model".to_string(), toml::Value::String(rm.to_string()));
                }
            }
        }
    }
    if let Some(url) = patch.ollama_url.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        target.insert("ollama_url".to_string(), toml::Value::String(url.to_string()));
    }
    if let Some(cw) = patch.context_window {
        target.insert("context_window".to_string(), toml::Value::Integer(cw as i64));
    }
    // Zero-config Ollama wiring (CON-190 amended): keep `[providers.ollama]` in sync with
    // `provider = "ollama"`, `ollama_url`, and `context_window` so `harness-session` picks them
    // up automatically without manual TOML edits.
    let active_provider = target.get("provider").and_then(|v| v.as_str()).unwrap_or_default().to_string();
    let touch_ollama = active_provider == "ollama"
        || patch.ollama_url.is_some()
        || patch.kv_cache_type.is_some()
        || patch.auto_tune.is_some();
    if touch_ollama {
        let fallback_url = target
            .get("ollama_url")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("http://127.0.0.1:11434")
            .to_string();
        let providers_tbl = target
            .entry("providers".to_string())
            .or_insert_with(|| toml::Value::Table(toml::Table::new()));
        if let toml::Value::Table(pt) = providers_tbl {
            let ollama_tbl = pt
                .entry("ollama".to_string())
                .or_insert_with(|| toml::Value::Table(toml::Table::new()));
            if let toml::Value::Table(ot) = ollama_tbl {
                ot.insert("kind".to_string(), toml::Value::String("ollama".to_string()));
                if let Some(url) = patch.ollama_url.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    ot.insert("base_url".to_string(), toml::Value::String(url.to_string()));
                } else if !ot.contains_key("base_url") {
                    ot.insert("base_url".to_string(), toml::Value::String(fallback_url));
                }
                if let Some(cw) = patch.context_window {
                    ot.insert("context_window".to_string(), toml::Value::Integer(cw as i64));
                }
                if let Some(kv) = patch.kv_cache_type.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    let clean = harness_provider_ollama::tuning::sanitize_kv_cache_type(kv);
                    ot.insert("kv_cache_type".to_string(), toml::Value::String(clean));
                }
                if let Some(at) = patch.auto_tune {
                    ot.insert("auto_tune".to_string(), toml::Value::Boolean(at));
                }
            }
        }
    }
    if let Some(own) = patch.delegate_own {
        target.insert("delegate_own".to_string(), toml::Value::Boolean(own));
    }
    if let Some(skip) = patch.delegate_skip {
        target.insert("delegate_skip".to_string(), toml::Value::Boolean(skip));
        let perm_val = toml::Value::String(if skip { "skip" } else { "ask" }.to_string());
        let sync_provider = if active_provider.is_empty() {
            "ollama".to_string()
        } else {
            active_provider.clone()
        };
        let providers_tbl = target
            .entry("providers".to_string())
            .or_insert_with(|| toml::Value::Table(toml::Table::new()));
        if let toml::Value::Table(pt) = providers_tbl {
            let p_tbl = pt
                .entry(sync_provider)
                .or_insert_with(|| toml::Value::Table(toml::Table::new()));
            if let toml::Value::Table(obj) = p_tbl {
                obj.insert("permissions".to_string(), perm_val.clone());
            }
            // Always keep `[providers.ollama]` and any existing own-loop provider rows in sync
            // when `delegate_skip` is toggled so per-tab Ollama chats never remain stuck on a
            // stale `permissions = "ask"` when another provider is the global default (journal#3285).
            let ollama_tbl = pt
                .entry("ollama".to_string())
                .or_insert_with(|| toml::Value::Table(toml::Table::new()));
            if let toml::Value::Table(ot) = ollama_tbl {
                ot.entry("kind".to_string())
                    .or_insert_with(|| toml::Value::String("ollama".to_string()));
                ot.insert("permissions".to_string(), perm_val.clone());
            }
            for own in ["local", "openai", "anthropic", "chatgpt"] {
                if let Some(toml::Value::Table(obj)) = pt.get_mut(own) {
                    obj.insert("permissions".to_string(), perm_val.clone());
                }
            }
        }
    }
    if let Some(mt) = patch.max_tokens {
        target.insert("max_tokens".to_string(), toml::Value::Integer(mt as i64));
    }
    if let Some(turns) = patch.max_turns {
        if turns == 0 {
            target.remove("max_turns");
        } else {
            target.insert("max_turns".to_string(), toml::Value::Integer(turns as i64));
        }
    }
    if let Some(cost) = patch.max_cost_usd {
        if cost <= 0.0 {
            target.remove("max_cost_usd");
        } else {
            target.insert("max_cost_usd".to_string(), toml::Value::Float(cost));
        }
    }
    if let Some(cat) = patch.compact_at_tokens {
        if cat == 0 {
            target.remove("compact_at_tokens");
        } else {
            target.insert("compact_at_tokens".to_string(), toml::Value::Integer(cat as i64));
        }
    }
    if let Some(mn) = patch.map_max_nodes {
        target.insert("map_max_nodes".to_string(), toml::Value::Integer(mn as i64));
    }
    if let Some(sl) = patch.search_max_linked {
        target.insert("search_max_linked".to_string(), toml::Value::Integer(sl as i64));
    }
    if let Some((ref server_name, enabled)) = patch.mcp_toggle {
        let mut off_list: Vec<String> = target
            .get("mcp_off")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        off_list.retain(|s| s != server_name);
        if !enabled {
            off_list.push(server_name.clone());
        }
        off_list.sort();
        target.insert(
            "mcp_off".to_string(),
            toml::Value::Array(off_list.into_iter().map(toml::Value::String).collect()),
        );
    }

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
    }
    let rendered = toml::to_string_pretty(&doc).map_err(|e| format!("serialize toml: {e}"))?;
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, rendered).map_err(|e| format!("write {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("rename {}: {e}", path.display()))?;
    Ok(())
}

fn active_config_path() -> Result<PathBuf, String> {
    config_candidates()
        .into_iter()
        .find(|p| p.is_file())
        .or_else(|| config_candidates().into_iter().next())
        .ok_or_else(|| "could not resolve config.toml path".to_string())
}

/// Pushes `settings` (`op: "open"`) and rebinds all tracked tabs (`op: "rebind"`) on every live
/// desktop window for `ctx.data_dir` so policy/permission/provider changes take effect immediately
/// without restarting Ultimatool (journal#3285).
fn reconfigure_desktop_windows_with_settings(ctx: &BridgeContext, settings: &harness_session::Settings) {
    let Some(client) = Client::find(&ctx.data_dir) else {
        return;
    };
    let windows: Vec<(PathBuf, Arc<DesktopWindowState>)> = {
        let guard = desktop_windows().lock().expect("desktop windows");
        guard
            .iter()
            .filter(|((data_dir, _), _)| data_dir == &ctx.data_dir)
            .map(|((_, root), state)| (root.clone(), state.clone()))
            .collect()
    };
    if windows.is_empty() {
        return;
    }
    let env = harness_session::this_environment();
    for (root, state) in windows {
        let root_s = root.to_string_lossy().into_owned();
        let _ = client.conversation_op(&json!({
            "window": state.window,
            "op": "open",
            "root": root_s,
            "settings": settings,
            "env": env,
        }));
        let mut tabs: std::collections::BTreeSet<u64> = std::collections::BTreeSet::new();
        tabs.insert(0);
        if let Ok(ts) = state.tab_sessions.lock() {
            tabs.extend(ts.keys().copied());
        }
        if let Ok(tc) = state.tab_choices.lock() {
            tabs.extend(tc.keys().copied());
        }
        for tab in tabs {
            let _ = client.conversation_op(&json!({
                "window": state.window,
                "op": "rebind",
                "tab": tab,
            }));
        }
    }
}

fn reconfigure_desktop_windows(ctx: &BridgeContext) {
    let settings = load_user_settings();
    reconfigure_desktop_windows_with_settings(ctx, &settings);
}

/// Persists Settings defaults into the active `profile.toml` / `config.toml`, reconfigures open
/// daemon windows so updated policy/permissions take effect live, and returns the refreshed snapshot.
pub fn save_settings_defaults(ctx: &BridgeContext, patch: SettingsDefaultsPatch) -> Result<Value, String> {
    let target_path = active_config_path()?;
    save_settings_defaults_at(&target_path, &patch)?;
    reconfigure_desktop_windows(ctx);
    Ok(settings_snapshot(ctx))
}

/// Persists an API key for `provider` under `[auth]` in `config.toml` (journal#2951).
pub fn save_provider_api_key_at(path: &Path, provider: &str, key: &str) -> Result<(), String> {
    let prov = provider.trim();
    if prov.is_empty() {
        return Err("provider name is required".to_string());
    }
    let existing = std::fs::read_to_string(path).unwrap_or_default();
    let mut doc: toml::Table = if existing.trim().is_empty() {
        toml::Table::new()
    } else {
        toml::from_str(&existing).map_err(|e| format!("parse {}: {e}", path.display()))?
    };
    let auth = doc
        .entry("auth".to_string())
        .or_insert_with(|| toml::Value::Table(toml::Table::new()));
    if let toml::Value::Table(tbl) = auth {
        let trimmed = key.trim();
        if trimmed.is_empty() {
            tbl.remove(prov);
        } else {
            tbl.insert(prov.to_string(), toml::Value::String(trimmed.to_string()));
        }
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
    }
    let rendered = toml::to_string_pretty(&doc).map_err(|e| format!("serialize toml: {e}"))?;
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, rendered).map_err(|e| format!("write {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("rename {}: {e}", path.display()))?;
    Ok(())
}

pub fn save_provider_api_key(ctx: &BridgeContext, provider: &str, key: &str) -> Result<Value, String> {
    let target_path = active_config_path()?;
    save_provider_api_key_at(&target_path, provider, key)?;
    Ok(json!({ "ok": true, "provider": provider, "saved": !key.trim().is_empty(), "settings": settings_snapshot(ctx) }))
}

/// Scans standard delegate configs (`~/.claude.json`, `~/.gemini/antigravity/mcp_config.json`)
/// and syncs newly discovered stdio MCP servers into `[session.mcp_servers]` (CON-237, journal#2951).
pub fn sync_mcp_servers(ctx: &BridgeContext) -> Result<Value, String> {
    let target_path = active_config_path()?;
    let existing = std::fs::read_to_string(&target_path).unwrap_or_default();
    let mut doc: toml::Table = if existing.trim().is_empty() {
        toml::Table::new()
    } else {
        toml::from_str(&existing).map_err(|e| format!("parse {}: {e}", target_path.display()))?
    };

    let mut discovered: Vec<(String, String, Vec<String>)> = Vec::new();
    if let Ok(home) = std::env::var("HOME") {
        let home_p = PathBuf::from(home);
        for candidate in [
            home_p.join(".claude.json"),
            home_p.join(".gemini/antigravity/mcp_config.json"),
        ] {
            if let Ok(raw) = std::fs::read_to_string(&candidate)
                && let Ok(val) = serde_json::from_str::<Value>(&raw)
                && let Some(servers) = val.get("mcpServers").and_then(Value::as_object)
            {
                for (name, cfg) in servers {
                    if let Some(cmd) = cfg.get("command").and_then(Value::as_str) {
                        let args: Vec<String> = cfg
                            .get("args")
                            .and_then(Value::as_array)
                            .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
                            .unwrap_or_default();
                        discovered.push((name.clone(), cmd.to_string(), args));
                    }
                }
            }
        }
    }

    let sess = doc
        .entry("session".to_string())
        .or_insert_with(|| toml::Value::Table(toml::Table::new()));
    let mut synced = 0usize;
    let mut total = 0usize;
    if let toml::Value::Table(sess_tbl) = sess {
        let mcps = sess_tbl
            .entry("mcp_servers".to_string())
            .or_insert_with(|| toml::Value::Table(toml::Table::new()));
        if let toml::Value::Table(mcp_tbl) = mcps {
            for (name, cmd, args) in discovered {
                if !mcp_tbl.contains_key(&name) {
                    let mut entry = toml::Table::new();
                    entry.insert("command".to_string(), toml::Value::String(cmd));
                    entry.insert(
                        "args".to_string(),
                        toml::Value::Array(args.into_iter().map(toml::Value::String).collect()),
                    );
                    mcp_tbl.insert(name, toml::Value::Table(entry));
                    synced += 1;
                }
            }
            total = mcp_tbl.len();
        }
    }

    if synced > 0 {
        if let Some(parent) = target_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let rendered = toml::to_string_pretty(&doc).map_err(|e| format!("serialize toml: {e}"))?;
        let tmp = target_path.with_extension("toml.tmp");
        std::fs::write(&tmp, rendered).map_err(|e| format!("write {}: {e}", tmp.display()))?;
        std::fs::rename(&tmp, &target_path).map_err(|e| format!("rename {}: {e}", target_path.display()))?;
    }

    Ok(json!({
        "ok": true,
        "synced": synced,
        "total": total,
        "settings": settings_snapshot(ctx),
    }))
}

/// Installs or reinstalls the Multitool Chrome Extension Native Messaging bridge (journal#2657, journal#2951).
pub fn install_chrome_bridge(ctx: &BridgeContext) -> Result<Value, String> {
    let mut cmd = std::process::Command::new("multitool");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let out = cmd.args(["chrome", "install"]).output();
    match out {
        Ok(o) => {
            let stdout = String::from_utf8_lossy(&o.stdout).trim().to_string();
            let stderr = String::from_utf8_lossy(&o.stderr).trim().to_string();
            Ok(json!({
                "ok": o.status.success(),
                "message": if o.status.success() {
                    if stdout.is_empty() { "Chrome extension bridge installed.".to_string() } else { stdout }
                } else {
                    if stderr.is_empty() { stdout } else { stderr }
                },
                "chrome": chrome_status(&ctx.data_dir),
            }))
        }
        Err(e) => Err(format!("could not invoke `multitool chrome install`: {e}")),
    }
}

/// Lists project custom callbacks (`.harness/callbacks/<name>/`) with standing & subscription status (CON-183).
pub fn project_callbacks_list(ctx: &BridgeContext, tab_id: Option<u64>) -> Value {
    if let Some(client) = Client::find(&ctx.data_dir)
        && let Some(tab) = tab_id
        && let Ok(resp) = client.conversation_op(&json!({
            "op": "project_callbacks",
            "window": "ultimatool",
            "tab": tab,
            "root": ctx.root.to_string_lossy(),
        }))
        && resp.get("callbacks").is_some()
    {
        return resp;
    }

    let mut items: Vec<Value> = Vec::new();
    let cb_dir = ctx.root.join(".harness").join("callbacks");
    for entry in std::fs::read_dir(&cb_dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let cfg_raw = std::fs::read_to_string(path.join("config.toml")).unwrap_or_default();
        let cfg = toml::from_str::<Value>(&cfg_raw).unwrap_or_else(|_| json!({}));
        let description = cfg.get("description").and_then(Value::as_str).unwrap_or("").to_string();
        let types: Vec<String> = cfg
            .get("types")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
            .unwrap_or_default();
        items.push(json!({
            "name": name,
            "description": description,
            "types": types,
            "standing": "unapproved",
            "subscribed": "no",
            "handler": path.to_string_lossy(),
        }));
    }
    items.sort_by(|a, b| a["name"].as_str().unwrap_or("").cmp(b["name"].as_str().unwrap_or("")));
    json!({
        "callbacks": items,
        "url": Value::Null,
    })
}

/// Approves (SHA-256 pin) and/or subscribes a conversation to a project callback (CON-183).
pub fn callback_approve_and_subscribe(
    ctx: &BridgeContext,
    tab_id: u64,
    name: &str,
    on: bool,
    approve: bool,
) -> Result<Value, String> {
    let client = Client::find(&ctx.data_dir).ok_or_else(|| "multitool-daemon is not running".to_string())?;
    if approve {
        let _ = client.conversation_op(&json!({
            "op": "callback_approve",
            "window": "ultimatool",
            "tab": tab_id,
            "root": ctx.root.to_string_lossy(),
            "name": name,
        }))?;
    }
    client.conversation_op(&json!({
        "op": "callback_subscribe",
        "window": "ultimatool",
        "tab": tab_id,
        "root": ctx.root.to_string_lossy(),
        "name": name,
        "on": on,
    }))
}

/// Asks the daemon to reload project callback definitions from disk.
pub fn reload_callbacks(ctx: &BridgeContext) -> Value {
    if let Some(client) = Client::find(&ctx.data_dir) {
        let _ = client.conversation_op(&json!({
            "op": "reload_callbacks",
            "window": "ultimatool",
            "root": ctx.root.to_string_lossy(),
        }));
    }
    project_callbacks_list(ctx, None)
}

/// Patch payload for Comms, Workspace & Admin Settings (`Telegram`, `Voice`, `Behaviour`,
/// `Journal`, `Games`, `Pipelines`, journal#2952).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CommsAdminSettingsPatch {
    #[serde(default)]
    pub telegram_token: Option<String>,
    #[serde(default)]
    pub telegram_users: Option<Vec<i64>>,
    #[serde(default)]
    pub voice_provider: Option<String>,
    #[serde(default)]
    pub voice_model: Option<String>,
    #[serde(default)]
    pub voice_device: Option<String>,
    #[serde(default)]
    pub on_exit: Option<String>,
    #[serde(default)]
    pub on_loss: Option<String>,
    #[serde(default)]
    pub games_enabled: Option<bool>,
    #[serde(default)]
    pub games_texas_holdem: Option<bool>,
    #[serde(default)]
    pub pipeline_retention_days: Option<u64>,
    #[serde(default)]
    pub journal_backend: Option<String>,
    #[serde(default)]
    pub journal_tracker: Option<String>,
    #[serde(default)]
    pub journal_tracker_place: Option<String>,
    #[serde(default)]
    pub journal_tracker_enabled: Option<bool>,
    #[serde(default)]
    pub journal_tracker_token: Option<String>,
}

fn read_toml_table(path: &Path) -> toml::Table {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| toml::from_str::<toml::Table>(&s).ok())
        .unwrap_or_default()
}

fn ensure_subtable<'a>(parent: &'a mut toml::Table, key: &str) -> &'a mut toml::Table {
    if !parent.get(key).is_some_and(|v| v.is_table()) {
        parent.insert(key.to_string(), toml::Value::Table(toml::Table::new()));
    }
    parent.get_mut(key).and_then(|v| v.as_table_mut()).unwrap()
}

fn write_toml_atomic(path: &Path, doc: &toml::Table) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
    }
    let rendered = toml::to_string_pretty(doc).map_err(|e| format!("serialize toml: {e}"))?;
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, rendered).map_err(|e| format!("write {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("rename {}: {e}", path.display()))?;
    Ok(())
}

pub fn save_comms_admin_settings_at(
    config_path: &Path,
    project_root: &Path,
    patch: &CommsAdminSettingsPatch,
) -> Result<(), String> {
    let existing = std::fs::read_to_string(config_path).unwrap_or_default();
    let mut doc: toml::Table = if existing.trim().is_empty() {
        toml::Table::new()
    } else {
        toml::from_str(&existing).map_err(|e| format!("parse {}: {e}", config_path.display()))?
    };

    if patch.telegram_token.is_some() || patch.telegram_users.is_some() {
        let tg = doc
            .entry("telegram".to_string())
            .or_insert_with(|| toml::Value::Table(toml::Table::new()));
        if let toml::Value::Table(tbl) = tg {
            if let Some(tok) = patch.telegram_token.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                tbl.insert("token".to_string(), toml::Value::String(tok.to_string()));
            }
            if let Some(users) = &patch.telegram_users {
                tbl.insert(
                    "allowed_users".to_string(),
                    toml::Value::Array(users.iter().map(|u| toml::Value::Integer(*u)).collect()),
                );
            }
        }
    }

    if patch.voice_provider.is_some() || patch.voice_model.is_some() || patch.voice_device.is_some() {
        let vc = doc
            .entry("voice".to_string())
            .or_insert_with(|| toml::Value::Table(toml::Table::new()));
        if let toml::Value::Table(tbl) = vc {
            if let Some(p) = patch.voice_provider.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                tbl.insert("provider".to_string(), toml::Value::String(p.to_string()));
            }
            if let Some(m) = patch.voice_model.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                tbl.insert("model".to_string(), toml::Value::String(m.to_string()));
            }
            if let Some(d) = patch.voice_device.as_deref().map(str::trim) {
                if d.is_empty() {
                    tbl.remove("device");
                } else {
                    tbl.insert("device".to_string(), toml::Value::String(d.to_string()));
                }
            }
        }
    }

    if patch.on_exit.is_some() || patch.on_loss.is_some() {
        let bh = doc
            .entry("behaviour".to_string())
            .or_insert_with(|| toml::Value::Table(toml::Table::new()));
        if let toml::Value::Table(tbl) = bh {
            if let Some(oe) = patch.on_exit.as_deref().map(str::trim) {
                if oe.is_empty() || oe == "ask" {
                    tbl.remove("on_exit");
                } else {
                    tbl.insert("on_exit".to_string(), toml::Value::String(oe.to_string()));
                }
            }
            if let Some(ol) = patch.on_loss.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                tbl.insert("on_loss".to_string(), toml::Value::String(ol.to_string()));
            }
        }
    }

    if patch.games_enabled.is_some() || patch.games_texas_holdem.is_some() {
        let gm = doc
            .entry("games".to_string())
            .or_insert_with(|| toml::Value::Table(toml::Table::new()));
        if let toml::Value::Table(tbl) = gm {
            if let Some(en) = patch.games_enabled {
                tbl.insert("enabled".to_string(), toml::Value::Boolean(en));
            }
            if let Some(th) = patch.games_texas_holdem {
                tbl.insert("texas_holdem".to_string(), toml::Value::Boolean(th));
            }
        }
    }

    if let Some(days) = patch.pipeline_retention_days {
        let pp = doc
            .entry("pipelines".to_string())
            .or_insert_with(|| toml::Value::Table(toml::Table::new()));
        if let toml::Value::Table(tbl) = pp {
            tbl.insert("retention_days".to_string(), toml::Value::Integer(days as i64));
        }
    }

    write_toml_atomic(config_path, &doc)?;

    if patch.journal_backend.is_some()
        || patch.journal_tracker.is_some()
        || patch.journal_tracker_place.is_some()
        || patch.journal_tracker_enabled.is_some()
        || patch.journal_tracker_token.is_some()
    {
        let jpath = project_root.join(".harness").join("journal.toml");
        let jraw = std::fs::read_to_string(&jpath).unwrap_or_default();
        let mut jdoc: toml::Table = if jraw.trim().is_empty() {
            toml::Table::new()
        } else {
            toml::from_str(&jraw).unwrap_or_default()
        };
        if let Some(b) = patch.journal_backend.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            jdoc.insert("backend".to_string(), toml::Value::String(b.to_string()));
        }
        if let Some(t) = patch.journal_tracker.as_deref().map(str::trim) {
            if t.is_empty() || t == "none" {
                jdoc.remove("tracker");
            } else {
                jdoc.insert("tracker".to_string(), toml::Value::String(t.to_string()));
            }
        }
        if let Some(p) = patch.journal_tracker_place.as_deref().map(str::trim) {
            if p.is_empty() {
                jdoc.remove("place");
            } else {
                jdoc.insert("place".to_string(), toml::Value::String(p.to_string()));
            }
        }
        if let Some(en) = patch.journal_tracker_enabled {
            jdoc.insert("tracker_enabled".to_string(), toml::Value::Boolean(en));
        }
        if let Some(tok) = patch.journal_tracker_token.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            jdoc.insert("tracker_token".to_string(), toml::Value::String(tok.to_string()));
        }
        write_toml_atomic(&jpath, &jdoc)?;
    }

    Ok(())
}

pub fn save_comms_admin_settings(ctx: &BridgeContext, patch: CommsAdminSettingsPatch) -> Result<Value, String> {
    let cfg = active_config_path()?;
    save_comms_admin_settings_at(&cfg, &ctx.root, &patch)?;
    Ok(settings_snapshot(ctx))
}

/// Triggers Failover Mesh step-down on the local daemon (CON-241).
pub fn telegram_mesh_step_down(ctx: &BridgeContext) -> Result<Value, String> {
    let client = Client::find(&ctx.data_dir).ok_or_else(|| "multitool-daemon is not running".to_string())?;
    client.conversation_op(&json!({ "op": "telegram_step_down", "window": "ultimatool" }))
}

/// Manages Multitool profiles (`add`, `delete`, `use`, CON-125).
pub fn profile_manage_at(
    profiles_dir: &Path,
    config_path: &Path,
    action: &str,
    name: &str,
) -> Result<Vec<String>, String> {
    let clean = name.trim();
    if clean.is_empty() || !clean.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return Err("profile name must be alphanumeric, '-' or '_'".to_string());
    }
    match action {
        "add" => {
            std::fs::create_dir_all(profiles_dir.join(clean))
                .map_err(|e| format!("create profile {clean}: {e}"))?;
        }
        "delete" => {
            if clean == "default" {
                return Err("cannot delete default profile".to_string());
            }
            let dir = profiles_dir.join(clean);
            if dir.exists() {
                std::fs::remove_dir_all(&dir).map_err(|e| format!("delete profile {clean}: {e}"))?;
            }
        }
        "use" => {
            let existing = std::fs::read_to_string(config_path).unwrap_or_default();
            let mut doc: toml::Table = if existing.trim().is_empty() {
                toml::Table::new()
            } else {
                toml::from_str(&existing).unwrap_or_default()
            };
            doc.insert("active_profile".to_string(), toml::Value::String(clean.to_string()));
            write_toml_atomic(config_path, &doc)?;
        }
        other => return Err(format!("unknown profile action: {other}")),
    }
    let mut profiles = vec!["default".to_string()];
    for entry in std::fs::read_dir(profiles_dir).into_iter().flatten().flatten() {
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            let n = entry.file_name().to_string_lossy().into_owned();
            if !profiles.contains(&n) {
                profiles.push(n);
            }
        }
    }
    profiles.sort();
    Ok(profiles)
}

pub fn profile_manage(ctx: &BridgeContext, action: &str, name: &str) -> Result<Value, String> {
    let home = std::env::var("HOME").map_err(|_| "HOME env var not set".to_string())?;
    let pdir = PathBuf::from(home).join(".config/harness-multitool/profiles");
    let cfg = active_config_path()?;
    let profiles = profile_manage_at(&pdir, &cfg, action, name)?;
    Ok(json!({ "ok": true, "profiles": profiles, "settings": settings_snapshot(ctx) }))
}

/// Manages project Team configuration in `.harness/team.toml` (CON-225, journal#2952).
pub fn team_manage_at(
    team_path: &Path,
    action: &str,
    name: Option<&str>,
    admin: bool,
    remote: Option<&str>,
) -> Result<Value, String> {
    let raw = std::fs::read_to_string(team_path).unwrap_or_default();
    let mut doc: toml::Table = if raw.trim().is_empty() {
        toml::Table::new()
    } else {
        toml::from_str(&raw).unwrap_or_default()
    };

    match action {
        "add_member" => {
            let who = name.map(str::trim).filter(|s| !s.is_empty()).ok_or("member name required")?;
            let mut members: Vec<toml::Value> = doc
                .get("members")
                .and_then(toml::Value::as_array)
                .cloned()
                .unwrap_or_default();
            members.retain(|m| m.get("name").and_then(toml::Value::as_str) != Some(who));
            let mut m = toml::Table::new();
            m.insert("name".into(), toml::Value::String(who.to_string()));
            m.insert("admin".into(), toml::Value::Boolean(admin));
            members.push(toml::Value::Table(m));
            doc.insert("members".into(), toml::Value::Array(members));
            write_toml_atomic(team_path, &doc)?;
        }
        "remove_member" => {
            let who = name.map(str::trim).filter(|s| !s.is_empty()).ok_or("member name required")?;
            let mut members: Vec<toml::Value> = doc
                .get("members")
                .and_then(toml::Value::as_array)
                .cloned()
                .unwrap_or_default();
            members.retain(|m| m.get("name").and_then(toml::Value::as_str) != Some(who));
            doc.insert("members".into(), toml::Value::Array(members));
            write_toml_atomic(team_path, &doc)?;
        }
        "set_remote" => {
            let rem = remote.unwrap_or("").trim();
            if rem.is_empty() {
                doc.remove("remote");
            } else {
                doc.insert("remote".into(), toml::Value::String(rem.to_string()));
            }
            write_toml_atomic(team_path, &doc)?;
        }
        "get" => {}
        other => return Err(format!("unknown team action: {other}")),
    }

    let members_json: Vec<Value> = doc
        .get("members")
        .and_then(toml::Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|m| {
                    let n = m.get("name").and_then(toml::Value::as_str)?;
                    let a = m.get("admin").and_then(toml::Value::as_bool).unwrap_or(false);
                    Some(json!({ "name": n, "admin": a }))
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(json!({
        "remote": doc.get("remote").and_then(toml::Value::as_str).unwrap_or(""),
        "members": members_json,
    }))
}

pub fn team_manage(
    ctx: &BridgeContext,
    action: &str,
    name: Option<&str>,
    admin: bool,
    remote: Option<&str>,
) -> Result<Value, String> {
    let team_path = ctx.root.join(".harness").join("team.toml");
    let team = team_manage_at(&team_path, action, name, admin, remote)?;
    Ok(json!({ "ok": true, "team": team, "settings": settings_snapshot(ctx) }))
}

/// Exports a project conversation to a `.zip` archive via `harness_session::chat_archive::dump` (CON-171).
pub fn chat_dump_zip(ctx: &BridgeContext, session_id: &str) -> Result<Value, String> {
    let data = ctx.data_dir.to_string_lossy();
    let root = ctx.root.to_string_lossy();
    let dumped = harness_session::chat_archive::dump(&data, &root, session_id, None)?;
    Ok(json!({
        "ok": true,
        "path": dumped.path.to_string_lossy(),
        "session_id": session_id,
    }))
}

/// Imports a `.zip` conversation archive into this project via `harness_session::chat_archive::load` (CON-171/173).
pub fn chat_load_zip(ctx: &BridgeContext, zip_path: &Path) -> Result<Value, String> {
    let data = ctx.data_dir.to_string_lossy();
    let root = ctx.root.to_string_lossy();
    let loaded = harness_session::chat_archive::load(
        &data,
        &root,
        zip_path,
        &harness_session::chat_archive::LoadOptions::default(),
    )?;
    Ok(json!({
        "ok": true,
        "session_id": loaded.session,
        "title": loaded.name,
    }))
}

/// Reads editable conversation cards from a session's JSONL log (CON-189).
pub fn chat_edit_cards(ctx: &BridgeContext, session_id: &str) -> Result<Value, String> {
    let sdir = harness_daemon::project_dash::sessions_dir(&ctx.data_dir, &ctx.root.to_string_lossy());
    let file = sdir.join(format!("{session_id}.jsonl"));
    let raw = std::fs::read_to_string(&file).map_err(|e| format!("read {}: {e}", file.display()))?;
    let mut log: Vec<harness_api::LogEntry> = Vec::new();
    for line in raw.lines() {
        if let Ok(entry) = serde_json::from_str::<harness_api::LogEntry>(line) {
            log.push(entry);
        }
    }
    let last_seq = log.last().map(|e| e.seq).unwrap_or(0);
    let by_seq: HashMap<u64, &harness_api::LogEntry> = log.iter().map(|e| (e.seq, e)).collect();
    let cards = harness_session::chat_edit::cards(&log);
    let out: Vec<Value> = cards
        .iter()
        .enumerate()
        .map(|(idx, c)| {
            let role = match c.kind {
                harness_session::chat_edit::CardKind::User => "user",
                harness_session::chat_edit::CardKind::Inbound => "inbound",
                harness_session::chat_edit::CardKind::Answer => "assistant",
                harness_session::chat_edit::CardKind::Tool => "tool",
            };
            let mut summary = String::new();
            for seq in &c.seqs {
                if let Some(le) = by_seq.get(seq) {
                    match &le.event {
                        harness_api::Event::UserMessage { text } => {
                            summary.push_str(text);
                            break;
                        }
                        harness_api::Event::Inbound { label, text } => {
                            summary.push_str(&format!("[{label}] {text}"));
                            break;
                        }
                        harness_api::Event::TextDelta { text } => {
                            summary.push_str(text);
                            if summary.len() >= 120 {
                                break;
                            }
                        }
                        harness_api::Event::ModelToolCall { call } => {
                            summary.push_str(&call.name);
                            break;
                        }
                        _ => {}
                    }
                }
            }
            let summary: String = summary.trim().chars().take(120).collect();
            json!({
                "index": idx,
                "role": role,
                "summary": if summary.is_empty() { format!("{role} turn") } else { summary },
                "seqs": c.seqs,
            })
        })
        .collect();
    Ok(json!({
        "session_id": session_id,
        "last_seq": last_seq,
        "cards": out,
    }))
}

/// Saves an edited copy of a conversation omitting selected card indices (CON-189).
pub fn chat_edit_save(
    ctx: &BridgeContext,
    session_id: &str,
    name: &str,
    deleted_indices: &[usize],
) -> Result<Value, String> {
    chat_edit_save_with_edits(ctx, session_id, name, deleted_indices, &HashMap::new())
}

/// Saves an edited copy of a conversation applying per-card text replacements and deletions (CON-189).
pub fn chat_edit_save_with_edits(
    ctx: &BridgeContext,
    session_id: &str,
    name: &str,
    deleted_indices: &[usize],
    text_edits: &HashMap<usize, String>,
) -> Result<Value, String> {
    let sdir = harness_daemon::project_dash::sessions_dir(&ctx.data_dir, &ctx.root.to_string_lossy());
    let file = sdir.join(format!("{session_id}.jsonl"));
    let raw = std::fs::read_to_string(&file).map_err(|e| format!("read {}: {e}", file.display()))?;
    let mut log: Vec<harness_api::LogEntry> = Vec::new();
    for line in raw.lines() {
        if let Ok(entry) = serde_json::from_str::<harness_api::LogEntry>(line) {
            log.push(entry);
        }
    }
    let last_seq = log.last().map(|e| e.seq).unwrap_or(0);
    let cards = harness_session::chat_edit::cards(&log);
    let deleted_seqs = harness_session::chat_edit::seqs_of(&cards, deleted_indices);
    let saved = harness_session::chat_edit::save_with_edits(
        &ctx.data_dir.to_string_lossy(),
        &ctx.root.to_string_lossy(),
        session_id,
        name,
        last_seq,
        &deleted_seqs,
        text_edits,
        deleted_indices.len(),
    )?;
    Ok(json!({
        "ok": true,
        "session_id": saved.session,
        "title": saved.name,
    }))
}

/// Applies the CON-181 leave policy (`stop` | `finish-command` | `finish-work` | `keep`) and
/// optionally persists `on_exit` in `config.toml`.
pub fn session_leave(
    ctx: &BridgeContext,
    tab_id: u64,
    mode: &str,
    remember: bool,
) -> Result<Value, String> {
    if remember
        && let Ok(cfg) = active_config_path()
    {
        let _ = save_comms_admin_settings_at(
            &cfg,
            &ctx.root,
            &CommsAdminSettingsPatch {
                on_exit: Some(mode.to_string()),
                ..Default::default()
            },
        );
    }
    if let Some(client) = Client::find(&ctx.data_dir) {
        let _ = client.conversation_op(&json!({
            "op": "leave",
            "window": "ultimatool",
            "tab": tab_id,
            "mode": mode,
        }));
    }
    Ok(json!({ "ok": true, "mode": mode, "remembered": remember }))
}

/// Lists active Orchestra Rooms `(R)` from the daemon (CON-203).
pub fn rooms_list(ctx: &BridgeContext) -> Value {
    let Some(client) = Client::find(&ctx.data_dir) else {
        return json!({ "rooms": [] });
    };
    client
        .conversation_op(&json!({
            "op": "room_list",
            "window": "ultimatool",
            "root": ctx.root.to_string_lossy(),
        }))
        .unwrap_or_else(|_| json!({ "rooms": [] }))
}

/// Reads messages of an Orchestra Room `(R)` (CON-203).
pub fn room_read(ctx: &BridgeContext, room_id: &str) -> Value {
    let Some(client) = Client::find(&ctx.data_dir) else {
        return json!({ "room": room_id, "messages": [] });
    };
    client
        .conversation_op(&json!({
            "op": "room_read",
            "window": "ultimatool",
            "room": room_id,
        }))
        .unwrap_or_else(|_| json!({ "room": room_id, "messages": [] }))
}

/// Posts a user message to an Orchestra Room `(R)` (CON-203).
pub fn room_post(ctx: &BridgeContext, room_id: &str, text: &str) -> Result<Value, String> {
    let client = Client::find(&ctx.data_dir).ok_or_else(|| "multitool-daemon is not running".to_string())?;
    client.conversation_op(&json!({
        "op": "room_post",
        "window": "ultimatool",
        "room": room_id,
        "text": text,
    }))
}

/// Closes an Orchestra Room `(R)` with a summary (CON-203).
pub fn room_close(ctx: &BridgeContext, room_id: &str, summary: &str) -> Result<Value, String> {
    let client = Client::find(&ctx.data_dir).ok_or_else(|| "multitool-daemon is not running".to_string())?;
    client.conversation_op(&json!({
        "op": "room_close",
        "window": "ultimatool",
        "room": room_id,
        "summary": summary,
    }))
}

/// Inspects OAuth / API-key sign-in state for all supported providers (journal#2972).
pub fn provider_auth_status_at(cfg_path: &Path, _data_dir: &Path) -> Value {
    let doc = read_toml_table(cfg_path);
    let auth_tbl = doc
        .get("session")
        .and_then(|s| s.get("auth"))
        .and_then(|a| a.as_table());
    let home = std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .ok()
        .map(PathBuf::from);

    let providers = [
        ("chatgpt", "ChatGPT (OpenAI OAuth)"),
        ("claude-code", "Claude Code"),
        ("codex", "Codex CLI"),
        ("agy", "Antigravity (AGY)"),
        ("opencode", "OpenCode"),
    ];
    let items: Vec<Value> = providers
        .iter()
        .map(|(id, label)| {
            let entry = auth_tbl.and_then(|t| t.get(*id));
            let has_toml_auth = entry.is_some();
            let method = if let Some(e) = entry {
                if e.get("oauth").is_some() {
                    "oauth"
                } else if e.get("api_key").is_some() {
                    "api_key"
                } else {
                    "configured"
                }
            } else {
                match *id {
                    "claude-code" if home.as_ref().is_some_and(|h| h.join(".claude").exists()) => "cli",
                    "codex" if home.as_ref().is_some_and(|h| h.join(".codex").exists()) => "cli",
                    "agy" if home.as_ref().is_some_and(|h| h.join(".gemini").exists()) => "cli",
                    _ => "none",
                }
            };
            let signed_in = has_toml_auth || method != "none";
            json!({
                "provider": id,
                "label": label,
                "signed_in": signed_in,
                "method": method,
            })
        })
        .collect();
    json!({ "providers": items })
}

pub fn provider_auth_status(ctx: &BridgeContext) -> Value {
    let Ok(cfg_path) = active_config_path() else {
        return json!({ "providers": [] });
    };
    provider_auth_status_at(&cfg_path, &ctx.data_dir)
}

/// Launches non-blocking CLI OAuth login for a provider without restarting `multitool-daemon` (journal#2972).
pub fn provider_oauth_login(
    ctx: &BridgeContext,
    provider: &str,
    profile: Option<&str>,
) -> Result<Value, String> {
    let (program, args): (&str, Vec<String>) = match provider {
        "chatgpt" => {
            let mut a = vec!["login".to_string(), "chatgpt".to_string()];
            if let Some(p) = profile.filter(|s| !s.trim().is_empty() && *s != "default") {
                a.insert(0, p.to_string());
                a.insert(0, "--profile".to_string());
            }
            ("multitool", a)
        }
        "claude-code" => ("claude", vec!["login".to_string()]),
        "codex" => ("codex", vec!["login".to_string()]),
        "agy" => ("agy", vec!["auth".to_string(), "login".to_string()]),
        other => ("multitool", vec!["login".to_string(), other.to_string()]),
    };

    // Persist oauth marker in config.toml for chatgpt immediately if needed
    if provider == "chatgpt"
        && let Ok(cfg_path) = active_config_path()
    {
        let mut doc = read_toml_table(&cfg_path);
        let session = ensure_subtable(&mut doc, "session");
        let auth = ensure_subtable(session, "auth");
        let entry = ensure_subtable(auth, "chatgpt");
        entry.insert("oauth".to_string(), toml::Value::String("chatgpt".to_string()));
        let _ = write_toml_atomic(&cfg_path, &doc);
    }

    let mut cmd = std::process::Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let spawned = cmd
        .args(&args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();

    Ok(json!({
        "ok": true,
        "provider": provider,
        "launched": spawned.is_ok(),
        "command": format!("{program} {}", args.join(" ")),
        "auth": provider_auth_status(ctx),
    }))
}

pub fn provider_oauth_logout_at(cfg_path: &Path, data_dir: &Path, provider: &str) -> Result<Value, String> {
    let mut doc = read_toml_table(cfg_path);
    if let Some(auth) = doc
        .get_mut("session")
        .and_then(|s| s.as_table_mut())
        .and_then(|s| s.get_mut("auth"))
        .and_then(|a| a.as_table_mut())
    {
        auth.remove(provider);
        write_toml_atomic(cfg_path, &doc)?;
    }
    Ok(json!({
        "ok": true,
        "provider": provider,
        "auth": provider_auth_status_at(cfg_path, data_dir),
    }))
}

pub fn provider_oauth_logout(ctx: &BridgeContext, provider: &str) -> Result<Value, String> {
    let cfg_path = active_config_path()?;
    provider_oauth_logout_at(&cfg_path, &ctx.data_dir, provider)
}

/// Queries, opens, or closes the live daemon's public Dashboard Tunnel (`Settings > Frontend`, journal#2972).
pub fn dashboard_tunnel_action(ctx: &BridgeContext, action: &str) -> Result<Value, String> {
    let client = Client::find(&ctx.data_dir).ok_or_else(|| "multitool-daemon is not running".to_string())?;
    let op = match action {
        "open" => "dashboard_tunnel_open",
        "close" => "dashboard_tunnel_close",
        _ => "dashboard_tunnel_status",
    };
    client.conversation_op(&json!({
        "op": op,
        "window": "ultimatool",
        "root": ctx.root.to_string_lossy(),
    }))
}

fn command_in_path(bin: &str) -> bool {
    std::process::Command::new("which")
        .arg(bin)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn decode_base64_simple(input: &str) -> Result<Vec<u8>, String> {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut rev = [255u8; 256];
    for (i, &c) in TABLE.iter().enumerate() {
        rev[c as usize] = i as u8;
    }
    let clean: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    let mut out = Vec::with_capacity(clean.len() * 3 / 4);
    for chunk in clean.chunks(4) {
        if chunk.len() < 2 {
            break;
        }
        let b0 = rev[chunk[0] as usize];
        let b1 = rev[chunk[1] as usize];
        if b0 == 255 || b1 == 255 {
            return Err("invalid base64 audio payload".into());
        }
        out.push((b0 << 2) | (b1 >> 4));
        if chunk.len() > 2 && chunk[2] != b'=' {
            let b2 = rev[chunk[2] as usize];
            if b2 == 255 {
                return Err("invalid base64 audio payload".into());
            }
            out.push((b1 << 4) | (b2 >> 2));
            if chunk.len() > 3 && chunk[3] != b'=' {
                let b3 = rev[chunk[3] as usize];
                if b3 == 255 {
                    return Err("invalid base64 audio payload".into());
                }
                out.push((b2 << 6) | b3);
            }
        }
    }
    Ok(out)
}

/// Checks configured STT backend, local whisper binary, and microphone readiness (journal#2973).
pub fn voice_status_and_test_at(cfg_path: &Path) -> Value {
    let doc = read_toml_table(cfg_path);
    let voice = doc.get("voice").and_then(|v| v.as_table());
    let provider = voice
        .and_then(|t| t.get("provider").or_else(|| t.get("backend")))
        .and_then(|v| v.as_str())
        .unwrap_or("whisper");
    let model = voice
        .and_then(|t| t.get("model"))
        .and_then(|v| v.as_str())
        .unwrap_or("base");
    let device = voice
        .and_then(|t| t.get("device"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let whisper_bin = command_in_path("whisper") || command_in_path("whisper-cli");
    let ffmpeg_bin = command_in_path("ffmpeg");
    json!({
        "ok": true,
        "provider": provider,
        "model": model,
        "device": device,
        "whisper_available": whisper_bin,
        "ffmpeg_available": ffmpeg_bin,
        "summary": format!("STT: {provider} ({model}) · whisper={} · ffmpeg={}", if whisper_bin { "ready" } else { "missing" }, if ffmpeg_bin { "ready" } else { "missing" }),
    })
}

pub fn voice_status_and_test(_ctx: &BridgeContext) -> Value {
    let Ok(cfg_path) = active_config_path() else {
        return json!({ "ok": false, "summary": "config.toml unavailable" });
    };
    voice_status_and_test_at(&cfg_path)
}

/// Transcribes recorded base64 audio from ChatComposer using local Whisper CLI (journal#2973).
pub fn voice_transcribe_audio(
    _ctx: &BridgeContext,
    audio_base64: &str,
    mime_type: &str,
) -> Result<Value, String> {
    let bytes = decode_base64_simple(audio_base64)?;
    let ext = if mime_type.contains("wav") { "wav" } else if mime_type.contains("ogg") { "ogg" } else { "webm" };
    let tmp_dir = std::env::temp_dir().join(format!("ultimatool-voice-{}", std::process::id()));
    std::fs::create_dir_all(&tmp_dir).map_err(|e| format!("mkdir temp voice dir: {e}"))?;
    let audio_path = tmp_dir.join(format!("clip.{ext}"));
    std::fs::write(&audio_path, &bytes).map_err(|e| format!("write temp audio: {e}"))?;

    let cfg_path = active_config_path().ok();
    let model = cfg_path
        .as_ref()
        .and_then(|p| read_toml_table(p).get("voice").and_then(|v| v.get("model")).and_then(|m| m.as_str()).map(str::to_string))
        .unwrap_or_else(|| "base".to_string());

    if command_in_path("whisper") {
        let out = std::process::Command::new("whisper")
            .args([
                audio_path.to_string_lossy().as_ref(),
                "--model",
                &model,
                "--output_format",
                "txt",
                "--output_dir",
                tmp_dir.to_string_lossy().as_ref(),
            ])
            .output()
            .map_err(|e| format!("whisper exec: {e}"))?;
        let txt_path = tmp_dir.join("clip.txt");
        let text = std::fs::read_to_string(&txt_path)
            .unwrap_or_else(|_| String::from_utf8_lossy(&out.stdout).into_owned())
            .trim()
            .to_string();
        let _ = std::fs::remove_dir_all(&tmp_dir);
        return Ok(json!({ "ok": true, "text": text, "bytes": bytes.len() }));
    }

    let _ = std::fs::remove_dir_all(&tmp_dir);
    Ok(json!({
        "ok": false,
        "text": "",
        "error": "Local `whisper` CLI not found in PATH. Install openai-whisper or configure STT in Settings > Voice."
    }))
}

/// Triggers non-blocking local Whisper model download/prefetch (journal#2973).
pub fn voice_download_model(_ctx: &BridgeContext, model: &str) -> Result<Value, String> {
    let model = if model.trim().is_empty() { "base" } else { model.trim() };
    let launched = if command_in_path("whisper") {
        std::process::Command::new("python3")
            .args(["-c", &format!("import whisper; whisper.load_model({model:?})")])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .is_ok()
    } else {
        false
    };
    Ok(json!({
        "ok": true,
        "model": model,
        "launched": launched,
        "message": if launched {
            format!("Started downloading Whisper model `{model}` in background.")
        } else {
            format!("Whisper model `{model}` queued (install `openai-whisper` CLI to prefetch locally).")
        }
    }))
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RouterRule {
    pub pattern: String,
    pub provider: String,
    pub model: String,
}

pub fn router_rules_at(cfg_path: &Path) -> Vec<RouterRule> {
    let doc = read_toml_table(cfg_path);
    doc.get("router")
        .and_then(|r| r.get("rules"))
        .and_then(|arr| arr.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| {
                    let t = v.as_table()?;
                    Some(RouterRule {
                        pattern: t.get("pattern")?.as_str()?.to_string(),
                        provider: t.get("provider")?.as_str()?.to_string(),
                        model: t.get("model")?.as_str()?.to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn router_rules(_ctx: &BridgeContext) -> Value {
    let rules = active_config_path()
        .map(|p| router_rules_at(&p))
        .unwrap_or_default();
    json!({ "rules": rules })
}

pub fn save_router_rules_at(cfg_path: &Path, rules: &[RouterRule]) -> Result<Vec<RouterRule>, String> {
    let mut doc = read_toml_table(cfg_path);
    let router = ensure_subtable(&mut doc, "router");
    let arr: Vec<toml::Value> = rules
        .iter()
        .filter(|r| !r.pattern.trim().is_empty())
        .map(|r| {
            let mut t = toml::Table::new();
            t.insert("pattern".into(), toml::Value::String(r.pattern.trim().to_string()));
            t.insert("provider".into(), toml::Value::String(r.provider.trim().to_string()));
            t.insert("model".into(), toml::Value::String(r.model.trim().to_string()));
            toml::Value::Table(t)
        })
        .collect();
    router.insert("rules".into(), toml::Value::Array(arr));
    write_toml_atomic(cfg_path, &doc)?;
    Ok(router_rules_at(cfg_path))
}

pub fn save_router_rules(_ctx: &BridgeContext, rules: &[RouterRule]) -> Result<Value, String> {
    let cfg_path = active_config_path()?;
    let saved = save_router_rules_at(&cfg_path, rules)?;
    Ok(json!({ "ok": true, "rules": saved }))
}

/// Triggers CON-231 SQLite <-> Postgres journal migration via live daemon (or direct library fallback).
pub fn journal_migrate_bridge(
    ctx: &BridgeContext,
    adapter: &str,
    url: &str,
    database: &str,
    user: &str,
    password: &str,
) -> Result<Value, String> {
    let root = ctx.root.to_string_lossy();
    let client = Client::find(&ctx.data_dir)
        .ok_or_else(|| "multitool-daemon is not running (required for journal migration)".to_string())?;
    let report = client.journal_migrate(&root, adapter, url, database, user, password, false)?;
    Ok(json!({
        "ok": true,
        "report": report,
    }))
}

/// Deletes a saved project session `.jsonl` file cleanly (journal#2974).
pub fn chat_delete_session(ctx: &BridgeContext, session_id: &str) -> Result<Value, String> {
    if session_id.is_empty()
        || session_id.contains('/')
        || session_id.contains('\\')
        || session_id.contains("..")
    {
        return Err("invalid session id".into());
    }
    let sdir = harness_daemon::project_dash::sessions_dir(&ctx.data_dir, &ctx.root.to_string_lossy());
    let file = sdir.join(format!("{session_id}.jsonl"));
    if file.is_file() {
        std::fs::remove_file(&file).map_err(|e| format!("remove {}: {e}", file.display()))?;
    }
    Ok(json!({ "ok": true, "deleted": session_id }))
}

/// Sanitizes a slave agent nick into a valid Tauri webview window label (`slave-<slug>`).
pub fn slave_window_label(nick: &str) -> String {
    let slug: String = nick
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = slug.trim_matches('-');
    if trimmed.is_empty() {
        "slave-worker".to_string()
    } else {
        format!("slave-{trimmed}")
    }
}

/// Lists active Orchestra subagent tabs from the live daemon (journal#2975, enhanced journal#2988).
pub fn orchestra_subagents(ctx: &BridgeContext) -> Value {
    let Some(client) = Client::find(&ctx.data_dir) else {
        return json!({ "orchestrating": false, "subagents": [] });
    };
    let status = client.stats().ok();
    let mut subagents: Vec<Value> = Vec::new();
    let mut orchestrating = false;
    if let Some(st) = status
        && let Some(windows) = st["windows"].as_array()
    {
        for w in windows {
            let same_proj = w["folder"]
                .as_str()
                .or_else(|| w["root"].as_str())
                .is_none_or(|r| same_project_root(r, &ctx.root));
            if !same_proj {
                continue;
            }
            if w["orchestrating"].as_bool().unwrap_or(false)
                || w["mode"].as_str() == Some("orchestrate")
            {
                orchestrating = true;
            }
            let is_slave = w["slave"].as_bool().unwrap_or(false)
                || w["orchestra"].as_bool().unwrap_or(false)
                || w["master"].as_str().is_some_and(|m| !m.is_empty());
            if !is_slave {
                continue;
            }
            orchestrating = true;
            subagents.push(json!({
                "nick": w["nick"].as_str().unwrap_or("subagent"),
                "session_id": w["id"].as_str().or_else(|| w["session_id"].as_str()).unwrap_or(""),
                "adapter": w["adapter"].as_str().unwrap_or("agent"),
                "model": w["model"].as_str().unwrap_or(""),
                "task": w["task"].as_u64(),
                "busy": w["running"].as_bool().or_else(|| w["busy"].as_bool()).unwrap_or(false),
                "pending_permission": w["pending_permission"].clone(),
            }));
        }
    }
    json!({ "orchestrating": orchestrating, "subagents": subagents })
}

/// Toggles Orchestration Mode (`mode__orchestrate`) for the active master session (journal#2988).
pub fn orchestra_toggle(ctx: &BridgeContext, tab_id: u64, on: bool) -> Result<Value, String> {
    let client = Client::find(&ctx.data_dir).ok_or_else(|| "multitool-daemon is not running".to_string())?;
    client.conversation_op(&json!({
        "op": "mode__orchestrate",
        "window": "ultimatool",
        "tab": tab_id,
        "root": ctx.root.to_string_lossy(),
        "on": on,
    }))
}

/// Spawns a slave agent on an open journal task (`mode__agent_spawn`, journal#2988).
pub fn orchestra_spawn_slave(
    ctx: &BridgeContext,
    tab_id: u64,
    nick: &str,
    adapter: &str,
    model: &str,
    task: u64,
) -> Result<Value, String> {
    let client = Client::find(&ctx.data_dir).ok_or_else(|| "multitool-daemon is not running".to_string())?;
    let reply = client.conversation_op(&json!({
        "op": "mode__agent_spawn",
        "window": "ultimatool",
        "tab": tab_id,
        "root": ctx.root.to_string_lossy(),
        "nick": nick.trim(),
        "adapter": adapter.trim(),
        "model": model.trim(),
        "task": task,
    }))?;
    Ok(json!({
        "ok": true,
        "nick": nick.trim(),
        "adapter": adapter.trim(),
        "model": model.trim(),
        "task": task,
        "label": slave_window_label(nick),
        "reply": reply,
    }))
}

/// Reads a slave agent's live log/transcript (`mode__agent_read`, journal#2988).
pub fn orchestra_read_slave(ctx: &BridgeContext, tab_id: u64, nick: &str) -> Result<Value, String> {
    let client = Client::find(&ctx.data_dir).ok_or_else(|| "multitool-daemon is not running".to_string())?;
    client.conversation_op(&json!({
        "op": "mode__agent_read",
        "window": "ultimatool",
        "tab": tab_id,
        "root": ctx.root.to_string_lossy(),
        "nick": nick.trim(),
    }))
}

/// Closes a slave agent session (`mode__agent_close`, journal#2988).
pub fn orchestra_close_slave(ctx: &BridgeContext, tab_id: u64, nick: &str) -> Result<Value, String> {
    let client = Client::find(&ctx.data_dir).ok_or_else(|| "multitool-daemon is not running".to_string())?;
    client.conversation_op(&json!({
        "op": "mode__agent_close",
        "window": "ultimatool",
        "tab": tab_id,
        "root": ctx.root.to_string_lossy(),
        "nick": nick.trim(),
    }))
}

/// Forwards an orchestrator permission answer (`once` | `always` | `deny`) for a subagent (journal#2975).
pub fn orchestra_answer_permission(
    ctx: &BridgeContext,
    nick: &str,
    answer: &str,
) -> Result<Value, String> {
    let client = Client::find(&ctx.data_dir).ok_or_else(|| "multitool-daemon is not running".to_string())?;
    client.conversation_op(&json!({
        "op": "agent_answer",
        "window": "ultimatool",
        "nick": nick,
        "answer": answer,
    }))
}

pub fn settings_snapshot(ctx: &BridgeContext) -> Value {
    let mut config_path: Option<String> = None;
    let mut raw_toml: Value = json!({});
    for path in config_candidates() {
        if let Ok(raw) = std::fs::read_to_string(&path)
            && let Ok(parsed) = toml::from_str::<Value>(&raw)
        {
            config_path = Some(path.to_string_lossy().into_owned());
            raw_toml = parsed;
            break;
        }
    }

    let settings = load_user_settings();
    let daemon = daemon_status(&ctx.data_dir);
    let chrome = chrome_status(&ctx.data_dir);
    let monitors = monitors_list(&ctx.data_dir);
    let protocols = protocols_list(ctx);
    let verifier = verifier_gate_status(ctx);

    // Discover real profiles under ~/.config/harness-multitool/profiles/
    let mut profiles: Vec<String> = vec!["default".to_string()];
    if let Ok(home) = std::env::var("HOME") {
        let pdir = PathBuf::from(home).join(".config/harness-multitool/profiles");
        for entry in std::fs::read_dir(&pdir).into_iter().flatten().flatten() {
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                let name = entry.file_name().to_string_lossy().into_owned();
                if !profiles.contains(&name) {
                    profiles.push(name);
                }
            }
        }
    }
    profiles.sort();

    // Discover custom project callbacks under <root>/.harness/callbacks/
    let mut callbacks: Vec<String> = Vec::new();
    let cb_dir = ctx.root.join(".harness/callbacks");
    for entry in std::fs::read_dir(&cb_dir).into_iter().flatten().flatten() {
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            callbacks.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    callbacks.sort();

    // Inspect .harness/journal.toml if present
    let journal_toml_path = ctx.root.join(".harness/journal.toml");
    let journal_toml = std::fs::read_to_string(&journal_toml_path)
        .ok()
        .and_then(|s| toml::from_str::<Value>(&s).ok())
        .unwrap_or_else(|| json!({}));
    let journal_backend = journal_toml
        .get("backend")
        .and_then(Value::as_str)
        .unwrap_or("sqlite")
        .to_string();

    let src = raw_toml.get("session").unwrap_or(&raw_toml);
    let mcp_names: Vec<String> = settings.mcp_servers.keys().cloned().collect();
    let telegram_cfg = raw_toml.get("telegram").cloned().unwrap_or_else(|| json!({}));
    let voice_cfg = raw_toml.get("voice").cloned().unwrap_or_else(|| json!({}));
    let behaviour_cfg = raw_toml.get("behaviour").cloned().unwrap_or_else(|| json!({}));
    let games_cfg = raw_toml.get("games").cloned().unwrap_or_else(|| json!({}));
    let pipelines_cfg = raw_toml.get("pipelines").cloned().unwrap_or_else(|| json!({}));
    let team_val = team_manage_at(&ctx.root.join(".harness/team.toml"), "get", None, false, None)
        .unwrap_or_else(|_| json!({ "remote": "", "members": [] }));

    let ollama_row = src.get("providers").and_then(|p| p.get("ollama"));
    let ollama_url = ollama_row
        .and_then(|o| o.get("base_url"))
        .and_then(Value::as_str)
        .or_else(|| src.get("ollama_url").and_then(Value::as_str))
        .unwrap_or("http://127.0.0.1:11434");
    let effective_context_window = ollama_row
        .filter(|_| settings.provider == "ollama")
        .and_then(|o| o.get("context_window"))
        .and_then(Value::as_u64)
        .or_else(|| src.get("context_window").and_then(Value::as_u64));
    let ollama_queue = harness_daemon::client::Client::find(&ctx.data_dir)
        .and_then(|c| c.ollama_queue_status().ok())
        .unwrap_or_else(|| json!({"active": 0, "queued": 0}));
    let ollama_tuning_cfg = harness_provider_ollama::tuning::OllamaTuningConfig::from_settings(
        ollama_row.unwrap_or(&Value::Null),
    );
    let ollama_tuning = ollama_tuning_cfg.to_json();
    let active_provider_row = src.get("providers").and_then(|p| p.get(&settings.provider));
    let delegate_skip = active_provider_row
        .and_then(|row| row.get("permissions"))
        .and_then(Value::as_str)
        .map(|s| s == "skip")
        .unwrap_or_else(|| src.get("delegate_skip").and_then(Value::as_bool).unwrap_or(false));

    json!({
        "config_path": config_path,
        "provider": {
            "provider": settings.provider,
            "model": settings.model,
            "prompt_load": format!("{:?}", settings.prompt_load).to_ascii_lowercase(),
            "ollama_url": ollama_url,
            "context_window": effective_context_window,
            "delegate_own": src.get("delegate_own").and_then(Value::as_bool).unwrap_or(false),
            "delegate_skip": delegate_skip,
            "hooks_off": settings.hooks_off,
            "available_hooks": harness_api::HARNESS_HOOKS
                .iter()
                .map(|(id, description)| json!({"id": id, "description": description}))
                .collect::<Vec<_>>(),
            "ollama_queue": ollama_queue,
            "ollama_tuning": ollama_tuning,
        },
        "tools": {
            "enabled": settings.tools,
            "mcp_servers": mcp_names,
            "mcp_off": settings.mcp_off,
            "chrome": chrome,
            "computer": computer_status(&ctx.data_dir),
        },
        "policy": {
            "plan_first": settings.plan_first.unwrap_or_else(|| "remind".to_string()),
            "max_tokens": settings.max_tokens,
            "max_turns": settings.max_turns,
            "max_cost_usd": settings.max_cost_usd,
            "zero_trust": {
                "mode": match settings.zero_trust.mode {
                    harness_api::ZeroTrustMode::Off => "off",
                    harness_api::ZeroTrustMode::Human => "human",
                    harness_api::ZeroTrustMode::Reviewer => "reviewer",
                },
                "on_danger": match settings.zero_trust.on_danger {
                    harness_api::ZeroTrustOnDanger::Escalate => "escalate",
                    harness_api::ZeroTrustOnDanger::Deny => "deny",
                },
                "reviewer_provider": settings.zero_trust.reviewer_provider,
                "reviewer_model": settings.zero_trust.reviewer_model,
            },
        },
        "memory": {
            "compact_at_tokens": settings.compact_at_tokens,
            "map_max_nodes": settings.map_max_nodes,
            "search_max_linked": settings.search_max_linked,
        },
        "router": {
            "connected": daemon["connected"],
            "pid": daemon["pid"],
            "port": daemon["port"],
            "rss_mb": daemon["stats"]["rss_mb"],
            "memory_ops": daemon["stats"]["memory_ops"],
            "socket_clients": daemon["stats"]["socket_clients"],
        },
        "callbacks": {
            "project_callbacks": callbacks,
        },
        "telegram": {
            "live": daemon["telegram"],
            "configured": telegram_cfg.as_object().is_some_and(|m| !m.is_empty()),
            "node": daemon["telegram"]["node"],
            "role": daemon["telegram"]["role"],
            "allowed_users": telegram_cfg.get("allowed_users").cloned().unwrap_or_else(|| json!([])),
        },
        "voice": {
            "configured": voice_cfg.as_object().is_some_and(|m| !m.is_empty()),
            "provider": voice_cfg.get("provider").and_then(Value::as_str),
            "model": voice_cfg.get("model").and_then(Value::as_str),
            "device": voice_cfg.get("device").and_then(Value::as_str),
        },
        "profiles": profiles,
        "active_profile": raw_toml.get("active_profile").and_then(Value::as_str).unwrap_or("default"),
        "behaviour": {
            "protocols": protocols["protocols"],
            "prompt_load": src.get("prompt_load").and_then(Value::as_str).unwrap_or("medium"),
            "on_exit": behaviour_cfg.get("on_exit").and_then(Value::as_str).unwrap_or("ask"),
            "on_loss": behaviour_cfg.get("on_loss").and_then(Value::as_str).unwrap_or("finish-work"),
        },
        "journal": {
            "backend": journal_backend,
            "has_sqlite": ctx.root.join(".harness/journal.sqlite").is_file(),
            "has_config": journal_toml_path.is_file(),
            "tracker": journal_toml.get("tracker").and_then(Value::as_str).unwrap_or("none"),
            "tracker_place": journal_toml.get("place").and_then(Value::as_str).unwrap_or(""),
            "tracker_enabled": journal_toml.get("tracker_enabled").and_then(Value::as_bool).unwrap_or(false),
        },
        "games": {
            "enabled": games_cfg.get("enabled").and_then(Value::as_bool).unwrap_or(false),
            "texas_holdem": games_cfg.get("texas_holdem").and_then(Value::as_bool).unwrap_or(true),
        },
        "team": team_val,
        "chats": {
            "daemon_windows": daemon["conversations"]["windows"],
            "daemon_busy": daemon["conversations"]["busy"],
        },
        "pipelines": {
            "step_debug_windows": daemon["stats"]["step_debug_windows"],
            "verifier_gate": verifier,
            "monitors": monitors["monitors"],
            "retention_days": pipelines_cfg.get("retention_days").and_then(Value::as_u64).unwrap_or(14),
        },
    })
}

/// Bundled up-to-date `project.html` (with `embed=shell` & `postMessage` tab/theme sync) so
/// Harness Ultimatool NEVER shows duplicate tabs even if the user's running `multitool-daemon`
/// has not yet been restarted after an upgrade.
const BUNDLED_PROJECT_HTML: &str = include_str!("../../daemon/src/project.html");

static DASHBOARD_PROXIES: OnceLock<Mutex<HashMap<u16, u16>>> = OnceLock::new();

fn ensure_dashboard_proxy(daemon_port: u16) -> Option<u16> {
    let map = DASHBOARD_PROXIES.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(&local_port) = map.lock().expect("dashboard proxies").get(&daemon_port) {
        return Some(local_port);
    }
    let listener = TcpListener::bind("127.0.0.1:0").ok()?;
    let local_port = listener.local_addr().ok()?.port();
    map.lock().expect("dashboard proxies").insert(daemon_port, local_port);

    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            std::thread::spawn(move || handle_dashboard_proxy_conn(stream, daemon_port));
        }
    });
    Some(local_port)
}

fn is_dashboard_html_request(first_line: &str) -> bool {
    let mut parts = first_line.split_whitespace();
    let method = parts.next().unwrap_or_default();
    let target = parts.next().unwrap_or_default();
    if method != "GET" {
        return false;
    }
    let path = target.split('?').next().unwrap_or(target);
    let Some(rest) = path.strip_prefix("/dashboard/project/") else {
        return false;
    };
    !rest.is_empty() && !rest.trim_end_matches('/').contains('/')
}

fn handle_dashboard_proxy_conn(mut client: std::net::TcpStream, daemon_port: u16) {
    let mut head = Vec::with_capacity(2048);
    let mut buf = [0u8; 2048];
    loop {
        let Ok(n) = client.read(&mut buf) else { return };
        if n == 0 {
            return;
        }
        head.extend_from_slice(&buf[..n]);
        if head.windows(4).any(|w| w == b"\r\n\r\n") || head.len() > 32 * 1024 {
            break;
        }
    }
    let head_str = String::from_utf8_lossy(&head);
    let first_line = head_str.lines().next().unwrap_or_default();
    if is_dashboard_html_request(first_line) {
        let body = BUNDLED_PROJECT_HTML.as_bytes();
        let resp_head = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: text/html; charset=utf-8\r\ncontent-length: {}\r\ncache-control: no-store\r\nconnection: close\r\n\r\n",
            body.len()
        );
        let _ = client.write_all(resp_head.as_bytes());
        let _ = client.write_all(body);
        return;
    }

    let Ok(mut upstream) = std::net::TcpStream::connect(("127.0.0.1", daemon_port)) else {
        let _ = client.write_all(b"HTTP/1.1 502 Bad Gateway\r\ncontent-length: 0\r\nconnection: close\r\n\r\n");
        return;
    };
    if upstream.write_all(&head).is_err() {
        return;
    }
    let Ok(mut client_r) = client.try_clone() else { return };
    let Ok(mut upstream_w) = upstream.try_clone() else { return };
    let t = std::thread::spawn(move || {
        let _ = std::io::copy(&mut client_r, &mut upstream_w);
        let _ = upstream_w.shutdown(std::net::Shutdown::Write);
    });
    let _ = std::io::copy(&mut upstream, &mut client);
    let _ = client.shutdown(std::net::Shutdown::Write);
    let _ = t.join();
}

/// Returns the authenticated local HTTP URL of the real `multitool-daemon` Project Dashboard
/// served through Ultimatool's same-origin shell proxy (`embed=shell` guaranteed even against
/// older running daemons), registering `ctx.root` with the daemon first so `project_by_id` resolves.
pub fn project_dashboard_url(ctx: &BridgeContext) -> Value {
    let Some(client) = Client::find(&ctx.data_dir) else {
        return json!({ "connected": false, "url": null });
    };
    let root_s = ctx.root.to_string_lossy().into_owned();
    // Touch daemon memory once so `ctx.root` is guaranteed to be in `daemon.roots` for `project_by_id`.
    let _ = client.memory(&Request {
        root: root_s.clone(),
        owner: "ultimatool".into(),
        call: Call::JournalList {
            filter: JournalFilter {
                limit: 1,
                ..Default::default()
            },
        },
        window: None,
        tab: None,
    });

    let addr_raw = std::fs::read_to_string(harness_daemon::address_path(&ctx.data_dir)).ok();
    let addr_json: Value = addr_raw
        .as_deref()
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or_else(|| json!({}));
    let port = addr_json["port"].as_u64().or_else(|| {
        addr_json["url"]
            .as_str()
            .and_then(|u| u.rsplit(':').next())
            .and_then(|p| p.trim_end_matches('/').parse::<u64>().ok())
    });
    let Some(port) = port.and_then(|p| u16::try_from(p).ok()) else {
        return json!({ "connected": true, "url": null });
    };

    let token = std::fs::read_to_string(harness_daemon::dashboard_token_path(&ctx.data_dir))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| addr_json["token"].as_str().map(str::to_string))
        .unwrap_or_default();

    let serve_port = ensure_dashboard_proxy(port).unwrap_or(port);
    let pid = harness_daemon::project_dash::id_of_folder(&ctx.data_dir, &root_s);
    let url = if token.is_empty() {
        format!("http://127.0.0.1:{serve_port}/dashboard/project/{pid}")
    } else {
        format!("http://127.0.0.1:{serve_port}/dashboard/project/{pid}?token={token}")
    };
    json!({
        "connected": true,
        "project_id": pid,
        "url": url,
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

fn same_project_root(a: &str, b: &Path) -> bool {
    if a.is_empty() {
        return false;
    }
    let pa = Path::new(a);
    if pa == b {
        return true;
    }
    match (std::fs::canonicalize(pa), std::fs::canonicalize(b)) {
        (Ok(ca), Ok(cb)) => ca == cb,
        _ => false,
    }
}

fn pipeline_state_str(p: &Value) -> &str {
    p["state"]["state"]
        .as_str()
        .or_else(|| p["state"].as_str())
        .unwrap_or("running")
}

/// Returns the currently executing Debug Pipeline plan flowchart for the project/session
/// so Harness Ultimatool can pin a live miniature flowchart strip at the top of the chat
/// highlighting the active node in real time (journal#2938, fixed disk-fallback in journal#2950).
pub fn project_active_plan(ctx: &BridgeContext, session_id: Option<&str>) -> Value {
    let client = Client::find(&ctx.data_dir);
    let mut pipelines: Vec<Value> = Vec::new();
    if let Some(ref c) = client
        && let Ok(body) = c.conversation_op(&json!({
            "op": "plan_pipeline_status",
            "window": "ultimatool",
            "root": ctx.root.to_string_lossy(),
            "all_project": true,
        }))
        && let Some(arr) = body["pipelines"].as_array()
    {
        pipelines = arr.clone();
    }

    // Fallback: read `<data_dir>/pipelines/plan.json` directly so PinnedPlanBar works even when
    // the running daemon predates `all_project: true` or has no attached tab yet (journal#2950).
    if pipelines.is_empty() {
        let plan_file = ctx.data_dir.join("pipelines").join("plan.json");
        if let Ok(raw) = std::fs::read_to_string(&plan_file)
            && let Ok(Value::Array(arr)) = serde_json::from_str::<Value>(&raw)
        {
            pipelines = arr
                .into_iter()
                .filter(|p| {
                    p["root"]
                        .as_str()
                        .is_some_and(|r| same_project_root(r, &ctx.root))
                })
                .collect();
        }
    }

    let active_pipe = session_id
        .and_then(|sid| {
            pipelines
                .iter()
                .find(|p| p["session"].as_str() == Some(sid) && pipeline_state_str(p) != "done")
                .cloned()
        })
        .or_else(|| {
            pipelines
                .iter()
                .find(|p| pipeline_state_str(p) != "done")
                .cloned()
        })
        // Retain the latest completed/debugged plan until a new plan replaces it (user request 2026-12-21)
        .or_else(|| {
            session_id
                .and_then(|sid| {
                    pipelines
                        .iter()
                        .rev()
                        .find(|p| p["session"].as_str() == Some(sid))
                        .cloned()
                })
                .or_else(|| pipelines.into_iter().next_back())
        });

    let Some(pipe) = active_pipe else {
        return json!({ "connected": client.is_some(), "active": false });
    };
    let Some(map_id) = pipe["flowchart"].as_u64().or_else(|| pipe["map"].as_u64()) else {
        return json!({ "connected": client.is_some(), "active": false });
    };
    let raw_map = match client.as_ref() {
        Some(c) => memory_call(c, &ctx.root, Call::MapRead { map: map_id }).ok(),
        None => None,
    };
    let Some(raw_map) = raw_map.filter(|m| !m.is_null()) else {
        return json!({ "connected": client.is_some(), "active": false });
    };

    let tasks = pipe["tasks"].as_array().cloned().unwrap_or_default();
    let step_total = tasks.len();
    let done_count = tasks.iter().filter(|t| t["done"].as_bool().unwrap_or(false)).count();
    let pipe_state = pipeline_state_str(&pipe);
    let current_node_id = if pipe_state == "done" {
        None
    } else {
        pipe["current"]["node"]
            .as_u64()
            .or_else(|| {
                pipe["current"].as_u64().and_then(|todo_id| {
                    tasks
                        .iter()
                        .find(|t| t["todo"].as_u64() == Some(todo_id))
                        .and_then(|t| t["node"].as_u64())
                })
            })
            .or_else(|| {
                tasks
                    .iter()
                    .find(|t| !t["done"].as_bool().unwrap_or(false))
                    .and_then(|t| t["node"].as_u64())
            })
    };
    let step_index = if pipe_state == "done" {
        step_total.max(1)
    } else {
        (done_count + 1).min(step_total.max(1))
    };

    let nodes: Vec<Value> = raw_map["nodes"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|n| n["kind"].as_str() != Some("topic"))
        .map(|mut n| {
            let nid = n["id"].as_u64();
            if let Some(cid) = current_node_id
                && nid == Some(cid)
            {
                n["active"] = json!(true);
            } else {
                n["active"] = json!(false);
            }
            n
        })
        .collect();

    json!({
        "connected": true,
        "active": true,
        "map_id": map_id,
        "title": raw_map["title"].as_str().unwrap_or("Active Plan"),
        "state": pipe_state,
        "step_index": step_index,
        "step_total": step_total,
        "active_node_id": current_node_id,
        "nodes": nodes,
        "edges": raw_map["edges"].clone(),
    })
}

/// Live UI state snapshot & command queue for env-gated CLI self-debugging (CON-248).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DesktopUiDebugState {
    pub theme: String,
    pub active_tab: String,
    pub project_root: Option<String>,
    pub active_session_id: Option<String>,
    pub settings_section: Option<String>,
    pub command_palette_open: bool,
    pub last_updated_ms: u64,
    #[serde(default)]
    pub extra: Value,
    #[serde(default)]
    pub pending_commands: Vec<Value>,
    #[serde(default)]
    pub last_command_seq: u64,
}

/// Env-gated anti-flood debug router (`MULTITOOL_DEBUG_MODE=1`, `debug_contract`) for Harness
/// Ultimatool automated verification (CON-226, CON-248). Never binds unless `MULTITOOL_DEBUG_MODE=1`.
pub struct DebugRouterHandle {
    pub addr: SocketAddr,
    stop: Arc<AtomicBool>,
    approved: Arc<Mutex<u64>>,
    ui_state: Arc<Mutex<DesktopUiDebugState>>,
}

impl DebugRouterHandle {
    pub fn approved_count(&self) -> u64 {
        *self.approved.lock().expect("approved")
    }

    pub fn ui_state(&self) -> DesktopUiDebugState {
        self.ui_state.lock().expect("ui_state").clone()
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

fn read_http_request(stream: &mut std::net::TcpStream) -> Option<(String, String, Vec<u8>)> {
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(2)));
    let mut buf = Vec::with_capacity(4096);
    let mut chunk = [0u8; 4096];
    let mut header_end = None;
    let mut content_len = 0usize;
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                buf.extend_from_slice(&chunk[..n]);
                if header_end.is_none()
                    && let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n")
                {
                    let end = pos + 4;
                    header_end = Some(end);
                    let headers_str = String::from_utf8_lossy(&buf[..pos]);
                    for line in headers_str.lines() {
                        if let Some((k, v)) = line.split_once(':')
                            && k.trim().eq_ignore_ascii_case("content-length")
                        {
                            content_len = v.trim().parse::<usize>().unwrap_or(0).min(256 * 1024);
                        }
                    }
                }
                if let Some(end) = header_end
                    && buf.len() >= end + content_len
                {
                    break;
                }
                if buf.len() > 300 * 1024 {
                    break;
                }
            }
            Err(_) => break,
        }
    }
    let end = header_end?;
    let header_text = String::from_utf8_lossy(&buf[..end - 4]).into_owned();
    let first = header_text.lines().next().unwrap_or_default().to_string();
    let body_end = (end + content_len).min(buf.len());
    let body = buf[end..body_end].to_vec();
    Some((first, header_text, body))
}

fn now_epoch_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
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
    let ui_state = Arc::new(Mutex::new(DesktopUiDebugState {
        theme: "dark".into(),
        active_tab: "chat".into(),
        ..Default::default()
    }));
    let stop_bg = stop.clone();
    let approved_bg = approved.clone();
    let ui_bg = ui_state.clone();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            if stop_bg.load(Ordering::SeqCst) {
                break;
            }
            let Some((first, headers, body_bytes)) = read_http_request(&mut stream) else {
                continue;
            };
            let cors = "access-control-allow-origin: *\r\naccess-control-allow-headers: authorization, content-type\r\naccess-control-allow-methods: GET, POST, OPTIONS\r\n";
            if first.starts_with("OPTIONS ") {
                let _ = write!(stream, "HTTP/1.1 204 No Content\r\n{cors}content-length: 0\r\nconnection: close\r\n\r\n");
                continue;
            }
            let auth_ok = headers.lines().any(|l| {
                l.to_ascii_lowercase().starts_with("authorization:")
                    && l.split_once(':').map(|(_, v)| v.trim()) == Some(format!("Bearer {expected_token}").as_str())
            });
            if !auth_ok {
                let body = r#"{"error":"unauthorized"}"#;
                let _ = write!(stream, "HTTP/1.1 401 Unauthorized\r\n{cors}content-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
                continue;
            }
            let path = first.split_whitespace().nth(1).unwrap_or_default();
            let path_clean = path.split('?').next().unwrap_or(path);
            let (status, body) = if first.starts_with("GET ") && path_clean == "/debug/status" {
                let count = *approved_bg.lock().expect("approved");
                let st = ui_bg.lock().expect("ui_state");
                (
                    "200 OK",
                    json!({
                        "ok": true,
                        "app": "harness-ultimatool",
                        "approved": count,
                        "breakpoints": ["verifier_gate"],
                        "ui_state_updated_ms": st.last_updated_ms,
                        "pending_commands": st.pending_commands.len(),
                    })
                    .to_string(),
                )
            } else if first.starts_with("POST ") && path_clean == "/debug/approve" {
                let mut count = approved_bg.lock().expect("approved");
                *count += 1;
                ("200 OK", json!({"ok": true, "approved": *count}).to_string())
            } else if first.starts_with("GET ") && path_clean == "/debug/ui/state" {
                let st = ui_bg.lock().expect("ui_state").clone();
                ("200 OK", json!({"ok": true, "state": st}).to_string())
            } else if first.starts_with("POST ") && path_clean == "/debug/ui/command" {
                match serde_json::from_slice::<Value>(&body_bytes) {
                    Ok(mut cmd) => {
                        let mut st = ui_bg.lock().expect("ui_state");
                        st.last_command_seq += 1;
                        let seq = st.last_command_seq;
                        if let Some(obj) = cmd.as_object_mut() {
                            obj.insert("seq".into(), json!(seq));
                            obj.insert("queued_at_ms".into(), json!(now_epoch_ms()));
                        } else {
                            cmd = json!({ "seq": seq, "payload": cmd, "queued_at_ms": now_epoch_ms() });
                        }
                        st.pending_commands.push(cmd);
                        if st.pending_commands.len() > 64 {
                            let excess = st.pending_commands.len() - 64;
                            st.pending_commands.drain(0..excess);
                        }
                        (
                            "200 OK",
                            json!({"ok": true, "seq": seq, "pending_commands": st.pending_commands.len()}).to_string(),
                        )
                    }
                    Err(e) => ("400 Bad Request", json!({"error": format!("invalid json: {e}")}).to_string()),
                }
            } else if first.starts_with("POST ") && path_clean == "/debug/ui/report" {
                match serde_json::from_slice::<Value>(&body_bytes) {
                    Ok(report) => {
                        let mut st = ui_bg.lock().expect("ui_state");
                        if let Some(v) = report["theme"].as_str() {
                            st.theme = v.to_string();
                        }
                        if let Some(v) = report["active_tab"].as_str() {
                            st.active_tab = v.to_string();
                        }
                        if report.get("project_root").is_some() {
                            st.project_root = report["project_root"].as_str().map(str::to_string);
                        }
                        if report.get("active_session_id").is_some() {
                            st.active_session_id = report["active_session_id"].as_str().map(str::to_string);
                        }
                        if report.get("settings_section").is_some() {
                            st.settings_section = report["settings_section"].as_str().map(str::to_string);
                        }
                        if let Some(v) = report["command_palette_open"].as_bool() {
                            st.command_palette_open = v;
                        }
                        if let Some(extra) = report.get("extra") {
                            st.extra = extra.clone();
                        }
                        if let Some(ack_seq) = report["ack_seq"].as_u64() {
                            st.pending_commands.retain(|c| c["seq"].as_u64().unwrap_or(0) > ack_seq);
                        }
                        st.last_updated_ms = now_epoch_ms();
                        (
                            "200 OK",
                            json!({"ok": true, "pending_commands": st.pending_commands}).to_string(),
                        )
                    }
                    Err(e) => ("400 Bad Request", json!({"error": format!("invalid json: {e}")}).to_string()),
                }
            } else {
                ("404 Not Found", r#"{"error":"not found"}"#.to_string())
            };
            let _ = write!(stream, "HTTP/1.1 {status}\r\n{cors}content-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
        }
    });
    Ok(DebugRouterHandle { addr, stop, approved, ui_state })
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
                matcher: None,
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
        assert_eq!(msgs[2]["role"], "callback");
        assert_eq!(msgs[2]["kind"], "callback");
        assert_eq!(msgs[2]["label"], "ci");
        assert!(msgs[2]["content"].as_str().unwrap().contains("tests passed"));

        // Path traversal must be rejected safely.
        let bad = project_session_messages(&ctx, "../evil", 50);
        assert!(bad["messages"].as_array().unwrap().is_empty());
    }

    #[test]
    fn rich_session_transcript_emits_tools_hooks_callbacks_thinking_and_live_activity() {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("data");
        let root = dir.path().join("proj-rich");
        std::fs::create_dir_all(&root).unwrap();

        let sdir = harness_daemon::project_dash::sessions_dir(&data_dir, &root.to_string_lossy());
        std::fs::create_dir_all(&sdir).unwrap();

        let log = [
            r#"{"seq":1,"at_ms":1700000001000,"event":"hook_ran","point":"SessionStart","hook":"workflow-spec","outcome":{"kind":"reminder","lines":["Read agent_workflow.md"]},"detail":null}"#,
            r#"{"seq":2,"at_ms":1700000002000,"event":"user_message","text":"Fix login bug"}"#,
            r#"{"seq":3,"at_ms":1700000003000,"event":"task_state","to":"running","reason":null}"#,
            r#"{"seq":4,"at_ms":1700000004000,"event":"thinking_delta","text":"Checking auth handler first."}"#,
            r#"{"seq":5,"at_ms":1700000005000,"event":"model_tool_call","call":{"id":"c1","name":"read_file","input":{"Path":"/src/auth.rs"}}}"#,
            r#"{"seq":6,"at_ms":1700000006000,"event":"tool_result","id":"c1","output":"fn login() {}","is_error":false}"#,
            r#"{"seq":7,"at_ms":1700000007000,"event":"model_tool_call","call":{"id":"c2","name":"flowchart_add","input":{"map":321,"text":"Step 1"}}}"#,
            r#"{"seq":8,"at_ms":1700000008000,"event":"tool_result","id":"c2","output":"added node","is_error":false}"#,
            r#"{"seq":9,"at_ms":1700000009000,"event":"text_delta","text":"Fixed login bug."}"#,
            r#"{"seq":10,"at_ms":1700000010000,"event":"turn_finished","turn":1,"stop":"end_turn","usage":{"input":100,"output":50,"cache_read":0,"cache_write":0},"cost_micro_usd":120}"#,
            r#"{"seq":11,"at_ms":1700000011000,"event":"inbound","label":"monitor:ci","text":"CI passed"}"#,
            r#"{"seq":12,"at_ms":1700000012000,"event":"inbound","label":"telegram","text":"Looks good"}"#,
            r#"{"seq":13,"at_ms":1700000013000,"event":"inbound","label":"agent:verifier","text":"Approved"}"#,
            r#"{"seq":14,"at_ms":1700000014000,"event":"thinking_delta","text":"Still reasoning on next step..."}"#,
        ]
        .join("\n")
            + "\n";
        std::fs::write(sdir.join("rich-1.jsonl"), log).unwrap();

        let ctx = BridgeContext {
            data_dir: data_dir.clone(),
            root: root.clone(),
            session_id: None,
        };
        let res = project_session_messages(&ctx, "rich-1", 100);
        let msgs = res["messages"].as_array().unwrap();

        // Hook card
        assert!(msgs.iter().any(|m| m["role"] == "hook" && m["label"] == "workflow-spec" && m["outcome"] == "reminder"), "{res}");
        // Tool call correlated with ToolResult + input/output
        let t1 = msgs.iter().find(|m| m["role"] == "tool" && m["label"] == "read_file").unwrap();
        assert_eq!(t1["status"], "done");
        assert_eq!(t1["content"], "/src/auth.rs");
        assert_eq!(t1["output"], "fn login() {}");
        // Flowchart tool tagged with map_tab & map_id
        let t2 = msgs.iter().find(|m| m["role"] == "tool" && m["label"] == "flowchart_add").unwrap();
        assert_eq!(t2["map_tab"], "flowcharts");
        assert_eq!(t2["map_id"], 321);
        // Semantic inbound kinds
        assert!(msgs.iter().any(|m| m["role"] == "callback" && m["kind"] == "monitor" && m["label"] == "monitor:ci"));
        assert!(msgs.iter().any(|m| m["role"] == "callback" && m["kind"] == "telegram" && m["label"] == "telegram"));
        assert!(msgs.iter().any(|m| m["role"] == "callback" && m["kind"] == "agent" && m["label"] == "agent:verifier"));
        // Live activity reports running + thinking phase + live_thinking text
        assert_eq!(res["activity"]["running"], true, "{res}");
        assert_eq!(res["activity"]["phase"], "thinking", "{res}");
        assert!(res["activity"]["live_thinking"].as_str().unwrap().contains("Still reasoning"), "{res}");
    }

    #[test]
    fn turn_finished_resets_activity_to_idle() {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("data");
        let root = dir.path().join("proj-idle");
        std::fs::create_dir_all(&root).unwrap();

        let sdir = harness_daemon::project_dash::sessions_dir(&data_dir, &root.to_string_lossy());
        std::fs::create_dir_all(&sdir).unwrap();

        let log = [
            r#"{"seq":1,"at_ms":1700000001000,"event":"user_message","text":"Hello"}"#,
            r#"{"seq":2,"at_ms":1700000002000,"event":"turn_started","turn":1,"model":"gemini-4-neon-medium"}"#,
            r#"{"seq":3,"at_ms":1700000003000,"event":"thinking_delta","text":"Thinking..."}"#,
            r#"{"seq":4,"at_ms":1700000004000,"event":"text_delta","text":"All done!"}"#,
            r#"{"seq":5,"at_ms":1700000005000,"event":"turn_finished","turn":1,"stop":"end_turn","usage":{"input":10,"output":5,"cache_read":0,"cache_write":0},"cost_micro_usd":10}"#,
        ]
        .join("\n")
            + "\n";
        std::fs::write(sdir.join("idle-1.jsonl"), log).unwrap();

        let ctx = BridgeContext {
            data_dir,
            root,
            session_id: None,
        };
        let res = project_session_messages(&ctx, "idle-1", 100);
        assert_eq!(res["activity"]["running"], false, "{res}");
        assert_eq!(res["activity"]["phase"], "idle", "{res}");
        assert!(res["activity"]["live_thinking"].is_null(), "{res}");
        assert!(res["activity"]["live_text"].is_null(), "{res}");
    }

    #[test]
    fn save_settings_defaults_updates_toml_preserving_other_keys() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("config.toml");
        std::fs::write(
            &cfg,
            "provider = \"chatgpt\"\nmodel = \"gpt-6.1-sol\"\nprompt_load = \"medium\"\n\n[telegram]\ntoken = \"keep-me\"\n",
        )
        .unwrap();

        save_settings_defaults_at(
            &cfg,
            &SettingsDefaultsPatch {
                provider: Some("agy".into()),
                model: Some("gemini-4-neon-medium".into()),
                prompt_load: Some("light".into()),
                plan_first: Some("always".into()),
                ..Default::default()
            },
        )
        .unwrap();

        let saved: toml::Table = toml::from_str(&std::fs::read_to_string(&cfg).unwrap()).unwrap();
        assert_eq!(saved["provider"].as_str(), Some("agy"));
        assert_eq!(saved["model"].as_str(), Some("gemini-4-neon-medium"));
        assert_eq!(saved["prompt_load"].as_str(), Some("light"));
        assert_eq!(saved["plan_first"].as_str(), Some("always"));
        assert_eq!(saved["telegram"]["token"].as_str(), Some("keep-me"));
    }

    #[test]
    fn save_clipboard_image_and_compose_attachments() {
        let dir = tempfile::tempdir().unwrap();
        // 1x1 transparent PNG in base64
        let png_b64 = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII=";
        let saved = save_clipboard_image(dir.path(), &format!("data:image/png;base64,{png_b64}"), "png").unwrap();
        let saved_path = saved["path"].as_str().unwrap();
        assert!(Path::new(saved_path).is_file(), "{saved}");
        assert_eq!(saved["is_image"], true);
        assert_eq!(saved["mime"], "image/png");
        assert!(saved["preview_url"].as_str().unwrap().starts_with("data:image/png;base64,"));

        let composed = compose_message_with_attachments("Check this screenshot", &[saved_path.to_string()]);
        assert_eq!(composed, format!("'{saved_path}'\nCheck this screenshot"));
    }

    #[test]
    fn project_map_preview_and_ui_debug_router_roundtrip() {
        use harness_api::{MapKind, NewMapNode};

        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("data");
        let root = dir.path().join("proj-maps");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&root).unwrap();
        let root_s = root.to_string_lossy().into_owned();

        let daemon = harness_daemon::Daemon::start(&data_dir, 0).unwrap();
        let client = Client::find(&data_dir).unwrap();

        // Create a real flowchart with 3 nodes and 2 edges.
        let fc_id = client
            .memory(&Request {
                root: root_s.clone(),
                owner: "ult".into(),
                call: Call::MapNew {
                    title: "CON-248 Release Pipeline".into(),
                    kind: MapKind::Flowchart,
                    direction: Some("right".into()),
                },
                window: None,
                tab: None,
            })
            .unwrap()["id"]
            .as_u64()
            .unwrap();
        let add_fc = |kind: &str, text: &str, after: Option<u64>, label: &str| {
            let r = client
                .memory(&Request {
                    root: root_s.clone(),
                    owner: "ult".into(),
                    call: Call::MapAdd {
                        map: fc_id,
                        node: NewMapNode {
                            parent: None,
                            kind: kind.into(),
                            text: text.into(),
                            after,
                            label: label.into(),
                            refs: vec![],
                        },
                    },
                    window: None,
                    tab: None,
                })
                .unwrap();
            r["nodes"].as_array().unwrap().iter().map(|n| n["id"].as_u64().unwrap()).max().unwrap()
        };
        let n_start = add_fc("start", "Start", None, "");
        let n_proc = add_fc("process", "Build v2", Some(n_start), "");
        let _n_end = add_fc("end", "Release", Some(n_proc), "ok");

        // Create a real mindmap with child nodes.
        let mm_id = client
            .memory(&Request {
                root: root_s.clone(),
                owner: "ult".into(),
                call: Call::MapNew {
                    title: "Ultimatool v2 Architecture".into(),
                    kind: MapKind::MindMap,
                    direction: None,
                },
                window: None,
                tab: None,
            })
            .unwrap()["id"]
            .as_u64()
            .unwrap();
        let _ = client
            .memory(&Request {
                root: root_s.clone(),
                owner: "ult".into(),
                call: Call::MapAdd {
                    map: mm_id,
                    node: NewMapNode {
                        parent: None,
                        kind: "decision".into(),
                        text: "AGY Graphite Theme".into(),
                        after: None,
                        label: String::new(),
                        refs: vec![],
                    },
                },
                window: None,
                tab: None,
            })
            .unwrap();

        let ctx = BridgeContext {
            data_dir: data_dir.clone(),
            root: root.clone(),
            session_id: None,
        };

        // 1. project_map_preview returns structured flowchart nodes + edges.
        let fc_preview = project_map_preview(&ctx, fc_id);
        assert_eq!(fc_preview["connected"], true, "{fc_preview}");
        assert_eq!(fc_preview["found"], true, "{fc_preview}");
        assert_eq!(fc_preview["kind"], "flowchart", "{fc_preview}");
        assert_eq!(fc_preview["title"], "CON-248 Release Pipeline", "{fc_preview}");
        assert_eq!(fc_preview["nodes"].as_array().unwrap().len(), 4, "{fc_preview}");
        assert_eq!(fc_preview["edges"].as_array().unwrap().len(), 2, "{fc_preview}");

        // 2. project_map_preview returns structured mindmap nodes.
        let mm_preview = project_map_preview(&ctx, mm_id);
        assert_eq!(mm_preview["found"], true, "{mm_preview}");
        assert_eq!(mm_preview["kind"], "mindmap", "{mm_preview}");
        assert!(mm_preview["nodes"].as_array().unwrap().len() >= 2, "{mm_preview}");

        // 3. Missing map returns found=false cleanly.
        let missing = project_map_preview(&ctx, 999999);
        assert_eq!(missing["connected"], true, "{missing}");
        assert_eq!(missing["found"], false, "{missing}");

        // 4. Env-gated UI debug router round-trip (/debug/ui/state, /debug/ui/command, /debug/ui/report).
        let router = start_debug_router("127.0.0.1:0", "v2-token".into()).unwrap();
        let http_call = |method: &str, path: &str, token: Option<&str>, body: Option<&str>| -> String {
            let mut s = std::net::TcpStream::connect(router.addr).unwrap();
            let auth = token.map(|t| format!("Authorization: Bearer {t}\r\n")).unwrap_or_default();
            let payload = body.unwrap_or("");
            let req = format!(
                "{method} {path} HTTP/1.1\r\nHost: localhost\r\n{auth}Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{payload}",
                payload.len()
            );
            s.write_all(req.as_bytes()).unwrap();
            let mut resp = String::new();
            s.read_to_string(&mut resp).unwrap();
            resp
        };

        // Unauthorized rejected.
        assert!(http_call("GET", "/debug/ui/state", None, None).contains("401 Unauthorized"));

        // Queue a UI mutation command.
        let cmd_resp = http_call(
            "POST",
            "/debug/ui/command",
            Some("v2-token"),
            Some(r#"{"action":"switch_tab","tab":"flowcharts","theme":"light"}"#),
        );
        assert!(cmd_resp.contains("200 OK") && cmd_resp.contains(r#""seq":1"#), "{cmd_resp}");

        // GET /debug/ui/state returns the queued command.
        let st_resp = http_call("GET", "/debug/ui/state", Some("v2-token"), None);
        assert!(st_resp.contains("200 OK") && st_resp.contains(r#""action":"switch_tab""#), "{st_resp}");

        // Frontend reports executed state and acks seq=1.
        let rep_resp = http_call(
            "POST",
            "/debug/ui/report",
            Some("v2-token"),
            Some(r#"{"theme":"light","active_tab":"flowcharts","command_palette_open":false,"ack_seq":1}"#),
        );
        assert!(rep_resp.contains("200 OK") && rep_resp.contains(r#""pending_commands":[]"#), "{rep_resp}");
        let snapshot = router.ui_state();
        assert_eq!(snapshot.theme, "light");
        assert_eq!(snapshot.active_tab, "flowcharts");
        assert!(snapshot.pending_commands.is_empty());

        drop(router);
        drop(daemon);
    }

    #[test]
    fn live_chat_send_streaming_deliver_user_and_clean_titles() {
        use std::sync::Condvar;
        use std::time::Duration;
        use harness_daemon::ConversationHost;

        struct LiveChatMockHost {
            events: Mutex<Vec<(u64, Value)>>,
            wake: Condvar,
            delivered: Mutex<Vec<(String, String, String)>>,
            ops: Mutex<Vec<String>>,
        }

        impl ConversationHost for LiveChatMockHost {
            fn op(&self, _window: &str, op: &Value) -> Result<Value, String> {
                let name = op["op"].as_str().unwrap_or_default().to_string();
                self.ops.lock().unwrap().push(name.clone());
                match name.as_str() {
                    "open" => Ok(json!({"ok": true})),
                    "model_list" => Ok(json!({
                        "current": {"provider": "agy", "model": "gemini-4-neon-medium"},
                        "adapters": [
                            {"adapter": "agy", "models": ["gemini-4-neon-medium", "gemini-4-neon-high"]},
                            {"adapter": "claude-code", "models": ["claude-sonnet-4-5"]}
                        ]
                    })),
                    "resume" => {
                        let sid = op["text"].as_str().unwrap_or_default();
                        if sid == "tui-live-1" {
                            // Simulate older daemon returning `elsewhere: true` to test fallback.
                            Ok(json!({"elsewhere": true}))
                        } else if sid == "tui-shared-1" && op["shared"] == true {
                            let tab = op["tab"].as_u64().unwrap_or(0);
                            let mut evs = self.events.lock().unwrap();
                            evs.push((10, json!({"kind": "entry", "tab": tab, "line": r#"{"seq":1,"at_ms":1700000001000,"event":"user_message","text":"Hello from TUI"}"#})));
                            self.wake.notify_all();
                            Ok(json!({"ok": true, "shared": true, "attached": false}))
                        } else {
                            Ok(json!({"ok": true}))
                        }
                    }
                    "choose" | "research" | "plan" | "step_debug" | "stop" | "answer" => Ok(json!({"ok": true})),
                    "session_of" => Ok(json!({"session": "owned-sess-1"})),
                    "prompt" => {
                        let text = op["text"].as_str().unwrap_or_default();
                        let tab = op["tab"].as_u64().unwrap_or(0);
                        let mut evs = self.events.lock().unwrap();
                        evs.push((1, json!({"kind": "turn_started", "tab": tab, "model": "gemini-4-neon-medium"})));
                        evs.push((2, json!({"kind": "text", "tab": tab, "text": format!("Echo: {text}")})));
                        evs.push((3, json!({"kind": "turn_finished", "tab": tab})));
                        self.wake.notify_all();
                        Ok(json!({"ok": true}))
                    }
                    _ => Ok(json!({"ok": true})),
                }
            }

            fn events(&self, _window: &str, after: u64, wait: Duration) -> Vec<Value> {
                let mut evs = self.events.lock().unwrap();
                let matching = |v: &Vec<(u64, Value)>| -> Vec<Value> {
                    v.iter()
                        .filter(|(seq, _)| *seq > after)
                        .map(|(seq, e)| json!({"seq": seq, "event": e}))
                        .collect()
                };
                let ready = matching(&evs);
                if !ready.is_empty() {
                    return ready;
                }
                let (guard, _) = self.wake.wait_timeout(evs, wait.min(Duration::from_millis(80))).unwrap();
                evs = guard;
                matching(&evs)
            }

            fn stats(&self) -> Value {
                json!({})
            }
            fn close(&self, _only_if_idle: bool) -> bool {
                true
            }
            fn list_agents(&self) -> Vec<Value> {
                vec![json!({
                    "id": "tui-live-1",
                    "nick": "multitool-arch",
                    "title": "multitool-arch",
                    "adapter": "agy",
                    "model": "gemini-4-neon-medium",
                    "folder": "/tmp/proj",
                    "running": true,
                })]
            }
            fn deliver_to(&self, session: &str, label: &str, text: &str) -> bool {
                if session == "tui-live-1" {
                    self.delivered
                        .lock()
                        .unwrap()
                        .push((session.to_string(), label.to_string(), text.to_string()));
                    true
                } else {
                    false
                }
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("data");
        let root = dir.path().join("proj");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&root).unwrap();

        let host = Arc::new(LiveChatMockHost {
            events: Mutex::new(Vec::new()),
            wake: Condvar::new(),
            delivered: Mutex::new(Vec::new()),
            ops: Mutex::new(Vec::new()),
        });
        let daemon = harness_daemon::Daemon::start(&data_dir, 0).unwrap();
        daemon.host_conversations(host.clone());

        let ctx = BridgeContext {
            data_dir: data_dir.clone(),
            root: root.clone(),
            session_id: None,
        };

        // 1. project_sessions strips [from the harness] noise and marks live TUI session.
        let sdir = harness_daemon::project_dash::sessions_dir(&data_dir, &root.to_string_lossy());
        std::fs::create_dir_all(&sdir).unwrap();
        let noisy_log = [
            r#"{"seq":1,"at_ms":1700000001000,"event":"user_message","text":"[from the harness] The agent started."}"#,
            r#"{"seq":2,"at_ms":1700000002000,"event":"user_message","text":"Fix the streaming chat bug"}"#,
            r#"{"seq":3,"at_ms":1700000003000,"event":"inbound","label":"ultimatool","text":"Hello from desktop"}"#,
        ]
        .join("\n")
            + "\n";
        std::fs::write(sdir.join("tui-live-1.jsonl"), noisy_log).unwrap();

        let sessions = project_sessions(&ctx);
        let s0 = &sessions["sessions"][0];
        assert_eq!(s0["id"], "tui-live-1");
        assert_eq!(s0["live"], true, "{s0}");
        assert_eq!(s0["running"], true, "{s0}");
        assert_eq!(s0["title"], "Fix the streaming chat bug", "{s0}");
        assert_eq!(s0["nick"], "multitool-arch", "{s0}");

        // inbound(label="ultimatool") renders as role="user" in transcript.
        let transcript = project_session_messages(&ctx, "tui-live-1", 50);
        assert!(
            transcript["messages"]
                .as_array()
                .unwrap()
                .iter()
                .any(|m| m["role"] == "user" && m["content"] == "Hello from desktop"),
            "{transcript}"
        );

        // 2. authorized_models returns live adapters from daemon.
        let models = authorized_models(&ctx);
        assert_eq!(models["connected"], true, "{models}");
        assert_eq!(models["adapters"].as_array().unwrap().len(), 2, "{models}");

        // 3. chat_send to a session open in TUI delivers via deliver_user (live_elsewhere).
        let live_res = chat_send(
            &ctx,
            ChatSendRequest {
                tab_id: 1,
                session_id: Some("tui-live-1".into()),
                text: "Ping from Ultimatool".into(),
                adapter: None,
                model: None,
                mode: None,
                attachments: vec![],
            },
        )
        .unwrap();
        assert_eq!(live_res["mode"], "live_elsewhere", "{live_res}");
        assert_eq!(host.delivered.lock().unwrap().len(), 1);
        assert_eq!(host.delivered.lock().unwrap()[0].1, "ultimatool");

        // 4. chat_send to a new owned tab runs prompt and streams events into chat_poll_events.
        let owned_res = chat_send(
            &ctx,
            ChatSendRequest {
                tab_id: 2,
                session_id: None,
                text: "Say hello".into(),
                adapter: Some("Antigravity".into()),
                model: Some("gemini-4-neon-medium".into()),
                mode: Some("chat".into()),
                attachments: vec![],
            },
        )
        .unwrap();
        assert_eq!(owned_res["mode"], "owned", "{owned_res}");
        assert_eq!(owned_res["session_id"], "owned-sess-1", "{owned_res}");

        // Wait briefly for subscription thread to receive pushed events.
        let mut polled = json!({});
        for _ in 0..25 {
            polled = chat_poll_events(&ctx, 0);
            if polled["events"].as_array().is_some_and(|a| a.len() >= 3) {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        let evs = polled["events"].as_array().unwrap();
        assert!(
            evs.iter().any(|e| e["event"]["kind"] == "text" && e["event"]["text"] == "Echo: Say hello"),
            "{polled}"
        );
        assert!(
            evs.iter().any(|e| e["event"]["kind"] == "turn_finished"),
            "{polled}"
        );

        // 5. chat_stop and chat_answer succeed cleanly.
        assert_eq!(chat_stop(&ctx, 2).unwrap()["ok"], true);
        assert_eq!(chat_answer(&ctx, 2, "once").unwrap()["ok"], true);

        // 6. CON-249: chat_attach joins a shared live session and streams `user_message` live.
        let attached = chat_attach(&ctx, 5, "tui-shared-1").unwrap();
        assert_eq!(attached["mode"], "shared", "{attached}");
        let mut saw_user_msg = false;
        for _ in 0..25 {
            let p = chat_poll_events(&ctx, 0);
            if p["events"]
                .as_array()
                .is_some_and(|a| a.iter().any(|e| e["event"]["kind"] == "user_message" && e["event"]["text"] == "Hello from TUI"))
            {
                saw_user_msg = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(saw_user_msg, "expected live user_message from shared session");

        // 7. CON-250: computer_status / computer_stop / computer_resume round-trip cleanly.
        let c_st = computer_status(&ctx.data_dir);
        assert_eq!(c_st["stopped"], false, "{c_st}");
        assert_eq!(computer_stop(&ctx.data_dir).unwrap()["stopped"], true);
        assert_eq!(computer_status(&ctx.data_dir)["stopped"], true);
        assert_eq!(computer_resume(&ctx.data_dir).unwrap()["stopped"], false);

        reset_desktop_window(&ctx);
        drop(daemon);
    }

    #[test]
    fn relaunch_state_roundtrip_one_shot_and_ttl() {
        let dir = tempfile::tempdir().unwrap();
        // Absent file returns None (preserves CON-246 zero-auto-scan).
        assert!(take_relaunch_state(dir.path()).is_none());

        // Fresh state roundtrips once and is atomically deleted.
        let fresh = RelaunchState {
            project_root: Some("/workspace/demo".into()),
            session_id: Some("sess-42".into()),
            active_tab: Some("chat".into()),
            theme: Some("dark".into()),
            callback_url: Some("http://127.0.0.1:40725/callback/abc".into()),
            created_at_ms: now_unix_ms(),
        };
        let written = write_relaunch_state(dir.path(), &fresh).unwrap();
        assert!(written.exists());
        let taken = take_relaunch_state(dir.path()).expect("fresh handoff must be returned");
        assert_eq!(taken, fresh);
        assert!(!written.exists(), "handoff file must be removed after consume");
        assert!(take_relaunch_state(dir.path()).is_none(), "second consume must return None");

        // Expired state (> 120s) is rejected and still cleaned up.
        let stale = RelaunchState {
            created_at_ms: now_unix_ms().saturating_sub(RELAUNCH_TTL_MS + 10_000),
            ..fresh.clone()
        };
        let stale_path = write_relaunch_state(dir.path(), &stale).unwrap();
        assert!(take_relaunch_state(dir.path()).is_none());
        assert!(!stale_path.exists());

        // notify_relaunch_callback delivers valid JSON notification over loopback HTTP/1.1.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let mut buf = [0u8; 4096];
            let n = sock.read(&mut buf).unwrap();
            let req = String::from_utf8_lossy(&buf[..n]).into_owned();
            let _ = sock.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}");
            req
        });
        let url = format!("http://{addr}/callback/test-uuid");
        let res = notify_relaunch_callback(&url, "ultimatool-reload", "reloaded ok").unwrap();
        assert_eq!(res["ok"], true, "{res}");
        let raw_req = server.join().unwrap();
        assert!(raw_req.starts_with("POST /callback/test-uuid HTTP/1.1"), "{raw_req}");
        assert!(raw_req.contains("\"label\":\"ultimatool-reload\""), "{raw_req}");
        assert!(raw_req.contains("\"text\":\"reloaded ok\""), "{raw_req}");
    }

    /// Manual live E2E test against the host's real running `multitool-daemon` (CON-247 L3).
    /// Run with: `cargo test -p harness-desktop-bridge live_real_daemon_roundtrip -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_real_daemon_roundtrip() {
        let data_dir = default_data_dir();
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .to_path_buf();
        let ctx = BridgeContext {
            data_dir: data_dir.clone(),
            root: root.clone(),
            session_id: None,
        };

        let st = daemon_status(&data_dir);
        println!("DAEMON_STATUS: {st}");
        assert_eq!(st["connected"], true, "real daemon must be running");

        let sessions = project_sessions(&ctx);
        let arr = sessions["sessions"].as_array().unwrap();
        println!("PROJECT_SESSIONS count={}", arr.len());
        for s in arr.iter().take(8) {
            println!("  session: id={} nick={} live={} title={}", s["id"], s["nick"], s["live"], s["title"]);
            assert!(
                !s["title"].as_str().unwrap_or_default().starts_with("[from the harness]"),
                "title must not start with [from the harness]: {s}"
            );
        }

        let models = authorized_models(&ctx);
        println!("AUTHORIZED_MODELS: {models}");
        assert_eq!(models["connected"], true, "{models}");

        // Pick a fast authorized adapter/model (prefer agy or claude-code or first available).
        let adapters = models["adapters"].as_array().unwrap();
        assert!(!adapters.is_empty(), "must have at least one authorized adapter");
        let chosen = adapters
            .iter()
            .find(|a| a["adapter"] == "agy")
            .or_else(|| adapters.iter().find(|a| a["adapter"] == "claude-code"))
            .unwrap_or(&adapters[0]);
        let adapter = chosen["adapter"].as_str().unwrap().to_string();
        let model = chosen["models"]
            .as_array()
            .and_then(|m| m.first())
            .and_then(Value::as_str)
            .unwrap_or("gemini-4-neon-medium")
            .to_string();
        println!("SENDING LIVE PROMPT via {adapter}/{model}...");

        let send_res = chat_send(
            &ctx,
            ChatSendRequest {
                tab_id: 999,
                session_id: None,
                text: "Reply with exactly one token: ULTIMATOOL_LIVE_OK".into(),
                adapter: Some(adapter),
                model: Some(model),
                mode: Some("chat".into()),
                attachments: vec![],
            },
        )
        .unwrap();
        println!("CHAT_SEND_RES: {send_res}");
        assert_eq!(send_res["ok"], true, "{send_res}");

        let mut seq = 0u64;
        let mut streamed = String::new();
        let mut finished = false;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(45);
        while std::time::Instant::now() < deadline && !finished {
            let polled = chat_poll_events(&ctx, seq);
            seq = polled["last_seq"].as_u64().unwrap_or(seq);
            for item in polled["events"].as_array().into_iter().flatten() {
                let ev = &item["event"];
                let kind = ev["kind"].as_str().unwrap_or_default();
                println!("  EVENT seq={} kind={} payload={}", item["seq"], kind, ev);
                if matches!(kind, "text" | "text_delta") {
                    streamed.push_str(ev["text"].as_str().unwrap_or_default());
                } else if matches!(kind, "turn_finished" | "done" | "error") {
                    finished = true;
                }
            }
            if !finished {
                std::thread::sleep(std::time::Duration::from_millis(250));
            }
        }
        println!("LIVE_STREAMED_REPLY: {streamed:?}");
        assert!(finished, "live turn did not finish within 45s (streamed={streamed:?})");
        assert!(!streamed.trim().is_empty(), "live reply should not be empty");
        reset_desktop_window(&ctx);
    }

    #[test]
    fn project_active_plan_reads_disk_fallback_and_highlights_current_todo() {
        use harness_api::{MapKind, NewMapNode};

        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("data");
        let root = dir.path().join("proj-plan");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&root).unwrap();
        let daemon = harness_daemon::Daemon::start(&data_dir, 0).unwrap();
        let client = Client::find(&data_dir).unwrap();

        let created = memory_call(
            &client,
            &root,
            Call::MapNew {
                kind: MapKind::Flowchart,
                title: "Parity Plan".into(),
                direction: Some("right".into()),
            },
        )
        .unwrap();
        let map_id = created["id"].as_u64().unwrap();
        let start_res = memory_call(
            &client,
            &root,
            Call::MapAdd {
                map: map_id,
                node: NewMapNode {
                    kind: "start".into(),
                    text: "Start".into(),
                    parent: None,
                    after: None,
                    label: String::new(),
                    refs: vec![],
                },
            },
        )
        .unwrap();
        let start_id = start_res["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["kind"] == "start")
            .unwrap()["id"]
            .as_u64()
            .unwrap();
        let step1_res = memory_call(
            &client,
            &root,
            Call::MapAdd {
                map: map_id,
                node: NewMapNode {
                    kind: "process".into(),
                    text: "Step 1".into(),
                    parent: None,
                    after: Some(start_id),
                    label: String::new(),
                    refs: vec![],
                },
            },
        )
        .unwrap();
        let step1_id = step1_res["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["text"] == "Step 1")
            .unwrap()["id"]
            .as_u64()
            .unwrap();
        let step2_res = memory_call(
            &client,
            &root,
            Call::MapAdd {
                map: map_id,
                node: NewMapNode {
                    kind: "process".into(),
                    text: "Step 2".into(),
                    parent: None,
                    after: Some(step1_id),
                    label: String::new(),
                    refs: vec![],
                },
            },
        )
        .unwrap();
        let step2_id = step2_res["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["text"] == "Step 2")
            .unwrap()["id"]
            .as_u64()
            .unwrap();

        // Write `<data_dir>/pipelines/plan.json` directly (simulating disk fallback).
        let plan_dir = data_dir.join("pipelines");
        std::fs::create_dir_all(&plan_dir).unwrap();
        std::fs::write(
            plan_dir.join("plan.json"),
            serde_json::to_string_pretty(&json!([{
                "session": "sess-plan-1",
                "root": root.to_string_lossy(),
                "map": map_id,
                "start": start_id,
                "end": step2_id,
                "tasks": [
                    { "todo": 101, "node": step1_id, "done": true },
                    { "todo": 102, "node": step2_id, "done": false }
                ],
                "exit_at_end": false,
                "state": "running"
            }]))
            .unwrap(),
        )
        .unwrap();

        let ctx = BridgeContext {
            data_dir: data_dir.clone(),
            root: root.clone(),
            session_id: Some("sess-plan-1".into()),
        };
        let active = project_active_plan(&ctx, Some("sess-plan-1"));
        assert_eq!(active["active"], true, "{active}");
        assert_eq!(active["map_id"], map_id);
        assert_eq!(active["step_index"], 2);
        assert_eq!(active["step_total"], 2);
        assert_eq!(active["active_node_id"], step2_id);
        let nodes = active["nodes"].as_array().unwrap();
        assert!(nodes.iter().any(|n| n["id"] == step2_id && n["active"] == true));
        assert!(nodes.iter().any(|n| n["id"] == step1_id && n["active"] == false));

        drop(daemon);
    }

    #[test]
    fn skills_list_and_project_init_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("proj-init");
        std::fs::create_dir_all(&root).unwrap();
        let ctx = BridgeContext {
            data_dir: dir.path().join("data"),
            root: root.clone(),
            session_id: None,
        };
        let init_res = project_init(&ctx).unwrap();
        assert_eq!(init_res["ok"], true);
        assert!(root.join(".harness/skills").is_dir());
        assert!(root.join("docs").is_dir());

        let sk_dir = root.join(".harness/skills/demo-skill");
        std::fs::create_dir_all(&sk_dir).unwrap();
        std::fs::write(
            sk_dir.join("SKILL.md"),
            "---\nname: demo-skill\ndescription: Demo harness skill\n---\nBody\n",
        )
        .unwrap();

        let listed = skills_list(&ctx);
        let skills = listed["skills"].as_array().unwrap();
        assert!(skills.iter().any(|s| s["name"] == "demo-skill" && s["scope"] == "project" && s["description"] == "Demo harness skill"));
    }

    #[test]
    fn save_core_settings_persists_policy_memory_provider_and_mcp() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("config.toml");
        std::fs::write(&cfg, "[session]\nprovider = \"agy\"\nmodel = \"m1\"\n").unwrap();

        save_settings_defaults_at(
            &cfg,
            &SettingsDefaultsPatch {
                ollama_url: Some("http://localhost:11435".into()),
                kv_cache_type: Some("q4_0".into()),
                auto_tune: Some(true),
                context_window: Some(128000),
                delegate_own: Some(true),
                delegate_skip: Some(false),
                max_tokens: Some(32000),
                max_turns: Some(25),
                max_cost_usd: Some(4.5),
                compact_at_tokens: Some(90000),
                map_max_nodes: Some(350),
                search_max_linked: Some(150),
                mcp_toggle: Some(("github".into(), false)),
                ..Default::default()
            },
        )
        .unwrap();
        save_provider_api_key_at(&cfg, "openai", "sk-test-123").unwrap();

        let parsed: toml::Table = toml::from_str(&std::fs::read_to_string(&cfg).unwrap()).unwrap();
        let sess = parsed["session"].as_table().unwrap();
        assert_eq!(sess["ollama_url"].as_str(), Some("http://localhost:11435"));
        assert_eq!(sess["context_window"].as_integer(), Some(128000));
        assert_eq!(sess["delegate_own"].as_bool(), Some(true));
        assert_eq!(sess["max_tokens"].as_integer(), Some(32000));
        assert_eq!(sess["max_turns"].as_integer(), Some(25));
        assert_eq!(sess["map_max_nodes"].as_integer(), Some(350));
        assert_eq!(sess["search_max_linked"].as_integer(), Some(150));
        assert_eq!(sess["mcp_off"].as_array().unwrap()[0].as_str(), Some("github"));
        assert_eq!(parsed["auth"]["openai"].as_str(), Some("sk-test-123"));
        // CON-190 amended: `[session.providers.ollama]` is automatically synced for harness-session.
        let ollama = sess["providers"]["ollama"].as_table().expect("providers.ollama auto-provisioned");
        assert_eq!(ollama["kind"].as_str(), Some("ollama"));
        assert_eq!(ollama["base_url"].as_str(), Some("http://localhost:11435"));
        assert_eq!(ollama["context_window"].as_integer(), Some(128000));
        assert_eq!(ollama["kv_cache_type"].as_str(), Some("q4_0"));
        assert_eq!(ollama["auto_tune"].as_bool(), Some(true));
        assert_eq!(ollama["permissions"].as_str(), Some("ask"));

        // Toggling `delegate_skip: Some(true)` with `provider = "ollama"` writes `permissions = "skip"` into `[session.providers.ollama]`.
        save_settings_defaults_at(
            &cfg,
            &SettingsDefaultsPatch {
                provider: Some("ollama".into()),
                delegate_skip: Some(true),
                ..Default::default()
            },
        )
        .unwrap();
        let parsed2: toml::Table = toml::from_str(&std::fs::read_to_string(&cfg).unwrap()).unwrap();
        let sess2 = parsed2["session"].as_table().unwrap();
        assert_eq!(sess2["delegate_skip"].as_bool(), Some(true));
        assert_eq!(sess2["providers"]["ollama"]["permissions"].as_str(), Some("skip"));

        // CON-252: Zero Trust settings persist under `[session.zero_trust]` and clear empty reviewer overrides.
        save_settings_defaults_at(
            &cfg,
            &SettingsDefaultsPatch {
                zero_trust_mode: Some("reviewer".into()),
                zero_trust_on_danger: Some("deny".into()),
                reviewer_provider: Some("anthropic".into()),
                reviewer_model: Some("claude-haiku-4-5".into()),
                ..Default::default()
            },
        )
        .unwrap();
        let parsed3: toml::Table = toml::from_str(&std::fs::read_to_string(&cfg).unwrap()).unwrap();
        let zt = parsed3["session"]["zero_trust"].as_table().expect("zero_trust table");
        assert_eq!(zt["mode"].as_str(), Some("reviewer"));
        assert_eq!(zt["on_danger"].as_str(), Some("deny"));
        assert_eq!(zt["reviewer_provider"].as_str(), Some("anthropic"));
        assert_eq!(zt["reviewer_model"].as_str(), Some("claude-haiku-4-5"));

        save_settings_defaults_at(
            &cfg,
            &SettingsDefaultsPatch {
                zero_trust_mode: Some("off".into()),
                reviewer_provider: Some(String::new()),
                reviewer_model: Some(String::new()),
                ..Default::default()
            },
        )
        .unwrap();
        let parsed4: toml::Table = toml::from_str(&std::fs::read_to_string(&cfg).unwrap()).unwrap();
        let zt4 = parsed4["session"]["zero_trust"].as_table().expect("zero_trust table");
        assert_eq!(zt4["mode"].as_str(), Some("off"));
        assert!(!zt4.contains_key("reviewer_provider"));
        assert!(!zt4.contains_key("reviewer_model"));
    }

    #[test]
    fn callbacks_list_discovers_project_callbacks() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("proj-cb");
        let cb_dir = root.join(".harness/callbacks/deploy-done");
        std::fs::create_dir_all(&cb_dir).unwrap();
        std::fs::write(
            cb_dir.join("config.toml"),
            "description = \"Notifies on deploy\"\ntypes = [\"deploy_done\"]\n",
        )
        .unwrap();
        let ctx = BridgeContext {
            data_dir: dir.path().join("no-daemon"),
            root,
            session_id: None,
        };
        let res = project_callbacks_list(&ctx, None);
        let list = res["callbacks"].as_array().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0]["name"], "deploy-done");
        assert_eq!(list[0]["description"], "Notifies on deploy");
    }

    #[test]
    fn save_comms_and_admin_settings_persists_toml() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("config.toml");
        let root = dir.path().join("proj-admin");
        let data_dir = dir.path().join("data");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&data_dir).unwrap();

        save_comms_admin_settings_at(
            &cfg,
            &root,
            &CommsAdminSettingsPatch {
                telegram_token: Some("123:abc".into()),
                telegram_users: Some(vec![42, 99]),
                voice_provider: Some("whisper".into()),
                voice_model: Some("large-v3".into()),
                voice_device: Some("default".into()),
                on_exit: Some("finish-work".into()),
                on_loss: Some("keep".into()),
                games_enabled: Some(true),
                games_texas_holdem: Some(true),
                pipeline_retention_days: Some(30),
                journal_backend: Some("postgres".into()),
                journal_tracker: Some("github".into()),
                journal_tracker_place: Some("acme/repo".into()),
                journal_tracker_enabled: Some(true),
                journal_tracker_token: None,
            },
        )
        .unwrap();

        let parsed: toml::Table = toml::from_str(&std::fs::read_to_string(&cfg).unwrap()).unwrap();
        assert_eq!(parsed["telegram"]["token"].as_str(), Some("123:abc"));
        assert_eq!(parsed["voice"]["model"].as_str(), Some("large-v3"));
        assert_eq!(parsed["behaviour"]["on_exit"].as_str(), Some("finish-work"));
        assert_eq!(parsed["games"]["enabled"].as_bool(), Some(true));
        assert_eq!(parsed["pipelines"]["retention_days"].as_integer(), Some(30));

        let jparsed: toml::Table = toml::from_str(&std::fs::read_to_string(root.join(".harness/journal.toml")).unwrap()).unwrap();
        assert_eq!(jparsed["backend"].as_str(), Some("postgres"));
        assert_eq!(jparsed["tracker"].as_str(), Some("github"));

        let pdir = dir.path().join("profiles");
        let profs = profile_manage_at(&pdir, &cfg, "add", "work").unwrap();
        assert!(profs.contains(&"work".to_string()));
        profile_manage_at(&pdir, &cfg, "use", "work").unwrap();
        let profs_after = profile_manage_at(&pdir, &cfg, "delete", "work").unwrap();
        assert!(!profs_after.contains(&"work".to_string()));

        let team_path = root.join(".harness/team.toml");
        let t1 = team_manage_at(&team_path, "add_member", Some("alice"), true, None).unwrap();
        assert_eq!(t1["members"].as_array().unwrap().len(), 1);
        let t2 = team_manage_at(&team_path, "set_remote", None, false, Some("git@github.com:acme/team.git")).unwrap();
        assert_eq!(t2["remote"], "git@github.com:acme/team.git");

        // Persisted hook toggle
        let ctx = BridgeContext { data_dir, root: root.clone(), session_id: None };
        hooks_create(
            &ctx,
            CreateHookRequest {
                name: "guard-1".into(),
                scope: "project".into(),
                event: "pre-message".into(),
                protocol: None,
                text: Some("Check PII".into()),
                matcher: None,
                continue_turn: false,
            },
        )
        .unwrap();
        let toggled = hooks_toggle(&ctx, "guard-1", "project", false).unwrap();
        assert_eq!(toggled["hooks"][0]["enabled"], false);
    }

    #[test]
    fn chat_dump_and_load_zip_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("data");
        let root = dir.path().join("proj-zip");
        std::fs::create_dir_all(&root).unwrap();
        let sdir = harness_daemon::project_dash::sessions_dir(&data_dir, &root.to_string_lossy());
        std::fs::create_dir_all(&sdir).unwrap();
        let log = [
            r#"{"seq":1,"at_ms":1700000001000,"event":"user_message","text":"Hello zip"}"#,
            r#"{"seq":2,"at_ms":1700000002000,"event":"text_delta","text":"Hi from zip"}"#,
            r#"{"seq":3,"at_ms":1700000003000,"event":"turn_finished","turn":1,"stop":"end_turn","usage":{"input":10,"output":5,"cache_read":0,"cache_write":0},"cost_micro_usd":1}"#,
        ]
        .join("\n")
            + "\n";
        std::fs::write(sdir.join("sess-zip-1.jsonl"), log).unwrap();

        let ctx = BridgeContext { data_dir, root: root.clone(), session_id: Some("sess-zip-1".into()) };
        let dumped = chat_dump_zip(&ctx, "sess-zip-1").unwrap();
        assert_eq!(dumped["ok"], true);
        let zip_path = PathBuf::from(dumped["path"].as_str().unwrap());
        assert!(zip_path.is_file(), "expected zip archive at {}", zip_path.display());

        let loaded = chat_load_zip(&ctx, &zip_path).unwrap();
        assert_eq!(loaded["ok"], true);
        assert!(loaded["session_id"].as_str().is_some_and(|s| !s.is_empty()));
    }

    #[test]
    fn chat_edit_save_filters_deleted_events() {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("data");
        let root = dir.path().join("proj-edit");
        std::fs::create_dir_all(&root).unwrap();
        let sdir = harness_daemon::project_dash::sessions_dir(&data_dir, &root.to_string_lossy());
        std::fs::create_dir_all(&sdir).unwrap();
        let log = [
            r#"{"seq":1,"at_ms":1700000001000,"event":"user_message","text":"Keep me"}"#,
            r#"{"seq":2,"at_ms":1700000002000,"event":"text_delta","text":"Reply 1"}"#,
            r#"{"seq":3,"at_ms":1700000003000,"event":"turn_finished","turn":1,"stop":"end_turn","usage":{"input":10,"output":5,"cache_read":0,"cache_write":0},"cost_micro_usd":1}"#,
            r#"{"seq":4,"at_ms":1700000004000,"event":"user_message","text":"Delete me"}"#,
            r#"{"seq":5,"at_ms":1700000005000,"event":"text_delta","text":"Reply 2"}"#,
            r#"{"seq":6,"at_ms":1700000006000,"event":"turn_finished","turn":2,"stop":"end_turn","usage":{"input":10,"output":5,"cache_read":0,"cache_write":0},"cost_micro_usd":1}"#,
        ]
        .join("\n")
            + "\n";
        std::fs::write(sdir.join("sess-edit-1.jsonl"), log).unwrap();

        let ctx = BridgeContext { data_dir, root, session_id: Some("sess-edit-1".into()) };
        let cards_val = chat_edit_cards(&ctx, "sess-edit-1").unwrap();
        let cards = cards_val["cards"].as_array().unwrap();
        assert!(cards.len() >= 2, "expected >=2 cards, got {cards:?}");

        let last_idx = cards.len() - 1;
        let saved = chat_edit_save(&ctx, "sess-edit-1", "My Chat", &[last_idx]).unwrap();
        assert_eq!(saved["ok"], true);
        let new_id = saved["session_id"].as_str().unwrap();
        let new_raw = std::fs::read_to_string(sdir.join(format!("{new_id}.jsonl"))).unwrap();
        assert!(new_raw.contains("Keep me"));
        assert!(!new_raw.contains("Reply 2"));
    }

    #[test]
    fn chat_edit_save_with_edits_updates_message_text_and_deletes_cards() {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("data");
        let root = dir.path().join("proj-edit-text");
        std::fs::create_dir_all(&root).unwrap();
        let sdir = harness_daemon::project_dash::sessions_dir(&data_dir, &root.to_string_lossy());
        std::fs::create_dir_all(&sdir).unwrap();
        let log = [
            r#"{"seq":1,"at_ms":1700000001000,"event":"user_message","text":"Original prompt"}"#,
            r#"{"seq":2,"at_ms":1700000002000,"event":"text_delta","text":"Part A "}"#,
            r#"{"seq":3,"at_ms":1700000002500,"event":"text_delta","text":"Part B"}"#,
            r#"{"seq":4,"at_ms":1700000003000,"event":"turn_finished","turn":1,"stop":"end_turn","usage":{"input":10,"output":5,"cache_read":0,"cache_write":0},"cost_micro_usd":1}"#,
            r#"{"seq":5,"at_ms":1700000004000,"event":"user_message","text":"Drop me"}"#,
        ]
        .join("\n")
            + "\n";
        std::fs::write(sdir.join("sess-edit-2.jsonl"), log).unwrap();

        let ctx = BridgeContext { data_dir, root, session_id: Some("sess-edit-2".into()) };
        let mut edits = HashMap::new();
        edits.insert(0usize, "Updated prompt".to_string());
        edits.insert(1usize, "Single clean reply".to_string());
        let saved = chat_edit_save_with_edits(&ctx, "sess-edit-2", "My Chat", &[2], &edits).unwrap();
        assert_eq!(saved["ok"], true);
        let new_id = saved["session_id"].as_str().unwrap();
        let new_raw = std::fs::read_to_string(sdir.join(format!("{new_id}.jsonl"))).unwrap();
        assert!(new_raw.contains("Updated prompt"), "{new_raw}");
        assert!(new_raw.contains("Single clean reply"), "{new_raw}");
        assert!(!new_raw.contains("Part B"), "second delta must be collapsed: {new_raw}");
        assert!(!new_raw.contains("Drop me"), "deleted card must be omitted: {new_raw}");
    }

    #[test]
    fn provider_auth_and_logout_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("config.toml");
        std::fs::write(&cfg, "[session.auth.chatgpt]\noauth = \"chatgpt\"\n").unwrap();
        let status1 = provider_auth_status_at(&cfg, dir.path());
        let providers1 = status1["providers"].as_array().unwrap();
        let cg1 = providers1.iter().find(|p| p["provider"] == "chatgpt").unwrap();
        assert_eq!(cg1["signed_in"], true);
        assert_eq!(cg1["method"], "oauth");

        let logged_out = provider_oauth_logout_at(&cfg, dir.path(), "chatgpt").unwrap();
        assert_eq!(logged_out["ok"], true);
        let providers2 = logged_out["auth"]["providers"].as_array().unwrap();
        let cg2 = providers2.iter().find(|p| p["provider"] == "chatgpt").unwrap();
        assert_eq!(cg2["signed_in"], false);
    }

    #[test]
    fn voice_status_reports_configured_backend() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("config.toml");
        std::fs::write(&cfg, "[voice]\nprovider = \"whisper\"\nmodel = \"small\"\ndevice = \"default\"\n").unwrap();
        let st = voice_status_and_test_at(&cfg);
        assert_eq!(st["ok"], true);
        assert_eq!(st["provider"], "whisper");
        assert_eq!(st["model"], "small");
        assert_eq!(st["device"], "default");
        assert_eq!(decode_base64_simple("SGVsbG8=").unwrap(), b"Hello");
    }

    #[test]
    fn save_router_rules_persists_toml() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("config.toml");
        let rules = vec![RouterRule {
            pattern: "code-review".into(),
            provider: "claude-code".into(),
            model: "claude-sonnet-4-6".into(),
        }];
        let saved = save_router_rules_at(&cfg, &rules).unwrap();
        assert_eq!(saved, rules);
        let reloaded = router_rules_at(&cfg);
        assert_eq!(reloaded, rules);
    }

    #[test]
    fn chat_delete_session_removes_log() {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("data");
        let root = dir.path().join("proj-del");
        std::fs::create_dir_all(&root).unwrap();
        let sdir = harness_daemon::project_dash::sessions_dir(&data_dir, &root.to_string_lossy());
        std::fs::create_dir_all(&sdir).unwrap();
        let file = sdir.join("sess-del-1.jsonl");
        std::fs::write(&file, "{}\n").unwrap();
        assert!(file.is_file());

        let ctx = BridgeContext { data_dir, root, session_id: None };
        let res = chat_delete_session(&ctx, "sess-del-1").unwrap();
        assert_eq!(res["ok"], true);
        assert!(!file.exists());
    }

    #[test]
    fn orchestra_subagents_handles_offline_gracefully() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = BridgeContext {
            data_dir: dir.path().join("no-daemon"),
            root: dir.path().to_path_buf(),
            session_id: None,
        };
        let res = orchestra_subagents(&ctx);
        assert_eq!(res["subagents"].as_array().unwrap().len(), 0);
    }

    #[test]
    fn slave_window_label_sanitizes_nick() {
        assert_eq!(slave_window_label("Worker 1 / UI"), "slave-worker-1---ui");
        assert_eq!(slave_window_label("coder_2"), "slave-coder_2");
        assert_eq!(slave_window_label("   "), "slave-worker");
    }

    #[test]
    fn orchestra_control_ops_handle_offline_gracefully() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = BridgeContext {
            data_dir: dir.path().join("offline"),
            root: dir.path().to_path_buf(),
            session_id: None,
        };
        assert!(orchestra_toggle(&ctx, 1, true).is_err());
        assert!(orchestra_spawn_slave(&ctx, 1, "worker-1", "agy", "gemini-4-neon-medium", 2988).is_err());
        assert!(orchestra_read_slave(&ctx, 1, "worker-1").is_err());
        assert!(orchestra_close_slave(&ctx, 1, "worker-1").is_err());
    }

    #[test]
    fn daemon_pair_info_and_ngrok_op_handle_offline_gracefully() {
        let dir = tempfile::tempdir().unwrap();
        assert!(daemon_pair_info(&dir.path().join("offline")).is_err());
        assert!(daemon_ngrok_op(&dir.path().join("offline"), "ngrok_status", None).is_err());
    }

    #[test]
    fn chat_poll_events_wait_wakes_on_live_deltas_and_recovers_stale_seq() {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("data-wait");
        let root = dir.path().join("proj-wait");
        let ctx = BridgeContext {
            data_dir: data_dir.clone(),
            root: root.clone(),
            session_id: None,
        };

        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&root).unwrap();

        // Create a dummy DesktopWindowState registered in desktop_windows()
        let events = Arc::new(Mutex::new(VecDeque::new()));
        let next_seq = Arc::new(AtomicU64::new(1));
        let _daemon = harness_daemon::Daemon::start(&data_dir, 0).unwrap();
        let client = Client::find(&data_dir).expect("daemon client");
        let state = Arc::new(DesktopWindowState {
            window: "test-wait-win".to_string(),
            _client: client,
            events: events.clone(),
            next_seq: next_seq.clone(),
            tab_sessions: Mutex::new(HashMap::new()),
            tab_choices: Mutex::new(HashMap::new()),
            tab_modes: Mutex::new(HashMap::new()),
        });
        desktop_windows()
            .lock()
            .expect("desktop windows")
            .insert((data_dir.clone(), root.clone()), state);

        // Push a thinking_delta from a background thread after 40ms
        let ev_bg = events.clone();
        let seq_bg = next_seq.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(40));
            let s = seq_bg.fetch_add(1, Ordering::SeqCst);
            ev_bg.lock().unwrap().push_back((
                s,
                json!({ "kind": "thinking", "tab": 1, "text": "Step 1..." }),
            ));
        });

        let started = std::time::Instant::now();
        let polled = chat_poll_events_wait(&ctx, 0, 400);
        let elapsed = started.elapsed();
        assert!(elapsed < std::time::Duration::from_millis(350), "should wake early, took {elapsed:?}");
        assert_eq!(polled["last_seq"], 1);
        assert_eq!(polled["events"].as_array().unwrap().len(), 1);
        assert_eq!(polled["events"][0]["event"]["kind"], "thinking");

        // Stale cursor (after_seq = 999 > current_head = 1) auto-recovers instead of dropping events
        let recovered = chat_poll_events_wait(&ctx, 999, 0);
        assert_eq!(recovered["last_seq"], 1);
        assert_eq!(recovered["events"].as_array().unwrap().len(), 1);

        desktop_windows()
            .lock()
            .expect("desktop windows")
            .remove(&(data_dir, root));
    }

    #[test]
    fn load_user_settings_from_toml_preserves_delegate_skip_zero_trust_and_session_providers() {
        let raw = r#"
[providers.ollama]
kind = "ollama"
base_url = "http://127.0.0.1:11434"

[session]
provider = "ollama"
model = "qwen2.5-coder:32b"
delegate_skip = true
prompt_load = "weak"
hooks_off = ["mode-guide"]

[session.providers.ollama]
permissions = "skip"
"#;
        let settings = load_user_settings_from_toml(raw).expect("parsed settings");
        assert_eq!(settings.provider, "ollama");
        assert_eq!(settings.model, "qwen2.5-coder:32b");
        assert!(settings.delegate_skip, "delegate_skip must be loaded");
        assert_eq!(settings.providers["ollama"]["permissions"], "skip");
        assert_eq!(settings.providers["ollama"]["base_url"], "http://127.0.0.1:11434");
        assert_eq!(settings.providers["ollama"]["kind"], "ollama");
        assert!(settings.skip_permissions(), "Ollama skip_permissions must be true");
        assert_eq!(settings.hooks_off, vec!["mode-guide".to_string()]);

        // Zero Trust loaded from `[session.zero_trust]` overrides `delegate_skip`.
        let raw_zt = r#"
[session]
provider = "ollama"
delegate_skip = true

[session.zero_trust]
mode = "human"
on_danger = "deny"
"#;
        let zt_settings = load_user_settings_from_toml(raw_zt).expect("parsed zt settings");
        assert!(zt_settings.zero_trust.is_active());
        assert!(!zt_settings.skip_permissions(), "Zero Trust must override delegate_skip");

        // Primary `~/.harness/profiles/default/profile.toml` appears before legacy config paths.
        let candidates = config_candidates();
        if let Some(profile_idx) = candidates
            .iter()
            .position(|p| p.to_string_lossy().ends_with(".harness/profiles/default/profile.toml"))
            && let Some(legacy_idx) = candidates
                .iter()
                .position(|p| p.to_string_lossy().contains("harness-multitool"))
        {
            assert!(
                profile_idx < legacy_idx,
                "~/.harness/profiles/default/profile.toml must precede legacy harness-multitool config paths"
            );
        }
    }

    #[test]
    fn save_settings_defaults_at_syncs_ollama_permissions_when_another_provider_is_active() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("profile.toml");
        std::fs::write(
            &cfg,
            r#"[session]
provider = "agy"
model = "gemini-4-neon-medium"

[session.providers.ollama]
kind = "ollama"
permissions = "ask"
"#,
        )
        .unwrap();

        save_settings_defaults_at(
            &cfg,
            &SettingsDefaultsPatch {
                delegate_skip: Some(true),
                ..Default::default()
            },
        )
        .unwrap();

        let raw = std::fs::read_to_string(&cfg).unwrap();
        let mut loaded = load_user_settings_from_toml(&raw).expect("loaded");
        assert!(loaded.delegate_skip);
        assert_eq!(loaded.providers["agy"]["permissions"], "skip");
        assert_eq!(loaded.providers["ollama"]["permissions"], "skip");
        loaded.provider = "ollama".to_string();
        assert!(loaded.skip_permissions(), "per-tab Ollama chat must skip permissions after global toggle");
    }

    #[test]
    fn reconfigure_desktop_windows_pushes_open_and_rebind_with_skip_permissions() {
        struct RecordingHost {
            ops: Mutex<Vec<(String, Value)>>,
        }
        impl harness_daemon::ConversationHost for RecordingHost {
            fn op(&self, window: &str, op: &Value) -> Result<Value, String> {
                self.ops.lock().unwrap().push((window.to_string(), op.clone()));
                Ok(json!({ "ok": true }))
            }
            fn events(&self, _window: &str, _after: u64, _wait: std::time::Duration) -> Vec<Value> {
                Vec::new()
            }
            fn stats(&self) -> Value {
                json!({})
            }
            fn close(&self, _only_if_idle: bool) -> bool {
                true
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("data");
        let root = dir.path().join("proj-reconf");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&root).unwrap();

        let daemon = harness_daemon::Daemon::start(&data_dir, 0).unwrap();
        let host = Arc::new(RecordingHost { ops: Mutex::new(Vec::new()) });
        daemon.host_conversations(host.clone());

        let client = Client::find(&data_dir).expect("daemon client");
        let mut sessions = HashMap::new();
        sessions.insert(1, "sess-ollama-1".to_string());
        let mut choices = HashMap::new();
        choices.insert(2, ("ollama".to_string(), "qwen2.5-coder:32b".to_string()));
        let state = Arc::new(DesktopWindowState {
            window: "test-reconf-win".to_string(),
            _client: client,
            events: Arc::new(Mutex::new(VecDeque::new())),
            next_seq: Arc::new(AtomicU64::new(1)),
            tab_sessions: Mutex::new(sessions),
            tab_choices: Mutex::new(choices),
            tab_modes: Mutex::new(HashMap::new()),
        });
        desktop_windows()
            .lock()
            .expect("desktop windows")
            .insert((data_dir.clone(), root.clone()), state);

        let ctx = BridgeContext {
            data_dir: data_dir.clone(),
            root: root.clone(),
            session_id: None,
        };
        let mut settings = harness_session::Settings {
            provider: "ollama".to_string(),
            model: "qwen2.5-coder:32b".to_string(),
            delegate_skip: true,
            ..Default::default()
        };
        settings
            .providers
            .insert("ollama".to_string(), json!({ "kind": "ollama", "permissions": "skip" }));

        reconfigure_desktop_windows_with_settings(&ctx, &settings);

        desktop_windows()
            .lock()
            .expect("desktop windows")
            .remove(&(data_dir, root));

        let ops = host.ops.lock().unwrap();
        assert_eq!(ops.len(), 4, "expected 1 open + 3 rebind ops (tabs 0, 1, 2), got: {ops:?}");
        assert_eq!(ops[0].0, "test-reconf-win");
        assert_eq!(ops[0].1["op"], "open");
        let sent_settings: harness_session::Settings =
            serde_json::from_value(ops[0].1["settings"].clone()).expect("sent settings");
        assert!(sent_settings.skip_permissions(), "daemon must receive skip_permissions == true");

        let rebound_tabs: Vec<u64> = ops[1..]
            .iter()
            .map(|(_, op)| {
                assert_eq!(op["op"], "rebind");
                op["tab"].as_u64().unwrap()
            })
            .collect();
        assert_eq!(rebound_tabs, vec![0, 1, 2]);
    }

    #[test]
    fn project_graph_search_finds_journal_mindmaps_flowcharts_and_graph_nodes() {
        use harness_api::{JournalEntry, MapKind, NewMapNode};

        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("data");
        let root = dir.path().join("proj-search");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&root).unwrap();
        let root_s = root.to_string_lossy().into_owned();

        let daemon = harness_daemon::Daemon::start(&data_dir, 0).unwrap();
        let client = Client::find(&data_dir).unwrap();

        // Add two journal entries (one citing the other).
        let j1 = client
            .memory(&Request {
                root: root_s.clone(),
                owner: "ult".into(),
                call: Call::JournalAdd {
                    entry: JournalEntry {
                        category: "specification".into(),
                        body: "CON-248 Unified Graph Search architecture".into(),
                        tags: vec!["ultimatool".into(), "search".into()],
                        flags: vec!["specification".into()],
                        salience: Some("high".into()),
                        feature: None,
                        proofs: vec![],
                        blocked_by: None,
                    },
                },
                window: None,
                tab: None,
            })
            .unwrap()["id"]
            .as_u64()
            .unwrap();

        let j2 = client
            .memory(&Request {
                root: root_s.clone(),
                owner: "ult".into(),
                call: Call::JournalAdd {
                    entry: JournalEntry {
                        category: "decision".into(),
                        body: format!("Nano Banana split-pane overlay citing journal#{j1}"),
                        tags: vec!["design".into()],
                        flags: vec![],
                        salience: Some("medium".into()),
                        feature: None,
                        proofs: vec![],
                        blocked_by: None,
                    },
                },
                window: None,
                tab: None,
            })
            .unwrap()["id"]
            .as_u64()
            .unwrap();

        // Create a mindmap with a node referencing j1.
        let mm_id = client
            .memory(&Request {
                root: root_s.clone(),
                owner: "ult".into(),
                call: Call::MapNew {
                    title: "Ultimatool Search Mindmap".into(),
                    kind: MapKind::MindMap,
                    direction: None,
                },
                window: None,
                tab: None,
            })
            .unwrap()["id"]
            .as_u64()
            .unwrap();
        let _ = client
            .memory(&Request {
                root: root_s.clone(),
                owner: "ult".into(),
                call: Call::MapAdd {
                    map: mm_id,
                    node: NewMapNode {
                        parent: None,
                        kind: "decision".into(),
                        text: "Split-pane SVG preview for CON-248".into(),
                        after: None,
                        label: String::new(),
                        refs: vec![j1],
                    },
                },
                window: None,
                tab: None,
            })
            .unwrap();

        // Create a flowchart with a node referencing j2.
        let fc_id = client
            .memory(&Request {
                root: root_s.clone(),
                owner: "ult".into(),
                call: Call::MapNew {
                    title: "Search Pipeline Flowchart".into(),
                    kind: MapKind::Flowchart,
                    direction: Some("right".into()),
                },
                window: None,
                tab: None,
            })
            .unwrap()["id"]
            .as_u64()
            .unwrap();
        let _ = client
            .memory(&Request {
                root: root_s.clone(),
                owner: "ult".into(),
                call: Call::MapAdd {
                    map: fc_id,
                    node: NewMapNode {
                        parent: None,
                        kind: "process".into(),
                        text: "Execute project_graph_search IPC".into(),
                        after: None,
                        label: String::new(),
                        refs: vec![j2],
                    },
                },
                window: None,
                tab: None,
            })
            .unwrap();

        let ctx = BridgeContext {
            data_dir: data_dir.clone(),
            root: root.clone(),
            session_id: None,
        };

        // 1. Empty query returns recent journal entries, mindmaps, and flowcharts.
        let empty = project_graph_search(&ctx, Some(""), Some("all"), 20);
        assert_eq!(empty["connected"], true, "{empty}");
        assert!(empty["journal"].as_array().unwrap().len() >= 2, "{empty}");
        assert_eq!(empty["mindmaps"].as_array().unwrap().len(), 1, "{empty}");
        assert_eq!(empty["flowcharts"].as_array().unwrap().len(), 1, "{empty}");

        // 2. Keyword query matches journal, mindmap node text, and graph_nodes.
        let kw = project_graph_search(&ctx, Some("CON-248"), Some("all"), 20);
        assert_eq!(kw["connected"], true, "{kw}");
        assert!(kw["journal"].as_array().unwrap().iter().any(|e| e["id"].as_u64() == Some(j1)), "{kw}");
        assert!(kw["mindmaps"].as_array().unwrap().iter().any(|m| m["id"].as_u64() == Some(mm_id)), "{kw}");
        assert!(!kw["graph_nodes"].as_array().unwrap().is_empty(), "{kw}");

        // 3. Direct #id query finds the exact journal entry AND the map node referencing it.
        let by_id = project_graph_search(&ctx, Some(&format!("#{j1}")), Some("all"), 20);
        assert!(by_id["journal"].as_array().unwrap().iter().any(|e| e["id"].as_u64() == Some(j1)), "{by_id}");
        assert!(by_id["mindmaps"].as_array().unwrap().iter().any(|m| m["id"].as_u64() == Some(mm_id)), "{by_id}");

        // 4. Keyword matching flowchart node text returns the flowchart with nodes preview.
        let fc_kw = project_graph_search(&ctx, Some("project_graph_search"), Some("flowcharts"), 20);
        let fcs = fc_kw["flowcharts"].as_array().unwrap();
        assert_eq!(fcs.len(), 1, "{fc_kw}");
        assert_eq!(fcs[0]["id"].as_u64(), Some(fc_id));
        assert!(fcs[0]["nodes"].as_array().unwrap().len() >= 2, "{fc_kw}");

        drop(daemon);
    }
}
