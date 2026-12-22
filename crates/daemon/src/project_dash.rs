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

/// Whether a folder's project already has a journal: only then has it a dashboard to show (CON-212, CON-231).
pub fn has_journal(data_dir: &Path, root: &str) -> bool {
    crate::journal_adapters::ProjectStore::has_journal(
        data_dir,
        root,
        &crate::journal_adapters::shared_pool(),
        None,
    )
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
            Event::TurnPrompt { turn, provider, model, system, system_tokens, tools_count, tool_names, messages_count, hook_injections, raw_messages } => {
                out.push(json!({
                    "k": "turn_prompt",
                    "turn": turn,
                    "provider": provider,
                    "model": model,
                    "system": system,
                    "system_tokens": system_tokens,
                    "tools_count": tools_count,
                    "tool_names": tool_names,
                    "messages_count": messages_count,
                    "hook_injections": hook_injections,
                    "raw_messages": raw_messages,
                    "at": entry.at_ms,
                }));
            }
            Event::HookRan { point, hook, outcome, .. } => {
                out.push(json!({
                    "k": "hook",
                    "point": format!("{point:?}"),
                    "hook": hook,
                    "outcome": outcome,
                    "at": entry.at_ms,
                }));
            }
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
    /// The project's git commits, full hashes sorted, to find the ones an entry names (CON-209).
    hashes: Vec<String>,
    /// What the refs looked like at the last read of the history.
    refs: Option<Vec<(PathBuf, u64, std::time::SystemTime)>>,
    /// The commits moved since the journal was last read: its entries' links may have too.
    relink: bool,
    conn: Option<Connection>,
    version: Option<i64>,
    ext_version: Option<String>,
    pool: std::sync::Arc<crate::journal_adapters::WorkerPool>,
    sent: BTreeMap<String, u64>,
    scans: HashMap<String, Scan>,
    stats: HashMap<String, (u64, std::time::SystemTime)>,
    online: Vec<(String, Option<String>)>,
    svgs: HashMap<i64, (u64, String)>,
    /// A project bound to a shared daemon (CON-225 as amended, journal#2254 p.6): its journal's
    /// items asked from there, with the version last seen, in place of a local file.
    shared: Option<(SharedItems, String)>,
}

/// Asks a shared daemon for a project's journal items: given the version last seen, `None` when
/// nothing changed, else the new version and the items.
pub type SharedItems = Box<dyn FnMut(&str) -> Option<(String, Vec<(String, Value)>)> + Send>;

/// The version of a journal's files: it moves with any write to them.
pub fn journal_version(file: &Path) -> String {
    let stamp = |p: &Path| std::fs::metadata(p).ok().map(|m| (m.len(), m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos())));
    let wal = PathBuf::from(format!("{}-wal", file.display()));
    format!("{:?}{:?}", stamp(file), stamp(&wal))
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct MaterializedJournal {
    journal_ver: String,
    hashes_hash: u64,
    entries: Vec<(String, Value)>,
    minds: Vec<(String, Value)>,
    flows: Vec<(String, Value)>,
}

fn materialized_cache() -> &'static std::sync::RwLock<HashMap<String, MaterializedJournal>> {
    static CACHE: std::sync::OnceLock<std::sync::RwLock<HashMap<String, MaterializedJournal>>> = std::sync::OnceLock::new();
    CACHE.get_or_init(|| std::sync::RwLock::new(HashMap::new()))
}

fn shared_svg_cache() -> &'static std::sync::RwLock<HashMap<(i64, u64), String>> {
    static SVGS: std::sync::OnceLock<std::sync::RwLock<HashMap<(i64, u64), String>>> = std::sync::OnceLock::new();
    SVGS.get_or_init(|| std::sync::RwLock::new(HashMap::new()))
}

fn dash_cache_path(data_dir: &Path, project_id: &str) -> PathBuf {
    data_dir.join("dash_cache").join(format!("{project_id}.json"))
}

fn hashes_fingerprint(hashes: &[String]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    hashes.len().hash(&mut h);
    if let Some(first) = hashes.first() { first.hash(&mut h); }
    if let Some(last) = hashes.last() { last.hash(&mut h); }
    h.finish()
}

impl Feed {
    pub fn new(project: Project) -> Feed {
        Self::with_pool(project, crate::journal_adapters::shared_pool())
    }

    pub fn with_pool(project: Project, pool: std::sync::Arc<crate::journal_adapters::WorkerPool>) -> Feed {
        let uses_ext = matches!(
            crate::journal_adapters::resolve_backend(&project.data_dir, &project.root, None),
            Ok(crate::journal_adapters::ResolvedBackend::External { .. })
        );
        let conn = if uses_ext {
            None
        } else {
            journal::open_at(&project.file, &project.key, false).ok().flatten()
        };
        Feed {
            project,
            hashes: Vec::new(),
            refs: None,
            relink: false,
            conn,
            version: None,
            ext_version: None,
            pool,
            sent: BTreeMap::new(),
            scans: HashMap::new(),
            stats: HashMap::new(),
            online: Vec::new(),
            svgs: HashMap::new(),
            shared: None,
        }
    }

    /// The feed of a bound project: its journal is the shared daemon's.
    pub fn shared(project: Project, ask: SharedItems) -> Feed {
        let mut feed = Feed::new(project);
        feed.conn = None;
        feed.shared = Some((ask, String::new()));
        feed
    }

    fn uses_external(&self) -> bool {
        matches!(
            crate::journal_adapters::resolve_backend(&self.project.data_dir, &self.project.root, None),
            Ok(crate::journal_adapters::ResolvedBackend::External { .. })
        )
    }

    /// Every entry, mind map and flowchart of this feed's journal, keyed by kind and id ("e:", "m:",
    /// "f:"): what a shared daemon answers its members' daemons with.
    pub fn journal_items(&mut self) -> Vec<(String, Value)> {
        let (entries, minds, flows) = if self.uses_external() {
            let Ok(store) = crate::journal_adapters::ProjectStore::open(
                &self.project.data_dir,
                &self.project.root,
                "dashboard",
                self.pool.clone(),
                None,
            ) else {
                return Vec::new();
            };
            let Ok((raw_entries, maps)) = store.dashboard_data() else {
                return Vec::new();
            };
            self.format_items(raw_entries, maps)
        } else {
            let Some(conn) = journal::open_at(&self.project.file, &self.project.key, false).ok().flatten() else {
                return Vec::new();
            };
            self.items_of(&conn)
        };
        entries.into_iter().map(|(k, v)| (format!("e:{k}"), v)).chain(minds.into_iter().map(|(k, v)| (format!("m:{k}"), v))).chain(flows.into_iter().map(|(k, v)| (format!("f:{k}"), v))).collect()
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
        let relink = std::mem::take(&mut self.relink);
        // A bound project's items come from its shared daemon, when they changed there.
        if let Some((ask, version)) = &mut self.shared {
            let asked = if relink { String::new() } else { version.clone() };
            let Some((now, items)) = ask(&asked) else { return out };
            *version = now;
            let hashes = self.hashes.clone();
            let (mut entries, mut minds, mut flows) = (Vec::new(), Vec::new(), Vec::new());
            for (key, mut item) in items {
                if let Some(id) = key.strip_prefix("e:") {
                    let named = named_commits(item["entry"]["body"].as_str().unwrap_or_default(), &hashes);
                    if !named.is_empty() {
                        item["entry"]["commits"] = json!(named);
                    }
                    entries.push((id.to_string(), item));
                } else if let Some(id) = key.strip_prefix("m:") {
                    minds.push((id.to_string(), item));
                } else if let Some(id) = key.strip_prefix("f:") {
                    flows.push((id.to_string(), item));
                }
            }
            self.diff("e:", entries, "entry_gone", &mut out);
            self.diff("m:", minds, "map_gone", &mut out);
            self.diff("f:", flows, "flowchart_gone", &mut out);
            return out;
        }
        if self.uses_external() {
            self.conn = None;
            let now = Some(crate::journal_adapters::ProjectStore::version_of(
                &self.project.data_dir,
                &self.project.root,
                &self.pool,
                None,
            ));
            let moved = now != self.ext_version;
            self.ext_version = now;
            if !moved && !self.sent.is_empty() && !relink {
                return out;
            }
            let Ok(store) = crate::journal_adapters::ProjectStore::open(
                &self.project.data_dir,
                &self.project.root,
                "dashboard",
                self.pool.clone(),
                None,
            ) else {
                return out;
            };
            let Ok((raw_entries, maps)) = store.dashboard_data() else {
                return out;
            };
            let (entries, minds, flows) = self.format_items(raw_entries, maps);
            self.diff("e:", entries, "entry_gone", &mut out);
            self.diff("m:", minds, "map_gone", &mut out);
            self.diff("f:", flows, "flowchart_gone", &mut out);
            return out;
        }
        // Switched back to SQLite after previously using an external adapter: force a re-read.
        if self.ext_version.take().is_some() {
            self.version = None;
        }
        if !self.journal_moved() && !self.sent.is_empty() && !relink {
            return out;
        }
        let Some(conn) = self.conn.take() else { return out };
        let (entries, minds, flows) = self.items_of(&conn);
        self.conn = Some(conn);
        self.diff("e:", entries, "entry_gone", &mut out);
        self.diff("m:", minds, "map_gone", &mut out);
        self.diff("f:", flows, "flowchart_gone", &mut out);
        out
    }

    /// A journal's entries (with the commits they name), mind maps and flowcharts (drawn), each
    /// keyed by its id. Uses a process-wide + on-disk materialized snapshot cache keyed by
    /// `(journal_version, hashes_hash)` so repeated opens and cold WS connects serve in <5ms
    /// (journal#2956).
    #[allow(clippy::type_complexity)]
    fn items_of(&mut self, conn: &rusqlite::Connection) -> (Vec<(String, Value)>, Vec<(String, Value)>, Vec<(String, Value)>) {
        let jver = journal_version(&self.project.file);
        let hhash = hashes_fingerprint(&self.hashes);
        let cache_key = project_id(&self.project.key);

        // 1. Fast in-memory materialized cache hit (<1ms)
        if let Ok(guard) = materialized_cache().read()
            && let Some(hit) = guard.get(&cache_key)
            && hit.journal_ver == jver
            && hit.hashes_hash == hhash
        {
            return (hit.entries.clone(), hit.minds.clone(), hit.flows.clone());
        }

        // 2. On-disk materialized cache hit across cold daemon restarts (~15ms)
        let disk_path = dash_cache_path(&self.project.data_dir, &cache_key);
        if let Ok(raw) = std::fs::read_to_string(&disk_path)
            && let Ok(disk) = serde_json::from_str::<MaterializedJournal>(&raw)
            && disk.journal_ver == jver
            && disk.hashes_hash == hhash
        {
            let res = (disk.entries.clone(), disk.minds.clone(), disk.flows.clone());
            if let Ok(mut guard) = materialized_cache().write() {
                guard.insert(cache_key, disk);
            }
            return res;
        }

        // 3. Cache miss: compute once (reusing shared SVG cache for unchanged flowcharts) and persist
        let raw_entries = all_entries(conn);
        let summaries = mindmap::list(conn, None, true).unwrap_or_default();
        let maps: Vec<mindmap::Map> = summaries.iter().filter_map(|s| mindmap::load(conn, s.id).ok().flatten()).collect();
        let (entries, minds, flows) = self.format_items(raw_entries, maps);

        let snap = MaterializedJournal {
            journal_ver: jver,
            hashes_hash: hhash,
            entries: entries.clone(),
            minds: minds.clone(),
            flows: flows.clone(),
        };
        if let Ok(mut guard) = materialized_cache().write() {
            guard.insert(cache_key, snap.clone());
        }
        if let Some(parent) = disk_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(serialized) = serde_json::to_string(&snap) {
            let tmp = disk_path.with_extension("json.tmp");
            if std::fs::write(&tmp, serialized).is_ok() {
                let _ = std::fs::rename(&tmp, &disk_path);
            }
        }
        (entries, minds, flows)
    }

    #[allow(clippy::type_complexity)]
    fn format_items(
        &mut self,
        raw_entries: Vec<Value>,
        maps: Vec<mindmap::Map>,
    ) -> (Vec<(String, Value)>, Vec<(String, Value)>, Vec<(String, Value)>) {
        let hashes = &self.hashes;
        let entries: Vec<(String, Value)> = raw_entries
            .into_iter()
            .map(|mut e| {
                // The commits it names (CON-209): for the Updates graph.
                let named = named_commits(e["body"].as_str().unwrap_or_default(), hashes);
                if !named.is_empty() {
                    e["commits"] = json!(named);
                }
                (e["id"].to_string(), json!({"t": "entry", "entry": e}))
            })
            .collect();
        let mut minds = Vec::new();
        let mut flows = Vec::new();
        for map in maps {
            let id = map.summary.id;
            let value = serde_json::to_value(&map).unwrap_or_default();
            if map.summary.layout == "flowchart" {
                // Drawn again only when the chart itself changed (shared across all WS connections).
                let h = hash_of(&value);
                let svg = match self.svgs.get(&id) {
                    Some((old, svg)) if *old == h => svg.clone(),
                    _ => {
                        let cached = shared_svg_cache()
                            .read()
                            .ok()
                            .and_then(|g| g.get(&(id, h)).cloned());
                        let svg = match cached {
                            Some(s) => s,
                            None => {
                                let rendered = mindmap_flow::render_svg(&map, mindmap_svg::Theme::Auto);
                                if let Ok(mut g) = shared_svg_cache().write() {
                                    g.insert((id, h), rendered.clone());
                                }
                                rendered
                            }
                        };
                        self.svgs.insert(id, (h, svg.clone()));
                        svg
                    }
                };
                flows.push((id.to_string(), json!({"t": "flowchart", "map": value, "svg": svg})));
            } else {
                // A mind map opens in the page's own 3D graph (CON-210 as amended, journal#1825):
                // no drawing of it is sent.
                minds.push((id.to_string(), json!({"t": "map", "map": value})));
            }
        }
        (entries, minds, flows)
    }

    /// The project's commits that changed (CON-209): read again only when its refs moved. A history
    /// rewritten sends the commits gone.
    pub fn commit_changes(&mut self) -> Vec<Value> {
        let refs = refs_fingerprint(Path::new(&self.project.root));
        if self.refs.is_some() && self.refs == refs {
            return Vec::new();
        }
        self.refs = refs;
        let commits = commits(Path::new(&self.project.root));
        let mut hashes: Vec<String> = commits.iter().filter_map(|c| c["hash"].as_str().map(str::to_string)).collect();
        hashes.sort();
        if hashes != self.hashes {
            self.hashes = hashes;
            self.relink = true;
        }
        let now: Vec<(String, Value)> = commits.into_iter().map(|c| (c["hash"].as_str().unwrap_or_default().to_string(), json!({"t": "commit", "commit": c}))).collect();
        let mut out = Vec::new();
        self.diff("c:", now, "commit_gone", &mut out);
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

/// The commits of the repository at `root`, oldest first (CON-209): hash, parents, time, author,
/// subject, and the files and lines it changed. None when it is no repository or git is missing.
pub fn commits(root: &Path) -> Vec<Value> {
    let mut git_cmd = std::process::Command::new("git");
    harness_platform_native::no_window(&mut git_cmd);
    let output = git_cmd
        .arg("-C")
        .arg(root)
        .args(["log", "--all", "--reverse", "--date-order", "--format=%x1e%H%x1f%P%x1f%at%x1f%an%x1f%s", "--shortstat"])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output();
    let Ok(output) = output else { return Vec::new() };
    if !output.status.success() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let number = |line: &str, word: &str| -> u64 {
        line.split(',').find(|part| part.contains(word)).and_then(|part| part.split_whitespace().next()).and_then(|n| n.parse().ok()).unwrap_or(0)
    };
    text.split('\x1e')
        .filter(|r| !r.trim().is_empty())
        .filter_map(|record| {
            let mut lines = record.lines();
            let head: Vec<&str> = lines.next()?.split('\x1f').collect();
            if head.len() < 5 {
                return None;
            }
            let stat = lines.find(|l| l.contains("changed")).unwrap_or_default();
            Some(json!({
                "hash": head[0],
                "parents": head[1].split_whitespace().collect::<Vec<_>>(),
                "at": head[2].parse::<i64>().unwrap_or(0),
                "author": head[3],
                "subject": head[4],
                "files": number(stat, "changed"),
                "added": number(stat, "insertion"),
                "removed": number(stat, "deletion"),
            }))
        })
        .collect()
}

/// The web page of a repository on GitHub, from its origin's URL (CON-210): commits link to
/// `<page>/commit/<hash>`. None for another host or no remote.
pub fn github_page(origin: &str) -> Option<String> {
    let origin = origin.trim();
    let path = origin
        .strip_prefix("git@github.com:")
        .or_else(|| origin.strip_prefix("https://github.com/"))
        .or_else(|| origin.strip_prefix("http://github.com/"))
        .or_else(|| origin.strip_prefix("ssh://git@github.com/"))?;
    let path = path.trim_end_matches('/').trim_end_matches(".git");
    let mut parts = path.split('/');
    let (owner, repo) = (parts.next()?, parts.next()?);
    (parts.next().is_none() && !owner.is_empty() && !repo.is_empty()).then(|| format!("https://github.com/{owner}/{repo}"))
}

/// Encodes a recording of the dashboard (CON-210) with ffmpeg: `to` is "gif" (15 fps, a palette of
/// its own, looping) or "mp4" (H.264, yuv420p, faststart). The program is MULTITOOL_FFMPEG, else
/// `ffmpeg` on the PATH. Err(None) when there is no ffmpeg; Err(Some(reason)) when it failed.
pub fn encode(input: &[u8], to: &str) -> Result<Vec<u8>, Option<String>> {
    let program = std::env::var("MULTITOOL_FFMPEG").unwrap_or_else(|_| "ffmpeg".to_string());
    let dir = tempfile_dir().map_err(Some)?;
    let source = dir.join("in.media");
    let target = dir.join(if to == "gif" { "out.gif" } else { "out.mp4" });
    let result = (|| {
        std::fs::write(&source, input).map_err(|e| Some(e.to_string()))?;
        let mut command = std::process::Command::new(&program);
        harness_platform_native::no_window(&mut command);
        command.args(["-loglevel", "error", "-y", "-i"]).arg(&source);
        match to {
            "gif" => command.args(["-vf", "fps=15,split[a][b];[a]palettegen=stats_mode=diff[p];[b][p]paletteuse=dither=sierra2_4a", "-loop", "0"]),
            "mp4" => command.args(["-c:v", "libx264", "-pix_fmt", "yuv420p", "-preset", "medium", "-crf", "20", "-movflags", "+faststart", "-an"]),
            _ => return Err(Some(format!("no such format: {to}"))),
        };
        let out = command.arg(&target).stdin(std::process::Stdio::null()).output();
        let out = match out {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(None),
            Err(e) => return Err(Some(e.to_string())),
            Ok(out) => out,
        };
        if !out.status.success() {
            return Err(Some(String::from_utf8_lossy(&out.stderr).lines().last().unwrap_or("ffmpeg failed").to_string()));
        }
        std::fs::read(&target).map_err(|e| Some(e.to_string()))
    })();
    let _ = std::fs::remove_dir_all(&dir);
    result
}

/// A private temporary folder for one encoding.
fn tempfile_dir() -> Result<PathBuf, String> {
    let dir = std::env::temp_dir().join(format!("multitool-encode-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos())));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    }
    Ok(dir)
}

/// What the refs of the repository at `root` look like: HEAD, packed-refs and every file under
/// refs/, each by size and time. It moves when a commit is made, fetched or rewritten.
fn refs_fingerprint(root: &Path) -> Option<Vec<(PathBuf, u64, std::time::SystemTime)>> {
    let mut git = root.join(".git");
    // A worktree's .git is a file naming its git dir.
    if git.is_file() {
        let text = std::fs::read_to_string(&git).ok()?;
        git = PathBuf::from(text.trim().strip_prefix("gitdir:")?.trim());
    }
    if !git.is_dir() {
        return None;
    }
    let mut out = Vec::new();
    let mut add = |path: PathBuf| {
        if let Ok(meta) = std::fs::metadata(&path) {
            out.push((path, meta.len(), meta.modified().unwrap_or(std::time::UNIX_EPOCH)));
        }
    };
    add(git.join("HEAD"));
    add(git.join("packed-refs"));
    let mut stack = vec![git.join("refs")];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() { stack.push(path) } else { add(path) }
        }
    }
    out.sort();
    Some(out)
}

/// The commits a text names: every run of 7 to 40 hex digits that begins a commit's hash, as
/// 'commit 0b6370d' (CON-209). `hashes` is sorted.
pub fn named_commits(text: &str, hashes: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for word in text.split(|c: char| !c.is_ascii_alphanumeric()) {
        // A short hash can be all digits ('3268361'): a number only links when it begins a commit.
        if !(7..=40).contains(&word.len()) || !word.chars().all(|c| c.is_ascii_hexdigit()) {
            continue;
        }
        let word = word.to_ascii_lowercase();
        let at = hashes.partition_point(|h| h.as_str() < word.as_str());
        // Only a prefix that names one commit.
        let hits: Vec<&String> = hashes[at..].iter().take_while(|h| h.starts_with(&word)).take(2).collect();
        if hits.len() == 1 && !out.contains(hits[0]) {
            out.push(hits[0].clone());
        }
    }
    out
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

/// Rough token estimate (Cyrillic/CJK-safe, ~3 chars/token).
fn est_prompt_tokens(text: &str) -> u64 {
    (text.chars().count() as u64).div_ceil(3)
}

fn parse_prompt_tier(raw: &str) -> Option<harness_api::PromptLoad> {
    harness_api::PromptLoad::parse(raw)
}

/// Enumerates every prompt file and dynamic augmentation sent to the LLM for `project`
/// (CON-234 / journal#3035): 3-tier externalized prompts, project/user rules, hooks, and journal
/// binding specs summary — each with byte count, estimated tokens, editability, and content.
pub fn list_prompts(project: &Project) -> Value {
    use harness_api::PromptLoad;
    use harness_context_default::prompts;

    let prompts_root = prompts::ensure_unpacked(&project.data_dir);
    let mut items: Vec<Value> = Vec::new();

    for tier in PromptLoad::ALL {
        let tier_name = tier.as_str();
        for key in prompts::KEYS {
            let path = prompts_root.join(tier_name).join(format!("{key}.md"));
            let bundled = prompts::bundled(tier, key);
            let content = std::fs::read_to_string(&path).unwrap_or_else(|_| bundled.to_string());
            let overridden = content.trim() != bundled.trim();
            items.push(json!({
                "id": format!("tier:{tier_name}:{key}"),
                "category": "tier_prompt",
                "tier": tier_name,
                "key": key,
                "title": format!("{tier_name}/{key}.md"),
                "path": path.to_string_lossy(),
                "editable": true,
                "resettable": true,
                "overridden": overridden,
                "bytes": content.len(),
                "est_tokens": est_prompt_tokens(&content),
                "content": content,
            }));
        }
    }

    // Project & user rules (`CLAUDE.md`, `.claude/rules/*.md`, `.harness/protocols/*/PROTOCOL.md`).
    let root_path = Path::new(&project.root);
    let mut rule_candidates: Vec<(&str, PathBuf, bool)> = vec![
        ("project_rules", root_path.join("CLAUDE.md"), true),
        ("project_rules", root_path.join(".harness/README.md"), true),
    ];
    if let Ok(rd) = std::fs::read_dir(root_path.join(".claude/rules")) {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().and_then(|s| s.to_str()) == Some("md") {
                rule_candidates.push(("project_rules", p, true));
            }
        }
    }
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        let home_p = PathBuf::from(home);
        rule_candidates.push(("claude_rules", home_p.join(".claude/CLAUDE.md"), false));
        if let Ok(rd) = std::fs::read_dir(home_p.join(".claude/rules")) {
            for e in rd.flatten() {
                let p = e.path();
                if p.extension().and_then(|s| s.to_str()) == Some("md") {
                    rule_candidates.push(("claude_rules", p, false));
                }
            }
        }
        let settings_p = home_p.join(".claude/settings.json");
        if settings_p.is_file() {
            rule_candidates.push(("hooks", settings_p, false));
        }
    }
    for (cat, path, editable) in rule_candidates {
        if let Ok(content) = std::fs::read_to_string(&path) {
            let title = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.to_string_lossy().into_owned());
            items.push(json!({
                "id": format!("file:{}", path.to_string_lossy()),
                "category": cat,
                "tier": Value::Null,
                "key": title,
                "title": title,
                "path": path.to_string_lossy(),
                "editable": editable,
                "resettable": false,
                "overridden": false,
                "bytes": content.len(),
                "est_tokens": est_prompt_tokens(&content),
                "content": content,
            }));
        }
    }

    // Dynamic journal augmentation snapshot (binding specs/constraints/invariants/principles).
    if project.file.is_file()
        && let Ok(conn) = Connection::open(&project.file)
        && let Ok(mut stmt) = conn.prepare(
            "SELECT id, body FROM entries WHERE flags LIKE '%specification%' OR flags LIKE '%constraint%' OR flags LIKE '%invariant%' OR flags LIKE '%principle%' ORDER BY id DESC LIMIT 25",
        )
    {
        let mut lines = Vec::new();
        if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))) {
            for row in rows.flatten() {
                let snippet: String = row.1.replace('\n', " ").chars().take(240).collect();
                lines.push(format!("- #{}: {snippet}", row.0));
            }
        }
        let body = lines.join("\n");
        items.push(json!({
            "id": "dynamic:journal_binding",
            "category": "journal_augmentations",
            "tier": Value::Null,
            "key": "journal_binding",
            "title": format!("Journal Specs & Constraints ({} entries)", lines.len()),
            "path": project.file.to_string_lossy(),
            "editable": false,
            "resettable": false,
            "overridden": false,
            "bytes": body.len(),
            "est_tokens": est_prompt_tokens(&body),
            "content": body,
        }));
    }

    json!({
        "prompts_dir": prompts_root.to_string_lossy(),
        "items": items,
    })
}

/// Saves an edited prompt file (strictly validated inside `<data_dir>/prompts/<tier>/` or
/// project `<root>/CLAUDE.md` / `<root>/.claude/rules/` / `<root>/.harness/`).
pub fn save_prompt(project: &Project, input: &Value) -> Result<Value, String> {
    use harness_context_default::prompts;

    let content = input["content"].as_str().ok_or("content is required")?;
    if let (Some(tier_str), Some(key)) = (input["tier"].as_str(), input["key"].as_str()) {
        let tier = parse_prompt_tier(tier_str).ok_or_else(|| format!("invalid tier: {tier_str}"))?;
        if !prompts::KEYS.contains(&key) {
            return Err(format!("unknown prompt key: {key}"));
        }
        let dir = prompts::ensure_unpacked(&project.data_dir).join(tier.as_str());
        std::fs::create_dir_all(&dir).map_err(|e| format!("mkdir {}: {e}", dir.display()))?;
        let path = dir.join(format!("{key}.md"));
        std::fs::write(&path, content).map_err(|e| format!("write {}: {e}", path.display()))?;
        return Ok(json!({
            "ok": true,
            "path": path.to_string_lossy(),
            "bytes": content.len(),
            "est_tokens": est_prompt_tokens(content),
            "overridden": content.trim() != prompts::bundled(tier, key).trim(),
        }));
    }

    let raw_path = input["path"].as_str().filter(|s| !s.trim().is_empty()).ok_or("tier+key or path is required")?;
    if raw_path.contains("..") {
        return Err("path traversal is not allowed".to_string());
    }
    let target = PathBuf::from(raw_path);
    let root = PathBuf::from(&project.root);
    let allowed = target == root.join("CLAUDE.md")
        || target.starts_with(root.join(".claude").join("rules"))
        || target.starts_with(root.join(".harness"));
    if !allowed {
        return Err(format!("refused to write outside allowed project prompt paths: {}", target.display()));
    }
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
    }
    std::fs::write(&target, content).map_err(|e| format!("write {}: {e}", target.display()))?;
    Ok(json!({
        "ok": true,
        "path": target.to_string_lossy(),
        "bytes": content.len(),
        "est_tokens": est_prompt_tokens(content),
    }))
}

/// Resets an externalized tier prompt file back to its bundled default content.
pub fn reset_prompt(project: &Project, input: &Value) -> Result<Value, String> {
    use harness_context_default::prompts;

    let tier_str = input["tier"].as_str().ok_or("tier is required")?;
    let key = input["key"].as_str().ok_or("key is required")?;
    let tier = parse_prompt_tier(tier_str).ok_or_else(|| format!("invalid tier: {tier_str}"))?;
    if !prompts::KEYS.contains(&key) {
        return Err(format!("unknown prompt key: {key}"));
    }
    let bundled = prompts::bundled(tier, key);
    let dir = prompts::ensure_unpacked(&project.data_dir).join(tier.as_str());
    std::fs::create_dir_all(&dir).map_err(|e| format!("mkdir {}: {e}", dir.display()))?;
    let path = dir.join(format!("{key}.md"));
    std::fs::write(&path, bundled).map_err(|e| format!("write {}: {e}", path.display()))?;
    Ok(json!({
        "ok": true,
        "path": path.to_string_lossy(),
        "content": bundled,
        "bytes": bundled.len(),
        "est_tokens": est_prompt_tokens(bundled),
        "overridden": false,
    }))
}

/// Valid hook lifecycle event names for `CON-242` amended.
const VALID_HOOK_EVENTS: [&str; 14] = [
    "on-start",
    "on-compact",
    "pre-message",
    "post-message",
    "pre-tool-call",
    "post-tool-call",
    "pre-cron",
    "post-cron",
    "pre-monitor",
    "post-monitor",
    "pre-callback",
    "post-callback",
    "pre-a2a-message",
    "post-a2a-message",
];

fn normalize_hook_event(raw: &str) -> Result<&'static str, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "on-start" | "on_start" | "session-start" | "sessionstart" => Ok("on-start"),
        "on-compact" | "on_compact" | "post-compact" | "postcompact" => Ok("on-compact"),
        "pre-message" | "pre_message" | "userpromptsubmit" => Ok("pre-message"),
        "post-message" | "post_message" | "stop" => Ok("post-message"),
        "pre-tool-call" | "pre_tool_call" | "pre-tool-use" | "pretooluse" => Ok("pre-tool-call"),
        "post-tool-call" | "post_tool_call" | "post-tool-use" | "posttooluse" => Ok("post-tool-call"),
        "pre-cron" | "pre_cron" => Ok("pre-cron"),
        "post-cron" | "post_cron" => Ok("post-cron"),
        "pre-monitor" | "pre_monitor" => Ok("pre-monitor"),
        "post-monitor" | "post_monitor" => Ok("post-monitor"),
        "pre-callback" | "pre_callback" => Ok("pre-callback"),
        "post-callback" | "post_callback" => Ok("post-callback"),
        "pre-a2a-message" | "pre_a2a_message" | "pre-a2a" | "pre_a2a" => Ok("pre-a2a-message"),
        "post-a2a-message" | "post_a2a_message" | "post-a2a" | "post_a2a" => Ok("post-a2a-message"),
        other => Err(format!("unknown hook event {other:?}: use one of {}", VALID_HOOK_EVENTS.join(", "))),
    }
}

fn validate_hook_name(raw: &str) -> Result<String, String> {
    let name = raw.trim();
    if name.is_empty() || name.len() > 64 || !name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_')) {
        return Err(format!("invalid hook name {name:?}: use 1..=64 lowercase letters, digits, hyphens, or underscores"));
    }
    Ok(name.to_string())
}

fn hook_file_path(project: &Project, scope: &str, session_id: Option<&str>) -> Result<PathBuf, String> {
    match scope.trim().to_ascii_lowercase().as_str() {
        "global" | "user" => {
            let home = std::env::var("HOME")
                .or_else(|_| std::env::var("USERPROFILE"))
                .map_err(|_| "cannot resolve home directory".to_string())?;
            Ok(PathBuf::from(home).join(".harness").join("message_hooks.json"))
        }
        "project" => Ok(PathBuf::from(&project.root).join(".harness").join("message_hooks.json")),
        "session" => {
            let sid = session_id.map(str::trim).filter(|s| !s.is_empty()).ok_or("session_id is required for session scope")?;
            if sid.contains('/') || sid.contains('\\') || sid.contains("..") {
                return Err(format!("invalid session_id {sid:?}"));
            }
            Ok(project.data_dir.join("session_hooks").join(format!("{sid}.json")))
        }
        other => Err(format!("unknown scope {other:?}: use session, project, or global")),
    }
}

fn read_hook_entries(path: &Path) -> Vec<Value> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v["hooks"].as_array().cloned())
        .unwrap_or_default()
}

fn write_hook_entries(path: &Path, hooks: &[Value]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
    }
    let body = serde_json::to_string_pretty(&json!({ "hooks": hooks })).map_err(|e| e.to_string())?;
    let tmp = path.with_extension(format!("json.{}.tmp", std::process::id()));
    std::fs::write(&tmp, body).map_err(|e| format!("write {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("rename {}: {e}", path.display()))
}

/// Lists all behavioral-protocol & text-instruction hooks across global, project, and session scopes
/// for the Web Dashboard (CON-242 amended).
pub fn list_hooks(project: &Project) -> Value {
    let mut items = Vec::new();
    for scope in ["global", "project"] {
        if let Ok(path) = hook_file_path(project, scope, None) {
            for mut h in read_hook_entries(&path) {
                if let Some(obj) = h.as_object_mut() {
                    obj.insert("scope".into(), json!(scope));
                    obj.entry("enabled").or_insert(json!(true));
                }
                items.push(h);
            }
        }
    }
    let sess_dir = project.data_dir.join("session_hooks");
    if let Ok(rd) = std::fs::read_dir(&sess_dir) {
        let mut files: Vec<_> = rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "json")).collect();
        files.sort();
        for path in files {
            let sid = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_string();
            for mut h in read_hook_entries(&path) {
                if let Some(obj) = h.as_object_mut() {
                    obj.insert("scope".into(), json!("session"));
                    obj.insert("session_id".into(), json!(sid));
                    obj.entry("enabled").or_insert(json!(true));
                }
                items.push(h);
            }
        }
    }
    json!({ "hooks": items, "events": VALID_HOOK_EVENTS })
}

/// Creates or updates a hook from the Web Dashboard (CON-242 amended).
pub fn save_hook(project: &Project, input: &Value) -> Result<Value, String> {
    let name = validate_hook_name(input["name"].as_str().unwrap_or_default())?;
    let event = normalize_hook_event(input["event"].as_str().unwrap_or_default())?;
    let scope = input["scope"].as_str().unwrap_or("project");
    let session_id = input["session_id"].as_str();
    let path = hook_file_path(project, scope, session_id)?;
    let protocol = input["protocol"].as_str().map(str::trim).filter(|s| !s.is_empty());
    let text = input["text"].as_str().map(str::trim).filter(|s| !s.is_empty());
    if protocol.is_none() && text.is_none() {
        return Err("provide protocol or text".to_string());
    }
    let matcher = if matches!(event, "pre-tool-call" | "post-tool-call") {
        input["matcher"].as_str().map(str::trim).filter(|s| !s.is_empty())
    } else {
        None
    };
    let enabled = input["enabled"].as_bool().unwrap_or(true);
    let is_post = matches!(event, "post-message" | "post-cron" | "post-monitor" | "post-callback" | "post-a2a-message");
    let continue_turn = input["continue_turn"].as_bool().unwrap_or(is_post) && is_post;
    let mut entry = json!({
        "name": name,
        "event": event,
        "continue_turn": continue_turn,
        "enabled": enabled,
    });
    if let Some(p) = protocol {
        entry["protocol"] = json!(p);
    }
    if let Some(t) = text {
        entry["text"] = json!(t);
    }
    if let Some(m) = matcher {
        entry["matcher"] = json!(m);
    }
    let mut hooks = read_hook_entries(&path);
    if let Some(slot) = hooks.iter_mut().find(|h| h["name"].as_str() == Some(&name)) {
        *slot = entry;
    } else {
        hooks.push(entry);
    }
    write_hook_entries(&path, &hooks)?;
    Ok(json!({ "ok": true, "hooks": list_hooks(project)["hooks"] }))
}

/// Toggles `enabled` on a hook from the Web Dashboard (CON-242 amended).
pub fn toggle_hook(project: &Project, input: &Value) -> Result<Value, String> {
    let name = validate_hook_name(input["name"].as_str().unwrap_or_default())?;
    let scope = input["scope"].as_str().unwrap_or("project");
    let session_id = input["session_id"].as_str();
    let enabled = input["enabled"].as_bool().ok_or("enabled boolean is required")?;
    let path = hook_file_path(project, scope, session_id)?;
    let mut hooks = read_hook_entries(&path);
    let Some(slot) = hooks.iter_mut().find(|h| h["name"].as_str() == Some(&name)) else {
        return Err(format!("no hook named {name:?} in {scope} scope"));
    };
    slot["enabled"] = json!(enabled);
    write_hook_entries(&path, &hooks)?;
    Ok(json!({ "ok": true, "hooks": list_hooks(project)["hooks"] }))
}

/// Deletes/detaches a hook from the Web Dashboard (CON-242 amended).
pub fn delete_hook(project: &Project, input: &Value) -> Result<Value, String> {
    let name = validate_hook_name(input["name"].as_str().unwrap_or_default())?;
    let scope = input["scope"].as_str().unwrap_or("project");
    let session_id = input["session_id"].as_str();
    let path = hook_file_path(project, scope, session_id)?;
    let mut hooks = read_hook_entries(&path);
    let before = hooks.len();
    hooks.retain(|h| h["name"].as_str() != Some(&name));
    if hooks.len() == before {
        return Err(format!("no hook named {name:?} in {scope} scope"));
    }
    write_hook_entries(&path, &hooks)?;
    Ok(json!({ "ok": true, "hooks": list_hooks(project)["hooks"] }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git(dir: &Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git").arg("-C").arg(dir).args(args).env("GIT_AUTHOR_NAME", "Ann").env("GIT_AUTHOR_EMAIL", "a@x").env("GIT_COMMITTER_NAME", "Ann").env("GIT_COMMITTER_EMAIL", "a@x").output().unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    #[test]
    fn commits_are_read_with_their_stats_and_named_by_entries() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        git(root, &["init", "-q", "-b", "main"]);
        std::fs::write(root.join("a.txt"), "one\ntwo\n").unwrap();
        git(root, &["add", "a.txt"]);
        git(root, &["commit", "-q", "-m", "first"]);
        std::fs::write(root.join("a.txt"), "one\n").unwrap();
        std::fs::write(root.join("b.txt"), "b\nb\nb\n").unwrap();
        git(root, &["add", "a.txt", "b.txt"]);
        git(root, &["commit", "-q", "-m", "second"]);
        let list = commits(root);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0]["subject"], "first");
        assert_eq!((list[0]["files"].as_u64(), list[0]["added"].as_u64(), list[0]["removed"].as_u64()), (Some(1), Some(2), Some(0)));
        assert_eq!((list[1]["files"].as_u64(), list[1]["added"].as_u64(), list[1]["removed"].as_u64()), (Some(2), Some(3), Some(1)));
        assert_eq!(list[1]["parents"][0], list[0]["hash"]);
        assert_eq!(list[1]["author"], "Ann");
        let mut hashes: Vec<String> = list.iter().map(|c| c["hash"].as_str().unwrap().to_string()).collect();
        hashes.sort();
        let first = list[0]["hash"].as_str().unwrap();
        let named = named_commits(&format!("Implements it, commit {}. Not a commit: deadbee, 1234567.", &first[..7]), &hashes);
        assert_eq!(named, [first.to_string()]);
        // A hash of digits only is still a hash.
        let digits = vec!["3268361aa".to_string(), "ffff".to_string()];
        assert_eq!(named_commits("commit 3268361.", &digits), ["3268361aa".to_string()]);
        assert!(commits(&root.join("nowhere")).is_empty(), "no repository, no commits");
        let before = refs_fingerprint(root);
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(root.join("c.txt"), "c").unwrap();
        git(root, &["add", "c.txt"]);
        git(root, &["commit", "-q", "-m", "third"]);
        assert_ne!(before, refs_fingerprint(root), "a commit moves the refs");
    }

    #[test]
    fn a_github_origin_gives_its_page() {
        for origin in ["git@github.com:o/r.git", "https://github.com/o/r", "https://github.com/o/r.git", "ssh://git@github.com/o/r.git", "https://github.com/o/r/"] {
            assert_eq!(github_page(origin).as_deref(), Some("https://github.com/o/r"), "{origin}");
        }
        assert_eq!(github_page("git@gitlab.com:o/r.git"), None);
        assert_eq!(github_page("https://github.com/o"), None);
    }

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

/// A project's state as its dashboard's feed sends it, once (CON-217): commits, entries, mind maps
/// and flowcharts, never the agents' conversations. With `public`, every text is scrubbed (`scrub`)
/// and the project's folder is left out. Read straight from the journal and git: no daemon.
pub fn snapshot(data_dir: &Path, root: &str, public: Option<&Private>) -> Value {
    let place = harness_memory_journal::project::place(data_dir, Path::new(root), crate::git_origin(root).as_deref());
    let project = Project { root: root.to_string(), file: place.file, key: place.key, data_dir: data_dir.to_path_buf() };
    let name = project.name();
    let web = crate::git_origin(root).and_then(|o| github_page(&o));
    let mut feed = Feed::new(project);
    let mut items = feed.commit_changes();
    items.extend(feed.journal_changes());
    let mut out = json!({"t": "snapshot", "project": {"name": name, "web": web}, "items": items});
    if let Some(private) = public {
        scrub_value(&mut out, "", private);
    } else {
        out["project"]["root"] = json!(root);
    }
    out
}

/// What `scrub` leaves alone: identifiers, not text.
const KEPT_KEYS: [&str; 4] = ["hash", "parents", "commits", "id"];

fn scrub_value(v: &mut Value, key: &str, private: &Private) {
    if KEPT_KEYS.contains(&key) {
        return;
    }
    match v {
        Value::String(s) => {
            let clean = private.mask(&scrub(s));
            if clean != *s {
                *s = clean;
            }
        }
        Value::Array(list) => list.iter_mut().for_each(|x| scrub_value(x, key, private)),
        Value::Object(map) => map.iter_mut().for_each(|(k, x)| scrub_value(x, k, private)),
        _ => {}
    }
}

/// The owner and the name of a repository, from its remote's URL in any of git's forms
/// (`git@host:owner/repo.git`, `https://host/owner/repo`, `ssh://git@host/owner/repo`).
pub fn remote_owner_repo(url: &str) -> Option<(String, String)> {
    let url = url.trim().trim_end_matches('/').trim_end_matches(".git");
    let path = match url.split_once("://") {
        Some((_, rest)) => rest.split_once('/')?.1,
        None => url.split_once(':')?.1,
    };
    let mut parts = path.rsplit('/');
    let repo = parts.next()?.to_string();
    let owner = parts.next()?.to_string();
    (!owner.is_empty() && !repo.is_empty()).then_some((owner, repo))
}

/// The words a public snapshot may not hold besides what `scrub`'s rules find (CON-217,
/// journal#1953): who and where the user is, their other projects and those projects' owners,
/// their Telegram bot and people, and their own list. Each is masked as a whole word, any case:
/// ‹user›, ‹host›, ‹project›, ‹bot›, ‹private›. The kept words (this project's name, its
/// repository's owner, and the list's `!word` lines) are never masked, nor a word inside them.
#[derive(Debug, Default, Clone)]
pub struct Private {
    /// (word, mark), the longest first.
    words: Vec<(String, &'static str)>,
    masks: Vec<(regex::Regex, &'static str)>,
    keep: Option<regex::Regex>,
    /// This project's folder name and what it is written as.
    rename: Option<(regex::Regex, String)>,
}

/// Where a Private set's words come from. Every field may be empty.
#[derive(Debug, Default, Clone)]
pub struct PrivateSources {
    /// The user's names on this machine and the machine's: $USER, the home folder's name.
    pub users: Vec<String>,
    pub hosts: Vec<String>,
    /// Folders whose names are other projects: their children's names are masked, and the owners
    /// of those that are git repositories.
    pub project_dirs: Vec<PathBuf>,
    /// The daemon's journals folder: `<name>-<hash>.db` names other projects.
    pub journals: Option<PathBuf>,
    /// The Telegram bot's token (only its id is taken), its username, and people's ids.
    pub bot_token: Option<String>,
    pub bot_username: Option<String>,
    pub people: Vec<i64>,
    /// The user's own list, outside every repository: a word a line, `!word` keeps it, `#` a note.
    pub deny_file: Option<PathBuf>,
    /// This project: its folder's name and its repository's owner and name stay.
    pub own: Vec<String>,
    /// This project's folder, when its name is not its repository's: it is written as the
    /// repository's name, as a reader of the public repository knows it.
    pub folder_as: Option<(String, String)>,
}

/// A private word as a pattern: as it is, or, written `stem*`, the stem with any ending (a Russian
/// name takes endings: клодбейс, клодбейсом, клодбейсовский).
fn word_pattern(w: &str) -> String {
    match w.strip_suffix('*') {
        Some(stem) => format!(r"{}[\p{{L}}\p{{N}}_]*", regex::escape(stem)),
        None => regex::escape(w),
    }
}

/// Whether a found word is the private word `w` (a `stem*` takes any ending).
fn is_word(w: &str, found: &str) -> bool {
    match w.strip_suffix('*') {
        Some(stem) => found.to_lowercase().starts_with(&stem.to_lowercase()),
        None => w.to_lowercase() == found.to_lowercase(),
    }
}

impl Private {
    /// What this machine says, for the project at `root`: the user and host, the projects beside
    /// it and in the daemon's journals, the bot of `<data>/daemon/telegram.json` with the token and
    /// people given, and `<harness root>/public-deny`.
    pub fn of_machine(data_dir: &Path, root: &str, harness_root: Option<&Path>, bot_token: Option<String>, people: Vec<i64>) -> Private {
        let mut src = PrivateSources { bot_token, people, journals: Some(data_dir.join("journals")), ..Default::default() };
        if let Ok(user) = std::env::var("USER").or_else(|_| std::env::var("USERNAME")) {
            src.users.push(user);
        }
        if let Some(home) = std::env::var_os("HOME").map(PathBuf::from).and_then(|h| h.file_name().map(|n| n.to_string_lossy().into_owned())) {
            src.users.push(home);
        }
        for f in ["/etc/hostname", "/proc/sys/kernel/hostname"] {
            if let Ok(h) = std::fs::read_to_string(f) {
                src.hosts.push(h.trim().to_string());
            }
        }
        if let Some(parent) = Path::new(root).parent() {
            src.project_dirs.push(parent.to_path_buf());
        }
        let kept: Value = std::fs::read_to_string(data_dir.join("daemon").join("telegram.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null);
        src.bot_username = kept["username"].as_str().map(str::to_string);
        src.deny_file = harness_root.map(|h| h.join("public-deny"));
        let folder = Path::new(root).file_name().map(|n| n.to_string_lossy().into_owned());
        match crate::git_origin(root).as_deref().and_then(remote_owner_repo) {
            Some((owner, repo)) => {
                if let Some(folder) = folder.filter(|f| !f.eq_ignore_ascii_case(&repo)) {
                    src.folder_as = Some((folder, repo.clone()));
                }
                src.own.push(owner);
                src.own.push(repo);
            }
            None => src.own.extend(folder),
        }
        Private::from_sources(&src)
    }

    pub fn from_sources(src: &PrivateSources) -> Private {
        let mut words: Vec<(String, &'static str)> = Vec::new();
        let mut kept: Vec<String> = src.own.iter().filter(|w| !w.is_empty()).cloned().collect();
        let add = |w: &str, mark: &'static str, words: &mut Vec<(String, &'static str)>| {
            let w = w.trim();
            if !w.is_empty() && !words.iter().any(|(x, _)| x.eq_ignore_ascii_case(w)) {
                words.push((w.to_string(), mark));
            }
        };
        for u in &src.users {
            add(u, "‹user›", &mut words);
        }
        for h in &src.hosts {
            add(h, "‹host›", &mut words);
        }
        // Another project's name, and its stem before a dot ("shop.ai" also as "shop").
        let project = |name: &str, words: &mut Vec<(String, &'static str)>| {
            add(name, "‹project›", words);
            if let Some((stem, _)) = name.split_once('.').filter(|(s, _)| s.len() >= 3) {
                add(stem, "‹project›", words);
            }
        };
        for dir in &src.project_dirs {
            let Ok(list) = std::fs::read_dir(dir) else { continue };
            for e in list.flatten() {
                let path = e.path();
                if !path.is_dir() {
                    continue;
                }
                let name = e.file_name().to_string_lossy().into_owned();
                if name.starts_with('.') {
                    continue;
                }
                project(&name, &mut words);
                if let Some((owner, _)) = crate::git_origin(&path.to_string_lossy()).as_deref().and_then(remote_owner_repo) {
                    add(&owner, "‹private›", &mut words);
                }
            }
        }
        if let Some(dir) = &src.journals
            && let Ok(list) = std::fs::read_dir(dir)
        {
            for e in list.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                // <name>-<12 hex>.db, and its .before-import-<time> copies.
                let Some(stem) = name.split(".db").next().filter(|_| name.contains(".db")).or_else(|| name.split(".before-import").next().filter(|_| name.contains(".before-import"))) else { continue };
                let Some((base, hash)) = stem.rsplit_once('-') else { continue };
                if hash.len() == 12 && hash.bytes().all(|b| b.is_ascii_hexdigit()) {
                    project(base, &mut words);
                }
            }
        }
        if let Some(token) = &src.bot_token
            && let Some((id, _)) = token.split_once(':')
            && id.bytes().all(|b| b.is_ascii_digit())
        {
            add(id, "‹bot›", &mut words);
        }
        if let Some(name) = &src.bot_username {
            add(name.trim_start_matches('@'), "‹bot›", &mut words);
        }
        for p in &src.people {
            add(&p.to_string(), "‹private›", &mut words);
        }
        if let Some(file) = &src.deny_file
            && let Ok(text) = std::fs::read_to_string(file)
        {
            for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
                match line.strip_prefix('!') {
                    Some(keep) => kept.push(keep.trim().to_string()),
                    None => add(line, "‹private›", &mut words),
                }
            }
        }
        // A word is not private when it is one this project keeps, or a part of one (the
        // project's public site keeps its repository's name).
        words.retain(|(w, _)| !kept.iter().any(|k| k.eq_ignore_ascii_case(w)));
        if let Some((folder, _)) = &src.folder_as {
            words.retain(|(w, _)| !w.eq_ignore_ascii_case(folder));
        }
        words.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then_with(|| a.0.cmp(&b.0)));
        let mut private = Private::new(words, kept);
        private.rename = src.folder_as.as_ref().map(|(folder, repo)| {
            (regex::Regex::new(&format!(r"(?i)(^|[^\p{{L}}\p{{N}}_]){}($|[^\p{{L}}\p{{N}}_])", regex::escape(folder))).expect("an escaped word"), repo.clone())
        });
        private
    }

    fn new(words: Vec<(String, &'static str)>, kept: Vec<String>) -> Private {
        // One pattern for every word, the longest first, so a longer name ("alice-box") wins over
        // a word inside it ("alice"), whatever their marks.
        let mut masks = Vec::new();
        if !words.is_empty() {
            let alts: Vec<String> = words.iter().map(|(w, _)| word_pattern(w)).collect();
            // A word stands alone: no letter, digit or underscore on either side. `-`, `.` and `/`
            // are edges, so a word is found inside paths and dash-encoded folders too.
            let re = regex::Regex::new(&format!(r"(?i)(^|[^\p{{L}}\p{{N}}_])({})($|[^\p{{L}}\p{{N}}_])", alts.join("|"))).expect("escaped words");
            masks.push((re, ""));
        }
        let mut kept_sorted = kept;
        kept_sorted.retain(|k| !k.is_empty());
        kept_sorted.sort_by_key(|k| std::cmp::Reverse(k.len()));
        let keep = (!kept_sorted.is_empty()).then(|| regex::Regex::new(&format!("(?i){}", kept_sorted.iter().map(|k| regex::escape(k)).collect::<Vec<_>>().join("|"))).expect("escaped words"));
        Private { words, masks, keep, rename: None }
    }

    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    /// The text with every private word masked; the kept words are left as they are.
    pub fn mask(&self, text: &str) -> String {
        let renamed;
        let text = match &self.rename {
            Some((re, repo)) if re.is_match(text) => {
                renamed = re.replace_all(text, format!("${{1}}{repo}${{2}}").as_str()).into_owned();
                renamed.as_str()
            }
            _ => text,
        };
        if self.masks.is_empty() {
            return text.to_string();
        }
        // Kept words step aside behind placeholders, then come back.
        let mut held: Vec<String> = Vec::new();
        let mut out = match &self.keep {
            Some(keep) => keep
                .replace_all(text, |c: &regex::Captures<'_>| {
                    held.push(c[0].to_string());
                    format!("\u{E000}{}\u{E001}", held.len() - 1)
                })
                .into_owned(),
            None => text.to_string(),
        };
        let mark_of = |word: &str| self.words.iter().find(|(w, _)| is_word(w, word)).map_or("‹private›", |(_, m)| *m);
        for (re, _) in &self.masks {
            // Twice: two words side by side share the edge between them.
            for _ in 0..2 {
                if !re.is_match(&out) {
                    break;
                }
                out = re.replace_all(&out, |c: &regex::Captures<'_>| format!("{}{}{}", &c[1], mark_of(&c[2]), &c[3])).into_owned();
            }
        }
        if !held.is_empty() {
            let back = regex::Regex::new("\u{E000}(\\d+)\u{E001}").expect("a valid pattern");
            out = back.replace_all(&out, |c: &regex::Captures<'_>| held[c[1].parse::<usize>().unwrap_or(0)].clone()).into_owned();
        }
        out
    }

    /// The private words still in a text, kept words aside: each with how often it is there.
    pub fn found(&self, text: &str) -> Vec<(String, &'static str, usize)> {
        let clean = match &self.keep {
            Some(keep) => keep.replace_all(text, " ").into_owned(),
            None => text.to_string(),
        };
        let lower = clean.to_lowercase();
        self.words
            .iter()
            .filter_map(|(w, mark)| {
                let re = regex::Regex::new(&format!(r"(?i)(^|[^\p{{L}}\p{{N}}_]){}($|[^\p{{L}}\p{{N}}_])", word_pattern(w))).ok()?;
                let n = if lower.contains(&w.trim_end_matches('*').to_lowercase()) { re.find_iter(&clean).count() } else { 0 };
                (n > 0).then(|| (w.clone(), *mark, n))
            })
            .collect()
    }
}

/// A text fit to publish (CON-217): emails, IP addresses other than loopback, home paths and
/// token-like strings are each replaced by a mark (‹email›, ‹ip›, ‹home›, ‹secret›).
pub fn scrub(text: &str) -> String {
    use regex::Regex;
    use std::sync::OnceLock;
    static RULES: OnceLock<Vec<(Regex, &'static str)>> = OnceLock::new();
    let rules = RULES.get_or_init(|| {
        let r = |p: &str| Regex::new(p).expect("a valid pattern");
        vec![
            (r(r"(?i)\b(bearer|api[_-]?key|secret|token|password|passwd)\b(\s*[:=]\s*|\s+)[A-Za-z0-9._\-+/=]{16,}"), "${1}${2}‹secret›"),
            (r(r"\b\d{8,10}:[A-Za-z0-9_-]{30,}\b"), "‹secret›"),
            (r(r"\b[0-9a-fA-F]{32,}\b"), "‹secret›"),
            (r(r"[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}"), "‹email›"),
            // A home folds to `~`, as a reader writes it (journal#1955); a folder named after a
            // home, as Claude Code names its projects (`-home-<user>-…`), loses the user.
            (r(r"/(home|Users)/[^/\s'\x22`]+"), "~"),
            (r(r"(^|[/\s'\x22`])-(home|Users)-[^-/\s'\x22`]+"), "${1}-${2}-‹user›"),
        ]
    });
    let mut out = text.to_string();
    for (re, with) in rules {
        if re.is_match(&out) {
            out = re.replace_all(&out, *with).into_owned();
        }
    }
    // Addresses: loopback and the unspecified address stay; an IPv6 needs a hex letter, so a time
    // such as 14:52:30 is not one.
    static V4: OnceLock<Regex> = OnceLock::new();
    static V6: OnceLock<Regex> = OnceLock::new();
    let v4 = V4.get_or_init(|| Regex::new(r"\b(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})\b").expect("a valid pattern"));
    out = v4
        .replace_all(&out, |c: &regex::Captures<'_>| {
            let parts: Vec<u32> = (1..=4).filter_map(|i| c[i].parse().ok()).collect();
            let loopback = parts.first() == Some(&127) || parts.iter().all(|p| *p == 0);
            if parts.len() == 4 && parts.iter().all(|p| *p <= 255) && !loopback { "‹ip›".to_string() } else { c[0].to_string() }
        })
        .into_owned();
    let v6 = V6.get_or_init(|| Regex::new(r"\b(?:[0-9a-fA-F]{1,4}:){3,7}[0-9a-fA-F]{1,4}\b").expect("a valid pattern"));
    out = v6.replace_all(&out, |c: &regex::Captures<'_>| if c[0].chars().any(|ch| ch.is_ascii_alphabetic()) { "‹ip›".to_string() } else { c[0].to_string() }).into_owned();
    out
}

/// How big a part of a feed's frame may grow (CON-215): well under the 4 MB a tunnel's relay passes.
pub const PART_BYTES: usize = 1 << 20;

/// Items as JSON, joined by commas into parts of at most `max` bytes each (one item bigger than that
/// is a part alone). Always at least one part, empty when there are no items.
pub fn in_parts(items: &[Value], max: usize) -> Vec<String> {
    let mut parts = vec![String::new()];
    for item in items {
        let text = item.to_string();
        let last = parts.last_mut().expect("one part");
        if !last.is_empty() && last.len() + 1 + text.len() > max {
            parts.push(text);
        } else {
            if !last.is_empty() {
                last.push(',');
            }
            last.push_str(&text);
        }
    }
    parts
}

#[cfg(test)]
mod scrubbing {
    use super::*;

    #[test]
    fn what_is_private_is_marked_and_the_rest_kept() {
        let cases = [
            ("mail me at a.b+c@example.co.uk now", "mail me at ‹email› now"),
            ("ssh root@95.179.242.74", "ssh root@‹ip›"),
            ("the server 95.179.242.74 answers", "the server ‹ip› answers"),
            ("on 127.0.0.1:8080 and 0.0.0.0", "on 127.0.0.1:8080 and 0.0.0.0"),
            ("v6 fe80:0:0:0:abcd:1:2:3 here", "v6 ‹ip› here"),
            ("at 14:52:30 sharp", "at 14:52:30 sharp"),
            ("in /home/codefather-server/Documents/x", "in ~/Documents/x"),
            ("in /tmp/c/-home-alice-Documents-x/y.log", "in /tmp/c/-home-‹user›-Documents-x/y.log"),
            ("codex-home-skills stays", "codex-home-skills stays"),
            ("bot 1234567890:AAH-abcdefghijklmnopqrstuvwxyz0123456", "bot ‹secret›"),
            ("hash 0123456789abcdef0123456789abcdef", "hash ‹secret›"),
            ("commit a6606a0 and d9c7260", "commit a6606a0 and d9c7260"),
            ("Authorization: Bearer sk-abcdefghijklmnopqrstu", "Authorization: Bearer ‹secret›"),
            ("the token is the only key", "the token is the only key"),
            ("Ввод данных и проверка", "Ввод данных и проверка"),
        ];
        for (raw, want) in cases {
            assert_eq!(scrub(raw), want, "{raw}");
        }
    }

    #[test]
    fn identifiers_stay_and_text_is_scrubbed() {
        let mut v = json!({"t": "commit", "commit": {"hash": "0123456789abcdef0123456789abcdef01234567", "parents": ["0123456789abcdef0123456789abcdef01234567"], "subject": "from a@b.cd"}, "entry": {"id": 5, "body": "x 10.0.0.1", "commits": ["0123456789abcdef0123456789abcdef01234567"]}});
        scrub_value(&mut v, "", &Private::default());
        assert_eq!(v["commit"]["hash"].as_str().map(str::len), Some(40));
        assert_eq!(v["commit"]["parents"][0].as_str().map(str::len), Some(40));
        assert_eq!(v["commit"]["subject"], "from ‹email›");
        assert_eq!(v["entry"]["body"], "x ‹ip›");
        assert_eq!(v["entry"]["commits"][0].as_str().map(str::len), Some(40));
    }
}

#[cfg(test)]
mod private_words {
    use super::*;

    fn machine() -> (PathBuf, Private) {
        let dir = std::env::temp_dir().join(format!("mt-private-{}-{:?}", std::process::id(), std::thread::current().id()));
        let _ = std::fs::remove_dir_all(&dir);
        let projects = dir.join("projects");
        for p in ["shopfront", "cv", "trader.ai", "harness-multitool.dev", "mine-local"] {
            std::fs::create_dir_all(projects.join(p)).unwrap();
        }
        std::fs::write(projects.join("notes.md"), "a file, not a project").unwrap();
        let journals = dir.join("journals");
        std::fs::create_dir_all(&journals).unwrap();
        std::fs::write(journals.join("ledgerapp-0123456789ab.db"), "").unwrap();
        std::fs::write(journals.join("oldthing-0123456789ab.before-import-1793624894"), "").unwrap();
        std::fs::write(journals.join("readme.txt"), "").unwrap();
        let deny = dir.join("public-deny");
        std::fs::write(&deny, "# notes\nAcmeCloud\ndeploy-user\n!shopfront\nкотлет*\n").unwrap();
        let src = PrivateSources {
            users: vec!["alice".into()],
            hosts: vec!["alice-box".into()],
            project_dirs: vec![projects],
            journals: Some(journals),
            bot_token: Some("8805383492:AAH-abcdefghijklmnopqrstuvwxyz0123456".into()),
            bot_username: Some("@alice_dev_bot".into()),
            people: vec![123456789],
            deny_file: Some(deny),
            own: vec!["codeowner".into(), "harness-multitool".into()],
            folder_as: Some(("mine-local".into(), "harness-multitool".into())),
        };
        (dir, Private::from_sources(&src))
    }

    #[test]
    fn every_source_gives_its_words_and_each_is_masked() {
        let (dir, private) = machine();
        let cases = [
            ("/tmp/claude-1000/-home-alice-Documents-projects-trader.ai/x", "/tmp/claude-1000/-home-‹user›-Documents-projects-‹project›/x"),
            ("ssh to alice-box as deploy-user on AcmeCloud", "ssh to ‹host› as ‹private› on ‹private›"),
            ("@alice_dev_bot (id 8805383492) for 123456789", "@‹bot› (id ‹bot›) for ‹private›"),
            ("trader's log, the cv folder, CV too", "‹project›'s log, the ‹project› folder, ‹project› too"),
            ("ledgerapp and oldthing moved", "‹project› and ‹project› moved"),
            ("shopfront is kept by the list", "shopfront is kept by the list"),
            ("https://github.com/codeowner/harness-multitool and harness-multitool.dev", "https://github.com/codeowner/harness-multitool and harness-multitool.dev"),
            ("built in mine-local/target", "built in harness-multitool/target"),
            ("notes.md, recv and cvs stay", "notes.md, recv and cvs stay"),
            ("с котлетой и котлетный, но не скотлета", "с ‹private› и ‹private›, но не скотлета"),
        ];
        for (raw, want) in cases {
            assert_eq!(private.mask(raw), want, "{raw}");
            assert!(private.found(&private.mask(raw)).is_empty(), "{raw}");
        }
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_word_left_in_is_found_and_the_snapshot_is_refused() {
        let (dir, private) = machine();
        let left = private.found("the trader.ai run on alice-box");
        let marks: Vec<&str> = left.iter().map(|(_, m, _)| *m).collect();
        assert!(marks.contains(&"‹project›") && marks.contains(&"‹host›"), "{left:?}");
        assert!(private.found("nothing private here").is_empty());
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn remotes_name_their_owner_and_repository() {
        for url in ["git@github.com:owner/repo.git", "https://github.com/owner/repo", "ssh://git@gh-labs/owner/repo.git", "gh-vlad:owner/repo"] {
            assert_eq!(remote_owner_repo(url), Some(("owner".to_string(), "repo".to_string())), "{url}");
        }
        assert_eq!(remote_owner_repo("/a/local/path"), None);
    }
}

#[cfg(test)]
mod parts {
    use super::*;

    #[test]
    fn items_go_in_parts_under_the_limit_and_come_back_whole() {
        let items: Vec<Value> = (0..1000).map(|i| serde_json::json!({"t": "entry", "entry": {"id": i, "body": "x".repeat(i % 50)}})).collect();
        let parts = in_parts(&items, 4096);
        assert!(parts.len() > 5 && parts.iter().all(|p| p.len() <= 4096));
        let back: Vec<Value> = parts.iter().flat_map(|p| serde_json::from_str::<Vec<Value>>(&format!("[{p}]")).unwrap()).collect();
        assert_eq!(back, items);
        assert_eq!(in_parts(&[], 4096), vec![String::new()], "an empty state is one empty part");
        let big = serde_json::json!({"t": "map", "pad": "y".repeat(5000)});
        assert_eq!(in_parts(&[big.clone(), big], 4096).len(), 2, "a big item is a part of its own");
    }

    #[test]
    fn materialized_dashboard_cache_hits_and_invalidates_on_version_change() {
        let dir = std::env::temp_dir().join(format!("mt-dash-cache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let root = dir.join("proj");
        let data_dir = dir.join("data");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&data_dir).unwrap();

        let key = root.canonicalize().unwrap_or_else(|_| root.clone());
        let id = project_id(&key);
        let file = data_dir.join("projects").join(&id).join("journal.sqlite");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let mut conn = journal::open_at(&file, &key, true).unwrap().unwrap();
        let entry1 = journal::NewEntry {
            category: "finding".into(),
            body: "First cached finding".into(),
            tags: vec!["perf".into()],
            ..Default::default()
        };
        journal::add(&mut conn, &entry1, 1_700_000_001).unwrap();
        drop(conn);

        let proj = Project {
            root: root.to_string_lossy().into_owned(),
            key: key.clone(),
            file: file.clone(),
            data_dir: data_dir.clone(),
        };

        // First Feed builds and writes materialized cache to memory + disk
        let mut f1 = Feed::new(proj.clone());
        let c1 = f1.journal_changes();
        assert!(!c1.is_empty());
        let disk_file = dash_cache_path(&data_dir, &id);
        assert!(disk_file.is_file(), "expected materialized disk cache at {}", disk_file.display());

        // Clear memory cache -> second Feed must hydrate cleanly from disk cache
        if let Ok(mut g) = materialized_cache().write() {
            g.remove(&id);
        }
        let mut f2 = Feed::new(proj.clone());
        let c2 = f2.journal_changes();
        assert_eq!(c1.len(), c2.len());

        // Write a new entry -> journal_version changes and invalidates cache
        let mut conn2 = journal::open_at(&file, &key, true).unwrap().unwrap();
        let entry2 = journal::NewEntry {
            category: "update".into(),
            body: "Second finding invalidating cache".into(),
            tags: vec!["perf".into()],
            ..Default::default()
        };
        journal::add(&mut conn2, &entry2, 1_700_000_002).unwrap();
        drop(conn2);

        let mut f3 = Feed::new(proj);
        let c3 = f3.journal_changes();
        assert_eq!(c3.len(), c1.len() + 1, "cache must invalidate on new journal write");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn prompts_list_save_reset_and_turn_prompt_raw_items_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("data");
        let root = dir.path().join("proj");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("CLAUDE.md"), "# Project rules\nBe concise.").unwrap();
        let proj = Project {
            root: root.to_string_lossy().into_owned(),
            file: data_dir.join("journals/none.sqlite"),
            key: "test".into(),
            data_dir,
        };

        let listed = list_prompts(&proj);
        let items = listed["items"].as_array().unwrap();
        assert!(items.iter().any(|i| i["tier"] == "weak" && i["key"] == "agent_workflow"), "tier prompts listed");
        assert!(items.iter().any(|i| i["category"] == "project_rules" && i["title"] == "CLAUDE.md"), "CLAUDE.md listed");

        // Save override to weak/agent_workflow
        let saved = save_prompt(&proj, &json!({"tier": "weak", "key": "agent_workflow", "content": "Custom weak workflow"})).unwrap();
        assert_eq!(saved["overridden"], true);
        let after = list_prompts(&proj);
        let item = after["items"].as_array().unwrap().iter().find(|i| i["tier"] == "weak" && i["key"] == "agent_workflow").unwrap();
        assert_eq!(item["content"], "Custom weak workflow");

        // Reset restores bundled default
        let reset = reset_prompt(&proj, &json!({"tier": "weak", "key": "agent_workflow"})).unwrap();
        assert_eq!(reset["overridden"], false);
        assert_ne!(reset["content"].as_str().unwrap(), "Custom weak workflow");

        // Path traversal is refused
        assert!(save_prompt(&proj, &json!({"path": "/etc/passwd", "content": "x"})).is_err());
        assert!(save_prompt(&proj, &json!({"path": "../escape.md", "content": "x"})).is_err());

        // TurnPrompt appears in conversation_items for RAW mode
        let entry = harness_api::LogEntry {
            seq: 1,
            at_ms: 1_700_000_000,
            event: harness_api::Event::TurnPrompt {
                turn: 1,
                provider: "ollama".into(),
                model: "gemma4".into(),
                system: Some("sys prompt".into()),
                system_tokens: 4,
                tools_count: 2,
                tool_names: vec!["read".into(), "tool_search".into()],
                messages_count: 1,
                hook_injections: vec!["reminder".into()],
                raw_messages: vec![harness_api::Message::user("hi")],
            },
        };
        let conv = conversation_items(&[harness_api::event::to_line(&entry)]);
        assert_eq!(conv.len(), 1);
        assert_eq!(conv[0]["k"], "turn_prompt");
        assert_eq!(conv[0]["system"], "sys prompt");

        // Dashboard Protocols & Hooks CRUD + toggle (CON-242 amended).
        let saved = save_hook(&proj, &json!({
            "name": "dash-start",
            "event": "on-start",
            "scope": "session",
            "session_id": "s-1",
            "text": "Verify facts first."
        })).unwrap();
        assert_eq!(saved["ok"], true);
        let toggled = toggle_hook(&proj, &json!({
            "name": "dash-start",
            "scope": "session",
            "session_id": "s-1",
            "enabled": false
        })).unwrap();
        assert!(toggled["hooks"].as_array().unwrap().iter().any(|h| h["name"] == "dash-start" && h["enabled"] == false));
        let deleted = delete_hook(&proj, &json!({
            "name": "dash-start",
            "scope": "session",
            "session_id": "s-1"
        })).unwrap();
        assert!(!deleted["hooks"].as_array().unwrap().iter().any(|h| h["name"] == "dash-start"));
    }
}
