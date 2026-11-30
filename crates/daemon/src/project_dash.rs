//! The project dashboard's data (CON-206, journal#1719, journal#1720): one project's journal, mind
//! maps, flowcharts and sessions, sent to a page once and then only as what changed.
//!
//! What changed is found here, per page: [`Feed`] keeps a hash of everything it sent, reads the
//! project again when woken, and answers only what differs. That holds for every writer, the
//! daemon or a program that opened the journal itself: the journal's own `PRAGMA data_version`
//! says when anyone committed, and a session's log is a file that grows.

use std::collections::{BTreeMap, HashMap};
use std::hash::{Hash, Hasher};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use harness_memory_journal::{journal, mindmap, mindmap_flow, mindmap_svg};
use rusqlite::Connection;
use serde_json::{Value, json};
use sha2::Digest;

/// A project in a URL: 16 hex of the sha256 of its journal key, so no folder name is in it.
pub fn project_id(key: &Path) -> String {
    let digest = sha2::Sha256::digest(key.to_string_lossy().as_bytes());
    digest.iter().take(8).map(|b| format!("{b:02x}")).collect()
}

/// The dashboard id of the project a folder is in.
pub fn id_of_folder(data_dir: &Path, root: &str) -> String {
    let place = harness_memory_journal::project::place(data_dir, Path::new(root), crate::git_origin(root).as_deref());
    project_id(&place.key)
}

/// Where a folder's session logs are, `<data>/sessions/<root as a slug>`.
pub fn sessions_dir(data_dir: &Path, root: &str) -> PathBuf {
    let slug: String = root.chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
    data_dir.join("sessions").join(slug.trim_matches('-'))
}

/// A project the dashboard shows.
#[derive(Debug, Clone)]
pub struct Project {
    pub root: String,
    /// Its journal's file and key.
    pub file: PathBuf,
    pub key: PathBuf,
    pub data_dir: PathBuf,
}

impl Project {
    pub fn name(&self) -> String {
        Path::new(&self.root).file_name().map_or(self.root.clone(), |n| n.to_string_lossy().into_owned())
    }
}

fn hash_of(v: &Value) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    v.to_string().hash(&mut h);
    h.finish()
}

/// Every entry of a journal, newest first, with tags, flags and links.
fn all_entries(conn: &Connection) -> Vec<Value> {
    let filter = journal::Filter::default();
    let mut out = Vec::new();
    loop {
        let Ok((_, page)) = journal::list(conn, &filter, out.len(), journal::MAX_PAGE_SIZE) else { break };
        let n = page.len();
        out.extend(page.into_iter().map(|e| serde_json::to_value(e).unwrap_or_default()));
        if n < journal::MAX_PAGE_SIZE {
            break;
        }
    }
    out
}

/// One session as the Agents tab lists it, kept up to date by reading only what its log grew by.
#[derive(Debug, Clone, Default)]
struct Scan {
    offset: u64,
    first: Option<String>,
    named: Option<String>,
    imported: Option<String>,
    imported_title: Option<String>,
    linked: bool,
    model: Option<String>,
    nick: Option<String>,
    last_ms: u64,
    messages: u64,
}

impl Scan {
    fn take(&mut self, entry: &harness_api::event::LogEntry) {
        use harness_api::event::Event;
        self.last_ms = entry.at_ms;
        match &entry.event {
            Event::UserMessage { text } => {
                self.messages += 1;
                if self.first.is_none() {
                    self.first = Some(harness_api::event::telling_words(text).unwrap_or_else(|| text.lines().next().unwrap_or_default().to_string()));
                }
            }
            Event::Edited { title, .. } if !title.is_empty() => self.named = Some(title.clone()),
            Event::ConversationImported { id, title, .. } => {
                if self.imported.is_none() {
                    self.imported = Some(id.clone());
                    if !title.is_empty() && title != id {
                        self.imported_title = Some(title.clone());
                    }
                }
            }
            Event::FormSynced { .. } => self.linked = true,
            Event::TurnStarted { model, .. } => self.model = Some(model.clone()),
            Event::AgentName { name, .. } => self.nick = Some(name.clone()),
            _ => {}
        }
    }

    fn title(&self) -> Option<String> {
        let words = self.named.clone().or_else(|| self.imported_title.clone()).or_else(|| self.first.clone())?;
        let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
        let cut: String = words.chars().take(80).collect();
        Some(if cut.chars().count() < words.chars().count() { format!("{cut}…") } else { cut })
    }
}

/// Whole lines appended to `path` since `offset`, and the offset after the last of them; a line
/// still being written stays for the next read.
fn read_from(path: &Path, offset: u64) -> (Vec<String>, u64) {
    let Ok(mut file) = std::fs::File::open(path) else { return (Vec::new(), offset) };
    let len = file.metadata().map_or(0, |m| m.len());
    // A log rewritten shorter (an edited copy saved over it) is read again from the start.
    let offset = if len < offset { 0 } else { offset };
    if file.seek(SeekFrom::Start(offset)).is_err() {
        return (Vec::new(), offset);
    }
    let mut bytes = Vec::new();
    if file.take(len - offset).read_to_end(&mut bytes).is_err() {
        return (Vec::new(), offset);
    }
    let Some(end) = bytes.iter().rposition(|b| *b == b'\n') else { return (Vec::new(), offset) };
    let text = String::from_utf8_lossy(&bytes[..end]);
    (text.lines().map(str::to_string).collect(), offset + end as u64 + 1)
}

/// How long a tool's input or output may be on the page.
const CLIP: usize = 4000;

fn clip(text: &str) -> String {
    if text.chars().count() <= CLIP {
        return text.to_string();
    }
    let cut: String = text.chars().take(CLIP).collect();
    format!("{cut}\n… ({} more characters)", text.chars().count() - CLIP)
}

/// A conversation's events as the page draws them: what was said, by whom, and the tool calls,
/// the streamed pieces of one text joined.
pub fn conversation_items(lines: &[String]) -> Vec<Value> {
    use harness_api::event::Event;
    let mut out: Vec<Value> = Vec::new();
    let push_text = |out: &mut Vec<Value>, kind: &str, text: &str| match out.last_mut() {
        Some(last) if last["k"] == kind => {
            let joined = format!("{}{text}", last["t"].as_str().unwrap_or_default());
            last["t"] = Value::String(joined);
        }
        _ => out.push(json!({"k": kind, "t": text})),
    };
    for line in lines {
        let Ok(entry) = harness_api::event::from_line(line) else { continue };
        match entry.event {
            Event::UserMessage { text } => out.push(json!({"k": "user", "t": text, "at": entry.at_ms})),
            Event::Inbound { label, text } => out.push(json!({"k": "inbound", "label": label, "t": clip(&text), "at": entry.at_ms})),
            Event::Notice { label, text } => out.push(json!({"k": "notice", "label": label, "t": clip(&text)})),
            Event::TextDelta { text } => push_text(&mut out, "text", &text),
            Event::ThinkingDelta { text } => push_text(&mut out, "thinking", &text),
            Event::ModelToolCall { call } => out.push(json!({"k": "call", "id": call.id, "name": call.name, "input": clip(&serde_json::to_string_pretty(&call.input).unwrap_or_default())})),
            Event::ToolResult { id, output, is_error } => out.push(json!({"k": "result", "id": id, "t": clip(&output), "err": is_error})),
            Event::TurnStarted { model, .. } => out.push(json!({"k": "turn", "model": model, "at": entry.at_ms})),
            Event::Error { source, message } => out.push(json!({"k": "error", "t": format!("{source}: {message}")})),
            _ => {}
        }
    }
    out
}

/// At most this many items of a conversation go to the page when it opens it; the rest are
/// counted.
pub const LOG_ITEMS: usize = 1500;

/// What a page was sent of one project, and the project's state, to find what changed.
pub struct Feed {
    pub project: Project,
    conn: Option<Connection>,
    version: Option<i64>,
    sent: BTreeMap<String, u64>,
    scans: HashMap<String, Scan>,
    stats: HashMap<String, (u64, std::time::SystemTime)>,
    online: Vec<(String, Option<String>)>,
    svgs: HashMap<i64, (u64, String)>,
}

impl Feed {
    pub fn new(project: Project) -> Feed {
        let conn = journal::open_at(&project.file, &project.key, false).ok().flatten();
        Feed { project, conn, version: None, sent: BTreeMap::new(), scans: HashMap::new(), stats: HashMap::new(), online: Vec::new(), svgs: HashMap::new() }
    }

    /// Whether anyone committed to the journal since the last look.
    fn journal_moved(&mut self) -> bool {
        if self.conn.is_none() {
            // A journal written for the first time after the page opened.
            self.conn = journal::open_at(&self.project.file, &self.project.key, false).ok().flatten();
        }
        let Some(conn) = &self.conn else { return false };
        let now: Option<i64> = conn.query_row("PRAGMA data_version", [], |r| r.get(0)).ok();
        let moved = now != self.version;
        self.version = now;
        moved
    }

    /// The items that differ from what was sent under `prefix`, and the removal of those gone.
    fn diff(&mut self, prefix: &str, now: Vec<(String, Value)>, gone: &str, out: &mut Vec<Value>) {
        let mut seen = Vec::new();
        for (key, item) in now {
            let full = format!("{prefix}{key}");
            let h = hash_of(&item);
            if self.sent.get(&full) != Some(&h) {
                self.sent.insert(full.clone(), h);
                out.push(item);
            }
            seen.push(full);
        }
        let stale: Vec<String> = self.sent.keys().filter(|k| k.starts_with(prefix) && !seen.contains(k)).cloned().collect();
        for key in stale {
            self.sent.remove(&key);
            out.push(json!({"t": gone, "id": key[prefix.len()..]}));
        }
    }

    /// The journal's entries, mind maps and flowcharts that changed: everything, the first time.
    pub fn journal_changes(&mut self) -> Vec<Value> {
        let mut out = Vec::new();
        if !self.journal_moved() && !self.sent.is_empty() {
            return out;
        }
        let Some(conn) = &self.conn else { return out };
        let entries: Vec<(String, Value)> = all_entries(conn).into_iter().map(|e| (e["id"].to_string(), json!({"t": "entry", "entry": e}))).collect();
        let summaries = mindmap::list(conn, None, true).unwrap_or_default();
        let maps: Vec<mindmap::Map> = summaries.iter().filter_map(|s| mindmap::load(conn, s.id).ok().flatten()).collect();
        let mut minds = Vec::new();
        let mut flows = Vec::new();
        for map in maps {
            let id = map.summary.id;
            let value = serde_json::to_value(&map).unwrap_or_default();
            if map.summary.layout == "flowchart" {
                // Drawn again only when the chart itself changed.
                let h = hash_of(&value);
                let svg = match self.svgs.get(&id) {
                    Some((old, svg)) if *old == h => svg.clone(),
                    _ => {
                        let svg = mindmap_flow::render_svg(&map, mindmap_svg::Theme::Dark);
                        self.svgs.insert(id, (h, svg.clone()));
                        svg
                    }
                };
                flows.push((id.to_string(), json!({"t": "flowchart", "map": value, "svg": svg})));
            } else {
                minds.push((id.to_string(), json!({"t": "map", "map": value})));
            }
        }
        self.diff("e:", entries, "entry_gone", &mut out);
        self.diff("m:", minds, "map_gone", &mut out);
        self.diff("f:", flows, "flowchart_gone", &mut out);
        out
    }

    /// The sessions that changed: a log that grew, or one opened or closed in a window.
    pub fn session_changes(&mut self, online: Vec<(String, Option<String>)>) -> Vec<Value> {
        let dir = sessions_dir(&self.project.data_dir, &self.project.root);
        let mut stats = HashMap::new();
        for file in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let name = file.file_name().to_string_lossy().into_owned();
            let Some(id) = name.strip_suffix(".jsonl") else { continue };
            // The file's own metadata, not the directory listing's: on Windows a listing does not
            // see a log grow while its writer holds it open.
            let Ok(meta) = std::fs::metadata(file.path()) else { continue };
            stats.insert(id.to_string(), (meta.len(), meta.modified().unwrap_or(std::time::UNIX_EPOCH)));
        }
        if stats == self.stats && online == self.online && !self.sent.keys().all(|k| !k.starts_with("s:")) {
            return Vec::new();
        }
        for (id, stat) in &stats {
            if self.stats.get(id) == Some(stat) {
                continue;
            }
            let scan = self.scans.entry(id.clone()).or_default();
            if stat.0 < scan.offset {
                *scan = Scan::default();
            }
            let (lines, offset) = read_from(&dir.join(format!("{id}.jsonl")), scan.offset);
            for line in &lines {
                if let Ok(entry) = harness_api::event::from_line(line) {
                    scan.take(&entry);
                }
            }
            scan.offset = offset;
        }
        self.scans.retain(|id, _| stats.contains_key(id));
        self.stats = stats;
        self.online = online;
        // A conversation brought in, and later linked: the linked one is the conversation, as the
        // start page shows them (session::recent).
        let linked: Vec<String> = self.scans.values().filter(|s| s.linked).filter_map(|s| s.imported.clone()).collect();
        let now: Vec<(String, Value)> = self
            .scans
            .iter()
            .filter(|(_, s)| s.linked || s.imported.as_ref().is_none_or(|i| !linked.contains(i)))
            .filter_map(|(id, s)| {
                let title = s.title()?;
                let open = self.online.iter().find(|(o, _)| o == id);
                let nick = open.and_then(|(_, n)| n.clone()).or_else(|| s.nick.clone());
                Some((id.clone(), json!({"t": "session", "session": {"id": id, "title": title, "nick": nick, "model": s.model, "last_ms": s.last_ms, "messages": s.messages, "open": open.is_some()}})))
            })
            .collect();
        let mut out = Vec::new();
        self.diff("s:", now, "session_gone", &mut out);
        out
    }
}

/// One conversation followed for a page: its items from the start, then what its log grows by.
pub struct LogFeed {
    path: PathBuf,
    offset: u64,
}

impl LogFeed {
    pub fn new(project: &Project, session: &str) -> Option<LogFeed> {
        // A session id is a file name here: nothing that climbs out of the folder.
        if session.is_empty() || session.contains(['/', '\\']) || session.contains("..") {
            return None;
        }
        let path = sessions_dir(&project.data_dir, &project.root).join(format!("{session}.jsonl"));
        path.exists().then_some(LogFeed { path, offset: 0 })
    }

    /// The first message: the conversation's last [`LOG_ITEMS`] items and how many came before.
    pub fn first(&mut self) -> Value {
        let (lines, offset) = read_from(&self.path, 0);
        self.offset = offset;
        let mut items = conversation_items(&lines);
        let earlier = items.len().saturating_sub(LOG_ITEMS);
        items.drain(..earlier);
        json!({"t": "log", "reset": true, "earlier": earlier, "items": items})
    }

    /// What the log grew by, if anything.
    pub fn more(&mut self) -> Option<Value> {
        let len = std::fs::metadata(&self.path).map_or(0, |m| m.len());
        if len == self.offset {
            return None;
        }
        if len < self.offset {
            return Some(self.first());
        }
        let (lines, offset) = read_from(&self.path, self.offset);
        self.offset = offset;
        let items = conversation_items(&lines);
        (!items.is_empty()).then(|| json!({"t": "log", "items": items}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_id_is_stable_and_names_no_folder() {
        let key = Path::new("/home/someone/secret-project");
        let id = project_id(key);
        assert_eq!(id, project_id(key));
        assert_eq!(id.len(), 16);
        assert!(id.chars().all(|c| c.is_ascii_hexdigit()));
        assert!(!id.contains("secret"));
        assert_ne!(id, project_id(Path::new("git:github.com/x/y")));
    }

    #[test]
    fn streamed_text_is_joined_and_tools_are_kept() {
        let lines: Vec<String> = [
            r#"{"seq":0,"at_ms":1,"event":"user_message","text":"hi"}"#,
            r#"{"seq":1,"at_ms":2,"event":"text_delta","text":"Hel"}"#,
            r#"{"seq":2,"at_ms":3,"event":"text_delta","text":"lo"}"#,
            r#"{"seq":3,"at_ms":4,"event":"model_tool_call","call":{"id":"c1","name":"read","input":{"path":"a"}}}"#,
            r#"{"seq":4,"at_ms":5,"event":"tool_result","id":"c1","output":"text","is_error":false}"#,
            r#"{"seq":5,"at_ms":6,"event":"text_delta","text":"done"}"#,
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let items = conversation_items(&lines);
        let kinds: Vec<&str> = items.iter().map(|i| i["k"].as_str().unwrap()).collect();
        assert_eq!(kinds, ["user", "text", "call", "result", "text"]);
        assert_eq!(items[1]["t"], "Hello");
        assert_eq!(items[2]["name"], "read");
    }

    #[test]
    fn a_line_still_being_written_waits() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.jsonl");
        std::fs::write(&path, "one\ntwo\nthr").unwrap();
        let (lines, offset) = read_from(&path, 0);
        assert_eq!(lines, ["one", "two"]);
        assert_eq!(offset, 8);
        std::fs::write(&path, "one\ntwo\nthree\n").unwrap();
        let (lines, _) = read_from(&path, offset);
        assert_eq!(lines, ["three"]);
    }

    #[test]
    fn a_feed_sends_everything_once_then_only_what_changed() {
        let data = tempfile::tempdir().unwrap();
        let key = PathBuf::from("git:example/dash");
        let file = data.path().join("j.db");
        let mut conn = journal::open_at(&file, &key, true).unwrap().unwrap();
        let entry = |body: &str| journal::NewEntry { body: body.to_string(), category: "finding".to_string(), tags: vec!["t".to_string()], salience: "medium".to_string(), ..Default::default() };
        journal::add(&mut conn, &entry("first"), 1).unwrap();
        journal::add(&mut conn, &entry("second"), 2).unwrap();
        let owner = mindmap::Owner { nick: "me".to_string(), host: None };
        let (map, root) = mindmap::create(&mut conn, "plan", &owner, 3).unwrap();
        let mut feed = Feed::new(Project { root: "/nowhere".to_string(), file: file.clone(), key: key.clone(), data_dir: data.path().to_path_buf() });
        let first = feed.journal_changes();
        assert_eq!(first.iter().filter(|m| m["t"] == "entry").count(), 2);
        assert_eq!(first.iter().filter(|m| m["t"] == "map").count(), 1);
        assert!(feed.journal_changes().is_empty(), "nothing changed, nothing sent");
        // Another connection writes, as a session with no daemon does.
        let mut other = journal::open_at(&file, &key, false).unwrap().unwrap();
        journal::add(&mut other, &entry("third"), 4).unwrap();
        let next = feed.journal_changes();
        assert_eq!(next.len(), 1, "only the new entry: {next:?}");
        assert_eq!(next[0]["entry"]["body"], "third");
        mindmap::add_node(&mut other, map, Some(root), "task", "do it", &[], 5).unwrap();
        let next = feed.journal_changes();
        assert_eq!(next.len(), 1, "only the map: {next:?}");
        assert_eq!(next[0]["t"], "map");
    }
}
