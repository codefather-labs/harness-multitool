//! Antigravity's (`agy`) form of a conversation (IF-18, CON-134, ADR 0033):
//! - `<dir>/conversation_summaries.db` (SQLite index of conversations, titles and workspace URIs),
//! - `<dir>/conversations/<id>.db` (SQLite + Protobuf trajectory steps: 14 user, 15 planner, 132 tool),
//! - `<dir>/annotations/<id>.pbtxt` (`title:"..."`),
//! - `<dir>/brain/<id>/.system_generated/logs/transcript.jsonl` (NDJSON step mirror),
//! - `<dir>/presence/<id>.lock` (active conversation lock).
//!
//! A cursor is `bytes:next_idx`: the complete-line byte offset in `transcript.jsonl`, and the next
//! `steps.idx` in `conversations/<id>.db`.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufRead, BufReader, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use harness_api::event::{Event, LogEntry};
use harness_api::*;
use rusqlite::{Connection, OpenFlags, params};
use serde_json::{Map, Value, json};

use crate::NAME;
use crate::proto::{self, DecodedStep, EncodedCall};

/// Environment variable overriding where a profile's Antigravity CLI app-data directory lives.
pub const AGY_DIR_VAR: &str = "MULTITOOL_AGY_DIR";

/// Maximum bytes of a single tool output kept in the harness's log on import (CON-72).
const OUTPUT_CAP: usize = 4096;

/// Above 18 MiB on disk, base64-encoded binary tool results (such as PNG renders read with
/// `read_file`) risk exceeding CCPA's 30 MiB (`31.457 MB`) gRPC message limit when switching models.
const MAX_TRAJECTORY_DB_BYTES: u64 = 18 * 1024 * 1024;

pub struct AgyConversations {
    dir: PathBuf,
}

impl AgyConversations {
    /// `dir` is Antigravity CLI's app-data directory (e.g. `~/.gemini/antigravity-cli`).
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        AgyConversations { dir: dir.into() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// `$MULTITOOL_AGY_DIR`, else `~/.gemini/antigravity-cli`.
    pub fn from_env() -> PluginResult<Self> {
        Self::from_lookup(&|name| std::env::var(name).ok())
    }

    /// The same, reading a given environment (a window's, in the daemon).
    pub fn from_lookup(env: &dyn Fn(&str) -> Option<String>) -> PluginResult<Self> {
        if let Some(dir) = env(AGY_DIR_VAR).filter(|d| !d.is_empty()) {
            return Ok(Self::new(dir));
        }
        let home = env("HOME").or_else(|| env("USERPROFILE")).ok_or_else(|| PluginError::new("no home directory"))?;
        Ok(Self::new(Path::new(&home).join(".gemini").join("antigravity-cli")))
    }

    fn check_id(id: &str) -> PluginResult<()> {
        if id.is_empty() || id.contains(['/', '\\']) || id.contains("..") {
            return Err(PluginError::new(format!("not a conversation id: {id}")));
        }
        Ok(())
    }

    fn db_path(&self, id: &str) -> PluginResult<PathBuf> {
        Self::check_id(id)?;
        Ok(self.dir.join("conversations").join(format!("{id}.db")))
    }

    fn summaries_path(&self) -> PathBuf {
        self.dir.join("conversation_summaries.db")
    }

    fn annotation_path(&self, id: &str) -> PathBuf {
        self.dir.join("annotations").join(format!("{id}.pbtxt"))
    }

    fn transcript_path(&self, id: &str) -> PathBuf {
        self.dir.join("brain").join(id).join(".system_generated").join("logs").join("transcript.jsonl")
    }

    fn presence_lock_path(&self, id: &str) -> PathBuf {
        self.dir.join("presence").join(format!("{id}.lock"))
    }

    fn annotation_title(&self, id: &str) -> Option<String> {
        let text = std::fs::read_to_string(self.annotation_path(id)).ok()?;
        for line in text.lines() {
            let line = line.trim();
            if let Some(rest) = line.strip_prefix("title:") {
                let unquoted = rest.trim().strip_prefix('"')?.strip_suffix('"')?;
                let title = unquoted.replace("\\\"", "\"").replace("\\\\", "\\");
                if !title.is_empty() {
                    return Some(title);
                }
            }
        }
        None
    }

    fn write_annotation(&self, id: &str, title: &str) -> std::io::Result<()> {
        if title.is_empty() {
            return Ok(());
        }
        let dir = self.dir.join("annotations");
        std::fs::create_dir_all(&dir)?;
        let escaped = title.replace('\\', "\\\\").replace('"', "\\\"");
        std::fs::write(self.annotation_path(id), format!("title:\"{escaped}\"\n"))
    }

    fn step_count_db(db: &Path) -> PluginResult<Option<u64>> {
        if !db.is_file() {
            return Ok(None);
        }
        let conn = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)
            .map_err(|e| PluginError::new(format!("{}: {e}", db.display())))?;
        let next: i64 = conn
            .query_row("SELECT COALESCE(MAX(idx) + 1, 0) FROM steps WHERE status = 3", [], |r| r.get(0))
            .map_err(|e| PluginError::new(format!("{}: {e}", db.display())))?;
        Ok(Some(u64::try_from(next.max(0)).unwrap_or(0)))
    }

    /// Sibling Antigravity IDE / Desktop app-data directory (`~/.gemini/antigravity`) when `dir`
    /// is the default CLI directory (`~/.gemini/antigravity-cli`), so native conversations started
    /// in either Antigravity surface can be listed and resumed in the harness.
    fn secondary_dir(&self) -> Option<PathBuf> {
        if self.dir.file_name().and_then(|n| n.to_str()) != Some("antigravity-cli") {
            return None;
        }
        let sibling = self.dir.parent()?.join("antigravity");
        sibling.is_dir().then_some(sibling)
    }

    fn list_in_dir(base: &Path, root: &str, seen: &mut HashSet<String>, out: &mut Vec<ConversationInfo>) -> PluginResult<()> {
        let summaries = base.join("conversation_summaries.db");
        let annotation_of = |id: &str| -> Option<String> {
            let text = std::fs::read_to_string(base.join("annotations").join(format!("{id}.pbtxt"))).ok()?;
            for line in text.lines() {
                let line = line.trim();
                if let Some(rest) = line.strip_prefix("title:") {
                    let unquoted = rest.trim().strip_prefix('"')?.strip_suffix('"')?;
                    let title = unquoted.replace("\\\"", "\"").replace("\\\\", "\\");
                    if !title.is_empty() {
                        return Some(title);
                    }
                }
            }
            None
        };
        let transcript_of = |id: &str| base.join("brain").join(id).join(".system_generated").join("logs").join("transcript.jsonl");

        if summaries.is_file()
            && let Ok(conn) = Connection::open_with_flags(&summaries, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)
            && let Ok(mut stmt) = conn.prepare(
                "SELECT conversation_id, title, preview, workspace_uris, nesting_depth, last_modified_time, killed
                 FROM conversation_summaries",
            )
            && let Ok(rows) = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1).unwrap_or_default(),
                    r.get::<_, String>(2).unwrap_or_default(),
                    r.get::<_, String>(3).unwrap_or_default(),
                    r.get::<_, i64>(4).unwrap_or(0),
                    r.get::<_, String>(5).unwrap_or_default(),
                    r.get::<_, i64>(6).unwrap_or(0),
                ))
            })
        {
            for row in rows.flatten() {
                let (id, db_title, preview, uris, depth, modified_str, killed) = row;
                if seen.contains(&id) {
                    continue;
                }
                // Always mark subagents (`nesting_depth > 0`) and killed conversations in `seen`
                // so the `conversations/*.db` fallback scan never re-adds them as top-level forks.
                if killed != 0 || depth > 0 {
                    seen.insert(id);
                    continue;
                }
                let db_file = base.join("conversations").join(format!("{id}.db"));
                let transcript = transcript_of(&id);
                let db_matches = matches_workspace(&uris, root) || db_matches_workspace(&db_file, root);
                if !db_matches {
                    continue;
                }
                let db_meta = std::fs::metadata(&db_file).ok();
                let tr_meta = std::fs::metadata(&transcript).ok();
                if db_meta.is_none() && tr_meta.is_none() {
                    continue;
                }
                seen.insert(id.clone());
                let file_ms = db_meta
                    .as_ref()
                    .or(tr_meta.as_ref())
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_millis() as u64);
                let parsed_ms = millis(&modified_str).unwrap_or(0);
                let last_ms = parsed_ms.max(file_ms);
                let bytes = db_meta.map_or(0, |m| m.len()) + tr_meta.map_or(0, |m| m.len());
                let title = annotation_of(&id)
                    .or_else(|| (!db_title.is_empty()).then_some(db_title))
                    .or_else(|| clean_preview_title(&preview))
                    .or_else(|| first_user_title_db(&db_file))
                    .unwrap_or_default();
                out.push(ConversationInfo { id, title, last_ms, bytes });
            }
        }

        // Fallback scan of `conversations/*.db` for trajectories whose summary row was not written
        // yet or whose workspace URI lives only in `trajectory_metadata_blob`.
        if let Ok(entries) = std::fs::read_dir(base.join("conversations")) {
            for entry in entries.flatten() {
                let path = entry.path();
                let Some(name) = path.file_name().and_then(|n| n.to_str()) else { continue };
                let Some(id) = name.strip_suffix(".db") else { continue };
                if id.ends_with(".partial") || seen.contains(id) {
                    continue;
                }
                if !db_matches_workspace(&path, root) {
                    continue;
                }
                let Ok(db_meta) = entry.metadata() else { continue };
                seen.insert(id.to_string());
                let transcript = transcript_of(id);
                // Skip subagent transcripts that start with a SYSTEM_MESSAGE before their summary row is flushed.
                if let Ok(head) = std::fs::read_to_string(&transcript)
                    && let Some(first_line) = head.lines().next()
                    && first_line.contains("\"source\":\"SYSTEM\"")
                    && first_line.contains("\"type\":\"SYSTEM_MESSAGE\"")
                {
                    continue;
                }
                let tr_meta = std::fs::metadata(&transcript).ok();
                let last_ms = db_meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_millis() as u64);
                let bytes = db_meta.len() + tr_meta.map_or(0, |m| m.len());
                let title = annotation_of(id).or_else(|| first_user_title_db(&path)).unwrap_or_default();
                out.push(ConversationInfo { id: id.to_string(), title, last_ms, bytes });
            }
        }
        Ok(())
    }
}

fn root_uri(root: &str) -> String {
    if root.starts_with("file://") {
        root.to_string()
    } else if root.starts_with('/') {
        format!("file://{root}")
    } else {
        format!("file:///{}", root.replace('\\', "/").trim_start_matches('/'))
    }
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3])
            && let Ok(val) = u8::from_str_radix(hex, 16)
        {
            out.push(val);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn normalize_uri_or_path(s: &str) -> String {
    let decoded = percent_decode(s.trim());
    let stripped = decoded.strip_prefix("file://").unwrap_or(&decoded);
    stripped.trim_end_matches('/').to_string()
}

fn matches_single_uri(candidate: &str, wanted_norm: &str, canonical_norm: Option<&str>) -> bool {
    let cand = normalize_uri_or_path(candidate);
    if cand.is_empty() {
        return false;
    }
    if cand == wanted_norm || canonical_norm == Some(cand.as_str()) {
        return true;
    }
    std::fs::canonicalize(&cand)
        .ok()
        .and_then(|p| p.to_str().map(|s| s.trim_end_matches('/').to_string()))
        .is_some_and(|canon| canon == wanted_norm || canonical_norm == Some(canon.as_str()))
}

fn matches_workspace(uris_json: &str, root: &str) -> bool {
    let wanted_norm = normalize_uri_or_path(&root_uri(root));
    let canonical = std::fs::canonicalize(root).ok().and_then(|p| p.to_str().map(|s| s.trim_end_matches('/').to_string()));
    if let Ok(Value::Array(items)) = serde_json::from_str::<Value>(uris_json) {
        return items.iter().filter_map(Value::as_str).any(|u| matches_single_uri(u, &wanted_norm, canonical.as_deref()));
    }
    let wanted_uri = root_uri(root);
    uris_json.contains(&wanted_uri) || (!wanted_norm.is_empty() && percent_decode(uris_json).contains(&wanted_norm))
}

fn db_matches_workspace(db_file: &Path, root: &str) -> bool {
    if !db_file.is_file() {
        return false;
    }
    let Ok(conn) = Connection::open_with_flags(db_file, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX) else {
        return false;
    };
    let Ok(blob) = conn.query_row("SELECT data FROM trajectory_metadata_blob LIMIT 1", [], |r| r.get::<_, Vec<u8>>(0)) else {
        return false;
    };
    let wanted_norm = normalize_uri_or_path(&root_uri(root));
    let canonical = std::fs::canonicalize(root).ok().and_then(|p| p.to_str().map(|s| s.trim_end_matches('/').to_string()));
    let text = String::from_utf8_lossy(&blob);
    for part in text.split("file://").skip(1) {
        let end = part.find(|c: char| c.is_control() || matches!(c, '"' | '\'' | '\u{fffd}')).unwrap_or(part.len());
        let uri = format!("file://{}", &part[..end]);
        if matches_single_uri(&uri, &wanted_norm, canonical.as_deref()) {
            return true;
        }
    }
    false
}

fn is_internal_session_title(title: &str) -> bool {
    let t = title.trim();
    if t.starts_with("imported-") {
        return true;
    }
    if let Some((a, b)) = t.split_once('-')
        && a.len() >= 10
        && a.chars().all(|c| c.is_ascii_digit())
        && !b.is_empty()
        && b.chars().all(|c| c.is_ascii_digit())
    {
        return true;
    }
    false
}

fn clean_preview_title(preview: &str) -> Option<String> {
    let clean = unwrap_user_request(preview).unwrap_or_else(|| preview.trim().to_string());
    let first = clean.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with("[from the harness]") && !l.starts_with("[a summary of the conversation") && !l.starts_with("[The earlier part of this conversation"))?;
    Some(first.chars().take(120).collect())
}

fn first_user_title_db(db_file: &Path) -> Option<String> {
    if !db_file.is_file() {
        return None;
    }
    let conn = Connection::open_with_flags(db_file, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX).ok()?;
    let mut stmt = conn.prepare("SELECT step_payload FROM steps WHERE step_type = 14 AND status = 3 ORDER BY idx ASC LIMIT 3").ok()?;
    let rows = stmt.query_map([], |r| r.get::<_, Vec<u8>>(0)).ok()?;
    for payload in rows.flatten() {
        if let Some(DecodedStep::User { text, .. }) = proto::decode_step(14, &payload)
            && let Some(title) = clean_preview_title(&text)
        {
            return Some(title);
        }
    }
    None
}

impl ConversationFormat for AgyConversations {
    fn name(&self) -> &str {
        NAME
    }

    fn list(&self, root: &str) -> PluginResult<Vec<ConversationInfo>> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        Self::list_in_dir(&self.dir, root, &mut seen, &mut out)?;
        if let Some(secondary) = self.secondary_dir() {
            let _ = Self::list_in_dir(&secondary, root, &mut seen, &mut out);
        }
        out.sort_by_key(|c| std::cmp::Reverse(c.last_ms));
        Ok(out)
    }

    fn read(&self, root: &str, id: &str) -> PluginResult<ImportedConversation> {
        let mut db = self.db_path(id)?;
        let mut transcript = self.transcript_path(id);
        let mut base = self.dir.clone();
        if !db.is_file() && !transcript.is_file()
            && let Some(secondary) = self.secondary_dir()
        {
            let sec_db = secondary.join("conversations").join(format!("{id}.db"));
            let sec_tr = secondary.join("brain").join(id).join(".system_generated").join("logs").join("transcript.jsonl");
            if sec_db.is_file() || sec_tr.is_file() {
                // Materialize into `antigravity-cli` when possible so `agy acp` can resume it directly.
                if sec_db.is_file()
                    && std::fs::create_dir_all(self.dir.join("conversations")).is_ok()
                    && std::fs::copy(&sec_db, &db).is_ok()
                {
                    let now = now_millis();
                    let uri = root_uri(root);
                    let meta_blob = proto::encode_trajectory_metadata(id, id, &uri, now);
                    let next = Self::step_count_db(&db)?.unwrap_or(0);
                    let title = summary_title(&secondary.join("conversation_summaries.db"), id).unwrap_or_default();
                    let _ = upsert_summary(&self.summaries_path(), id, id, &title, &title, next, -1, &uri, now, now, &meta_blob);
                } else {
                    db = sec_db;
                    transcript = sec_tr;
                    base = secondary;
                }
            }
        }
        if !db.is_file() && !transcript.is_file() {
            return Err(PluginError::new(format!("no {NAME} conversation {id} in {}", self.dir.display())));
        }
        let bytes = std::fs::metadata(&db).map_or(0, |m| m.len()) + std::fs::metadata(&transcript).map_or(0, |m| m.len());
        let (mut entries, next_idx, tr_bytes, damaged) = if db.is_file() {
            let (entries, next_idx, damaged) = read_db_steps(&db, 0)?;
            let tr_bytes = if transcript.is_file() { complete_length(&transcript).unwrap_or(0) } else { 0 };
            (entries, next_idx, tr_bytes, damaged)
        } else {
            read_transcript_range(&transcript, 0)?
        };
        let title = self
            .annotation_title(id)
            .or_else(|| summary_title(&base.join("conversation_summaries.db"), id))
            .or_else(|| {
                entries.iter().find_map(|e| match &e.event {
                    Event::UserMessage { text } => clean_preview_title(text).or_else(|| text.lines().next().map(str::to_string)),
                    _ => None,
                })
            })
            .unwrap_or_else(|| id.to_string());
        let last_ms = entries.last().map_or(0, |e| e.at_ms);
        let cursor = format!("{tr_bytes}:{next_idx}");
        entries.push(LogEntry { seq: entries.len() as u64, at_ms: last_ms, event: Event::ConversationImported { source: NAME.to_string(), id: id.to_string(), title: title.clone() } });
        entries.push(LogEntry { seq: entries.len() as u64, at_ms: last_ms, event: Event::FormSynced { source: NAME.to_string(), id: id.to_string(), cursor, holds: None, digest: None } });
        Ok(ImportedConversation { info: ConversationInfo { id: id.to_string(), title, last_ms, bytes }, entries, damaged })
    }

    fn write(&self, root: &str, title: &str, history: &[Message]) -> PluginResult<String> {
        let id = uuid_v4();
        let trajectory_id = uuid_v4();
        let now = now_millis();
        let uri = root_uri(root);

        let conv_dir = self.dir.join("conversations");
        std::fs::create_dir_all(&conv_dir).map_err(|e| PluginError::new(format!("{}: {e}", conv_dir.display())))?;
        let db_path = conv_dir.join(format!("{id}.db"));
        let staging = conv_dir.join(format!("{id}.partial.db"));
        let _ = std::fs::remove_file(&staging);

        let conn = Connection::open(&staging).map_err(|e| PluginError::new(format!("{}: {e}", staging.display())))?;
        init_conversation_schema(&conn).map_err(|e| PluginError::new(format!("{}: {e}", staging.display())))?;
        conn.execute(
            "INSERT INTO trajectory_meta (trajectory_id, cascade_id, trajectory_type, source) VALUES (?1, ?2, 4, 17)",
            params![trajectory_id, id],
        )
        .map_err(|e| PluginError::new(format!("{}: {e}", staging.display())))?;
        let meta_blob = proto::encode_trajectory_metadata(&trajectory_id, &id, &uri, now);
        conn.execute(
            "INSERT INTO trajectory_metadata_blob (id, data) VALUES ('main', ?1)",
            params![meta_blob],
        )
        .map_err(|e| PluginError::new(format!("{}: {e}", staging.display())))?;

        let mut transcript_lines = String::new();
        let (next_idx, last_user_idx) = write_history_steps(&conn, &trajectory_id, &id, 0, now, history, &mut transcript_lines)?;
        drop(conn);

        std::fs::rename(&staging, &db_path).map_err(|e| PluginError::new(format!("{}: {e}", db_path.display())))?;

        let tr_path = self.transcript_path(&id);
        if let Some(parent) = tr_path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| PluginError::new(format!("{}: {e}", parent.display())))?;
        }
        std::fs::write(&tr_path, transcript_lines.as_bytes()).map_err(|e| PluginError::new(format!("{}: {e}", tr_path.display())))?;
        let preview = first_user_preview(history);
        let display_title = if is_internal_session_title(title) && !preview.is_empty() { preview.as_str() } else { title };
        let _ = self.write_annotation(&id, display_title);
        upsert_summary(&self.summaries_path(), &id, &trajectory_id, display_title, &preview, next_idx, last_user_idx, &uri, now, now, &meta_blob)?;
        Ok(id)
    }

    fn tip(&self, _root: &str, id: &str) -> PluginResult<String> {
        let db = self.db_path(id)?;
        let transcript = self.transcript_path(id);
        let tr_bytes = if transcript.is_file() { complete_length(&transcript).unwrap_or(0) } else { 0 };
        if let Some(next_idx) = Self::step_count_db(&db)? {
            return Ok(format!("{tr_bytes}:{next_idx}"));
        }
        if !transcript.is_file() {
            return Ok("0:0".to_string());
        }
        let (_, next_idx, bytes, _) = read_transcript_range(&transcript, 0)?;
        Ok(format!("{bytes}:{next_idx}"))
    }

    fn tip_after(&self, root: &str, id: &str, cursor: &str) -> PluginResult<String> {
        let db = self.db_path(id)?;
        let transcript = self.transcript_path(id);
        if !db.is_file() && !transcript.is_file() {
            return Ok(cursor.to_string());
        }
        let (old_bytes, old_idx) = parse_cursor(cursor)?;
        let tr_bytes = if transcript.is_file() { complete_length(&transcript).unwrap_or(0) } else { 0 };
        if let Some(next_idx) = Self::step_count_db(&db)? {
            return Ok(format!("{tr_bytes}:{}", next_idx.max(old_idx)));
        }
        if tr_bytes < old_bytes {
            return self.tip(root, id);
        }
        let (_, next_idx, end, _) = read_transcript_range(&transcript, old_bytes)?;
        Ok(format!("{end}:{}", next_idx.max(old_idx)))
    }

    fn pull(&self, _root: &str, id: &str, cursor: &str) -> PluginResult<PulledForm> {
        let db = self.db_path(id)?;
        let transcript = self.transcript_path(id);
        if !db.is_file() && !transcript.is_file() {
            return Ok(PulledForm { entries: Vec::new(), cursor: cursor.to_string(), rewound: false });
        }
        let (old_bytes, old_idx) = parse_cursor(cursor)?;
        if db.is_file() {
            let next_db = Self::step_count_db(&db)?.unwrap_or(0);
            if next_db < old_idx {
                return Err(PluginError::new(format!("{NAME} conversation {id} has fewer steps than when the harness last read it: it was changed outside Antigravity")));
            }
            if next_db == old_idx {
                return Ok(PulledForm { entries: Vec::new(), cursor: cursor.to_string(), rewound: false });
            }
            let tr_end = if transcript.is_file() { complete_length(&transcript).unwrap_or(0) } else { 0 };
            let (entries, new_idx, _) = read_db_steps(&db, old_idx)?;
            return Ok(PulledForm { entries, cursor: format!("{tr_end}:{new_idx}"), rewound: false });
        }
        if transcript.is_file() {
            let tr_end = complete_length(&transcript).map_err(|e| PluginError::new(format!("{}: {e}", transcript.display())))?;
            if tr_end < old_bytes {
                return Err(PluginError::new(format!("{NAME} conversation {id} is shorter than when the harness last read it: it was changed outside Antigravity")));
            }
        }
        let tr_end = complete_length(&transcript).map_err(|e| PluginError::new(format!("{}: {e}", transcript.display())))?;
        if tr_end == old_bytes {
            return Ok(PulledForm { entries: Vec::new(), cursor: cursor.to_string(), rewound: false });
        }
        let (entries, next_idx, end, _) = read_transcript_range(&transcript, old_bytes)?;
        Ok(PulledForm { entries, cursor: format!("{end}:{}", next_idx.max(old_idx)), rewound: false })
    }

    fn append(&self, root: &str, id: &str, cursor: &str, history: &[Message]) -> PluginResult<String> {
        let db = self.db_path(id)?;
        if !db.is_file() {
            return Err(PluginError::new(format!("no {NAME} conversation database {}", db.display())));
        }
        let (_old_bytes, old_idx) = parse_cursor(cursor)?;
        let transcript = self.transcript_path(id);
        let tr_now = if transcript.is_file() {
            complete_length(&transcript).map_err(|e| PluginError::new(format!("{}: {e}", transcript.display())))?
        } else {
            0
        };
        let db_now = Self::step_count_db(&db)?.unwrap_or(0);
        if db_now != old_idx {
            return Err(PluginError::new(format!("{NAME} conversation {id} moved past the position it was to go on from")));
        }

        let conn = Connection::open(&db).map_err(|e| PluginError::new(format!("{}: {e}", db.display())))?;
        let trajectory_id: String = conn
            .query_row("SELECT trajectory_id FROM trajectory_meta LIMIT 1", [], |r| r.get(0))
            .unwrap_or_else(|_| id.to_string());
        let existing_meta: Option<Vec<u8>> = conn
            .query_row("SELECT data FROM trajectory_metadata_blob WHERE id = 'main'", [], |r| r.get(0))
            .ok();
        let now = now_millis();
        let mut tr_lines = String::new();
        let (next_idx, last_user_idx) = write_history_steps(&conn, &trajectory_id, id, old_idx, now, history, &mut tr_lines)?;
        drop(conn);

        if let Some(parent) = transcript.parent() {
            std::fs::create_dir_all(parent).map_err(|e| PluginError::new(format!("{}: {e}", parent.display())))?;
        }
        let mut file = std::fs::OpenOptions::new().create(true).append(true).open(&transcript).map_err(|e| PluginError::new(format!("{}: {e}", transcript.display())))?;
        file.write_all(tr_lines.as_bytes()).map_err(|e| PluginError::new(format!("{}: {e}", transcript.display())))?;
        let new_bytes = tr_now + tr_lines.len() as u64;

        let uri = root_uri(root);
        let meta_blob = existing_meta.unwrap_or_else(|| proto::encode_trajectory_metadata(&trajectory_id, id, &uri, now));
        let title = self.annotation_title(id).or_else(|| summary_title(&self.summaries_path(), id)).unwrap_or_default();
        let preview = first_user_preview(history);
        let _ = upsert_summary(&self.summaries_path(), id, &trajectory_id, &title, &preview, next_idx, last_user_idx, &uri, now, now, &meta_blob);
        Ok(format!("{new_bytes}:{next_idx}"))
    }

    fn exists(&self, _root: &str, id: &str) -> bool {
        self.db_path(id).is_ok_and(|p| p.is_file() || self.transcript_path(id).is_file())
    }

    fn oversized(&self, _root: &str, id: &str) -> bool {
        self.db_path(id)
            .ok()
            .and_then(|p| std::fs::metadata(p).ok())
            .is_some_and(|m| m.len() > MAX_TRAJECTORY_DB_BYTES)
    }

    fn held_by(&self, id: &str, except: Option<u32>) -> Option<String> {
        let lock = self.presence_lock_path(id);
        if lock_is_held(&lock) && except.is_none() {
            return Some("Antigravity (agy)".to_string());
        }
        if let Some(pid) = holder_process(id, except) {
            return Some(format!("Antigravity (process {pid})"));
        }
        None
    }
}

fn parse_cursor(cursor: &str) -> PluginResult<(u64, u64)> {
    let bad = || PluginError::new(format!("not a position: {cursor}"));
    let (bytes, idx) = cursor.split_once(':').ok_or_else(bad)?;
    Ok((bytes.parse().map_err(|_| bad())?, if idx.is_empty() { 0 } else { idx.parse().map_err(|_| bad())? }))
}

fn complete_length(path: &Path) -> std::io::Result<u64> {
    let mut file = File::open(path)?;
    let mut end = file.metadata()?.len();
    let mut chunk = vec![0u8; 65536];
    while end > 0 {
        let start = end.saturating_sub(chunk.len() as u64);
        file.seek(SeekFrom::Start(start))?;
        let part = &mut chunk[..(end - start) as usize];
        std::io::Read::read_exact(&mut file, part)?;
        if let Some(at) = part.iter().rposition(|b| *b == b'\n') {
            return Ok(start + at as u64 + 1);
        }
        end = start;
    }
    Ok(0)
}

fn init_conversation_schema(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "PRAGMA user_version = 1;
         CREATE TABLE IF NOT EXISTS trajectory_meta (trajectory_id text PRIMARY KEY, cascade_id text, trajectory_type integer, source integer);
         CREATE TABLE IF NOT EXISTS steps (idx integer PRIMARY KEY, step_type integer NOT NULL DEFAULT 0, status integer NOT NULL DEFAULT 0, has_subtrajectory numeric NOT NULL DEFAULT false, metadata blob, error_details blob, permissions blob, task_details blob, render_info blob, step_payload blob, step_format integer NOT NULL DEFAULT 0);
         CREATE INDEX IF NOT EXISTS idx_steps_status ON steps(status);
         CREATE INDEX IF NOT EXISTS idx_steps_step_type ON steps(step_type);
         CREATE TABLE IF NOT EXISTS gen_metadata (idx integer PRIMARY KEY, data blob, size integer NOT NULL DEFAULT 0);
         CREATE TABLE IF NOT EXISTS executor_metadata (idx integer PRIMARY KEY, data blob);
         CREATE TABLE IF NOT EXISTS parent_references (idx integer PRIMARY KEY, data blob);
         CREATE TABLE IF NOT EXISTS trajectory_metadata_blob (id text DEFAULT 'main' PRIMARY KEY, data blob);
         CREATE TABLE IF NOT EXISTS battle_mode_infos (idx integer PRIMARY KEY, data blob);",
    )
}

fn init_summaries_schema(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "PRAGMA user_version = 3;
         CREATE TABLE IF NOT EXISTS conversation_summaries (
            conversation_id text PRIMARY KEY,
            title text NOT NULL DEFAULT '',
            preview text NOT NULL DEFAULT '',
            step_count integer NOT NULL DEFAULT 0,
            last_modified_time datetime NOT NULL,
            workspace_uris text NOT NULL,
            status text NOT NULL DEFAULT '',
            source text NOT NULL DEFAULT '',
            project_id text NOT NULL DEFAULT '',
            agent_name text NOT NULL DEFAULT '',
            parent_conversation_id text NOT NULL DEFAULT '',
            nesting_depth integer NOT NULL DEFAULT 0,
            battle_id text NOT NULL DEFAULT '',
            winning_conversation_id text NOT NULL DEFAULT '',
            not_fully_idle numeric NOT NULL DEFAULT false,
            killed numeric NOT NULL DEFAULT false,
            last_user_input_time datetime NOT NULL,
            last_user_input_step_index integer NOT NULL DEFAULT -1,
            app_data_dir text NOT NULL DEFAULT '',
            raw_summary blob,
            group_id text NOT NULL DEFAULT ''
        );
        CREATE INDEX IF NOT EXISTS idx_conversation_summaries_last_user_input_time ON conversation_summaries(last_user_input_time);
        CREATE INDEX IF NOT EXISTS idx_conversation_summaries_last_modified_time ON conversation_summaries(last_modified_time);",
    )
}

fn summary_title(summaries_db: &Path, id: &str) -> Option<String> {
    if !summaries_db.is_file() {
        return None;
    }
    let conn = Connection::open_with_flags(summaries_db, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX).ok()?;
    conn.query_row("SELECT title FROM conversation_summaries WHERE conversation_id = ?1", params![id], |r| r.get::<_, String>(0))
        .ok()
        .filter(|t| !t.is_empty())
}

#[allow(clippy::too_many_arguments)]
fn upsert_summary(
    summaries_db: &Path,
    id: &str,
    trajectory_id: &str,
    title: &str,
    preview: &str,
    step_count: u64,
    last_user_idx: i64,
    root_uri: &str,
    created_ms: u64,
    modified_ms: u64,
    meta_blob: &[u8],
) -> PluginResult<()> {
    let app_data_dir = summaries_db
        .parent()
        .and_then(Path::file_name)
        .and_then(|n| n.to_str())
        .unwrap_or("antigravity-cli");
    if let Some(parent) = summaries_db.parent() {
        std::fs::create_dir_all(parent).map_err(|e| PluginError::new(format!("{}: {e}", parent.display())))?;
    }
    let conn = Connection::open(summaries_db).map_err(|e| PluginError::new(format!("{}: {e}", summaries_db.display())))?;
    init_summaries_schema(&conn).map_err(|e| PluginError::new(format!("{}: {e}", summaries_db.display())))?;
    let stamp = rfc3339(modified_ms as i64);
    let uris = json!([root_uri]).to_string();
    let raw = proto::encode_raw_summary(title, step_count, trajectory_id, root_uri, created_ms, modified_ms, last_user_idx, meta_blob);
    conn.execute(
        "INSERT INTO conversation_summaries (
            conversation_id, title, preview, step_count, last_modified_time, workspace_uris,
            status, source, project_id, nesting_depth, not_fully_idle, killed,
            last_user_input_time, last_user_input_step_index, app_data_dir, raw_summary
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'CASCADE_RUN_STATUS_IDLE', '', '', 0, 0, 0, ?5, ?7, ?8, ?9)
        ON CONFLICT(conversation_id) DO UPDATE SET
            title = CASE WHEN excluded.title != '' THEN excluded.title ELSE conversation_summaries.title END,
            preview = CASE WHEN conversation_summaries.preview != '' THEN conversation_summaries.preview ELSE excluded.preview END,
            step_count = excluded.step_count,
            last_modified_time = excluded.last_modified_time,
            last_user_input_time = excluded.last_user_input_time,
            last_user_input_step_index = CASE WHEN excluded.last_user_input_step_index >= 0 THEN excluded.last_user_input_step_index ELSE conversation_summaries.last_user_input_step_index END,
            app_data_dir = excluded.app_data_dir,
            raw_summary = excluded.raw_summary",
        params![id, title, preview, step_count as i64, stamp, uris, last_user_idx, app_data_dir, raw],
    )
    .map_err(|e| PluginError::new(format!("{}: {e}", summaries_db.display())))?;
    Ok(())
}

fn first_user_preview(history: &[Message]) -> String {
    history
        .iter()
        .filter(|m| m.role == Role::User)
        .flat_map(|m| &m.content)
        .find_map(|c| match c {
            Content::Text { text } if !text.trim().is_empty() => text.lines().next().map(|l| l.chars().take(120).collect()),
            _ => None,
        })
        .unwrap_or_default()
}

struct PendingCallMeta {
    name: String,
    args_json: String,
    args_kv: Vec<(String, String)>,
}

/// Writes `history` into `steps` starting at `start_idx` inside a single SQLite transaction, and
/// appends matching `transcript.jsonl` NDJSON lines into `tr_out`.
fn write_history_steps(
    conn: &Connection,
    trajectory_id: &str,
    cascade_id: &str,
    start_idx: u64,
    at_ms: u64,
    history: &[Message],
    tr_out: &mut String,
) -> PluginResult<(u64, i64)> {
    let tx = conn.unchecked_transaction().map_err(|e| PluginError::new(e.to_string()))?;
    let mut idx = start_idx;
    let mut last_user_idx = -1i64;
    let mut turn_id = uuid_v4();
    let stamp = rfc3339(at_ms as i64);
    let total = history.len() as u64;
    let mut call_lookup: HashMap<String, PendingCallMeta> = HashMap::new();

    for (n, message) in history.iter().enumerate() {
        harness_api::platform::progress::report("Writing Antigravity's copy", n as u64, total, harness_api::platform::progress::Unit::Messages);
        match message.role {
            Role::User => {
                // Tool results precede any typed user text in the same user turn.
                for content in &message.content {
                    if let Content::ToolResult { id: call_id, output, is_error } = content {
                        let rendered = if *is_error { format!("[error] {output}") } else { output.clone() };
                        let meta_info = call_lookup.remove(call_id).unwrap_or_else(|| PendingCallMeta {
                            name: "call_mcp_tool".to_string(),
                            args_json: "{}".to_string(),
                            args_kv: Vec::new(),
                        });
                        let enc = EncodedCall { id: call_id, name: &meta_info.name, args_json: &meta_info.args_json };
                        let (meta, payload) = proto::encode_generic_tool_step(
                            trajectory_id,
                            cascade_id,
                            idx,
                            &turn_id,
                            &hex32(),
                            at_ms,
                            &enc,
                            &meta_info.args_kv,
                            &rendered,
                        );
                        tx.execute(
                            "INSERT INTO steps (idx, step_type, status, has_subtrajectory, metadata, step_payload, step_format) VALUES (?1, 132, 3, 0, ?2, ?3, 0)",
                            params![idx as i64, meta, payload],
                        )
                        .map_err(|e| PluginError::new(e.to_string()))?;
                        let tr_line = json!({
                            "step_index": idx,
                            "source": "MODEL",
                            "type": "GENERIC",
                            "status": "DONE",
                            "created_at": stamp,
                            "content": rendered,
                        });
                        tr_out.push_str(&tr_line.to_string());
                        tr_out.push('\n');
                        idx += 1;
                    }
                }
                let texts: Vec<&str> = message
                    .content
                    .iter()
                    .filter_map(|c| match c {
                        Content::Text { text } if !text.is_empty() => Some(text.as_str()),
                        _ => None,
                    })
                    .collect();
                if !texts.is_empty() {
                    turn_id = uuid_v4();
                    let joined = texts.join("\n");
                    let (meta, payload) = proto::encode_user_step(trajectory_id, cascade_id, idx, &turn_id, &hex32(), at_ms, &joined);
                    tx.execute(
                        "INSERT INTO steps (idx, step_type, status, has_subtrajectory, metadata, step_payload, step_format) VALUES (?1, 14, 3, 0, ?2, ?3, 0)",
                        params![idx as i64, meta, payload],
                    )
                    .map_err(|e| PluginError::new(e.to_string()))?;
                    let tr_line = json!({
                        "step_index": idx,
                        "source": "USER_EXPLICIT",
                        "type": "USER_INPUT",
                        "status": "DONE",
                        "created_at": stamp,
                        "content": format!("<USER_REQUEST>\n{joined}\n</USER_REQUEST>"),
                    });
                    tr_out.push_str(&tr_line.to_string());
                    tr_out.push('\n');
                    last_user_idx = idx as i64;
                    idx += 1;
                }
            }
            Role::Assistant => {
                let text: String = message
                    .content
                    .iter()
                    .filter_map(|c| match c {
                        Content::Text { text } => Some(text.as_str()),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
                    .join("");
                let mut prepared: Vec<(String, String, String, Map<String, Value>)> = Vec::new();
                for content in &message.content {
                    if let Content::ToolUse { id: call_id, name, input } = content {
                        let (agy_name, agy_input) = harness_api::tool_names::to_agy(name, input);
                        let args_json = agy_input.to_string();
                        let mut kv = Vec::new();
                        let mut tr_args = Map::new();
                        if let Some(obj) = agy_input.as_object() {
                            for (k, v) in obj {
                                let v_json = v.to_string();
                                kv.push((k.clone(), v_json.clone()));
                                tr_args.insert(k.clone(), Value::String(v_json));
                            }
                        }
                        call_lookup.insert(
                            call_id.clone(),
                            PendingCallMeta { name: agy_name.clone(), args_json: args_json.clone(), args_kv: kv },
                        );
                        prepared.push((call_id.clone(), agy_name, args_json, tr_args));
                    }
                }
                if text.is_empty() && prepared.is_empty() {
                    continue;
                }
                let encoded_calls: Vec<EncodedCall<'_>> = prepared
                    .iter()
                    .map(|(cid, name, args_json, _)| EncodedCall { id: cid, name, args_json })
                    .collect();
                let (meta, payload) = proto::encode_planner_step(trajectory_id, cascade_id, idx, &turn_id, &hex32(), at_ms, &text, &encoded_calls);
                tx.execute(
                    "INSERT INTO steps (idx, step_type, status, has_subtrajectory, metadata, step_payload, step_format) VALUES (?1, 15, 3, 0, ?2, ?3, 0)",
                    params![idx as i64, meta, payload],
                )
                .map_err(|e| PluginError::new(e.to_string()))?;
                let mut tr_obj = Map::new();
                tr_obj.insert("step_index".into(), json!(idx));
                tr_obj.insert("source".into(), json!("MODEL"));
                tr_obj.insert("type".into(), json!("PLANNER_RESPONSE"));
                tr_obj.insert("status".into(), json!("DONE"));
                tr_obj.insert("created_at".into(), json!(stamp));
                tr_obj.insert("model".into(), json!("harness-import"));
                if !text.is_empty() {
                    tr_obj.insert("content".into(), json!(text));
                }
                if !prepared.is_empty() {
                    let tr_calls: Vec<Value> = prepared
                        .into_iter()
                        .map(|(_, name, _, args)| json!({"name": name, "args": Value::Object(args)}))
                        .collect();
                    tr_obj.insert("tool_calls".into(), Value::Array(tr_calls));
                }
                tr_out.push_str(&Value::Object(tr_obj).to_string());
                tr_out.push('\n');
                idx += 1;
            }
        }
    }
    harness_api::platform::progress::report("Writing Antigravity's copy", total, total, harness_api::platform::progress::Unit::Messages);
    tx.commit().map_err(|e| PluginError::new(e.to_string()))?;
    Ok((idx, last_user_idx))
}

/// Reads decoded steps from `conversations/<id>.db` starting at `from_idx`.
fn read_db_steps(db: &Path, from_idx: u64) -> PluginResult<(Vec<LogEntry>, u64, usize)> {
    let conn = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)
        .map_err(|e| PluginError::new(format!("{}: {e}", db.display())))?;
    let total: i64 = conn.query_row("SELECT COUNT(*) FROM steps WHERE idx >= ?1 AND status = 3", params![from_idx as i64], |r| r.get(0)).unwrap_or(0);
    let mut stmt = conn
        .prepare("SELECT idx, step_type, step_payload FROM steps WHERE idx >= ?1 AND status = 3 ORDER BY idx ASC")
        .map_err(|e| PluginError::new(format!("{}: {e}", db.display())))?;
    let rows = stmt
        .query_map(params![from_idx as i64], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, Vec<u8>>(2)?)))
        .map_err(|e| PluginError::new(format!("{}: {e}", db.display())))?;

    let mut steps = Vec::new();
    let mut next_idx = from_idx;
    let mut damaged = 0usize;
    for (n, row) in rows.enumerate() {
        harness_api::platform::progress::report("Reading Antigravity's copy", n as u64, total.max(0) as u64, harness_api::platform::progress::Unit::Messages);
        let Ok((idx, step_type, payload)) = row else {
            damaged += 1;
            continue;
        };
        next_idx = next_idx.max(u64::try_from(idx + 1).unwrap_or(next_idx));
        match proto::decode_step(step_type, &payload) {
            Some(step) => steps.push(step),
            None => damaged += 1,
        }
    }
    harness_api::platform::progress::report("Reading Antigravity's copy", total.max(0) as u64, total.max(0) as u64, harness_api::platform::progress::Unit::Messages);
    Ok((steps_to_entries(steps), next_idx, damaged))
}

/// Fallback reader when only `transcript.jsonl` is present.
fn read_transcript_range(path: &Path, from_bytes: u64) -> PluginResult<(Vec<LogEntry>, u64, u64, usize)> {
    let error = |e: std::io::Error| PluginError::new(format!("{}: {e}", path.display()));
    let end = complete_length(path).map_err(error)?;
    let mut file = File::open(path).map_err(error)?;
    file.seek(SeekFrom::Start(from_bytes)).map_err(error)?;
    let span = end.saturating_sub(from_bytes);
    let reader = BufReader::new(harness_api::platform::progress::Counting::new(std::io::Read::take(file, span), "Reading Antigravity's copy", span));

    let mut steps = Vec::new();
    let mut next_idx = 0u64;
    let mut damaged = 0usize;
    let mut call_seq = 0u64;
    let mut pending_queue: std::collections::VecDeque<String> = std::collections::VecDeque::new();

    for line in reader.split(b'\n').map_while(Result::ok) {
        if line.is_empty() {
            continue;
        }
        let Ok(v) = serde_json::from_slice::<Value>(&line) else {
            damaged += 1;
            continue;
        };
        if let Some(si) = v["step_index"].as_u64() {
            next_idx = next_idx.max(si + 1);
        } else {
            next_idx += 1;
        }
        let at_ms = v["created_at"].as_str().and_then(millis).unwrap_or(0);
        match v["type"].as_str().unwrap_or_default() {
            "USER_INPUT" => {
                if v["source"].as_str().is_some_and(|s| s != "USER_EXPLICIT") {
                    continue;
                }
                let raw = v["content"].as_str().unwrap_or_default();
                if let Some(clean) = unwrap_user_request(raw) {
                    steps.push(DecodedStep::User { at_ms, text: clean });
                }
            }
            "PLANNER_RESPONSE" => {
                let text = v["content"].as_str().unwrap_or_default().to_string();
                let mut calls = Vec::new();
                for tc in v["tool_calls"].as_array().into_iter().flatten() {
                    let name = tc["name"].as_str().unwrap_or_default().to_string();
                    if name.is_empty() {
                        continue;
                    }
                    call_seq += 1;
                    let cid = tc["id"].as_str().map(str::to_string).unwrap_or_else(|| format!("agy_call_{next_idx}_{call_seq}"));
                    pending_queue.push_back(cid.clone());
                    let args_val = parse_transcript_args(&tc["args"]);
                    calls.push((cid, name, args_val.to_string()));
                }
                steps.push(DecodedStep::Planner { at_ms, text, calls });
            }
            "GENERIC" | "MCP_TOOL" => {
                let cid = v["tool_call_id"].as_str().map(str::to_string).or_else(|| pending_queue.pop_front());
                let raw = v["content"].as_str().or_else(|| v["result"].as_str()).unwrap_or_default();
                steps.push(DecodedStep::ToolResult { at_ms, call_id: cid, output: strip_generic_timestamps(raw) });
            }
            _ => {}
        }
    }
    Ok((steps_to_entries(steps), next_idx, end, damaged))
}

fn parse_transcript_args(args: &Value) -> Value {
    let Some(obj) = args.as_object() else { return args.clone() };
    let mut out = Map::new();
    for (k, v) in obj {
        let parsed = match v.as_str() {
            Some(s) => serde_json::from_str::<Value>(s).unwrap_or_else(|_| Value::String(s.to_string())),
            None => v.clone(),
        };
        out.insert(k.clone(), parsed);
    }
    Value::Object(out)
}

fn strip_generic_timestamps(raw: &str) -> String {
    let mut lines = raw.lines().peekable();
    while let Some(line) = lines.peek() {
        if line.starts_with("Created At: ") || line.starts_with("Completed At: ") {
            lines.next();
        } else {
            break;
        }
    }
    lines.collect::<Vec<_>>().join("\n")
}

/// Extracts the user's own prompt text from `<USER_REQUEST>...</USER_REQUEST>`, or takes plain
/// unwrapped text while ignoring synthetic metadata blocks.
pub fn unwrap_user_request(raw: &str) -> Option<String> {
    if let Some(start) = raw.find("<USER_REQUEST>") {
        let after = &raw[start + "<USER_REQUEST>".len()..];
        let body = match after.find("</USER_REQUEST>") {
            Some(end) => &after[..end],
            None => after,
        };
        let trimmed = body.trim();
        return (!trimmed.is_empty()).then(|| trimmed.to_string());
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with("<ADDITIONAL_METADATA>") || trimmed.starts_with("<SYSTEM_MESSAGE>") {
        return None;
    }
    Some(trimmed.to_string())
}

fn cap(text: &str) -> String {
    if text.len() <= OUTPUT_CAP {
        return text.to_string();
    }
    let mut end = OUTPUT_CAP;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}\n… cut on import, {} bytes in all; Antigravity keeps the whole of it", &text[..end], text.len())
}

fn steps_to_entries(steps: Vec<DecodedStep>) -> Vec<LogEntry> {
    let mut events: Vec<(u64, Event)> = Vec::new();
    let (mut turn, mut open, mut at_ms) = (0u32, false, 0u64);
    let mut open_calls: Vec<String> = Vec::new();
    let mut answered: HashSet<String> = HashSet::new();

    let close_turn = |events: &mut Vec<(u64, Event)>, open: &mut bool, turn: u32, at_ms: u64, open_calls: &mut Vec<String>, answered: &mut HashSet<String>| {
        for id in open_calls.drain(..).filter(|id| !answered.contains(id)) {
            events.push((at_ms, Event::ToolResult { id, output: "no result in the record".to_string(), is_error: true }));
        }
        answered.clear();
        if *open {
            *open = false;
            events.push((at_ms, Event::TurnFinished { turn, stop: StopReason::EndTurn, usage: Usage::default(), cost_micro_usd: None }));
        }
    };

    for step in steps {
        match step {
            DecodedStep::User { at_ms: t, text } => {
                if t > 0 {
                    at_ms = t;
                }
                if let Some(clean) = unwrap_user_request(&text) {
                    close_turn(&mut events, &mut open, turn, at_ms, &mut open_calls, &mut answered);
                    events.push((at_ms, Event::UserMessage { text: clean }));
                }
            }
            DecodedStep::Planner { at_ms: t, text, calls } => {
                if t > 0 {
                    at_ms = t;
                }
                if text.is_empty() && calls.is_empty() {
                    continue;
                }
                if !open {
                    open = true;
                    turn += 1;
                    events.push((at_ms, Event::TurnStarted { turn, provider: NAME.to_string(), model: String::new() }));
                }
                if !text.is_empty() {
                    events.push((at_ms, Event::TextDelta { text }));
                }
                for (id, raw_name, args_json) in calls {
                    let raw_input = serde_json::from_str::<Value>(&args_json).unwrap_or_else(|_| json!({}));
                    let (name, input) = harness_api::tool_names::normalize_agy_mcp(&raw_name, &raw_input);
                    let call = ToolCall { id: id.clone(), name, input };
                    events.push((at_ms, Event::ModelToolCall { call: call.clone() }));
                    events.push((at_ms, Event::ToolRequested { call, capabilities: vec![] }));
                    open_calls.push(id);
                }
            }
            DecodedStep::ToolResult { at_ms: t, call_id, output } => {
                if t > 0 {
                    at_ms = t;
                }
                let id = call_id.or_else(|| open_calls.iter().find(|c| !answered.contains(*c)).cloned());
                if let Some(id) = id
                    && answered.insert(id.clone())
                {
                    let capped = cap(&output);
                    let (clean_out, is_error) = match capped.strip_prefix("[error] ") {
                        Some(rest) => (rest.to_string(), true),
                        None => (capped, false),
                    };
                    events.push((at_ms, Event::ToolResult { id, output: clean_out, is_error }));
                }
            }
            DecodedStep::Other => {}
        }
    }
    close_turn(&mut events, &mut open, turn, at_ms, &mut open_calls, &mut answered);
    events.into_iter().enumerate().map(|(seq, (at_ms, event))| LogEntry { seq: seq as u64, at_ms, event }).collect()
}

#[cfg(unix)]
fn lock_is_held(lock_path: &Path) -> bool {
    use std::os::unix::io::AsRawFd;
    let Ok(file) = File::open(lock_path) else { return false };
    let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if rc == 0 {
        unsafe {
            let _ = libc::flock(file.as_raw_fd(), libc::LOCK_UN);
        }
        false
    } else {
        true
    }
}

#[cfg(not(unix))]
fn lock_is_held(_lock_path: &Path) -> bool {
    false
}

#[cfg(unix)]
fn holder_process(id: &str, except: Option<u32>) -> Option<u32> {
    let out = std::process::Command::new("ps").args(["-eo", "pid=,args="]).stderr(std::process::Stdio::null()).output().ok()?;
    String::from_utf8_lossy(&out.stdout).lines().find_map(|line| {
        let (pid, args) = line.trim_start().split_once(' ')?;
        let pid: u32 = pid.parse().ok()?;
        if Some(pid) == except {
            return None;
        }
        let words: Vec<&str> = args.split_whitespace().collect();
        let is_agy = words.iter().take(2).any(|w| Path::new(w).file_name().is_some_and(|n| n == "agy"));
        let names_id = words.windows(2).any(|w| matches!(w[0], "--conversation" | "--resume" | "-r") && w[1] == id)
            || words.iter().any(|w| {
                w.strip_prefix("--conversation=").is_some_and(|v| v == id) || w.strip_prefix("--resume=").is_some_and(|v| v == id)
            });
        (is_agy && names_id).then_some(pid)
    })
}

#[cfg(not(unix))]
fn holder_process(_id: &str, _except: Option<u32>) -> Option<u32> {
    None
}

fn now_millis() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

fn uuid_v4() -> String {
    use std::hash::{BuildHasher, Hasher};
    let part = || std::collections::hash_map::RandomState::new().build_hasher().finish();
    let (a, b) = (part(), part());
    format!("{:08x}-{:04x}-4{:03x}-{:04x}-{:012x}", a >> 32, (a >> 16) & 0xffff, a & 0xfff, 0x8000 | ((b >> 48) & 0x3fff), b & 0xffff_ffff_ffff)
}

fn hex32() -> String {
    use std::hash::{BuildHasher, Hasher};
    let part = || std::collections::hash_map::RandomState::new().build_hasher().finish();
    format!("{:016x}{:016x}", part(), part())
}

fn rfc3339(millis: i64) -> String {
    let (days, rest) = (millis.div_euclid(86_400_000), millis.rem_euclid(86_400_000));
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (day, month) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z", rest / 3_600_000, rest / 60_000 % 60, rest / 1000 % 60, rest % 1000)
}

fn millis(stamp: &str) -> Option<u64> {
    let stamp = stamp.trim();
    let number = |range: std::ops::Range<usize>| stamp.get(range)?.parse::<i64>().ok();
    let (year, month, day) = (number(0..4)?, number(5..7)?, number(8..10)?);
    let (hour, minute, second) = (number(11..13)?, number(14..16)?, number(17..19)?);
    let rest = stamp.get(19..).unwrap_or("");
    let (fraction, tz_str) = if let Some(after_dot) = rest.strip_prefix('.') {
        let digits_len = after_dot.bytes().take_while(u8::is_ascii_digit).count();
        let mut ms = 0i64;
        for i in 0..3 {
            ms = ms * 10 + i64::from(after_dot.as_bytes().get(i).filter(|b| b.is_ascii_digit()).map_or(0, |b| b - b'0'));
        }
        (ms, &after_dot[digits_len..])
    } else {
        (0, rest)
    };
    let tz_offset_secs = if let Some(tz) = tz_str.strip_prefix('+').or_else(|| tz_str.strip_prefix('-')) {
        let sign = if tz_str.starts_with('-') { -1i64 } else { 1i64 };
        let tz_h = tz.get(0..2).and_then(|s| s.parse::<i64>().ok()).unwrap_or(0);
        let tz_m = tz.get(3..5).or_else(|| tz.get(2..4)).and_then(|s| s.parse::<i64>().ok()).unwrap_or(0);
        sign * (tz_h * 3600 + tz_m * 60)
    } else {
        0
    };
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    u64::try_from((days * 86_400 + hour * 3600 + minute * 60 + second - tz_offset_secs) * 1000 + fraction).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(entries: &[LogEntry]) -> Vec<String> {
        entries
            .iter()
            .filter_map(|e| match &e.event {
                Event::UserMessage { text } | Event::TextDelta { text } => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn synthesized_sqlite_and_protobuf_history_reads_back_whole_with_native_tool_names() {
        let text = |t: &str| Content::Text { text: t.to_string() };
        let history = vec![
            Message { role: Role::User, content: vec![text("first question")] },
            Message {
                role: Role::Assistant,
                content: vec![
                    text("checking"),
                    Content::Opaque { block: json!({"type": "thinking", "signature": "foreign"}) },
                    Content::ToolUse { id: "t1".into(), name: "Read".into(), input: json!({"file_path": "src/lib.rs"}) },
                    Content::ToolUse { id: "t2".into(), name: "journal_add".into(), input: json!({"body": "note"}) },
                    Content::ToolUse { id: "t3".into(), name: "mcp__rea__list_architectures".into(), input: json!({"filter": "x86"}) },
                ],
            },
            Message {
                role: Role::User,
                content: vec![
                    Content::ToolResult { id: "t1".into(), output: "fn main() {}".into(), is_error: false },
                    Content::ToolResult { id: "t2".into(), output: "disk full".into(), is_error: true },
                    Content::ToolResult { id: "t3".into(), output: "x86_64".into(), is_error: false },
                ],
            },
            Message { role: Role::Assistant, content: vec![text("all done")] },
        ];

        let dir = tempfile::tempdir().unwrap();
        let form = AgyConversations::new(dir.path());
        let id = form.write("/work/app", "My Agy Talk", &history).unwrap();
        assert!(form.exists("/work/app", &id));

        let listed = form.list("/work/app").unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!((listed[0].id.as_str(), listed[0].title.as_str()), (id.as_str(), "My Agy Talk"));
        assert!(form.list("/work/other").unwrap().is_empty(), "filtered by workspace URI");

        // Verify the transcript holds agy's native tool names (`read_file`, eager `mcp_harness_journal_add`, and lazy `call_mcp_tool` for external `rea`).
        let tr = std::fs::read_to_string(form.transcript_path(&id)).unwrap();
        assert!(tr.contains("read_file") && tr.contains("mcp_harness_journal_add") && tr.contains("call_mcp_tool"), "{tr}");
        assert!(!tr.contains("foreign"));

        // Reading back normalizes both eager `mcp_harness_journal_add` and lazy `call_mcp_tool` to `mcp__<server>__<tool>` and preserves error status.
        let imported = form.read("/work/app", &id).unwrap();
        assert_eq!(imported.info.title, "My Agy Talk");
        assert_eq!(said(&imported.entries), ["first question", "checking", "all done"]);
        assert!(imported.entries.iter().any(|e| matches!(&e.event, Event::ModelToolCall { call } if call.name == "read_file" && call.input == json!({"Path": "src/lib.rs"}))));
        assert!(imported.entries.iter().any(|e| matches!(&e.event, Event::ModelToolCall { call } if call.name == "mcp__harness__journal_add" && call.input == json!({"body": "note"}))));
        assert!(imported.entries.iter().any(|e| matches!(&e.event, Event::ModelToolCall { call } if call.name == "mcp__rea__list_architectures" && call.input == json!({"filter": "x86"}))));
        assert!(imported.entries.iter().any(|e| matches!(&e.event, Event::ToolResult { id, output, is_error: true } if id == "t2" && output == "disk full")));

        let state = SessionState::fold(imported.entries.iter().map(|e| &e.event));
        assert_eq!(conversation_digest(&provider_ready(&state.messages)), conversation_digest(&provider_ready(&history)));
    }

    #[test]
    fn append_and_pull_move_by_cursor_without_rereading_or_losing_earlier_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let form = AgyConversations::new(dir.path());
        let id = form
            .write(
                "/work/p",
                "talk",
                &[Message::user("one"), Message { role: Role::Assistant, content: vec![Content::Text { text: "two".into() }] }],
            )
            .unwrap();
        let cursor = form.tip("/work/p", &id).unwrap();
        assert!(cursor.ends_with(":2"), "{cursor}");
        assert!(form.pull("/work/p", &id, &cursor).unwrap().entries.is_empty());

        let tr_path = form.transcript_path(&id);
        let before = std::fs::read(&tr_path).unwrap();

        let next_cursor = form
            .append(
                "/work/p",
                &id,
                &cursor,
                &[Message::user("three"), Message { role: Role::Assistant, content: vec![Content::Text { text: "four".into() }] }],
            )
            .unwrap();
        let after = std::fs::read(&tr_path).unwrap();
        assert_eq!(&after[..before.len()], &before[..], "transcript is strictly appended");
        assert!(next_cursor.ends_with(":4"), "{next_cursor}");
        assert!(form.append("/work/p", &id, &cursor, &[Message::user("stale")]).is_err(), "stale cursor refused");

        let pulled = form.pull("/work/p", &id, &cursor).unwrap();
        assert_eq!(said(&pulled.entries), ["three", "four"]);
        assert_eq!(pulled.cursor, next_cursor);
        assert!(form.pull("/work/p", &id, &pulled.cursor).unwrap().entries.is_empty());

        // Async transcript flush without new DB steps keeps the cursor stable and still allows append.
        std::fs::OpenOptions::new().append(true).open(&tr_path).unwrap().write_all(b"\n").unwrap();
        let idle = form.pull("/work/p", &id, &next_cursor).unwrap();
        assert!(idle.entries.is_empty() && idle.cursor == next_cursor, "no spurious cursor drift on async transcript flush");
        let after_async = form.append("/work/p", &id, &next_cursor, &[Message::user("five")]).unwrap();
        assert!(after_async.ends_with(":5"), "{after_async}");
    }

    #[test]
    fn native_agy_listing_parses_go_nanosecond_timestamps_fallback_dbs_and_sibling_ide_dir() {
        let gemini = tempfile::tempdir().unwrap();
        let cli_dir = gemini.path().join("antigravity-cli");
        let ide_dir = gemini.path().join("antigravity");
        std::fs::create_dir_all(&cli_dir).unwrap();
        std::fs::create_dir_all(&ide_dir).unwrap();

        let cli_form = AgyConversations::new(&cli_dir);
        let ide_form = AgyConversations::new(&ide_dir);

        // 1. Internal session ID as title derives a clean human title from the first user prompt.
        let id1 = cli_form
            .write("/work/my app", "imported-fea526b9-1794407475691", &[Message::user("Native agy prompt in folder with space")])
            .unwrap();
        // Simulate Go's nanosecond timestamp + percent-encoded workspace URI in conversation_summaries.db.
        let conn = Connection::open(cli_form.summaries_path()).unwrap();
        conn.execute(
            "UPDATE conversation_summaries SET workspace_uris = ?1, last_modified_time = '2026-12-10 21:10:56.646907997+00:00' WHERE conversation_id = ?2",
            params![r#"["file:///work/my%20app"]"#, id1],
        )
        .unwrap();
        drop(conn);

        // 2. Orphan `.db` in `conversations/` whose summary row was removed: still discovered via `trajectory_metadata_blob`.
        let id2 = cli_form.write("/work/my app", "", &[Message::user("Orphan db trajectory question")]).unwrap();
        let conn = Connection::open(cli_form.summaries_path()).unwrap();
        conn.execute("DELETE FROM conversation_summaries WHERE conversation_id = ?1", params![id2]).unwrap();
        drop(conn);

        // 3. Conversation created in sibling Antigravity IDE directory (`~/.gemini/antigravity`).
        let id3 = ide_form.write("/work/my app", "IDE Native Session", &[Message::user("Started in Antigravity IDE")]).unwrap();

        let listed = cli_form.list("/work/my app").unwrap();
        let ids: Vec<&str> = listed.iter().map(|c| c.id.as_str()).collect();
        assert!(ids.contains(&id1.as_str()) && ids.contains(&id2.as_str()) && ids.contains(&id3.as_str()), "found all 3: {listed:?}");
        let info1 = listed.iter().find(|c| c.id == id1).unwrap();
        assert_eq!(info1.title, "Native agy prompt in folder with space");
        assert!(info1.last_ms >= 1_796_937_056_646, "Go nanosecond timestamp parsed: {}", info1.last_ms);
        let info2 = listed.iter().find(|c| c.id == id2).unwrap();
        assert_eq!(info2.title, "Orphan db trajectory question");

        // Reading `id3` through `cli_form` imports it and materializes `<id3>.db` into `antigravity-cli`.
        let imported3 = cli_form.read("/work/my app", &id3).unwrap();
        assert_eq!(imported3.info.title, "IDE Native Session");
        assert!(cli_dir.join("conversations").join(format!("{id3}.db")).is_file(), "materialized for agy acp resume");
    }

    #[test]
    fn cortex_step_mcp_tool_field_47_and_transcript_mcp_tool_decode_losslessly() {
        // 1. SQLite trajectory containing `CORTEX_STEP_TYPE_MCP_TOOL` (`step_type = 38`, field `47` `CortexStepMcpTool`).
        let dir = tempfile::tempdir().unwrap();
        let form = AgyConversations::new(dir.path());
        let id = form.write("/work/p", "Eager MCP Talk", &[Message::user("check journal 1")]).unwrap();
        let db = form.db_path(&id).unwrap();
        let conn = Connection::open(&db).unwrap();

        let call = EncodedCall { id: "eager_call_1", name: "default_api:mcp_harness_journal_get", args_json: r#"{"id":1}"# };
        let (p_meta, p_payload) = proto::encode_planner_step(&id, &id, 1, "turn-1", "abcd", 1_700_000_001_000, "", &[call]);
        conn.execute(
            "INSERT INTO steps (idx, step_type, status, has_subtrajectory, metadata, step_payload, step_format) VALUES (1, 15, 3, 0, ?1, ?2, 0)",
            params![p_meta, p_payload],
        )
        .unwrap();

        // Build `CortexStepMcpTool` (`{1: "harness", 2: ToolCall, 3: "{\"id\":1,\"body\":\"eager\"}"}`) at `CortexStep` field `47`.
        let tc = proto::encode_tool_call("eager_call_1", "default_api:mcp_harness_journal_get", r#"{"id":1}"#);
        let mut inner_meta = Vec::new();
        proto::put_timestamp(&mut inner_meta, 1, 1_700_000_002_000);
        let mut mcp_tool = Vec::new();
        proto::put_str(&mut mcp_tool, 1, "harness");
        proto::put_bytes(&mut mcp_tool, 2, &tc);
        proto::put_str_always(&mut mcp_tool, 3, r#"{"id":1,"body":"eager"}"#);
        let mut mcp_payload = Vec::new();
        proto::put_uint64_always(&mut mcp_payload, 1, 38);
        proto::put_uint64_always(&mut mcp_payload, 4, 3);
        proto::put_bytes(&mut mcp_payload, 5, &inner_meta);
        proto::put_bytes(&mut mcp_payload, 47, &mcp_tool);
        conn.execute(
            "INSERT INTO steps (idx, step_type, status, has_subtrajectory, metadata, step_payload, step_format) VALUES (2, 38, 3, 0, ?1, ?2, 0)",
            params![inner_meta, mcp_payload],
        )
        .unwrap();
        drop(conn);

        let imported = form.read("/work/p", &id).unwrap();
        assert!(imported.entries.iter().any(|e| matches!(&e.event, Event::ModelToolCall { call } if call.id == "eager_call_1" && call.name == "mcp__harness__journal_get" && call.input == json!({"id": 1}))));
        assert!(imported.entries.iter().any(|e| matches!(&e.event, Event::ToolResult { id, output, is_error: false } if id == "eager_call_1" && output == r#"{"id":1,"body":"eager"}"#)));

        // 2. Fallback `transcript.jsonl` containing `"type": "MCP_TOOL"`.
        let fb_id = "fallback-mcp-tool";
        let tr = form.transcript_path(fb_id);
        std::fs::create_dir_all(tr.parent().unwrap()).unwrap();
        let lines = [
            json!({"step_index": 0, "source": "USER_EXPLICIT", "type": "USER_INPUT", "created_at": "2026-12-11T15:00:00Z", "content": "<USER_REQUEST>\ngo\n</USER_REQUEST>"}).to_string(),
            json!({"step_index": 1, "source": "MODEL", "type": "PLANNER_RESPONSE", "created_at": "2026-12-11T15:00:01Z", "content": "", "tool_calls": [{"id": "mc1", "name": "mcp_mode_plan_enter", "args": {}}]}).to_string(),
            json!({"step_index": 2, "source": "MODEL", "type": "MCP_TOOL", "created_at": "2026-12-11T15:00:02Z", "content": "Plan mode is on."}).to_string(),
        ];
        std::fs::write(&tr, lines.join("\n") + "\n").unwrap();
        let fb = form.read("/work/p", fb_id).unwrap();
        assert!(fb.entries.iter().any(|e| matches!(&e.event, Event::ModelToolCall { call } if call.name == "mcp__mode__plan_enter")));
        assert!(fb.entries.iter().any(|e| matches!(&e.event, Event::ToolResult { id, output, is_error: false } if id == "mc1" && output == "Plan mode is on.")));
    }

    #[test]
    fn transcript_fallback_strips_user_request_wrappers_and_caps_large_outputs() {
        let dir = tempfile::tempdir().unwrap();
        let form = AgyConversations::new(dir.path());
        let id = "fallback-conv-1";
        let tr = form.transcript_path(id);
        std::fs::create_dir_all(tr.parent().unwrap()).unwrap();
        let huge = "я".repeat(OUTPUT_CAP);
        let lines = [
            json!({"step_index": 0, "source": "USER_EXPLICIT", "type": "USER_INPUT", "created_at": "2026-12-10T13:43:19Z", "content": "<USER_REQUEST>\nпривет мир\n</USER_REQUEST>\n<ADDITIONAL_METADATA>\ntime\n</ADDITIONAL_METADATA>"}).to_string(),
            json!({"step_index": 1, "source": "MODEL", "type": "PLANNER_RESPONSE", "created_at": "2026-12-10T13:43:20Z", "content": "читаю", "tool_calls": [{"name": "read_file", "args": {"Path": "\"README.md\""}}]}).to_string(),
            json!({"step_index": 2, "source": "MODEL", "type": "GENERIC", "created_at": "2026-12-10T13:43:21Z", "content": format!("Created At: 2026-12-10T13:43:21Z\nCompleted At: 2026-12-10T13:43:22Z\n{huge}")}).to_string(),
        ];
        std::fs::write(&tr, lines.join("\n") + "\n").unwrap();
        let imported = form.read("/work/p", id).unwrap();
        assert_eq!(said(&imported.entries), ["привет мир", "читаю"]);
        let out = imported.entries.iter().find_map(|e| if let Event::ToolResult { output, .. } = &e.event { Some(output.clone()) } else { None }).unwrap();
        assert!(out.contains("cut on import") && !out.contains("Created At:"), "{out}");
    }

    #[cfg(unix)]
    #[test]
    fn held_by_detects_flock_and_running_agy_process() {
        use std::os::unix::fs::PermissionsExt;
        use std::os::unix::io::AsRawFd;
        let dir = tempfile::tempdir().unwrap();
        let form = AgyConversations::new(dir.path());
        let id = "held-conv-001";
        assert_eq!(form.held_by(id, None), None);

        let lock_path = form.presence_lock_path(id);
        std::fs::create_dir_all(lock_path.parent().unwrap()).unwrap();
        let lock_file = File::create(&lock_path).unwrap();
        assert_eq!(unsafe { libc::flock(lock_file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) }, 0);
        assert!(form.held_by(id, None).is_some_and(|h| h.contains("Antigravity")));
        unsafe {
            let _ = libc::flock(lock_file.as_raw_fd(), libc::LOCK_UN);
        }
        drop(lock_file);

        let fake = dir.path().join("agy");
        std::fs::write(&fake, "#!/bin/sh\nsleep 30\n").unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut child = std::process::Command::new(&fake).args(["--conversation", id]).spawn().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(150));
        let held = form.held_by(id, None);
        let own = form.held_by(id, Some(child.id()));
        let _ = child.kill();
        let _ = child.wait();
        assert!(held.is_some_and(|h| h.contains("Antigravity")));
        assert_eq!(own, None, "our own delegate process is excluded");
    }

    #[test]
    #[ignore = "requires an installed and signed-in agy binary"]
    fn real_agy_acp_resumes_a_synthesized_conversation() {
        use std::io::{BufRead, BufReader, Write};
        use std::process::{Command, Stdio};

        let gemini_dir = tempfile::tempdir().unwrap();
        let agy_dir = gemini_dir.path().join("antigravity-cli");
        let root = gemini_dir.path().join("project");
        std::fs::create_dir_all(&root).unwrap();
        let root_str = root.to_string_lossy().into_owned();

        let form = AgyConversations::new(&agy_dir);
        let history = vec![
            Message::user("Read Cargo.toml and summarize it"),
            Message {
                role: Role::Assistant,
                content: vec![
                    Content::Text { text: "Reading Cargo.toml.".into() },
                    Content::ToolUse { id: "call_1".into(), name: "Read".into(), input: json!({"file_path": "/tmp/Cargo.toml"}) },
                    Content::ToolUse { id: "call_2".into(), name: "journal_get".into(), input: json!({"id": 1}) },
                ],
            },
            Message {
                role: Role::User,
                content: vec![
                    Content::ToolResult { id: "call_1".into(), output: "[package]\nname = \"demo\"\n".into(), is_error: false },
                    Content::ToolResult { id: "call_2".into(), output: "{\"id\":1,\"body\":\"ok\"}".into(), is_error: false },
                ],
            },
            Message {
                role: Role::Assistant,
                content: vec![Content::Text { text: "The crate is named demo.".into() }],
            },
        ];
        let sid = form.write(&root_str, "Synthesized smoke test", &history).unwrap();

        let log_file = gemini_dir.path().join("acp.log");
        let mut child = Command::new("agy")
            .args([
                "acp",
                "--stdio",
                "--include-default-customizations=false",
                "--gemini-dir",
                &gemini_dir.path().to_string_lossy(),
                "--log-file",
                &log_file.to_string_lossy(),
            ])
            .current_dir(&root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("agy installed");
        let mut stdin = child.stdin.take().unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();

        writeln!(
            stdin,
            "{}",
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": 1, "clientCapabilities": {"fs": {"readTextFile": false, "writeTextFile": false}, "terminal": false}, "clientInfo": {"name": "test", "version": "0.1"}}})
        )
        .unwrap();
        let init_reply: Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
        assert!(init_reply["error"].is_null(), "initialize failed: {init_reply}");

        writeln!(
            stdin,
            "{}",
            json!({"jsonrpc": "2.0", "id": 2, "method": "session/resume", "params": {"sessionId": sid, "cwd": root_str, "mcpServers": []}})
        )
        .unwrap();
        let mut resumed = None;
        for line in lines.by_ref() {
            let msg: Value = serde_json::from_str(&line.unwrap()).unwrap();
            if msg["id"] == 2 {
                resumed = Some(msg);
                break;
            }
        }
        let _ = child.kill();
        let _ = child.wait();
        let resumed = resumed.expect("session/resume reply");
        if !resumed["error"].is_null() {
            let log_text = std::fs::read_to_string(&log_file).unwrap_or_default();
            panic!("session/resume failed: {resumed}\n--- acp.log ---\n{log_text}");
        }
        assert_eq!(resumed["result"]["sessionId"], sid);
    }

    #[test]
    fn list_excludes_subagents_and_killed_from_fallback_scan() {
        let dir = std::env::temp_dir().join(format!("mt-agy-list-subagents-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let root = "/tmp/my-proj";
        let conv_dir = dir.join("conversations");
        std::fs::create_dir_all(&conv_dir).unwrap();

        let sum_conn = Connection::open(dir.join("conversation_summaries.db")).unwrap();
        sum_conn
            .execute_batch(
                "CREATE TABLE conversation_summaries (
                    conversation_id TEXT PRIMARY KEY,
                    title TEXT,
                    preview TEXT,
                    workspace_uris TEXT,
                    nesting_depth INTEGER,
                    last_modified_time TEXT,
                    killed INTEGER
                );",
            )
            .unwrap();
        for (id, title, depth, killed) in [
            ("top-1", "Main Chat", 0, 0),
            ("sub-1", "", 1, 0),
            ("dead-1", "Deleted Chat", 0, 1),
        ] {
            sum_conn
                .execute(
                    "INSERT INTO conversation_summaries VALUES (?1, ?2, '', '[\"file:///tmp/my-proj\"]', ?3, '2026-12-21 00:00:00+00:00', ?4)",
                    rusqlite::params![id, title, depth, killed],
                )
                .unwrap();
            // Also create a matching `.db` file so the fallback scan would see it if `seen` wasn't populated
            let cdb = Connection::open(conv_dir.join(format!("{id}.db"))).unwrap();
            cdb.execute_batch("CREATE TABLE meta (v TEXT); INSERT INTO meta VALUES ('file:///tmp/my-proj');")
                .unwrap();
        }
        drop(sum_conn);

        let mut seen = HashSet::new();
        let mut out = Vec::new();
        AgyConversations::list_in_dir(&dir, root, &mut seen, &mut out).unwrap();
        let ids: Vec<&str> = out.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, vec!["top-1"], "subagents and killed sessions must not leak via fallback scan");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
