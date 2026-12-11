//! The contract and shared domain engine of a multitool compiled journal storage adapter
//! (CON-231, IF-28).
//!
//! A compiled journal adapter lives in `$MULTITOOL_HOME/journal-adapters/<name>/`
//! (`~/.harness/journal-adapters/<name>/` by default), built to `target/release/<name>`. Once its
//! SHA-256 is approved in `Settings > Journal`, `multitool-daemon` (or a non-daemon CLI fallback)
//! runs it as a persistent JSON-lines stdio worker:
//!
//! - **stdin**: one JSON [`Request`] per line (`{id, project, root, owner, config, op}`);
//! - **stdout**: one JSON [`Response`] per line (`{id, ok}` or `{id, error}`);
//! - **stderr**: diagnostic logs only.
//!
//! An adapter may implement [`JournalAdapter`] directly, or implement [`StorageBackend`] (storing
//! entries, links, subjects, maps, and executing native database lexical/BM25 search) and let
//! [`Engine`] enforce every journal, branch, evidence-first, RRF query-expansion, rare-subject
//! derived-mention, mind map, flowchart, cross-map link, and lossless migration rule identically
//! to the built-in SQLite store.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub const MAX_BODY_CHARS: usize = 20_000;
pub const MAX_TEXT_CHARS: usize = 2_000;
pub const MAX_TITLE_CHARS: usize = 200;
pub const MAX_PAGE_SIZE: usize = 100;
pub const TITLE_CHARS: usize = 80;
pub const MIN_EVIDENCE_CHARS: usize = 40;
pub const DEDUP_WINDOW_SECS: i64 = 30 * 86_400;
pub const MENTIONS_PER_HIT: usize = 3;
pub const RELATED_CANDIDATES: usize = 5;
pub const MAX_ALSO: usize = 6;
const BRANCH_LIMIT: usize = 200;
const RRF_K: f64 = 60.0;
const BLOCKED_BY: &str = "blocked_by";
const ABANDONED: &str = "abandoned:";

pub const LINK_KINDS: [&str; 5] = ["cites", "replaces", "fixes", "implements", "verifies"];
const STRUCTURAL: [&str; 3] = ["implements", "verifies", "fixes"];

pub const FLAGS: [&str; 21] = [
    "todo",
    "question",
    "wait-for-decision",
    "problem",
    "bugreport",
    "reminder",
    "unverified",
    "disputed",
    "ai-feedback",
    "specification",
    "constraint",
    "invariant",
    "principle",
    "important",
    "idea",
    "concept",
    "comment",
    "research",
    "finding",
    "verified",
    "deprecated",
];

const MARKS: [&str; 12] = [
    "specification",
    "constraint",
    "invariant",
    "principle",
    "important",
    "idea",
    "concept",
    "comment",
    "research",
    "finding",
    "verified",
    "deprecated",
];

pub const PASSIVE: [&str; 7] = ["idea", "concept", "comment", "research", "finding", "verified", "deprecated"];

pub const NODE_KINDS: [&str; 10] =
    ["topic", "goal", "fact", "hypothesis", "question", "decision", "idea", "task", "dead-end", "note"];

pub const FLOW_KINDS: [&str; 20] = [
    "start",
    "end",
    "process",
    "decision",
    "io",
    "subprocess",
    "document",
    "data",
    "manual",
    "prep",
    "connector",
    "delay",
    "note",
    "and",
    "or",
    "not",
    "nand",
    "nor",
    "xor",
    "xnor",
];

pub const NODE_STATES: [&str; 3] = ["open", "done", "dropped"];

/// Connection parameters passed on each request after the daemon resolves `.harness/journal.toml`,
/// `MULTITOOL_JOURNAL_*` environment overrides, and user-private `0600` secrets.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdapterConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub database: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra: BTreeMap<String, String>,
}

/// One request line on `stdin` (IF-28).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Request {
    pub id: u64,
    pub project: String,
    pub root: String,
    pub owner: String,
    #[serde(default)]
    pub config: AdapterConfig,
    pub op: Op,
}

/// One response line on `stdout` (IF-28).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Response {
    pub id: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ok: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Op {
    Ping,
    HasJournal,
    Version,
    JournalAdd { entry: WireJournalEntry },
    JournalSearch {
        query: String,
        #[serde(default)]
        also: Vec<String>,
    },
    JournalRelated { text: String, exclude: Vec<u64> },
    JournalGet { id: u64 },
    JournalClose { id: u64, resolution: String },
    JournalBinding { limit: usize },
    JournalList { filter: WireJournalFilter },
    MapList,
    MapNew { map_kind: String, title: String, direction: Option<String> },
    MapAdd { map: u64, node: WireNewMapNode },
    MapRead { map: u64 },
    More { more: Value },
    SetSession { id: u64, session: String },
    SetMember { id: u64, member: String },
    SetNodeMember { id: u64, member: String },
    SessionOf { id: u64 },
    ReleasedBy { id: u64 },
    DashboardData,
    LoadFullMap { id: u64 },
    ExportStream,
    ImportStream { text: String, aside: bool },
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireJournalEntry {
    pub body: String,
    pub category: String,
    pub tags: Vec<String>,
    pub flags: Vec<String>,
    pub salience: Option<String>,
    pub feature: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocked_by: Option<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub proofs: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireJournalFilter {
    pub category: Option<String>,
    pub flags: Vec<String>,
    pub open: Option<bool>,
    pub limit: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireJournalRecord {
    pub id: u64,
    pub created: String,
    pub category: String,
    pub tags: Vec<String>,
    pub body: String,
    pub flags: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocked_by: Vec<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocker_dropped: Vec<u64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub open: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub proofs: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireRelatedCandidate {
    pub id: u64,
    pub title: String,
    pub why: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireNewMapNode {
    pub text: String,
    pub kind: String,
    pub parent: Option<u64>,
    pub after: Option<u64>,
    pub label: String,
    pub refs: Vec<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireMapNode {
    pub id: u64,
    pub parent: Option<u64>,
    pub kind: String,
    pub text: String,
    pub state: String,
    pub refs: Vec<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireMapEdge {
    pub from: u64,
    pub to: u64,
    pub label: String,
    pub refs: Vec<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireMapCrossLink {
    pub from_map: u64,
    pub from_node: u64,
    pub to_map: u64,
    pub to_node: u64,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireMapData {
    pub id: u64,
    pub title: String,
    pub kind: String,
    pub direction: String,
    pub root: u64,
    pub nodes: Vec<WireMapNode>,
    pub edges: Vec<WireMapEdge>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<WireMapCrossLink>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireImportReport {
    pub new: usize,
    pub updated: usize,
    pub maps: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aside: Option<String>,
}

/// Matches `harness_api::MemoryOp` JSON representation verbatim.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum WireMemoryOp {
    JournalList {
        category: Option<String>,
        tags: Vec<String>,
        flags: Vec<String>,
        open: Option<bool>,
        feature: Option<String>,
        offset: usize,
        limit: usize,
    },
    JournalAgenda {
        limit: usize,
    },
    JournalMark {
        id: u64,
        flags: Vec<String>,
    },
    JournalBlock {
        id: u64,
        by: u64,
    },
    JournalUnblock {
        id: u64,
        by: u64,
    },
    JournalReleased {
        id: u64,
    },
    JournalUnmark {
        id: u64,
        flags: Vec<String>,
    },
    JournalReopen {
        id: u64,
        flags: Vec<String>,
    },
    JournalAbandon {
        id: u64,
        resolution: String,
    },
    JournalBranch {
        id: u64,
    },
    JournalGraph {
        ids: Vec<u64>,
        depth: u64,
        offset: usize,
        limit: usize,
    },
    JournalLink {
        from: u64,
        to: u64,
        kind: String,
    },
    JournalTags {
        category: Option<String>,
    },
    MapEdit {
        map: u64,
        node: u64,
        text: Option<String>,
        kind: Option<String>,
    },
    MapNodeState {
        map: u64,
        node: u64,
        state: String,
    },
    MapLink {
        map: u64,
        from: u64,
        to: u64,
        label: String,
        refs: Vec<u64>,
        #[serde(default)]
        to_map: Option<u64>,
    },
    MapRef {
        map: u64,
        node: u64,
        entries: Vec<u64>,
    },
    MapClose {
        map: u64,
    },
}

/// Full stored journal entry matching `harness_memory_journal::journal::Entry` JSON shape.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FullEntry {
    pub id: i64,
    pub created_at: i64,
    pub created: String,
    pub category: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default = "default_salience")]
    pub salience: String,
    pub body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feature: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_artifact: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub flags: Vec<FullFlagState>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<FullLink>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub proofs: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocked_by: Vec<i64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocker_dropped: Vec<i64>,
}

fn default_salience() -> String {
    "medium".to_string()
}

fn default_open() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FullFlagState {
    pub flag: String,
    #[serde(default = "default_open")]
    pub open: bool,
    pub set_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closed_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closed_by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolution: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FullLink {
    pub kind: String,
    #[serde(default = "default_out_dir")]
    pub dir: String,
    pub id: i64,
}

fn default_out_dir() -> String {
    "out".to_string()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredEntry {
    pub id: i64,
    pub created_at: i64,
    pub category: String,
    pub body: String,
    pub sha256: String,
    pub salience: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feature: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_artifact: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub flags: Vec<FullFlagState>,
    #[serde(default)]
    pub proofs: Vec<String>,
}

/// Matches `harness_memory_journal::mindmap::MapSummary` JSON shape.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FullMapSummary {
    pub id: i64,
    pub title: String,
    pub owner_nick: String,
    #[serde(default)]
    pub owner_host: Option<String>,
    pub state: String,
    pub shared: bool,
    pub layout: String,
    pub direction: String,
    #[serde(rename = "node_count")]
    pub nodes: i64,
    pub open_nodes: i64,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FullMapNode {
    pub id: i64,
    pub parent: Option<i64>,
    pub kind: String,
    pub text: String,
    pub state: String,
    #[serde(default)]
    pub refs: Vec<i64>,
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FullMapEdge {
    pub id: i64,
    pub from: i64,
    pub to: i64,
    pub label: String,
    #[serde(default)]
    pub refs: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FullChain {
    pub id: i64,
    pub name: String,
    pub entries: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrossLink {
    pub from_map: i64,
    pub from_node: i64,
    pub to_map: i64,
    pub to_node: i64,
    pub label: String,
}

/// Matches `harness_memory_journal::mindmap::Map` JSON shape.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FullMap {
    #[serde(flatten)]
    pub summary: FullMapSummary,
    pub root: i64,
    pub nodes: Vec<FullMapNode>,
    pub edges: Vec<FullMapEdge>,
    #[serde(default)]
    pub chains: Vec<FullChain>,
    #[serde(default)]
    pub links: Vec<CrossLink>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DashboardData {
    pub entries: Vec<FullEntry>,
    pub maps: Vec<FullMap>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CounterKind {
    Entry,
    Map,
    Node,
    Edge,
    CrossLink,
}

impl CounterKind {
    pub fn as_str(self) -> &'static str {
        match self {
            CounterKind::Entry => "entry",
            CounterKind::Map => "map",
            CounterKind::Node => "node",
            CounterKind::Edge => "edge",
            CounterKind::CrossLink => "xlink",
        }
    }
}

/// Raw wire-level adapter trait. Implement [`StorageBackend`] + [`Engine`] unless custom wire
/// dispatch is needed.
pub trait JournalAdapter {
    fn handle(&mut self, req: Request) -> Result<Value, String>;
}

/// Storage & native index primitives implemented by PostgreSQL, Neo4j 5, or custom database
/// adapters. [`Engine`] layers all journal/map domain rules on top.
pub trait StorageBackend {
    fn connect(&mut self, config: &AdapterConfig) -> Result<(), String>;
    fn has_project(&mut self, project: &str) -> Result<bool, String>;
    fn version(&mut self, project: &str) -> Result<String, String>;
    fn bump_version(&mut self, project: &str) -> Result<(), String>;
    fn next_id(&mut self, project: &str, kind: CounterKind) -> Result<i64, String>;
    fn ensure_min_id(&mut self, project: &str, kind: CounterKind, min_id: i64) -> Result<(), String>;

    fn put_entry(&mut self, project: &str, entry: &StoredEntry) -> Result<(), String>;
    fn get_entry(&mut self, project: &str, id: i64) -> Result<Option<StoredEntry>, String>;
    fn all_entries(&mut self, project: &str) -> Result<Vec<StoredEntry>, String>;
    fn find_dedup(&mut self, project: &str, sha256: &str, category: &str, since_secs: i64) -> Result<Option<i64>, String>;

    fn put_link(&mut self, project: &str, from_id: i64, to_id: i64, kind: &str) -> Result<bool, String>;
    fn remove_link(&mut self, project: &str, from_id: i64, to_id: i64, kind: &str) -> Result<bool, String>;
    /// Returns `(kind, dir, other_id)` where `dir` is `"out"` or `"in"`.
    fn links_of(&mut self, project: &str, id: i64) -> Result<Vec<(String, String, i64)>, String>;

    fn put_subjects(&mut self, project: &str, entry_id: i64, subjects: &[(String, String)]) -> Result<(), String>;
    fn subject_entries(&mut self, project: &str, subject: &str) -> Result<Vec<i64>, String>;
    fn entry_subjects(&mut self, project: &str, entry_id: i64) -> Result<Vec<String>, String>;
    fn entry_count(&mut self, project: &str) -> Result<usize, String>;

    /// Native database lexical / full-text BM25 search returning `(entry_id, score)` best-first.
    fn search_lexical(&mut self, project: &str, query: &str, limit: usize) -> Result<Vec<(i64, f64)>, String>;

    fn put_map(&mut self, project: &str, map: &FullMap) -> Result<(), String>;
    fn get_map(&mut self, project: &str, id: i64) -> Result<Option<FullMap>, String>;
    fn all_maps(&mut self, project: &str) -> Result<Vec<FullMap>, String>;
    fn set_node_member(&mut self, project: &str, node_id: i64, member: &str) -> Result<bool, String>;

    fn put_cross_link(&mut self, project: &str, link: &CrossLink) -> Result<i64, String>;
    fn cross_links_of_map(&mut self, project: &str, map_id: i64) -> Result<Vec<CrossLink>, String>;

    fn retire_project(&mut self, project: &str, why: &str) -> Result<Option<String>, String>;
}

// ---------------------------------------------------------------------------
// Pure domain helpers (shared across all adapters)
// ---------------------------------------------------------------------------

pub fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub fn sha256_hex(text: &str) -> String {
    Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// Howard Hinnant civil-from-days UTC formatter (`YYYY-MM-DDTHH:MM:SSZ`), matching `chrono` UTC.
pub fn rfc3339(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let hour = rem / 3_600;
    let minute = (rem % 3_600) / 60;
    let second = rem % 60;

    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let mut y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    if m <= 2 {
        y += 1;
    }
    format!("{y:04}-{m:02}-{d:02}T{hour:02}:{minute:02}:{second:02}Z")
}

pub fn closable(flag: &str) -> bool {
    !MARKS.contains(&flag)
}

pub fn normalize_label(raw: &str) -> Option<String> {
    let s = raw.trim();
    let s = s.strip_prefix('#').unwrap_or(s).trim().to_lowercase();
    let s: String = s.split_whitespace().collect::<Vec<_>>().join("-");
    (!s.is_empty()).then_some(s)
}

pub fn normalize_tags<S: AsRef<str>>(raw: &[S]) -> Vec<String> {
    let mut seen = HashSet::new();
    raw.iter()
        .filter_map(|t| normalize_label(t.as_ref()))
        .filter(|t| seen.insert(t.clone()))
        .collect()
}

pub fn normalize_flags<S: AsRef<str>>(raw: &[S]) -> Result<Vec<String>, String> {
    let mut wanted = HashSet::new();
    for f in raw {
        let f = f.as_ref().trim().trim_start_matches('#').to_lowercase();
        if !FLAGS.contains(&f.as_str()) {
            return Err(format!("unknown flag `{f}`: one of {}", FLAGS.join(", ")));
        }
        wanted.insert(f);
    }
    Ok(FLAGS.iter().filter(|f| wanted.contains(**f)).map(|f| f.to_string()).collect())
}

pub fn normalize_salience(raw: Option<&str>) -> Result<String, String> {
    match raw.map(|s| s.trim().to_lowercase()).as_deref() {
        None | Some("") => Ok("medium".into()),
        Some(s @ ("high" | "medium" | "low")) => Ok(s.into()),
        Some(other) => Err(format!("salience must be high, medium or low, not `{other}`")),
    }
}

pub fn excerpt(body: &str) -> String {
    let flat = body.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() > 160 {
        format!("{}…", flat.chars().take(160).collect::<String>())
    } else {
        flat
    }
}

pub fn title(body: &str) -> String {
    let flat = body.split_whitespace().collect::<Vec<_>>().join(" ");
    let sentence = flat.find(". ").map_or(flat.as_str(), |end| &flat[..end]);
    if sentence.chars().count() > TITLE_CHARS {
        format!("{}…", sentence.chars().take(TITLE_CHARS).collect::<String>())
    } else {
        sentence.to_string()
    }
}

pub fn parse_refs(body: &str) -> Vec<(i64, &'static str)> {
    const MARK: &str = "journal#";
    let lower = body.to_lowercase();
    let mut out: Vec<(i64, &'static str)> = Vec::new();
    let mut from = 0;
    while let Some(at) = lower[from..].find(MARK).map(|i| from + i) {
        let clause_start = lower[..at].rfind(['.', ';', '\n', '(']).map_or(0, |i| i + 1);
        let before: Vec<&str> = lower[clause_start..at]
            .split_whitespace()
            .rev()
            .take(3)
            .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()))
            .collect();
        let said = |verbs: &[&str]| before.iter().any(|w| verbs.contains(w));
        let kind = if said(&["replaces", "supersedes", "corrects", "reverses"]) {
            "replaces"
        } else if said(&["fixes"]) {
            "fixes"
        } else if said(&["implements"]) {
            "implements"
        } else if said(&["verifies"]) {
            "verifies"
        } else {
            "cites"
        };
        let bytes = lower.as_bytes();
        let mut i = at + MARK.len();
        loop {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            if let Ok(id) = lower[start..i].parse::<i64>()
                && !out.iter().any(|(o, k)| *o == id && *k == kind)
            {
                out.push((id, kind));
            }
            let mut j = i;
            while j < bytes.len() && matches!(bytes[j], b'/' | b',' | b' ') {
                j += 1;
            }
            if lower[j..].starts_with("and ") {
                j += 4;
            }
            if lower[j..].starts_with(MARK) {
                j += MARK.len() - 1;
            }
            if j < bytes.len() && bytes[j] == b'#' && bytes.get(j + 1).is_some_and(u8::is_ascii_digit) {
                i = j + 1;
            } else {
                break;
            }
        }
        from = i.max(at + MARK.len());
    }
    out
}

pub fn subjects(body: &str) -> Vec<(String, String)> {
    const FOLDERS: [&str; 9] =
        ["crates/", "docs/", "tools/", "scripts/", "deploy/", "static/", "templates/", ".harness/", ".github/"];
    let mut out: Vec<(String, String)> = Vec::new();
    for raw in body.split(|c: char| c.is_whitespace() || "()[]{}<>,;'\"`|".contains(c)) {
        let token = raw.trim_end_matches(['.', ':', '!', '?']);
        let token = token.split(':').next().unwrap_or(token).trim_end_matches(['.', '/']);
        let kind = if FOLDERS.iter().any(|f| token.starts_with(f)) && token.len() > 8 {
            "path"
        } else if token.split_once('-').is_some_and(|(p, n)| {
            ["CON", "INV", "IF", "P", "W"].contains(&p) && !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())
        }) {
            "spec"
        } else if (7..=40).contains(&token.len())
            && token.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            && token.bytes().any(|b| b.is_ascii_digit())
            && token.bytes().any(|b| b.is_ascii_alphabetic())
        {
            "commit"
        } else {
            continue;
        };
        if !out.iter().any(|(s, _)| s == token) {
            out.push((token.to_string(), kind.to_string()));
        }
    }
    out
}

pub fn rrf_lists(lists: &[(&[(i64, f64)], f64)]) -> Vec<(i64, f64)> {
    let mut scores: HashMap<i64, f64> = HashMap::new();
    for (list, weight) in lists {
        for (rank, (id, _)) in list.iter().enumerate() {
            *scores.entry(*id).or_default() += weight / (RRF_K + rank as f64 + 1.0);
        }
    }
    let mut out: Vec<(i64, f64)> = scores.into_iter().collect();
    out.sort_by(|x, y| y.1.partial_cmp(&x.1).unwrap_or(std::cmp::Ordering::Equal).then(y.0.cmp(&x.0)));
    out
}

/// Tokenize a query into safe alphanumeric words for lexical / Lucene / SQL fallback queries.
pub fn query_terms(query: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    query
        .split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-')
        .map(|w| w.trim_matches(['-', '_']).to_lowercase())
        .filter(|w| w.chars().count() >= 2 && seen.insert(w.clone()))
        .collect()
}

/// Escapes special Lucene characters and builds an `OR` query string for Neo4j fulltext `queryNodes`.
pub fn lucene_or_query(query: &str) -> Option<String> {
    let terms = query_terms(query);
    if terms.is_empty() {
        return None;
    }
    let escaped: Vec<String> = terms
        .into_iter()
        .map(|t| {
            let mut s = String::with_capacity(t.len() + 4);
            for c in t.chars() {
                if "+-&|!(){}[]^\"~*?:\\/".contains(c) {
                    s.push('\\');
                }
                s.push(c);
            }
            s
        })
        .collect();
    Some(escaped.join(" OR "))
}

/// Lightweight BM25-like lexical scorer used as a fallback or in-memory/file backend scorer.
pub fn score_text_lexical(query: &str, body: &str, category: &str, tags: &[String], feature: Option<&str>) -> f64 {
    let terms = query_terms(query);
    if terms.is_empty() {
        return 0.0;
    }
    let hay_body = body.to_lowercase();
    let hay_cat = category.to_lowercase();
    let hay_tags = tags.join(" ").to_lowercase();
    let hay_feat = feature.unwrap_or_default().to_lowercase();
    let mut score = 0.0;
    for term in &terms {
        let mut tf = 0usize;
        let mut from = 0;
        while let Some(pos) = hay_body[from..].find(term.as_str()) {
            tf += 1;
            from += pos + term.len().max(1);
        }
        if hay_tags.contains(term.as_str()) {
            tf += 2;
        }
        if hay_cat == *term || hay_feat.contains(term.as_str()) {
            tf += 2;
        }
        if tf > 0 {
            let k1 = 1.2;
            let tf_f = tf as f64;
            score += (tf_f * (k1 + 1.0)) / (tf_f + k1);
        }
    }
    score
}

// ---------------------------------------------------------------------------
// Shared Domain Engine
// ---------------------------------------------------------------------------

pub struct Engine<B: StorageBackend> {
    pub backend: B,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CloseMode {
    Checked,
    Abandon,
}

impl<B: StorageBackend> Engine<B> {
    pub fn new(backend: B) -> Self {
        Engine { backend }
    }

    fn sorted_links(&mut self, project: &str, id: i64) -> Result<Vec<FullLink>, String> {
        let raw = self.backend.links_of(project, id)?;
        let mut links: Vec<FullLink> = raw
            .into_iter()
            .map(|(kind, dir, other)| FullLink { kind, dir, id: other })
            .collect();
        let rank = |l: &FullLink| match (l.kind.as_str(), l.dir.as_str()) {
            ("replaces", "in") => 0,
            ("replaces", _) => 1,
            ("fixes", _) => 2,
            _ => 3,
        };
        links.sort_by(|a, b| (rank(a), a.dir.as_str(), a.id).cmp(&(rank(b), b.dir.as_str(), b.id)));
        links.dedup();
        Ok(links)
    }

    fn open_work_items(entry: &StoredEntry) -> Vec<String> {
        entry
            .flags
            .iter()
            .filter(|f| f.open && closable(&f.flag))
            .map(|f| f.flag.clone())
            .collect()
    }

    fn blockers_of(&mut self, project: &str, id: i64) -> Result<Vec<i64>, String> {
        Ok(self
            .backend
            .links_of(project, id)?
            .into_iter()
            .filter_map(|(k, dir, other)| (k == BLOCKED_BY && dir == "out").then_some(other))
            .collect())
    }

    fn open_blockers(&mut self, project: &str, id: i64) -> Result<Vec<i64>, String> {
        let mut out = Vec::new();
        for b in self.blockers_of(project, id)? {
            if let Some(e) = self.backend.get_entry(project, b)?
                && !Self::open_work_items(&e).is_empty()
            {
                out.push(b);
            }
        }
        out.sort_unstable();
        out.dedup();
        Ok(out)
    }

    fn dropped_blockers(&mut self, project: &str, id: i64) -> Result<Vec<i64>, String> {
        let Some(me) = self.backend.get_entry(project, id)? else { return Ok(Vec::new()) };
        if Self::open_work_items(&me).is_empty() {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        for b in self.blockers_of(project, id)? {
            if let Some(be) = self.backend.get_entry(project, b)? {
                let abandoned = be
                    .flags
                    .iter()
                    .any(|f| !f.open && f.resolution.as_deref().is_some_and(|r| r.starts_with(ABANDONED)));
                if abandoned && Self::open_work_items(&be).is_empty() {
                    out.push(b);
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        Ok(out)
    }

    fn hydrate_entry(&mut self, project: &str, mut s: StoredEntry) -> Result<FullEntry, String> {
        s.flags.sort_by_key(|f| FLAGS.iter().position(|k| *k == f.flag).unwrap_or(99));
        let links = self.sorted_links(project, s.id)?;
        let blocked_by = self.open_blockers(project, s.id)?;
        let blocker_dropped = self.dropped_blockers(project, s.id)?;
        Ok(FullEntry {
            id: s.id,
            created_at: s.created_at,
            created: rfc3339(s.created_at),
            category: s.category,
            tags: s.tags,
            salience: s.salience,
            body: s.body,
            agent: s.agent,
            agent_id: s.agent_id,
            session_id: s.session_id,
            feature: s.feature,
            source_artifact: s.source_artifact,
            member: s.member,
            flags: s.flags,
            links,
            proofs: s.proofs,
            blocked_by,
            blocker_dropped,
        })
    }

    fn to_record(e: FullEntry, with_proofs: bool) -> WireJournalRecord {
        let open = e.flags.iter().any(|f| f.open && closable(&f.flag));
        WireJournalRecord {
            id: e.id as u64,
            created: e.created,
            category: e.category,
            tags: e.tags,
            body: e.body,
            flags: e.flags.into_iter().map(|f| f.flag).collect(),
            blocked_by: e.blocked_by.into_iter().map(|i| i as u64).collect(),
            blocker_dropped: e.blocker_dropped.into_iter().map(|i| i as u64).collect(),
            open,
            proofs: if with_proofs { e.proofs } else { Vec::new() },
            member: e.member,
        }
    }

    fn build_map_data(&mut self, project: &str, mut map: FullMap) -> Result<WireMapData, String> {
        map.links = self.backend.cross_links_of_map(project, map.summary.id)?;
        Ok(WireMapData {
            id: map.summary.id as u64,
            title: map.summary.title,
            kind: if map.summary.layout == "flowchart" { "flowchart".into() } else { "mindmap".into() },
            direction: map.summary.direction,
            root: map.root as u64,
            nodes: map
                .nodes
                .into_iter()
                .map(|n| WireMapNode {
                    id: n.id as u64,
                    parent: n.parent.map(|p| p as u64),
                    kind: n.kind,
                    text: n.text,
                    state: n.state,
                    refs: n.refs.into_iter().map(|r| r as u64).collect(),
                    member: n.member,
                })
                .collect(),
            edges: map
                .edges
                .into_iter()
                .map(|e| WireMapEdge {
                    from: e.from as u64,
                    to: e.to as u64,
                    label: e.label,
                    refs: e.refs.into_iter().map(|r| r as u64).collect(),
                })
                .collect(),
            links: map
                .links
                .into_iter()
                .map(|l| WireMapCrossLink {
                    from_map: l.from_map as u64,
                    from_node: l.from_node as u64,
                    to_map: l.to_map as u64,
                    to_node: l.to_node as u64,
                    label: l.label,
                })
                .collect(),
        })
    }

    fn check_blocker(&mut self, project: &str, id: i64, blocker: i64) -> Result<(), String> {
        if id == blocker {
            return Err("an entry cannot block itself".into());
        }
        let Some(target) = self.backend.get_entry(project, blocker)? else {
            return Err(format!("blocker entry #{blocker} does not exist"));
        };
        if Self::open_work_items(&target).is_empty()
            && !target.flags.iter().any(|f| closable(&f.flag))
        {
            return Err(format!("entry #{blocker} has no work item, so it cannot block #{id}"));
        }
        // Cycle detection along blocked_by edges from `blocker`.
        let mut seen = HashSet::from([blocker]);
        let mut queue = VecDeque::from([blocker]);
        while let Some(at) = queue.pop_front() {
            for next in self.blockers_of(project, at)? {
                if next == id {
                    return Err(format!("blocking #{id} on #{blocker} would make a cycle"));
                }
                if seen.insert(next) {
                    queue.push_back(next);
                }
            }
        }
        Ok(())
    }

    fn add_entry(&mut self, project: &str, owner: &str, input: WireJournalEntry) -> Result<WireJournalRecord, String> {
        let body = input.body.trim().to_string();
        if body.is_empty() {
            return Err("the entry is empty".into());
        }
        if body.chars().count() > MAX_BODY_CHARS {
            return Err(format!("the entry is longer than {MAX_BODY_CHARS} characters"));
        }
        let mut flags = normalize_flags(&input.flags)?;
        let category = normalize_label(&input.category)
            .or_else(|| flags.first().map(|f| if f == "bugreport" { "bug".to_string() } else { f.clone() }))
            .ok_or_else(|| "a category is required".to_string())?;
        if category == "finding" && !flags.iter().any(|f| f == "finding") {
            flags = normalize_flags(&[flags, vec!["finding".to_string()]].concat())?;
        }
        let tags = normalize_tags(&input.tags);
        if tags.is_empty() {
            return Err("at least one tag is required".into());
        }
        let salience = normalize_salience(input.salience.as_deref())?;
        let now = now_secs();
        let sha = sha256_hex(&body);

        if let Some(blocker) = input.blocked_by {
            if !flags.iter().any(|f| closable(f)) {
                return Err("this entry has nothing open to close, so nothing can block it: give it a work item such as todo".into());
            }
            self.check_blocker(project, -1, blocker as i64)?;
        }

        if let Some(existing_id) = self.backend.find_dedup(project, &sha, &category, now - DEDUP_WINDOW_SECS)?
            && let Some(mut existing) = self.backend.get_entry(project, existing_id)?
        {
            for t in tags {
                if !existing.tags.contains(&t) {
                    existing.tags.push(t);
                }
            }
            for f in flags {
                if !existing.flags.iter().any(|ef| ef.flag == f) {
                    existing.flags.push(FullFlagState {
                        flag: f,
                        open: true,
                        set_at: now,
                        closed_at: None,
                        closed_by: None,
                        resolution: None,
                    });
                }
            }
            for p in input.proofs {
                if !existing.proofs.contains(&p) {
                    existing.proofs.push(p);
                }
            }
            self.backend.put_entry(project, &existing)?;
            if let Some(blocker) = input.blocked_by {
                self.check_blocker(project, existing_id, blocker as i64)?;
                self.backend.put_link(project, existing_id, blocker as i64, BLOCKED_BY)?;
            }
            self.backend.bump_version(project)?;
            let full = self.hydrate_entry(project, existing)?;
            return Ok(Self::to_record(full, false));
        }

        let id = self.backend.next_id(project, CounterKind::Entry)?;
        let stored = StoredEntry {
            id,
            created_at: now,
            category,
            body: body.clone(),
            sha256: sha,
            salience,
            agent: (!owner.is_empty()).then(|| owner.to_string()),
            agent_id: None,
            session_id: None,
            feature: input.feature.filter(|s| !s.trim().is_empty()),
            source_artifact: None,
            member: None,
            tags,
            flags: flags
                .into_iter()
                .map(|flag| FullFlagState {
                    flag,
                    open: true,
                    set_at: now,
                    closed_at: None,
                    closed_by: None,
                    resolution: None,
                })
                .collect(),
            proofs: input.proofs,
        };
        self.backend.put_entry(project, &stored)?;
        let subs = subjects(&body);
        self.backend.put_subjects(project, id, &subs)?;
        for (to, kind) in parse_refs(&body) {
            if to != id && self.backend.get_entry(project, to)?.is_some() {
                self.backend.put_link(project, id, to, kind)?;
            }
        }
        if let Some(blocker) = input.blocked_by {
            self.backend.put_link(project, id, blocker as i64, BLOCKED_BY)?;
        }
        self.backend.bump_version(project)?;
        let full = self.hydrate_entry(project, stored)?;
        Ok(Self::to_record(full, false))
    }

    fn is_todo(&mut self, project: &str, id: i64) -> Result<bool, String> {
        Ok(self
            .backend
            .get_entry(project, id)?
            .is_some_and(|e| e.flags.iter().any(|f| f.flag == "todo")))
    }

    fn has_open_flag(&mut self, project: &str, id: i64, flag: &str) -> Result<bool, String> {
        Ok(self
            .backend
            .get_entry(project, id)?
            .is_some_and(|e| e.flags.iter().any(|f| f.flag == flag && f.open)))
    }

    fn branch_root(&mut self, project: &str, id: i64) -> Result<Option<i64>, String> {
        let mut seen = vec![id];
        let mut queue = VecDeque::from([id]);
        while let Some(at) = queue.pop_front() {
            if self.is_todo(project, at)? {
                return Ok(Some(at));
            }
            let mut parents: Vec<i64> = self
                .backend
                .links_of(project, at)?
                .into_iter()
                .filter_map(|(k, dir, other)| (dir == "out" && STRUCTURAL.contains(&k.as_str())).then_some(other))
                .collect();
            parents.sort_by(|a, b| b.cmp(a));
            for p in parents {
                if !seen.contains(&p) && seen.len() < BRANCH_LIMIT {
                    seen.push(p);
                    queue.push_back(p);
                }
            }
        }
        Ok(None)
    }

    fn branch_ids(&mut self, project: &str, root: i64) -> Result<Vec<i64>, String> {
        let mut seen = vec![root];
        let mut queue = VecDeque::from([root]);
        while let Some(at) = queue.pop_front() {
            let mut children: Vec<i64> = self
                .backend
                .links_of(project, at)?
                .into_iter()
                .filter_map(|(k, dir, other)| (dir == "in" && STRUCTURAL.contains(&k.as_str())).then_some(other))
                .collect();
            children.sort_unstable();
            for c in children {
                if seen.contains(&c) || seen.len() >= BRANCH_LIMIT || self.is_todo(project, c)? {
                    continue;
                }
                if self.branch_root(project, c)? == Some(root) {
                    seen.push(c);
                    queue.push_back(c);
                }
            }
        }
        Ok(seen)
    }

    fn evidence_gap(&mut self, project: &str, id: i64) -> Result<Option<String>, String> {
        let Some(entry) = self.backend.get_entry(project, id)? else {
            return Ok(Some(format!("no entry #{id}")));
        };
        if entry.flags.iter().any(|f| f.flag == "deprecated" && f.open) {
            return Ok(Some(format!("#{id} is deprecated")));
        }
        let mut text = entry.body.to_lowercase();
        for (ref_id, _) in parse_refs(&entry.body) {
            text = text.replace(&format!("journal#{ref_id}"), "").replace(&format!("#{ref_id}"), "");
        }
        let said = text.split_whitespace().collect::<Vec<_>>().join(" ").chars().count();
        if said < MIN_EVIDENCE_CHARS {
            return Ok(Some(format!(
                "#{id} says too little ({said} characters besides its references; {MIN_EVIDENCE_CHARS} at least)"
            )));
        }
        if entry.proofs.is_empty() {
            return Ok(Some(format!("#{id} points at no proof, and this project is evidence-first")));
        }
        Ok(None)
    }

    fn proof_of(&mut self, project: &str, id: i64) -> Result<Result<i64, String>, String> {
        let mut candidates: Vec<i64> = self
            .backend
            .links_of(project, id)?
            .into_iter()
            .filter_map(|(k, dir, other)| (dir == "in" && k == "verifies" && other != id).then_some(other))
            .collect();
        candidates.sort_unstable();
        let mut gaps = Vec::new();
        for c in candidates {
            if !self.has_open_flag(project, c, "verified")? {
                continue;
            }
            match self.evidence_gap(project, c)? {
                None => return Ok(Ok(c)),
                Some(g) => gaps.push(g),
            }
        }
        Ok(Err(gaps.join("; ")))
    }

    fn branch_evidence(&mut self, project: &str, root: i64, members: &[i64]) -> Result<Option<i64>, String> {
        for &e in members {
            if e != root && self.has_open_flag(project, e, "verified")? && self.evidence_gap(project, e)?.is_none() {
                return Ok(Some(e));
            }
        }
        for &m in members {
            let mut verifiers: Vec<i64> = self
                .backend
                .links_of(project, m)?
                .into_iter()
                .filter_map(|(k, dir, other)| (dir == "in" && k == "verifies").then_some(other))
                .collect();
            verifiers.sort_unstable();
            for e in verifiers {
                if e != root && self.has_open_flag(project, e, "verified")? && self.evidence_gap(project, e)?.is_none() {
                    return Ok(Some(e));
                }
            }
        }
        Ok(None)
    }

    fn close_entry(
        &mut self,
        project: &str,
        owner: &str,
        id: i64,
        flags: &[String],
        resolution: Option<&str>,
        mode: CloseMode,
    ) -> Result<Vec<String>, String> {
        let named = normalize_flags(flags)?;
        if let Some(f) = named.iter().find(|f| !closable(f)) {
            return Err(format!("`{f}` is a mark, not a work item: unmark it instead"));
        }
        let Some(mut entry) = self.backend.get_entry(project, id)? else {
            return Err(format!("no entry {id}"));
        };
        let open = Self::open_work_items(&entry);
        let targets: Vec<String> = if named.is_empty() { open.clone() } else { named };
        if let Some(f) = targets.iter().find(|f| !open.contains(f)) {
            return Err(format!("entry {id} has no open `{f}`"));
        }
        if targets.is_empty() {
            return Err(format!("entry {id} has nothing open to close"));
        }

        let mut res = resolution.map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
        if targets.iter().any(|f| f == "unverified") {
            match mode {
                CloseMode::Checked => {
                    let v = self
                        .proof_of(project, id)?
                        .map_err(|gaps| format!("#{id} stays unverified: {}", if gaps.is_empty() { "no entry verifies it" } else { &gaps }))?;
                    if res.is_none() {
                        res = Some(format!("verified: journal#{v}"));
                    }
                }
                CloseMode::Abandon => {
                    if res.is_none() {
                        return Err("--abandon needs a resolution saying why".into());
                    }
                }
            }
        }

        let mut also = Vec::new();
        if targets.iter().any(|f| f == "todo") {
            let branch = self.branch_ids(project, id)?;
            match mode {
                CloseMode::Checked => {
                    let Some(v) = self.branch_evidence(project, id, &branch)? else {
                        return Err(format!(
                            "todo {id} cannot close yet: its branch has no entry flagged --verified carrying proof and {MIN_EVIDENCE_CHARS}+ characters of evidence"
                        ));
                    };
                    if res.is_none() {
                        res = Some(format!("verified: journal#{v}"));
                    }
                }
                CloseMode::Abandon => {
                    if res.is_none() {
                        return Err("--abandon needs a resolution saying why the work was dropped".into());
                    }
                }
            }
            also = branch.into_iter().filter(|e| *e != id).collect();
        }

        if mode == CloseMode::Checked {
            for e in std::iter::once(id).chain(also.iter().copied()) {
                let waiting = self.open_blockers(project, e)?;
                if !waiting.is_empty() {
                    let names = waiting.iter().map(|b| format!("#{b}")).collect::<Vec<_>>().join(", ");
                    return Err(format!("entry {e} cannot close yet: blocked by {names}, not closed"));
                }
            }
        }

        if mode == CloseMode::Abandon && !res.as_deref().is_some_and(|r| r.starts_with(ABANDONED)) {
            let Some(why) = res.take() else {
                return Err("--abandon needs a resolution saying why the work was dropped".into());
            };
            res = Some(format!("{ABANDONED} {why}"));
        }

        let now = now_secs();
        let by = (!owner.is_empty()).then(|| owner.to_string());
        let mut closed = Vec::new();
        for f in &mut entry.flags {
            if targets.contains(&f.flag) && f.open {
                f.open = false;
                f.closed_at = Some(now);
                f.closed_by = by.clone();
                f.resolution = res.clone();
                closed.push(f.flag.clone());
            }
        }
        self.backend.put_entry(project, &entry)?;

        for other_id in also {
            let Some(mut other) = self.backend.get_entry(project, other_id)? else { continue };
            let mut changed = false;
            for f in &mut other.flags {
                if !f.open || !closable(&f.flag) {
                    continue;
                }
                if f.flag == "unverified" && mode == CloseMode::Checked && self.proof_of(project, other_id)?.is_err() {
                    continue;
                }
                f.open = false;
                f.closed_at = Some(now);
                f.closed_by = by.clone();
                f.resolution = res.clone();
                closed.push(format!("#{other_id} {}", f.flag));
                changed = true;
            }
            if changed {
                self.backend.put_entry(project, &other)?;
            }
        }
        self.backend.bump_version(project)?;
        Ok(closed)
    }

    fn released_by(&mut self, project: &str, id: i64) -> Result<Vec<i64>, String> {
        let closing = if self.is_todo(project, id)? { self.branch_ids(project, id)? } else { vec![id] };
        let mut released = Vec::new();
        for closed in closing {
            let mut waiting: Vec<i64> = self
                .backend
                .links_of(project, closed)?
                .into_iter()
                .filter_map(|(k, dir, other)| (dir == "in" && k == BLOCKED_BY).then_some(other))
                .collect();
            waiting.sort_unstable();
            for e in waiting {
                if !released.contains(&e)
                    && let Some(entry) = self.backend.get_entry(project, e)?
                    && !Self::open_work_items(&entry).is_empty()
                    && self.open_blockers(project, e)?.is_empty()
                {
                    released.push(e);
                }
            }
        }
        Ok(released)
    }

    #[allow(clippy::too_many_arguments)]
    fn filter_entries(
        &mut self,
        project: &str,
        category: Option<&str>,
        tags: &[String],
        flags: &[String],
        open: Option<bool>,
        feature: Option<&str>,
        not_blocked: bool,
    ) -> Result<Vec<FullEntry>, String> {
        let cat = category.and_then(normalize_label);
        let norm_tags = normalize_tags(tags);
        let norm_flags = normalize_flags(flags)?;
        let mut all = self.backend.all_entries(project)?;
        all.sort_by(|a, b| b.created_at.cmp(&a.created_at).then(b.id.cmp(&a.id)));
        let mut out = Vec::new();
        for e in all {
            if let Some(ref c) = cat
                && &e.category != c
            {
                continue;
            }
            if let Some(feat) = feature
                && e.feature.as_deref() != Some(feat)
            {
                continue;
            }
            if !norm_tags.is_empty() && !e.tags.iter().any(|t| norm_tags.contains(t)) {
                continue;
            }
            if !norm_flags.is_empty() || open.is_some() {
                let matched = e.flags.iter().any(|f| {
                    (norm_flags.is_empty() || norm_flags.contains(&f.flag))
                        && match open {
                            Some(true) => f.open,
                            Some(false) => !f.open,
                            None => true,
                        }
                });
                if !matched {
                    continue;
                }
            }
            if not_blocked && !self.open_blockers(project, e.id)?.is_empty() {
                continue;
            }
            out.push(self.hydrate_entry(project, e)?);
        }
        Ok(out)
    }

    fn search_expanded(&mut self, project: &str, query: &str, also: &[String], limit: usize) -> Result<Vec<FullEntry>, String> {
        let mut queries: Vec<(String, f64)> = Vec::new();
        if !query.trim().is_empty() {
            queries.push((query.trim().to_string(), 1.5));
        }
        for a in also.iter().take(MAX_ALSO) {
            let trimmed = a.trim();
            if !trimmed.is_empty() && !queries.iter().any(|(q, _)| q.eq_ignore_ascii_case(trimmed)) {
                queries.push((trimmed.to_string(), 1.0));
            }
        }
        if queries.is_empty() {
            return Ok(Vec::new());
        }
        let fetch_k = (limit * 3).max(30);
        let mut raw_lists: Vec<(Vec<(i64, f64)>, f64)> = Vec::new();
        for (q, weight) in &queries {
            let hits = self.backend.search_lexical(project, q, fetch_k)?;
            if !hits.is_empty() {
                raw_lists.push((hits, *weight));
            }
        }
        let borrowed: Vec<(&[(i64, f64)], f64)> = raw_lists.iter().map(|(v, w)| (v.as_slice(), *w)).collect();
        let fused = rrf_lists(&borrowed);
        let mut non_deprecated = Vec::new();
        let mut deprecated = Vec::new();
        for (id, _) in fused {
            if let Some(stored) = self.backend.get_entry(project, id)? {
                let is_dep = stored.flags.iter().any(|f| f.flag == "deprecated" && f.open);
                let full = self.hydrate_entry(project, stored)?;
                if is_dep {
                    deprecated.push(full);
                } else {
                    non_deprecated.push(full);
                }
            }
        }
        non_deprecated.extend(deprecated);
        non_deprecated.truncate(limit);
        Ok(non_deprecated)
    }

    fn mentions_of(&mut self, project: &str, id: i64, skip: &HashSet<i64>) -> Result<Vec<(i64, String)>, String> {
        let total = self.backend.entry_count(project)?.max(1) as f64;
        let cap = ((total * 0.01).ceil() as usize).max(2);
        let subs = self.backend.entry_subjects(project, id)?;
        let mut score: HashMap<i64, (f64, String)> = HashMap::new();
        for sub in subs {
            let naming = self.backend.subject_entries(project, &sub)?;
            let df = naming.len();
            if !(2..=cap).contains(&df) {
                continue;
            }
            let idf = (total / df as f64).ln();
            for other in naming {
                if other == id || skip.contains(&other) {
                    continue;
                }
                let e = score.entry(other).or_insert((0.0, sub.clone()));
                e.0 += idf;
            }
        }
        let mut ranked: Vec<(i64, (f64, String))> = score.into_iter().collect();
        ranked.sort_by(|a, b| b.1.0.partial_cmp(&a.1.0).unwrap_or(std::cmp::Ordering::Equal).then(b.0.cmp(&a.0)));
        Ok(ranked.into_iter().take(MENTIONS_PER_HIT).map(|(oid, (_, s))| (oid, s)).collect())
    }

    fn graph_page(&mut self, project: &str, seeds: &[i64], depth: u64, offset: usize, limit: usize) -> Result<Value, String> {
        let place = |id: i64| seeds.iter().position(|s| *s == id);
        let mut told: HashSet<i64> = HashSet::new();
        let mut found: Vec<(i64, String, bool)> = Vec::new();
        let mut frontier: Vec<i64> = seeds.to_vec();
        let mut hop = 0;
        while hop < depth && !frontier.is_empty() {
            let mut layer: BTreeMap<i64, String> = BTreeMap::new();
            for &at in &frontier {
                for link in self.sorted_links(project, at)? {
                    let other = link.id;
                    let earlier_seed = place(other).is_some_and(|there| hop > 0 || place(at).is_none_or(|here| there < here));
                    if other == at || told.contains(&other) || earlier_seed || self.backend.get_entry(project, other)?.is_none() {
                        continue;
                    }
                    let via = if link.dir == "out" {
                        format!("#{at} {} #{other}", link.kind)
                    } else {
                        format!("#{other} {} #{at}", link.kind)
                    };
                    layer.entry(other).or_insert(via);
                }
            }
            frontier = layer.keys().copied().filter(|id| place(*id).is_none()).collect();
            told.extend(layer.keys().copied());
            for (oid, via) in layer {
                found.push((oid, via, false));
            }
            hop += 1;
        }
        let mut skip: HashSet<i64> = told.iter().copied().chain(seeds.iter().copied()).collect();
        for &seed in seeds {
            for (other, subject) in self.mentions_of(project, seed, &skip)? {
                skip.insert(other);
                found.push((other, format!("#{seed} mentions {subject} as #{other} does (derived)"), true));
            }
        }
        let linked_total = found.len();
        let slice: Vec<(i64, String, bool)> = if limit == 0 {
            found.into_iter().skip(offset).collect()
        } else {
            found.into_iter().skip(offset).take(limit).collect()
        };
        let shown_end = offset.saturating_add(slice.len()).min(linked_total);
        let linked_left = linked_total.saturating_sub(shown_end);
        let next_offset = (linked_left > 0).then_some(shown_end);
        let mut linked = Vec::new();
        for (oid, via, derived) in slice {
            if let Some(entry) = self.backend.get_entry(project, oid)? {
                let mut obj = json!({
                    "id": oid,
                    "title": title(&entry.body),
                    "via": via,
                });
                if derived {
                    obj["derived"] = json!(true);
                }
                linked.push(obj);
            }
        }
        let mut out = json!({
            "linked": linked,
            "linked_total": linked_total,
            "linked_left": linked_left,
        });
        if let Some(next) = next_offset {
            out["next_offset"] = json!(next);
        }
        Ok(out)
    }

    fn related_candidates(&mut self, project: &str, text: &str, exclude: &[u64]) -> Result<Vec<WireRelatedCandidate>, String> {
        let mut skip: HashSet<i64> = exclude.iter().map(|i| *i as i64).collect();
        for &id in exclude {
            for l in self.sorted_links(project, id as i64)? {
                skip.insert(l.id);
            }
        }
        let total = self.backend.entry_count(project)?.max(1) as f64;
        let cap = ((total * 0.01).ceil() as usize).max(2);
        let mut by_subject: HashMap<i64, (f64, String)> = HashMap::new();
        for (sub, _) in subjects(text) {
            let naming = self.backend.subject_entries(project, &sub)?;
            let df = naming.len();
            if df == 0 || df > cap {
                continue;
            }
            let idf = (total / df as f64).ln();
            for other in naming {
                if skip.contains(&other) {
                    continue;
                }
                let e = by_subject.entry(other).or_insert((0.0, sub.clone()));
                if idf > e.0 {
                    e.1 = sub.clone();
                }
                e.0 += idf;
            }
        }
        let mut sub_list: Vec<(i64, f64)> = by_subject.iter().map(|(id, (s, _))| (*id, *s)).collect();
        sub_list.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal).then(b.0.cmp(&a.0)));
        let lex_list: Vec<(i64, f64)> = self
            .backend
            .search_lexical(project, text, 20)?
            .into_iter()
            .filter(|(id, _)| !skip.contains(id))
            .collect();
        let fused = rrf_lists(&[(sub_list.as_slice(), 2.0), (lex_list.as_slice(), 1.0)]);
        let mut out = Vec::new();
        for (id, _) in fused {
            if out.len() >= RELATED_CANDIDATES {
                break;
            }
            let Some(entry) = self.backend.get_entry(project, id)? else { continue };
            if entry.flags.iter().any(|f| f.flag == "deprecated" && f.open) {
                continue;
            }
            let why = match by_subject.get(&id) {
                Some((_, sub)) => format!("names {sub}"),
                None => "words".to_string(),
            };
            out.push(WireRelatedCandidate { id: id as u64, title: title(&entry.body), why });
        }
        Ok(out)
    }

    fn brief(&mut self, project: &str, id: i64) -> Result<Option<Value>, String> {
        let Some(e) = self.backend.get_entry(project, id)? else { return Ok(None) };
        let flags: Vec<String> = e
            .flags
            .iter()
            .map(|f| if f.open { f.flag.clone() } else { format!("{} (closed)", f.flag) })
            .collect();
        let mut obj = json!({
            "id": e.id,
            "created": rfc3339(e.created_at),
            "category": e.category,
            "excerpt": excerpt(&e.body),
        });
        if !flags.is_empty() {
            obj["flags"] = json!(flags);
        }
        Ok(Some(obj))
    }

    fn branch_json(&mut self, project: &str, id: i64) -> Result<Value, String> {
        let Some(root) = self.branch_root(project, id)? else {
            return Err(format!("entry #{id} belongs to no branch"));
        };
        let ids = self.branch_ids(project, root)?;
        let verified = self.branch_evidence(project, root, &ids)?;
        let mut entries = Vec::new();
        for &e in &ids {
            let parent = if e == root {
                None
            } else {
                self.backend
                    .links_of(project, e)?
                    .into_iter()
                    .filter(|(_, dir, to)| dir == "out" && ids.contains(to))
                    .max_by_key(|(_, _, to)| *to)
                    .map(|(k, _, to)| (to, k))
            };
            if let Some(b) = self.brief(project, e)? {
                let mut item = json!({ "entry": b });
                if let Some((p, via)) = parent {
                    item["parent"] = json!(p);
                    item["via"] = json!(via);
                }
                entries.push(item);
            }
        }
        let mut linked_branches = Vec::new();
        let mut seen_roots = HashSet::new();
        for &e in &ids {
            for l in self.sorted_links(project, e)? {
                if ids.contains(&l.id) {
                    continue;
                }
                let Some(other) = self.branch_root(project, l.id)? else { continue };
                if other == root || !seen_roots.insert(other) {
                    continue;
                }
                let via = if l.dir == "out" {
                    format!("#{e} {} #{}", l.kind, l.id)
                } else {
                    format!("#{} {} #{e}", l.id, l.kind)
                };
                if let Some(todo) = self.brief(project, other)? {
                    linked_branches.push(json!({ "root": other, "via": via, "todo": todo }));
                }
            }
        }
        let state = if !self.has_open_flag(project, root, "todo")? {
            "closed"
        } else if verified.is_some() {
            "verified"
        } else {
            "open"
        };
        let mut out = json!({
            "root": root,
            "state": state,
            "entries": entries,
        });
        if let Some(v) = verified {
            out["verified"] = json!(v);
        }
        if !linked_branches.is_empty() {
            out["linked_branches"] = json!(linked_branches);
        }
        Ok(out)
    }

    fn order_map_nodes(root: i64, nodes: &[FullMapNode]) -> Vec<FullMapNode> {
        let mut out = Vec::with_capacity(nodes.len());
        let mut seen = HashSet::new();
        fn visit(at: i64, nodes: &[FullMapNode], seen: &mut HashSet<i64>, out: &mut Vec<FullMapNode>) {
            if !seen.insert(at) {
                return;
            }
            if let Some(n) = nodes.iter().find(|n| n.id == at) {
                out.push(n.clone());
            }
            for child in nodes.iter().filter(|n| n.parent == Some(at)) {
                visit(child.id, nodes, seen, out);
            }
        }
        visit(root, nodes, &mut seen, &mut out);
        for n in nodes {
            if seen.insert(n.id) {
                out.push(n.clone());
            }
        }
        out
    }

    fn refresh_map_summary(map: &mut FullMap, now: i64) {
        map.nodes = Self::order_map_nodes(map.root, &map.nodes);
        map.summary.nodes = map.nodes.len() as i64;
        map.summary.open_nodes = map.nodes.iter().filter(|n| n.state == "open").count() as i64;
        map.summary.updated_at = now;
        if let Some(root_node) = map.nodes.iter().find(|n| n.id == map.root) {
            map.summary.title = root_node.text.clone();
        }
    }

    fn create_map(
        &mut self,
        project: &str,
        owner: &str,
        map_kind: &str,
        title_str: &str,
        direction: Option<&str>,
    ) -> Result<WireMapData, String> {
        let title_trimmed = title_str.trim();
        if title_trimmed.is_empty() || title_trimmed.chars().count() > MAX_TITLE_CHARS {
            return Err("a map title must be 1..=200 characters".into());
        }
        let layout = if map_kind == "flowchart" { "flowchart" } else { "mindmap" };
        let dir = match direction.unwrap_or("right") {
            "down" => "down",
            "right" => "right",
            other => return Err(format!("unknown direction `{other}`: down or right")),
        };
        let now = now_secs();
        let map_id = self.backend.next_id(project, CounterKind::Map)?;
        let root_id = self.backend.next_id(project, CounterKind::Node)?;
        let root_node = FullMapNode {
            id: root_id,
            parent: None,
            kind: "topic".into(),
            text: title_trimmed.to_string(),
            state: "open".into(),
            refs: Vec::new(),
            author: (!owner.is_empty()).then(|| owner.to_string()),
            member: None,
        };
        let map = FullMap {
            summary: FullMapSummary {
                id: map_id,
                title: title_trimmed.to_string(),
                owner_nick: owner.to_string(),
                owner_host: None,
                state: "open".into(),
                shared: true,
                layout: layout.to_string(),
                direction: dir.to_string(),
                nodes: 1,
                open_nodes: 1,
                created_at: now,
                updated_at: now,
            },
            root: root_id,
            nodes: vec![root_node],
            edges: Vec::new(),
            chains: Vec::new(),
            links: Vec::new(),
        };
        self.backend.put_map(project, &map)?;
        self.backend.bump_version(project)?;
        self.build_map_data(project, map)
    }

    fn add_map_node(&mut self, project: &str, owner: &str, map_id: u64, spec: WireNewMapNode) -> Result<WireMapData, String> {
        let Some(mut map) = self.backend.get_map(project, map_id as i64)? else {
            return Err(format!("no map #{map_id}"));
        };
        if map.summary.state != "open" {
            return Err(format!("map #{map_id} is closed"));
        }
        let text = spec.text.trim();
        if text.is_empty() || text.chars().count() > MAX_TEXT_CHARS {
            return Err("node text must be 1..=2000 characters".into());
        }
        let kind = if spec.kind.trim().is_empty() { "note" } else { spec.kind.trim() };
        if map.summary.layout == "flowchart" {
            if !FLOW_KINDS.contains(&kind) {
                return Err(format!("unknown flowchart symbol `{kind}`"));
            }
        } else if kind == "topic" || !NODE_KINDS.contains(&kind) {
            return Err(format!("unknown mind map node kind `{kind}`"));
        }
        for &r in &spec.refs {
            if self.backend.get_entry(project, r as i64)?.is_none() {
                return Err(format!("entry #{r} is not in this project's journal"));
            }
        }
        let parent_id = match spec.parent {
            Some(p) => {
                if !map.nodes.iter().any(|n| n.id == p as i64) {
                    return Err(format!("node #{p} is not in map #{map_id}"));
                }
                p as i64
            }
            None => map.root,
        };
        if let Some(after) = spec.after
            && !map.nodes.iter().any(|n| n.id == after as i64)
        {
            return Err(format!("node #{after} is not in map #{map_id}"));
        }
        let now = now_secs();
        let node_id = self.backend.next_id(project, CounterKind::Node)?;
        let mut refs: Vec<i64> = spec.refs.into_iter().map(|r| r as i64).collect();
        refs.dedup();
        map.nodes.push(FullMapNode {
            id: node_id,
            parent: Some(parent_id),
            kind: kind.to_string(),
            text: text.to_string(),
            state: "open".into(),
            refs,
            author: (!owner.is_empty()).then(|| owner.to_string()),
            member: None,
        });
        if let Some(after) = spec.after {
            let edge_id = self.backend.next_id(project, CounterKind::Edge)?;
            map.edges.push(FullMapEdge {
                id: edge_id,
                from: after as i64,
                to: node_id,
                label: spec.label.trim().to_string(),
                refs: Vec::new(),
            });
        }
        Self::refresh_map_summary(&mut map, now);
        self.backend.put_map(project, &map)?;
        self.backend.bump_version(project)?;
        self.build_map_data(project, map)
    }

    fn export_stream(&mut self, project: &str) -> Result<String, String> {
        let mut all = self.backend.all_entries(project)?;
        all.sort_by(|a, b| b.created_at.cmp(&a.created_at).then(b.id.cmp(&a.id)));
        let total = all.len() as i64;
        let mut out = String::new();
        if total == 0 {
            out.push_str(&json!({"entries": [], "total": 0}).to_string());
            out.push('\n');
        } else {
            for chunk in all.chunks(100) {
                let mut page = Vec::with_capacity(chunk.len());
                for s in chunk {
                    page.push(self.hydrate_entry(project, s.clone())?);
                }
                out.push_str(&json!({"entries": page, "total": total}).to_string());
                out.push('\n');
            }
        }
        let mut maps = self.backend.all_maps(project)?;
        maps.sort_by_key(|m| m.summary.id);
        for mut map in maps {
            map.links = self.backend.cross_links_of_map(project, map.summary.id)?;
            out.push_str(&json!({"map": map}).to_string());
            out.push('\n');
        }
        Ok(out)
    }

    fn import_stream(&mut self, project: &str, text: &str, aside: bool) -> Result<WireImportReport, String> {
        let mut entries: Vec<FullEntry> = Vec::new();
        let mut maps: Vec<FullMap> = Vec::new();
        for doc in serde_json::Deserializer::from_str(text).into_iter::<Value>() {
            let mut doc = doc.map_err(|e| format!("not JSON: {e}"))?;
            if let Some(list) = doc.get_mut("entries").map(Value::take) {
                let parsed: Vec<FullEntry> = serde_json::from_value(list).map_err(|e| format!("an entry: {e}"))?;
                entries.extend(parsed);
            } else if let Some(map_val) = doc.get_mut("map").map(Value::take) {
                let parsed: FullMap = serde_json::from_value(map_val).map_err(|e| format!("a map: {e}"))?;
                maps.push(parsed);
            }
        }
        entries.sort_by_key(|e| e.id);
        entries.dedup_by_key(|e| e.id);

        let mut report = WireImportReport::default();
        if aside {
            report.aside = self.backend.retire_project(project, "aside")?;
        }

        // First validate no conflicting entry ID exists with different body text.
        for e in &entries {
            let sha = sha256_hex(e.body.trim());
            if let Some(existing) = self.backend.get_entry(project, e.id)?
                && existing.sha256 != sha
            {
                return Err(format!("entry {} here says something else; move this journal aside first (--aside)", e.id));
            }
        }

        let mut max_entry_id = 0i64;
        for e in &entries {
            max_entry_id = max_entry_id.max(e.id);
            let sha = sha256_hex(e.body.trim());
            let existed = self.backend.get_entry(project, e.id)?.is_some();
            let stored = StoredEntry {
                id: e.id,
                created_at: e.created_at,
                category: e.category.clone(),
                body: e.body.trim().to_string(),
                sha256: sha,
                salience: e.salience.clone(),
                agent: e.agent.clone(),
                agent_id: e.agent_id.clone(),
                session_id: e.session_id.clone(),
                feature: e.feature.clone(),
                source_artifact: e.source_artifact.clone(),
                member: e.member.clone(),
                tags: e.tags.clone(),
                flags: e
                    .flags
                    .iter()
                    .map(|f| FullFlagState {
                        flag: f.flag.clone(),
                        open: f.closed_at.is_none(),
                        set_at: f.set_at,
                        closed_at: f.closed_at,
                        closed_by: f.closed_by.clone(),
                        resolution: f.resolution.clone(),
                    })
                    .collect(),
                proofs: e.proofs.clone(),
            };
            self.backend.put_entry(project, &stored)?;
            let subs = subjects(&stored.body);
            self.backend.put_subjects(project, e.id, &subs)?;
            if existed {
                report.updated += 1;
            } else {
                report.new += 1;
            }
        }
        if max_entry_id > 0 {
            self.backend.ensure_min_id(project, CounterKind::Entry, max_entry_id)?;
        }

        for e in &entries {
            for link in e.links.iter().filter(|l| l.dir != "in") {
                if self.backend.get_entry(project, link.id)?.is_some() {
                    self.backend.put_link(project, e.id, link.id, &link.kind)?;
                }
            }
        }

        let (mut max_map, mut max_node, mut max_edge) = (0i64, 0i64, 0i64);
        for map in &maps {
            max_map = max_map.max(map.summary.id);
            for n in &map.nodes {
                max_node = max_node.max(n.id);
            }
            for ed in &map.edges {
                max_edge = max_edge.max(ed.id);
            }
            let mut clean = map.clone();
            clean.nodes = Self::order_map_nodes(clean.root, &clean.nodes);
            self.backend.put_map(project, &clean)?;
        }
        if max_map > 0 {
            self.backend.ensure_min_id(project, CounterKind::Map, max_map)?;
        }
        if max_node > 0 {
            self.backend.ensure_min_id(project, CounterKind::Node, max_node)?;
        }
        if max_edge > 0 {
            self.backend.ensure_min_id(project, CounterKind::Edge, max_edge)?;
        }

        // Cross-map links once every map is imported (CON-196, journal#2069).
        for map in &maps {
            for link in &map.links {
                if link.from_map == map.summary.id {
                    let _ = self.backend.put_cross_link(project, link)?;
                }
            }
        }
        report.maps = maps.len();
        self.backend.bump_version(project)?;
        Ok(report)
    }

    fn handle_more(&mut self, project: &str, owner: &str, raw: Value) -> Result<Value, String> {
        let op: WireMemoryOp = serde_json::from_value(raw).map_err(|e| format!("invalid MemoryOp: {e}"))?;
        match op {
            WireMemoryOp::JournalList { category, tags, flags, open, feature, offset, limit } => {
                let all = self.filter_entries(project, category.as_deref(), &tags, &flags, open, feature.as_deref(), false)?;
                let total = all.len() as i64;
                let page: Vec<FullEntry> = all.into_iter().skip(offset).take(limit.min(MAX_PAGE_SIZE)).collect();
                Ok(json!({"total": total, "entries": page}))
            }
            WireMemoryOp::JournalAgenda { limit } => {
                let cap = limit.clamp(1, MAX_PAGE_SIZE);
                let mut groups = Vec::new();
                for flag in FLAGS.iter().filter(|f| !PASSIVE.contains(f)) {
                    let entries = self.filter_entries(project, None, &[], &[flag.to_string()], Some(true), None, closable(flag))?;
                    if !entries.is_empty() {
                        let total = entries.len();
                        let short: Vec<Value> = entries.into_iter().take(cap).map(|e| Self::agenda_item(&e)).collect();
                        groups.push(json!({"flag": flag, "total": total, "entries": short}));
                    }
                }
                let all = self.filter_entries(project, None, &[], &[], None, None, false)?;
                let mut blocked = Vec::new();
                let mut dropped = Vec::new();
                for e in all {
                    if !e.flags.iter().any(|f| f.open && closable(&f.flag)) {
                        continue;
                    }
                    if !e.blocked_by.is_empty() {
                        blocked.push(e.clone());
                    }
                    if !e.blocker_dropped.is_empty() {
                        dropped.push(e);
                    }
                }
                if !blocked.is_empty() {
                    let total = blocked.len();
                    let short: Vec<Value> = blocked.into_iter().take(cap).map(|e| Self::agenda_item(&e)).collect();
                    groups.push(json!({"flag": "blocked", "total": total, "entries": short}));
                }
                if !dropped.is_empty() {
                    let total = dropped.len();
                    let short: Vec<Value> = dropped.into_iter().take(cap).map(|e| Self::agenda_item(&e)).collect();
                    groups.push(json!({"flag": "blocker_dropped", "total": total, "entries": short}));
                }
                Ok(json!({"agenda": groups}))
            }
            WireMemoryOp::JournalMark { id, flags } => {
                let norm = normalize_flags(&flags)?;
                if norm.is_empty() {
                    return Err(format!("name at least one flag: {}", FLAGS.join(", ")));
                }
                let Some(mut entry) = self.backend.get_entry(project, id as i64)? else {
                    return Err(format!("no entry {id}"));
                };
                let now = now_secs();
                let mut marked = Vec::new();
                for f in norm {
                    if !entry.flags.iter().any(|ef| ef.flag == f) {
                        entry.flags.push(FullFlagState {
                            flag: f.clone(),
                            open: true,
                            set_at: now,
                            closed_at: None,
                            closed_by: None,
                            resolution: None,
                        });
                        marked.push(f);
                    }
                }
                self.backend.put_entry(project, &entry)?;
                self.backend.bump_version(project)?;
                Ok(json!({"id": id, "marked": marked}))
            }
            WireMemoryOp::JournalUnmark { id, flags } => {
                let norm = normalize_flags(&flags)?;
                if norm.is_empty() {
                    return Err(format!("name at least one flag: {}", FLAGS.join(", ")));
                }
                let Some(mut entry) = self.backend.get_entry(project, id as i64)? else {
                    return Err(format!("no entry {id}"));
                };
                if norm.iter().any(|f| f == "unverified") && entry.flags.iter().any(|f| f.flag == "unverified" && f.open) {
                    self.proof_of(project, id as i64)?
                        .map_err(|g| format!("#{id} stays unverified: {}", if g.is_empty() { "no entry verifies it" } else { &g }))?;
                }
                let mut unmarked = Vec::new();
                for f in norm {
                    let before = entry.flags.len();
                    entry.flags.retain(|ef| ef.flag != f);
                    if entry.flags.len() < before {
                        unmarked.push(f);
                    }
                }
                self.backend.put_entry(project, &entry)?;
                self.backend.bump_version(project)?;
                Ok(json!({"id": id, "unmarked": unmarked}))
            }
            WireMemoryOp::JournalBlock { id, by } => {
                let Some(entry) = self.backend.get_entry(project, id as i64)? else {
                    return Err(format!("no entry {id}"));
                };
                if Self::open_work_items(&entry).is_empty() {
                    return Err(format!("entry #{id} has nothing open to block"));
                }
                self.check_blocker(project, id as i64, by as i64)?;
                self.backend.put_link(project, id as i64, by as i64, BLOCKED_BY)?;
                self.backend.bump_version(project)?;
                Ok(json!({"id": id, "blocked_by": self.open_blockers(project, id as i64)?}))
            }
            WireMemoryOp::JournalUnblock { id, by } => {
                let lifted = self.backend.remove_link(project, id as i64, by as i64, BLOCKED_BY)?;
                self.backend.bump_version(project)?;
                Ok(json!({"id": id, "lifted": lifted, "blocked_by": self.open_blockers(project, id as i64)?}))
            }
            WireMemoryOp::JournalReleased { id } => {
                Ok(json!({"released": self.released_by(project, id as i64)?}))
            }
            WireMemoryOp::JournalReopen { id, flags } => {
                let norm = normalize_flags(&flags)?;
                let Some(mut entry) = self.backend.get_entry(project, id as i64)? else {
                    return Err(format!("no entry {id}"));
                };
                let closed_flags: Vec<String> = entry.flags.iter().filter(|f| !f.open).map(|f| f.flag.clone()).collect();
                let targets = if norm.is_empty() { closed_flags.clone() } else { norm };
                if let Some(f) = targets.iter().find(|f| !closed_flags.contains(f)) {
                    return Err(format!("entry {id} has no closed `{f}`"));
                }
                if targets.is_empty() {
                    return Err(format!("entry {id} has nothing closed to reopen"));
                }
                for f in &mut entry.flags {
                    if targets.contains(&f.flag) {
                        f.open = true;
                        f.closed_at = None;
                        f.closed_by = None;
                        f.resolution = None;
                    }
                }
                self.backend.put_entry(project, &entry)?;
                self.backend.bump_version(project)?;
                Ok(json!({"id": id, "reopened": targets}))
            }
            WireMemoryOp::JournalAbandon { id, resolution } => {
                let abandoned = self.close_entry(project, owner, id as i64, &[], Some(&resolution), CloseMode::Abandon)?;
                let released = self.released_by(project, id as i64)?;
                if released.is_empty() {
                    Ok(json!({"id": id, "abandoned": abandoned}))
                } else {
                    Ok(json!({
                        "id": id,
                        "abandoned": abandoned,
                        "released": released,
                        "note": "These waited for what was just dropped, so what they needed is still not there: re-read each, then lift the link with journal_mark remove, or block it on something else."
                    }))
                }
            }
            WireMemoryOp::JournalBranch { id } => self.branch_json(project, id as i64),
            WireMemoryOp::JournalGraph { ids, depth, offset, limit } => {
                let seeds: Vec<i64> = ids.into_iter().map(|i| i as i64).collect();
                self.graph_page(project, &seeds, depth, offset, limit)
            }
            WireMemoryOp::JournalLink { from, to, kind } => {
                if from == to {
                    return Err("an entry cannot link to itself".into());
                }
                if !LINK_KINDS.contains(&kind.as_str()) {
                    return Err(format!("unknown link kind `{kind}`: one of {}", LINK_KINDS.join(", ")));
                }
                if self.backend.get_entry(project, from as i64)?.is_none() {
                    return Err(format!("no entry {from}"));
                }
                if self.backend.get_entry(project, to as i64)?.is_none() {
                    return Err(format!("no entry {to}"));
                }
                let linked = self.backend.put_link(project, from as i64, to as i64, &kind)?;
                self.backend.bump_version(project)?;
                Ok(json!({"linked": linked}))
            }
            WireMemoryOp::JournalTags { category } => {
                let cat = category.as_deref().and_then(normalize_label);
                let all = self.backend.all_entries(project)?;
                let mut tag_counts: HashMap<String, usize> = HashMap::new();
                let mut cat_counts: HashMap<String, usize> = HashMap::new();
                for e in all {
                    *cat_counts.entry(e.category.clone()).or_default() += 1;
                    if cat.as_ref().is_none_or(|c| c == &e.category) {
                        for t in e.tags {
                            *tag_counts.entry(t).or_default() += 1;
                        }
                    }
                }
                let mut tags: Vec<(String, usize)> = tag_counts.into_iter().collect();
                tags.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
                let mut cats: Vec<(String, usize)> = cat_counts.into_iter().collect();
                cats.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
                Ok(json!({
                    "tags": tags.into_iter().map(|(t, c)| json!({"tag": t, "count": c})).collect::<Vec<_>>(),
                    "categories": cats.into_iter().map(|(k, c)| json!({"category": k, "count": c})).collect::<Vec<_>>(),
                }))
            }
            WireMemoryOp::MapEdit { map, node, text, kind } => {
                let Some(mut m) = self.backend.get_map(project, map as i64)? else {
                    return Err(format!("no map #{map}"));
                };
                if m.summary.state != "open" {
                    return Err(format!("map #{map} is closed"));
                }
                let is_root = m.root == node as i64;
                let layout = m.summary.layout.clone();
                let Some(n) = m.nodes.iter_mut().find(|n| n.id == node as i64) else {
                    return Err(format!("node #{node} is not in map #{map}"));
                };
                if let Some(t) = text {
                    let trimmed = t.trim();
                    if trimmed.is_empty() || trimmed.chars().count() > MAX_TEXT_CHARS {
                        return Err("node text must be 1..=2000 characters".into());
                    }
                    n.text = trimmed.to_string();
                }
                if let Some(k) = kind {
                    let trimmed = k.trim();
                    if is_root {
                        if trimmed != "topic" {
                            return Err("the root node is always topic".into());
                        }
                    } else if layout == "flowchart" {
                        if !FLOW_KINDS.contains(&trimmed) {
                            return Err(format!("unknown flowchart symbol `{trimmed}`"));
                        }
                        n.kind = trimmed.to_string();
                    } else {
                        if trimmed == "topic" || !NODE_KINDS.contains(&trimmed) {
                            return Err(format!("unknown mind map node kind `{trimmed}`"));
                        }
                        n.kind = trimmed.to_string();
                    }
                }
                Self::refresh_map_summary(&mut m, now_secs());
                self.backend.put_map(project, &m)?;
                self.backend.bump_version(project)?;
                Ok(json!({"map": map, "node": node}))
            }
            WireMemoryOp::MapNodeState { map, node, state } => {
                if !NODE_STATES.contains(&state.as_str()) {
                    return Err(format!("unknown node state `{state}`: open, done or dropped"));
                }
                let Some(mut m) = self.backend.get_map(project, map as i64)? else {
                    return Err(format!("no map #{map}"));
                };
                let Some(n) = m.nodes.iter_mut().find(|n| n.id == node as i64) else {
                    return Err(format!("node #{node} is not in map #{map}"));
                };
                n.state = state.clone();
                Self::refresh_map_summary(&mut m, now_secs());
                self.backend.put_map(project, &m)?;
                self.backend.bump_version(project)?;
                Ok(json!({"map": map, "node": node, "state": state}))
            }
            WireMemoryOp::MapLink { map, from, to, label, to_map: Some(to_map), .. } if to_map != map => {
                let Some(here) = self.backend.get_map(project, map as i64)? else {
                    return Err(format!("no map #{map}"));
                };
                let Some(there) = self.backend.get_map(project, to_map as i64)? else {
                    return Err(format!("no map #{to_map}"));
                };
                if !here.nodes.iter().any(|n| n.id == from as i64) {
                    return Err(format!("node #{from} is not in map #{map}"));
                }
                if !there.nodes.iter().any(|n| n.id == to as i64) {
                    return Err(format!("node #{to} is not in map #{to_map}"));
                }
                let link_id = self.backend.put_cross_link(
                    project,
                    &CrossLink {
                        from_map: map as i64,
                        from_node: from as i64,
                        to_map: to_map as i64,
                        to_node: to as i64,
                        label: label.trim().to_string(),
                    },
                )?;
                self.backend.bump_version(project)?;
                Ok(json!({"map": map, "to_map": to_map, "link": link_id}))
            }
            WireMemoryOp::MapLink { map, from, to, label, refs, .. } => {
                if from == to {
                    return Err("a node cannot link to itself".into());
                }
                let Some(mut m) = self.backend.get_map(project, map as i64)? else {
                    return Err(format!("no map #{map}"));
                };
                if !m.nodes.iter().any(|n| n.id == from as i64) || !m.nodes.iter().any(|n| n.id == to as i64) {
                    return Err(format!("both nodes must be in map #{map}"));
                }
                for &r in &refs {
                    if self.backend.get_entry(project, r as i64)?.is_none() {
                        return Err(format!("entry #{r} is not in this project's journal"));
                    }
                }
                let clean_label = label.trim().to_string();
                let edge_id = if let Some(existing) = m
                    .edges
                    .iter_mut()
                    .find(|e| e.from == from as i64 && e.to == to as i64 && e.label == clean_label)
                {
                    for r in refs {
                        if !existing.refs.contains(&(r as i64)) {
                            existing.refs.push(r as i64);
                        }
                    }
                    existing.id
                } else {
                    let id = self.backend.next_id(project, CounterKind::Edge)?;
                    m.edges.push(FullMapEdge {
                        id,
                        from: from as i64,
                        to: to as i64,
                        label: clean_label,
                        refs: refs.into_iter().map(|r| r as i64).collect(),
                    });
                    id
                };
                Self::refresh_map_summary(&mut m, now_secs());
                self.backend.put_map(project, &m)?;
                self.backend.bump_version(project)?;
                Ok(json!({"map": map, "edge": edge_id}))
            }
            WireMemoryOp::MapRef { map, node, entries } => {
                let Some(mut m) = self.backend.get_map(project, map as i64)? else {
                    return Err(format!("no map #{map}"));
                };
                for &r in &entries {
                    if self.backend.get_entry(project, r as i64)?.is_none() {
                        return Err(format!("entry #{r} is not in this project's journal"));
                    }
                }
                let Some(n) = m.nodes.iter_mut().find(|n| n.id == node as i64) else {
                    return Err(format!("node #{node} is not in map #{map}"));
                };
                let mut added = 0usize;
                for r in entries {
                    let ri = r as i64;
                    if !n.refs.contains(&ri) {
                        n.refs.push(ri);
                        added += 1;
                    }
                }
                Self::refresh_map_summary(&mut m, now_secs());
                self.backend.put_map(project, &m)?;
                self.backend.bump_version(project)?;
                Ok(json!({"map": map, "node": node, "added": added}))
            }
            WireMemoryOp::MapClose { map } => {
                let Some(mut m) = self.backend.get_map(project, map as i64)? else {
                    return Err(format!("no map #{map}"));
                };
                m.summary.state = "closed".into();
                m.summary.updated_at = now_secs();
                self.backend.put_map(project, &m)?;
                self.backend.bump_version(project)?;
                Ok(json!({"closed": map}))
            }
        }
    }

    fn agenda_item(e: &FullEntry) -> Value {
        let mut short = json!({
            "id": e.id,
            "category": e.category,
            "open": e.flags.iter().filter(|f| f.open && closable(&f.flag)).map(|f| f.flag.as_str()).collect::<Vec<_>>(),
            "excerpt": excerpt(&e.body),
        });
        if !e.blocked_by.is_empty() {
            short["blocked_by"] = json!(e.blocked_by);
        }
        if !e.blocker_dropped.is_empty() {
            short["blocker_dropped"] = json!(e.blocker_dropped);
        }
        short
    }
}

fn to_json<T: Serialize>(v: T) -> Result<Value, String> {
    serde_json::to_value(v).map_err(|e| e.to_string())
}

impl<B: StorageBackend> JournalAdapter for Engine<B> {
    fn handle(&mut self, req: Request) -> Result<Value, String> {
        self.backend.connect(&req.config)?;
        let p = req.project.as_str();
        let owner = req.owner.as_str();
        match req.op {
            Op::Ping => Ok(json!({"pong": true})),
            Op::HasJournal => to_json(self.backend.has_project(p)?),
            Op::Version => to_json(self.backend.version(p)?),
            Op::JournalAdd { entry } => to_json(self.add_entry(p, owner, entry)?),
            Op::JournalSearch { query, also } => {
                let hits = self.search_expanded(p, &query, &also, 10)?;
                let records: Vec<WireJournalRecord> = hits.into_iter().map(|e| Self::to_record(e, false)).collect();
                to_json(records)
            }
            Op::JournalRelated { text, exclude } => to_json(self.related_candidates(p, &text, &exclude)?),
            Op::JournalGet { id } => {
                let rec = match self.backend.get_entry(p, id as i64)? {
                    Some(stored) => Some(Self::to_record(self.hydrate_entry(p, stored)?, true)),
                    None => None,
                };
                to_json(rec)
            }
            Op::JournalClose { id, resolution } => {
                self.close_entry(p, owner, id as i64, &[], Some(&resolution), CloseMode::Checked)?;
                to_json(())
            }
            Op::JournalBinding { limit } => {
                let wanted = vec!["specification".into(), "constraint".into(), "invariant".into(), "principle".into()];
                let all = self.filter_entries(p, None, &[], &wanted, None, None, false)?;
                let records: Vec<WireJournalRecord> = all
                    .into_iter()
                    .filter(|e| !e.flags.iter().any(|f| f.flag == "deprecated"))
                    .take(limit.min(MAX_PAGE_SIZE))
                    .map(|e| Self::to_record(e, false))
                    .collect();
                to_json(records)
            }
            Op::JournalList { filter } => {
                let all = self.filter_entries(p, filter.category.as_deref(), &[], &filter.flags, filter.open, None, false)?;
                let records: Vec<WireJournalRecord> = all
                    .into_iter()
                    .take(filter.limit)
                    .map(|e| Self::to_record(e, false))
                    .collect();
                to_json(records)
            }
            Op::MapList => {
                let mut maps = self.backend.all_maps(p)?;
                maps.sort_by(|a, b| b.summary.updated_at.cmp(&a.summary.updated_at).then(b.summary.id.cmp(&a.summary.id)));
                let open: Vec<(u64, String)> = maps
                    .into_iter()
                    .filter(|m| m.summary.state == "open" && (m.summary.shared || m.summary.owner_nick == owner))
                    .map(|m| (m.summary.id as u64, m.summary.title))
                    .collect();
                to_json(open)
            }
            Op::MapNew { map_kind, title, direction } => to_json(self.create_map(p, owner, &map_kind, &title, direction.as_deref())?),
            Op::MapAdd { map, node } => to_json(self.add_map_node(p, owner, map, node)?),
            Op::MapRead { map } => {
                let got = match self.backend.get_map(p, map as i64)? {
                    Some(m) => Some(self.build_map_data(p, m)?),
                    None => None,
                };
                to_json(got)
            }
            Op::More { more } => self.handle_more(p, owner, more),
            Op::SetSession { id, session } => {
                if let Some(mut e) = self.backend.get_entry(p, id as i64)?
                    && e.session_id.is_none()
                {
                    e.session_id = Some(session);
                    self.backend.put_entry(p, &e)?;
                }
                to_json(())
            }
            Op::SetMember { id, member } => {
                if let Some(mut e) = self.backend.get_entry(p, id as i64)?
                    && e.member.is_none()
                {
                    e.member = Some(member);
                    self.backend.put_entry(p, &e)?;
                    self.backend.bump_version(p)?;
                }
                to_json(())
            }
            Op::SetNodeMember { id, member } => {
                if self.backend.set_node_member(p, id as i64, &member)? {
                    self.backend.bump_version(p)?;
                }
                to_json(())
            }
            Op::SessionOf { id } => {
                let s = self.backend.get_entry(p, id as i64)?.and_then(|e| e.session_id);
                to_json(s)
            }
            Op::ReleasedBy { id } => {
                let ids: Vec<u64> = self.released_by(p, id as i64)?.into_iter().map(|i| i as u64).collect();
                to_json(ids)
            }
            Op::DashboardData => {
                let entries = self.filter_entries(p, None, &[], &[], None, None, false)?;
                let mut maps = self.backend.all_maps(p)?;
                maps.sort_by(|a, b| b.summary.updated_at.cmp(&a.summary.updated_at).then(b.summary.id.cmp(&a.summary.id)));
                for m in &mut maps {
                    m.links = self.backend.cross_links_of_map(p, m.summary.id)?;
                }
                to_json(DashboardData { entries, maps })
            }
            Op::LoadFullMap { id } => {
                let got = match self.backend.get_map(p, id as i64)? {
                    Some(mut m) => {
                        m.links = self.backend.cross_links_of_map(p, m.summary.id)?;
                        Some(m)
                    }
                    None => None,
                };
                to_json(got)
            }
            Op::ExportStream => to_json(self.export_stream(p)?),
            Op::ImportStream { text, aside } => to_json(self.import_stream(p, &text, aside)?),
        }
    }
}

/// Runs a persistent JSON-lines stdio worker loop for an adapter implementing [`JournalAdapter`].
pub fn run_adapter(mut adapter: impl JournalAdapter) -> std::process::ExitCode {
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut reader = stdin.lock();
    let mut writer = stdout.lock();
    let mut line = String::new();
    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) => return std::process::ExitCode::SUCCESS,
            Ok(_) => {}
            Err(e) => {
                eprintln!("harness-journal: stdin error: {e}");
                return std::process::ExitCode::FAILURE;
            }
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Request>(trimmed) {
            Ok(req) => {
                let id = req.id;
                match adapter.handle(req) {
                    Ok(ok) => Response { id, ok: Some(ok), error: None },
                    Err(error) => Response { id, ok: None, error: Some(error) },
                }
            }
            Err(e) => Response { id: 0, ok: None, error: Some(format!("invalid request JSON: {e}")) },
        };
        if let Ok(encoded) = serde_json::to_string(&reply)
            && (writeln!(writer, "{encoded}").is_err() || writer.flush().is_err())
        {
            return std::process::ExitCode::FAILURE;
        }
    }
}

/// Runs a persistent JSON-lines stdio worker loop for a [`StorageBackend`] wrapped in [`Engine`].
pub fn run_backend(backend: impl StorageBackend) -> std::process::ExitCode {
    run_adapter(Engine::new(backend))
}

/// Helper to decode a typed response payload.
pub fn decode<T: DeserializeOwned>(value: Value) -> Result<T, String> {
    serde_json::from_value(value).map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------
// Reference JSON-file StorageBackend (used by `--template custom` and SDK tests)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct ProjectBucket {
    rev: u64,
    counters: HashMap<String, i64>,
    entries: BTreeMap<i64, StoredEntry>,
    links: Vec<(i64, i64, String)>,
    subjects: HashMap<i64, Vec<(String, String)>>,
    maps: BTreeMap<i64, FullMap>,
    xlinks: Vec<(i64, CrossLink)>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct JsonStoreFile {
    projects: BTreeMap<String, ProjectBucket>,
}

/// A zero-dependency file-backed [`StorageBackend`] used by the `custom` adapter starter template
/// and unit tests. Stores data in `<url or ./store.json>`.
pub struct JsonFileBackend {
    default_path: PathBuf,
    active_path: PathBuf,
    data: JsonStoreFile,
    loaded: bool,
}

impl JsonFileBackend {
    pub fn new(default_path: impl AsRef<Path>) -> Self {
        let p = default_path.as_ref().to_path_buf();
        JsonFileBackend { default_path: p.clone(), active_path: p, data: JsonStoreFile::default(), loaded: false }
    }

    fn save(&self) -> Result<(), String> {
        if let Some(parent) = self.active_path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let tmp = self.active_path.with_extension("json.tmp");
        let bytes = serde_json::to_vec_pretty(&self.data).map_err(|e| e.to_string())?;
        std::fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &self.active_path).map_err(|e| e.to_string())
    }
}

impl StorageBackend for JsonFileBackend {
    fn connect(&mut self, config: &AdapterConfig) -> Result<(), String> {
        let wanted = config
            .url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|u| PathBuf::from(u.strip_prefix("file://").unwrap_or(u)))
            .unwrap_or_else(|| self.default_path.clone());
        if !self.loaded || wanted != self.active_path {
            self.active_path = wanted;
            self.data = if self.active_path.is_file() {
                let text = std::fs::read_to_string(&self.active_path).map_err(|e| e.to_string())?;
                serde_json::from_str(&text).map_err(|e| format!("reading {}: {e}", self.active_path.display()))?
            } else {
                JsonStoreFile::default()
            };
            self.loaded = true;
        } else if self.active_path.is_file() {
            let text = std::fs::read_to_string(&self.active_path).map_err(|e| e.to_string())?;
            self.data = serde_json::from_str(&text).map_err(|e| format!("reading {}: {e}", self.active_path.display()))?;
        }
        Ok(())
    }

    fn has_project(&mut self, project: &str) -> Result<bool, String> {
        Ok(self.data.projects.get(project).is_some_and(|b| !b.entries.is_empty() || !b.maps.is_empty()))
    }

    fn version(&mut self, project: &str) -> Result<String, String> {
        Ok(self.data.projects.get(project).map_or_else(|| "0".into(), |b| b.rev.to_string()))
    }

    fn bump_version(&mut self, project: &str) -> Result<(), String> {
        let b = self.data.projects.entry(project.to_string()).or_default();
        b.rev += 1;
        self.save()
    }

    fn next_id(&mut self, project: &str, kind: CounterKind) -> Result<i64, String> {
        let b = self.data.projects.entry(project.to_string()).or_default();
        let c = b.counters.entry(kind.as_str().to_string()).or_insert(0);
        *c += 1;
        let out = *c;
        self.save()?;
        Ok(out)
    }

    fn ensure_min_id(&mut self, project: &str, kind: CounterKind, min_id: i64) -> Result<(), String> {
        let b = self.data.projects.entry(project.to_string()).or_default();
        let c = b.counters.entry(kind.as_str().to_string()).or_insert(0);
        if min_id > *c {
            *c = min_id;
            self.save()?;
        }
        Ok(())
    }

    fn put_entry(&mut self, project: &str, entry: &StoredEntry) -> Result<(), String> {
        let b = self.data.projects.entry(project.to_string()).or_default();
        b.entries.insert(entry.id, entry.clone());
        self.save()
    }

    fn get_entry(&mut self, project: &str, id: i64) -> Result<Option<StoredEntry>, String> {
        Ok(self.data.projects.get(project).and_then(|b| b.entries.get(&id).cloned()))
    }

    fn all_entries(&mut self, project: &str) -> Result<Vec<StoredEntry>, String> {
        Ok(self
            .data
            .projects
            .get(project)
            .map(|b| b.entries.values().rev().cloned().collect())
            .unwrap_or_default())
    }

    fn find_dedup(&mut self, project: &str, sha256: &str, category: &str, since_secs: i64) -> Result<Option<i64>, String> {
        Ok(self.data.projects.get(project).and_then(|b| {
            b.entries
                .values()
                .rev()
                .find(|e| e.sha256 == sha256 && e.category == category && e.created_at >= since_secs)
                .map(|e| e.id)
        }))
    }

    fn put_link(&mut self, project: &str, from_id: i64, to_id: i64, kind: &str) -> Result<bool, String> {
        let b = self.data.projects.entry(project.to_string()).or_default();
        let triple = (from_id, to_id, kind.to_string());
        if b.links.contains(&triple) {
            return Ok(false);
        }
        b.links.push(triple);
        self.save()?;
        Ok(true)
    }

    fn remove_link(&mut self, project: &str, from_id: i64, to_id: i64, kind: &str) -> Result<bool, String> {
        let Some(b) = self.data.projects.get_mut(project) else { return Ok(false) };
        let before = b.links.len();
        b.links.retain(|(f, t, k)| !(*f == from_id && *t == to_id && k == kind));
        let changed = b.links.len() < before;
        if changed {
            self.save()?;
        }
        Ok(changed)
    }

    fn links_of(&mut self, project: &str, id: i64) -> Result<Vec<(String, String, i64)>, String> {
        let Some(b) = self.data.projects.get(project) else { return Ok(Vec::new()) };
        let mut out = Vec::new();
        for (f, t, k) in &b.links {
            if *f == id {
                out.push((k.clone(), "out".into(), *t));
            }
            if *t == id {
                out.push((k.clone(), "in".into(), *f));
            }
        }
        Ok(out)
    }

    fn put_subjects(&mut self, project: &str, entry_id: i64, subs: &[(String, String)]) -> Result<(), String> {
        let b = self.data.projects.entry(project.to_string()).or_default();
        b.subjects.insert(entry_id, subs.to_vec());
        self.save()
    }

    fn subject_entries(&mut self, project: &str, subject: &str) -> Result<Vec<i64>, String> {
        let Some(b) = self.data.projects.get(project) else { return Ok(Vec::new()) };
        let mut ids: Vec<i64> = b
            .subjects
            .iter()
            .filter_map(|(eid, list)| list.iter().any(|(s, _)| s == subject).then_some(*eid))
            .collect();
        ids.sort_unstable();
        Ok(ids)
    }

    fn entry_subjects(&mut self, project: &str, entry_id: i64) -> Result<Vec<String>, String> {
        Ok(self
            .data
            .projects
            .get(project)
            .and_then(|b| b.subjects.get(&entry_id))
            .map(|list| list.iter().map(|(s, _)| s.clone()).collect())
            .unwrap_or_default())
    }

    fn entry_count(&mut self, project: &str) -> Result<usize, String> {
        Ok(self.data.projects.get(project).map_or(0, |b| b.entries.len()))
    }

    fn search_lexical(&mut self, project: &str, query: &str, limit: usize) -> Result<Vec<(i64, f64)>, String> {
        let Some(b) = self.data.projects.get(project) else { return Ok(Vec::new()) };
        let mut hits: Vec<(i64, f64)> = b
            .entries
            .values()
            .filter_map(|e| {
                let s = score_text_lexical(query, &e.body, &e.category, &e.tags, e.feature.as_deref());
                (s > 0.0).then_some((e.id, s))
            })
            .collect();
        hits.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal).then(b.0.cmp(&a.0)));
        hits.truncate(limit);
        Ok(hits)
    }

    fn put_map(&mut self, project: &str, map: &FullMap) -> Result<(), String> {
        let b = self.data.projects.entry(project.to_string()).or_default();
        let mut clean = map.clone();
        clean.links.clear();
        b.maps.insert(map.summary.id, clean);
        self.save()
    }

    fn get_map(&mut self, project: &str, id: i64) -> Result<Option<FullMap>, String> {
        Ok(self.data.projects.get(project).and_then(|b| b.maps.get(&id).cloned()))
    }

    fn all_maps(&mut self, project: &str) -> Result<Vec<FullMap>, String> {
        Ok(self
            .data
            .projects
            .get(project)
            .map(|b| b.maps.values().cloned().collect())
            .unwrap_or_default())
    }

    fn set_node_member(&mut self, project: &str, node_id: i64, member: &str) -> Result<bool, String> {
        let Some(b) = self.data.projects.get_mut(project) else { return Ok(false) };
        for map in b.maps.values_mut() {
            if let Some(node) = map.nodes.iter_mut().find(|n| n.id == node_id) {
                if node.member.is_none() {
                    node.member = Some(member.to_string());
                    self.save()?;
                    return Ok(true);
                }
                return Ok(false);
            }
        }
        Ok(false)
    }

    fn put_cross_link(&mut self, project: &str, link: &CrossLink) -> Result<i64, String> {
        let next = self.next_id(project, CounterKind::CrossLink)?;
        let b = self.data.projects.entry(project.to_string()).or_default();
        if let Some((id, _)) = b.xlinks.iter().find(|(_, l)| {
            l.from_node == link.from_node && l.to_node == link.to_node && l.label == link.label
        }) {
            return Ok(*id);
        }
        b.xlinks.push((next, link.clone()));
        self.save()?;
        Ok(next)
    }

    fn cross_links_of_map(&mut self, project: &str, map_id: i64) -> Result<Vec<CrossLink>, String> {
        let Some(b) = self.data.projects.get(project) else { return Ok(Vec::new()) };
        Ok(b.xlinks
            .iter()
            .filter(|(_, l)| l.from_map == map_id || l.to_map == map_id)
            .map(|(_, l)| l.clone())
            .collect())
    }

    fn retire_project(&mut self, project: &str, why: &str) -> Result<Option<String>, String> {
        let Some(old) = self.data.projects.remove(project) else { return Ok(None) };
        let retired = format!("{project}#{why}-{}", now_secs());
        self.data.projects.insert(retired.clone(), old);
        self.save()?;
        Ok(Some(retired))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc3339_matches_utc_timestamps() {
        assert_eq!(rfc3339(0), "1970-01-01T00:00:00Z");
        assert_eq!(rfc3339(100), "1970-01-01T00:01:40Z");
        assert_eq!(rfc3339(1_709_251_200), "2024-03-01T00:00:00Z");
        assert_eq!(rfc3339(1_709_164_800), "2024-02-29T00:00:00Z");
    }

    #[test]
    fn engine_enforces_branches_evidence_search_and_lossless_stream() {
        let dir = tempfile::tempdir().unwrap();
        let mut engine = Engine::new(JsonFileBackend::new(dir.path().join("store.json")));
        let call = |engine: &mut Engine<JsonFileBackend>, op: Op| -> Result<Value, String> {
            engine.handle(Request {
                id: 1,
                project: "git:example/repo".into(),
                root: "/tmp/repo".into(),
                owner: "arch".into(),
                config: AdapterConfig::default(),
                op,
            })
        };

        let todo: WireJournalRecord = decode(
            call(
                &mut engine,
                Op::JournalAdd {
                    entry: WireJournalEntry {
                        body: "Build crates/daemon/src/journal_adapters.rs for CON-231.".into(),
                        category: "todo".into(),
                        tags: vec!["storage".into()],
                        flags: vec!["todo".into()],
                        ..Default::default()
                    },
                },
            )
            .unwrap(),
        )
        .unwrap();

        // Refused before verification exists.
        assert!(call(&mut engine, Op::JournalClose { id: todo.id, resolution: "done".into() }).is_err());

        let imp: WireJournalRecord = decode(
            call(
                &mut engine,
                Op::JournalAdd {
                    entry: WireJournalEntry {
                        body: format!("Implements journal#{}: added crates/daemon/src/journal_adapters.rs.", todo.id),
                        category: "update".into(),
                        tags: vec!["storage".into()],
                        flags: vec!["unverified".into()],
                        ..Default::default()
                    },
                },
            )
            .unwrap(),
        )
        .unwrap();

        let _ver: WireJournalRecord = decode(
            call(
                &mut engine,
                Op::JournalAdd {
                    entry: WireJournalEntry {
                        body: format!(
                            "Verifies journal#{}: ran full conformance test suite across SQLite, Postgres and Neo4j 5, all passed.",
                            imp.id
                        ),
                        category: "verification".into(),
                        tags: vec!["storage".into()],
                        flags: vec!["verified".into()],
                        proofs: vec![".harness/proofs/conformance.log".into()],
                        ..Default::default()
                    },
                },
            )
            .unwrap(),
        )
        .unwrap();

        call(&mut engine, Op::JournalClose { id: todo.id, resolution: "shipped".into() }).unwrap();
        let closed: WireJournalRecord = decode(call(&mut engine, Op::JournalGet { id: todo.id }).unwrap()).unwrap();
        assert!(!closed.open);

        // Russian query with English `also` expansion finds the entry (CON-227).
        let hits: Vec<WireJournalRecord> = decode(
            call(
                &mut engine,
                Op::JournalSearch {
                    query: "адаптеры хранения журнала".into(),
                    also: vec!["journal_adapters CON-231".into()],
                },
            )
            .unwrap(),
        )
        .unwrap();
        assert!(!hits.is_empty());

        // Maps + cross-map link + lossless stream round-trip into another project.
        let m1: WireMapData = decode(
            call(&mut engine, Op::MapNew { map_kind: "mindmap".into(), title: "Strategy".into(), direction: None }).unwrap(),
        )
        .unwrap();
        let m2: WireMapData = decode(
            call(&mut engine, Op::MapNew { map_kind: "flowchart".into(), title: "Flow".into(), direction: Some("down".into()) }).unwrap(),
        )
        .unwrap();
        call(
            &mut engine,
            Op::More {
                more: json!({"op": "map_link", "map": m1.id, "from": m1.root, "to": m2.root, "label": "flows into", "refs": [], "to_map": m2.id}),
            },
        )
        .unwrap();

        let stream: String = decode(call(&mut engine, Op::ExportStream).unwrap()).unwrap();
        let report: WireImportReport = decode(
            engine
                .handle(Request {
                    id: 2,
                    project: "git:example/clone".into(),
                    root: "/tmp/clone".into(),
                    owner: "arch".into(),
                    config: AdapterConfig::default(),
                    op: Op::ImportStream { text: stream.clone(), aside: false },
                })
                .unwrap(),
        )
        .unwrap();
        assert_eq!((report.new, report.maps), (3, 2));
    }
}
