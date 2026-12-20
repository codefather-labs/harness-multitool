//! The store behind the `Memory` interface (IF-7), in-process until the daemon slice.

use std::cell::RefCell;
use std::path::Path;

use harness_api::*;
use rusqlite::Connection;

use crate::{journal, mindmap};

pub struct JournalMemory {
    conn: RefCell<Connection>,
    owner: mindmap::Owner,
}

fn fail(e: anyhow::Error) -> PluginError {
    PluginError::new(format!("{e:#}"))
}

fn now() -> i64 {
    journal::now_secs()
}

/// An entry in the agenda: enough to choose by. It is read on every fresh context, so it says what
/// `journal_get` would repeat only in brief.
fn agenda_entry(e: &journal::Entry) -> serde_json::Value {
    let mut short = serde_json::json!({
        "id": e.id,
        "category": e.category,
        "open": e.flags.iter().filter(|f| f.open && journal::closable(&f.flag)).map(|f| f.flag.as_str()).collect::<Vec<_>>(),
        "excerpt": journal::excerpt(&e.body),
    });
    if !e.blocked_by.is_empty() {
        short["blocked_by"] = serde_json::json!(e.blocked_by);
    }
    if !e.blocker_dropped.is_empty() {
        short["blocker_dropped"] = serde_json::json!(e.blocker_dropped);
    }
    short
}

fn record(e: journal::Entry) -> JournalRecord {
    JournalRecord {
        id: e.id as u64,
        created: e.created.clone(),
        category: e.category.clone(),
        tags: e.tags.clone(),
        body: e.body.clone(),
        flags: e.flags.iter().map(|f| f.flag.clone()).collect(),
        blocked_by: e.blocked_by.iter().map(|id| *id as u64).collect(),
        blocker_dropped: e.blocker_dropped.iter().map(|id| *id as u64).collect(),
        proofs: Vec::new(),
        member: e.member.clone(),
        // Only work items are open tasks: a mark (verified, specification, ...) never is (journal#587).
        open: e.flags.iter().any(|f| f.open && journal::closable(&f.flag)),
    }
}

fn map_data(map: mindmap::Map) -> MapData {
    MapData {
        id: map.summary.id as u64,
        title: map.summary.title.clone(),
        kind: if map.summary.layout == "flowchart" { MapKind::Flowchart } else { MapKind::MindMap },
        direction: map.summary.direction.clone(),
        root: map.root as u64,
        nodes: map
            .nodes
            .iter()
            .map(|n| MapNode { id: n.id as u64, parent: n.parent.map(|p| p as u64), kind: n.kind.clone(), text: n.text.clone(), state: n.state.clone(), refs: n.refs.iter().map(|r| *r as u64).collect(), member: n.member.clone() })
            .collect(),
        edges: map.edges.iter().map(|e| MapEdge { from: e.from as u64, to: e.to as u64, label: e.label.clone(), refs: e.refs.iter().map(|r| *r as u64).collect() }).collect(),
        links: map.links.iter().map(|l| harness_api::MapCrossLink { from_map: l.from_map as u64, from_node: l.from_node as u64, to_map: l.to_map as u64, to_node: l.to_node as u64, label: l.label.clone() }).collect(),
    }
}

fn ready<'a, T: 'a>(value: T) -> BoxFuture<'a, T> {
    Box::pin(std::future::ready(value))
}

impl JournalMemory {
    /// Notes the session that wrote entry `id`, once: who to tell when what blocks it is gone
    /// (journal#456).
    pub fn set_session(&self, id: u64, session: &str) -> Result<(), String> {
        self.conn
            .borrow()
            .execute("UPDATE entries SET session_id = ?1 WHERE id = ?2 AND session_id IS NULL", rusqlite::params![session, id as i64])
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// Notes the shared daemon's member whose session wrote entry `id`, once (CON-225).
    pub fn set_member(&self, id: u64, member: &str) -> Result<(), String> {
        self.conn
            .borrow()
            .execute("UPDATE entries SET member = ?1 WHERE id = ?2 AND member IS NULL", rusqlite::params![member, id as i64])
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// The member of a shared daemon who added map node `id` (CON-225, journal#2216 p.3): set once.
    pub fn set_node_member(&self, id: u64, member: &str) -> Result<(), String> {
        self.conn
            .borrow()
            .execute("UPDATE mindmap_nodes SET member = ?1 WHERE id = ?2 AND member IS NULL", rusqlite::params![member, id as i64])
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// The session that wrote entry `id`, if one was noted.
    pub fn session_of(&self, id: u64) -> Option<String> {
        self.conn.borrow().query_row("SELECT session_id FROM entries WHERE id = ?1", [id as i64], |r| r.get::<_, Option<String>>(0)).ok().flatten()
    }

    /// What closing `id` set free: open entries that waited only for it (CON-91).
    pub fn released_by(&self, id: u64) -> Vec<u64> {
        journal::released_by(&self.conn.borrow(), id as i64).map(|ids| ids.into_iter().map(|i| i as u64).collect()).unwrap_or_default()
    }

    /// Opens the journal of `key` kept in the file `file`, creating it when new (CON-197).
    pub fn open_at(file: &Path, key: &Path, owner: &str) -> Result<Self, String> {
        let conn = journal::open_at(file, key, true).map_err(|e| format!("{e:#}"))?.ok_or("the journal did not open")?;
        Ok(JournalMemory { conn: RefCell::new(conn), owner: mindmap::Owner { nick: owner.to_string(), host: None } })
    }

    /// Opens the journal of `key` under `dir`, creating it when new.
    pub fn open(dir: &Path, key: &Path, owner: &str) -> Result<Self, String> {
        std::fs::create_dir_all(dir).map_err(|e| format!("creating {}: {e}", dir.display()))?;
        let conn = journal::open(dir, key, true).map_err(|e| format!("{e:#}"))?.ok_or("the journal did not open")?;
        Ok(JournalMemory { conn: RefCell::new(conn), owner: mindmap::Owner { nick: owner.to_string(), host: None } })
    }

    fn read(&self, id: u64) -> PluginResult<MapData> {
        let map = mindmap::load(&self.conn.borrow(), id as i64).map_err(fail)?;
        map.map(map_data).ok_or_else(|| PluginError::new(format!("no map #{id}")))
    }
}

impl Memory for JournalMemory {
    fn journal_add(&self, entry: JournalEntry) -> BoxFuture<'_, PluginResult<JournalRecord>> {
        let result = (|| {
            let new = journal::NewEntry {
                body: entry.body,
                category: entry.category,
                tags: journal::normalize_tags(&entry.tags),
                salience: journal::normalize_salience(entry.salience.as_deref())?,
                feature: entry.feature,
                flags: journal::normalize_flags(&entry.flags)?,
                blocked_by: entry.blocked_by.iter().map(|id| *id as i64).collect(),
                proofs: entry.proofs.clone(),
                ..Default::default()
            };
            let mut conn = self.conn.borrow_mut();
            let (_, id) = journal::add(&mut conn, &new, now())?;
            journal::get(&conn, id)?.map(record).ok_or_else(|| anyhow::anyhow!("the entry was not stored"))
        })();
        ready(result.map_err(fail))
    }

    fn journal_search(&self, query: &str) -> BoxFuture<'_, PluginResult<Vec<JournalRecord>>> {
        let result = journal::search(&self.conn.borrow(), query, None, journal::SearchMode::Lexical, &journal::Filter::default(), 10);
        ready(result.map(|(_, hits)| hits.into_iter().map(|h| record(h.entry)).collect()).map_err(fail))
    }

    fn journal_search_also<'a>(&'a self, query: &'a str, also: &'a [String]) -> BoxFuture<'a, PluginResult<Vec<JournalRecord>>> {
        let result = journal::search_expanded(&self.conn.borrow(), query, also, &journal::Filter::default(), 10);
        ready(result.map(|hits| hits.into_iter().map(|h| record(h.entry)).collect()).map_err(fail))
    }

    fn journal_related<'a>(&'a self, text: &'a str, exclude: &'a [u64]) -> BoxFuture<'a, PluginResult<Vec<RelatedCandidate>>> {
        let exclude: Vec<i64> = exclude.iter().map(|id| *id as i64).collect();
        let found = journal::related_candidates(&self.conn.borrow(), text, &exclude, journal::RELATED_CANDIDATES);
        ready(found.map(|c| c.into_iter().map(|(id, title, why)| RelatedCandidate { id: id as u64, title, why }).collect()).map_err(fail))
    }

    fn journal_get(&self, id: u64) -> BoxFuture<'_, PluginResult<Option<JournalRecord>>> {
        let conn = self.conn.borrow();
        let found = journal::get(&conn, id as i64).and_then(|entry| {
            entry
                .map(|entry| {
                    let proofs = journal::proofs_of(&conn, entry.id)?;
                    Ok(JournalRecord { proofs, ..record(entry) })
                })
                .transpose()
        });
        ready(found.map_err(fail))
    }

    fn journal_close(&self, id: u64, resolution: &str) -> BoxFuture<'_, PluginResult<()>> {
        let result = journal::close(&mut self.conn.borrow_mut(), id as i64, &[], Some(&self.owner.nick), Some(resolution), now());
        ready(result.map(|_| ()).map_err(fail))
    }

    fn journal_binding(&self, limit: usize) -> BoxFuture<'_, PluginResult<Vec<JournalRecord>>> {
        let conn = self.conn.borrow();
        let filter = journal::Filter { flags: vec!["specification".into(), "constraint".into(), "invariant".into(), "principle".into()], ..Default::default() };
        let listed = journal::list(&conn, &filter, 0, limit.min(journal::MAX_PAGE_SIZE));
        let result = listed.map(|(_, entries)| entries.into_iter().filter(|e| !e.flags.iter().any(|f| f.flag == "deprecated")).map(record).collect());
        ready(result.map_err(fail))
    }

    fn journal_list(&self, filter: JournalFilter) -> BoxFuture<'_, PluginResult<Vec<JournalRecord>>> {
        let conn = self.conn.borrow();
        let wanted = journal::Filter { category: filter.category, flags: filter.flags, open: filter.open, ..Default::default() };
        // The store answers a page of at most MAX_PAGE_SIZE, for a tool's answer to stay small;
        // this is the interface's own read, which honours its limit page by page (journal#1013).
        let mut out = Vec::new();
        while out.len() < filter.limit {
            let page = match journal::list(&conn, &wanted, out.len(), (filter.limit - out.len()).min(journal::MAX_PAGE_SIZE)) {
                Ok((_, page)) => page,
                Err(e) => return ready(Err(fail(e))),
            };
            let full = page.len() == journal::MAX_PAGE_SIZE;
            out.extend(page.into_iter().map(record));
            if !full {
                break;
            }
        }
        ready(Ok(out))
    }

    fn map_list(&self) -> BoxFuture<'_, PluginResult<Vec<(u64, String)>>> {
        let listed = mindmap::list(&self.conn.borrow(), Some(&self.owner), false);
        ready(listed.map(|maps| maps.into_iter().map(|m| (m.id as u64, m.title)).collect()).map_err(fail))
    }

    fn map_new(&self, kind: MapKind, title: &str, direction: Option<&str>) -> BoxFuture<'_, PluginResult<MapData>> {
        let spec = mindmap::NewMap {
            title,
            layout: match kind {
                MapKind::MindMap => "mindmap",
                MapKind::Flowchart => "flowchart",
            },
            direction: direction.unwrap_or("right"),
            // A map of a project belongs to its agents together.
            shared: true,
        };
        let created = mindmap::create_map(&mut self.conn.borrow_mut(), &spec, &self.owner, now());
        ready(created.map_err(fail).and_then(|(id, _)| self.read(id as u64)))
    }

    fn map_add(&self, map: u64, node: NewMapNode) -> BoxFuture<'_, PluginResult<MapData>> {
        let refs: Vec<i64> = node.refs.iter().map(|r| *r as i64).collect();
        let spec = mindmap::NewNode {
            parent: node.parent.map(|p| p as i64),
            after: node.after.map(|a| a as i64),
            label: &node.label,
            kind: if node.kind.is_empty() { "note" } else { &node.kind },
            text: &node.text,
            refs: &refs,
            author: Some(&self.owner.nick),
        };
        let added = mindmap::add(&mut self.conn.borrow_mut(), map as i64, &spec, now());
        ready(added.map_err(fail).and_then(|_| self.read(map)))
    }

    fn map_read(&self, map: u64) -> BoxFuture<'_, PluginResult<Option<MapData>>> {
        let loaded = mindmap::load(&self.conn.borrow(), map as i64);
        ready(loaded.map(|m| m.map(map_data)).map_err(fail))
    }

    fn more(&self, op: MemoryOp) -> BoxFuture<'_, PluginResult<serde_json::Value>> {
        ready(self.do_more(op).map_err(fail))
    }
}

impl JournalMemory {
    fn do_more(&self, op: MemoryOp) -> anyhow::Result<serde_json::Value> {
        use serde_json::json;
        let mut conn = self.conn.borrow_mut();
        let by = Some(self.owner.nick.as_str());
        Ok(match op {
            MemoryOp::JournalList { category, tags, flags, open, feature, offset, limit } => {
                let filter = journal::Filter { category, tags, flags, open, feature, ..Default::default() };
                let (total, entries) = journal::list(&conn, &filter, offset, limit.min(journal::MAX_PAGE_SIZE))?;
                json!({"total": total, "entries": entries})
            }
            MemoryOp::JournalAgenda { limit } => {
                let groups = journal::agenda(&conn, limit.min(journal::MAX_PAGE_SIZE))?;
                json!({"agenda": groups.into_iter().map(|(flag, total, entries)| json!({"flag": flag, "total": total, "entries": entries.iter().map(agenda_entry).collect::<Vec<_>>()})).collect::<Vec<_>>()})
            }
            MemoryOp::JournalMark { id, flags } => json!({"id": id, "marked": journal::mark(&mut conn, id as i64, &flags, now())?}),
            MemoryOp::JournalBlock { id, by } => {
                journal::block(&mut conn, id as i64, by as i64)?;
                json!({"id": id, "blocked_by": journal::get(&conn, id as i64)?.map_or(Vec::new(), |e| e.blocked_by)})
            }
            MemoryOp::JournalUnblock { id, by } => {
                let lifted = journal::unblock(&conn, id as i64, by as i64)?;
                json!({"id": id, "lifted": lifted, "blocked_by": journal::get(&conn, id as i64)?.map_or(Vec::new(), |e| e.blocked_by)})
            }
            MemoryOp::JournalUnmark { id, flags } => json!({"id": id, "unmarked": journal::unmark(&mut conn, id as i64, &flags)?}),
            MemoryOp::JournalReopen { id, flags } => json!({"id": id, "reopened": journal::reopen(&mut conn, id as i64, &flags)?}),
            MemoryOp::JournalAbandon { id, resolution } => {
                let abandoned = journal::close_with(&mut conn, id as i64, &[], by, Some(&resolution), now(), journal::CloseMode::Abandon)?;
                let released = journal::released_by(&conn, id as i64)?;
                if released.is_empty() {
                    json!({"id": id, "abandoned": abandoned})
                } else {
                    json!({"id": id, "abandoned": abandoned, "released": released, "note": "These waited for what was just dropped, so what they needed is still not there: re-read each, then lift the link with journal_mark remove, or block it on something else."})
                }
            }
            MemoryOp::JournalGraph { ids, depth, offset, limit } => {
                let seeds: Vec<i64> = ids.iter().map(|id| *id as i64).collect();
                serde_json::to_value(journal::graph(&conn, &seeds, depth, offset, limit)?)?
            }
            MemoryOp::JournalReleased { id } => json!({"released": journal::released_by(&conn, id as i64)?}),
            MemoryOp::JournalBranch { id } => match journal::branch(&conn, id as i64)? {
                Some(branch) => serde_json::to_value(branch)?,
                None => anyhow::bail!("entry #{id} belongs to no branch"),
            },
            MemoryOp::JournalLink { from, to, kind } => json!({"linked": journal::link(&mut conn, from as i64, to as i64, &kind)?}),
            MemoryOp::JournalTags { category } => json!({"tags": journal::tags(&conn, category.as_deref())?, "categories": journal::categories(&conn)?}),
            MemoryOp::JournalEdit { id, body, tags } => match journal::edit(&mut conn, id as i64, &body, tags.as_deref())? {
                Some(entry) => serde_json::to_value(entry)?,
                None => anyhow::bail!("no entry #{id}"),
            },
            MemoryOp::JournalDelete { id } => json!({"id": id, "deleted": journal::delete(&conn, id as i64)?}),
            MemoryOp::MapEdit { map, node, text, kind } => {
                mindmap::edit_node(&mut conn, map as i64, node as i64, text.as_deref(), kind.as_deref(), now())?;
                json!({"map": map, "node": node})
            }
            MemoryOp::MapNodeState { map, node, state } => {
                mindmap::set_node_state(&mut conn, map as i64, node as i64, &state, now())?;
                json!({"map": map, "node": node, "state": state})
            }
            MemoryOp::MapLink { map, from, to, label, to_map: Some(to_map), .. } if to_map != map => {
                json!({"map": map, "to_map": to_map, "link": mindmap::add_cross_link(&mut conn, map as i64, from as i64, to_map as i64, to as i64, &label, now())?})
            }
            MemoryOp::MapLink { map, from, to, label, refs, .. } => {
                let refs: Vec<i64> = refs.iter().map(|r| *r as i64).collect();
                json!({"map": map, "edge": mindmap::add_edge(&mut conn, map as i64, from as i64, to as i64, &label, &refs, now())?})
            }
            MemoryOp::MapRef { map, node, entries } => {
                let entries: Vec<i64> = entries.iter().map(|r| *r as i64).collect();
                json!({"map": map, "node": node, "added": mindmap::add_refs(&mut conn, map as i64, mindmap::Target::Node(node as i64), &entries, now())?})
            }
            MemoryOp::MapClose { map } => {
                mindmap::set_state(&conn, map as i64, false, now())?;
                json!({"closed": map})
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A master checks W-42 by reading the entry.
    #[test]
    fn one_entry_read_answers_its_proofs() {
        let dir = tempfile::tempdir().unwrap();
        let m = JournalMemory::open(dir.path(), Path::new("git:github.com/a/b"), "agent").unwrap();
        let entry = JournalEntry { blocked_by: None, proofs: vec![".harness/run.log".into()], body: "Verifies the run, what it showed".into(), category: "verification".into(), tags: vec!["t".into()], flags: vec!["verified".into()], feature: None, salience: None };
        let added = pollster_free(m.journal_add(entry)).unwrap();
        assert_eq!(pollster_free(m.journal_get(added.id)).unwrap().unwrap().proofs, [".harness/run.log"]);
    }

    /// journal#587: `open` on a record counts work flags only. A verified or a specification
    /// entry is no open task (CON-109), and a closed todo is no open task either.
    #[test]
    fn open_counts_only_work_flags() {
        let dir = tempfile::tempdir().unwrap();
        let m = JournalMemory::open(dir.path(), Path::new("git:github.com/a/b"), "agent").unwrap();
        let entry = |body: &str, flags: &[&str]| JournalEntry { blocked_by: None, proofs: Vec::new(), body: body.into(), category: "finding".into(), tags: vec!["t".into()], flags: flags.iter().map(|f| f.to_string()).collect(), salience: None, feature: None };
        let verified = JournalEntry { proofs: vec![".harness/run.log".into()], ..entry("verifies the run", &["verified"]) };
        let verified = pollster_free(m.journal_add(verified)).unwrap().id;
        let spec = pollster_free(m.journal_add(entry("the rule", &["specification", "constraint"]))).unwrap().id;
        let todo = pollster_free(m.journal_add(entry("open work", &["todo"]))).unwrap().id;
        let closed = pollster_free(m.journal_add(entry("dropped work", &["todo"]))).unwrap().id;
        pollster_free(m.more(MemoryOp::JournalAbandon { id: closed, resolution: "dropped".into() })).unwrap();

        let open = |id| pollster_free(m.journal_get(id)).unwrap().unwrap().open;
        assert!(!open(verified), "a verified entry is no open task");
        assert!(!open(spec), "a specification entry is no open task");
        assert!(open(todo), "an open todo is an open task");
        assert!(!open(closed), "a closed todo is no open task");
    }

    /// journal#594: the agenda's `open` array lists work flags only, as `record().open` does.
    #[test]
    fn agenda_open_lists_only_work_flags() {
        let dir = tempfile::tempdir().unwrap();
        let m = JournalMemory::open(dir.path(), Path::new("git:github.com/a/b"), "agent").unwrap();
        let entry = JournalEntry { blocked_by: None, proofs: Vec::new(), body: "a rule still to build".into(), category: "todo".into(), tags: vec!["t".into()], flags: vec!["todo".into(), "specification".into(), "important".into()], salience: None, feature: None };
        pollster_free(m.journal_add(entry)).unwrap();
        let agenda = pollster_free(m.more(MemoryOp::JournalAgenda { limit: 5 })).unwrap();
        let short = &agenda["agenda"][0]["entries"][0];
        assert_eq!(short["open"], serde_json::json!(["todo"]), "marks are no open work: {short}");
    }

    #[test]
    fn the_store_answers_through_the_interface() {
        let dir = tempfile::tempdir().unwrap();
        let m = JournalMemory::open(dir.path(), Path::new("git:github.com/a/b"), "agent").unwrap();
                let entry = JournalEntry { blocked_by: None, proofs: Vec::new(), body: "chose sqlite because readers block".into(), category: "decision".into(), tags: vec!["sqlite".into()], flags: vec!["question".into()], salience: None, feature: None };
        let added = pollster_free(m.journal_add(entry)).unwrap();
        assert_eq!(added.id, 1);
        assert_eq!(added.flags, vec!["question"]);
        assert_eq!(pollster_free(m.journal_search("sqlite")).unwrap()[0].id, 1);
        pollster_free(m.journal_close(1, "done")).unwrap();
        assert!(pollster_free(m.journal_get(1)).unwrap().is_some());

        let chart = pollster_free(m.map_new(MapKind::Flowchart, "deploy", Some("down"))).unwrap();
        assert_eq!((chart.kind, chart.direction.as_str()), (MapKind::Flowchart, "down"));
        let next = NewMapNode { text: "build".into(), kind: "process".into(), after: Some(chart.root), ..Default::default() };
        let chart = pollster_free(m.map_add(chart.id, next)).unwrap();
        assert_eq!(chart.nodes.len(), 2);
        assert_eq!(chart.edges.len(), 1);
        assert!(pollster_free(m.map_read(99)).unwrap().is_none());
    }

    /// journal#1013: journal_list is the interface's own read and honours its limit past the
    /// store's page of 100, newest first, so a check over every binding entry sees them all.
    #[test]
    fn a_list_reads_past_one_page_up_to_its_limit() {
        let dir = tempfile::tempdir().unwrap();
        let m = JournalMemory::open(dir.path(), Path::new("git:github.com/a/b"), "agent").unwrap();
        for n in 0..130 {
            let entry = JournalEntry { blocked_by: None, proofs: Vec::new(), body: format!("CON-{n} rule"), category: "specification".into(), tags: vec!["t".into()], flags: vec!["specification".into()], salience: None, feature: None };
            pollster_free(m.journal_add(entry)).unwrap();
        }
        let list = |limit| pollster_free(m.journal_list(JournalFilter { flags: vec!["specification".into()], limit, ..Default::default() })).unwrap();
        let all = list(500);
        assert_eq!(all.len(), 130, "every entry, not one page");
        assert_eq!((all[0].id, all[129].id), (130, 1), "newest first");
        assert_eq!(list(120).len(), 120);
        assert_eq!(list(7).iter().map(|e| e.id).collect::<Vec<_>>(), [130, 129, 128, 127, 126, 125, 124]);
    }

    /// The plugin's futures are all ready at once; no executor is needed.
    fn pollster_free<T>(mut f: BoxFuture<'_, T>) -> T {
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        match f.as_mut().poll(&mut cx) {
            std::task::Poll::Ready(v) => v,
            std::task::Poll::Pending => panic!("the plugin's future was not ready"),
        }
    }

    #[test]
    fn the_rest_of_the_store_answers_through_the_interface() {
        let dir = tempfile::tempdir().unwrap();
        let m = JournalMemory::open(dir.path(), Path::new("git:github.com/a/b"), "agent").unwrap();
        let more = |op| pollster_free(m.more(op));
        let entry = |body: &str, flags: &[&str]| JournalEntry { blocked_by: None, proofs: Vec::new(), body: body.into(), category: "todo".into(), tags: vec!["t".into()], flags: flags.iter().map(|f| f.to_string()).collect(), salience: None, feature: None };
        let todo = pollster_free(m.journal_add(entry("do the thing", &["todo"]))).unwrap().id;
        let other = pollster_free(m.journal_add(entry("a remark", &[]))).unwrap().id;

        let listed = more(MemoryOp::JournalList { category: None, tags: vec![], flags: vec!["todo".into()], open: Some(true), feature: None, offset: 0, limit: 10 }).unwrap();
        assert_eq!((listed["total"].as_i64(), listed["entries"][0]["id"].as_u64()), (Some(1), Some(todo)));
        let agenda = more(MemoryOp::JournalAgenda { limit: 5 }).unwrap();
        assert_eq!(agenda["agenda"][0]["flag"], "todo");
        assert_eq!(agenda["agenda"][0]["entries"][0]["open"][0], "todo");
        let long = format!("{} the end", "words to be cut ".repeat(40));
        let waits = pollster_free(m.journal_add(JournalEntry { blocked_by: Some(todo), ..entry(&long, &["question"]) })).unwrap().id;
        let agenda = more(MemoryOp::JournalAgenda { limit: 5 }).unwrap();
        let blocked = agenda["agenda"].as_array().unwrap().iter().find(|g| g["flag"] == "blocked").unwrap();
        let short = &blocked["entries"][0];
        assert_eq!(short["id"], waits);
        assert_eq!(short["blocked_by"][0], todo);
        assert!(short["excerpt"].as_str().unwrap().ends_with('…'));
        assert!(!short.to_string().contains("the end"), "the whole body is for journal_get: {short}");
        assert_eq!(more(MemoryOp::JournalMark { id: other, flags: vec!["important".into()] }).unwrap()["marked"][0], "important");
        assert_eq!(more(MemoryOp::JournalUnmark { id: other, flags: vec!["important".into()] }).unwrap()["unmarked"][0], "important");
        assert!(more(MemoryOp::JournalMark { id: other, flags: vec!["nonsense".into()] }).is_err(), "the store's refusals reach the agent");
        assert!(more(MemoryOp::JournalBranch { id: todo }).unwrap().to_string().contains("do the thing"));
        assert_eq!(more(MemoryOp::JournalLink { from: other, to: todo, kind: "cites".into() }).unwrap()["linked"], true);
        assert_eq!(more(MemoryOp::JournalTags { category: None }).unwrap()["tags"][0]["name"], "t");
        assert!(pollster_free(m.journal_close(todo, "no evidence")).is_err(), "a todo still closes only with evidence");
        let (first, second) = (pollster_free(m.journal_add(entry("blocker", &["question"]))).unwrap().id, pollster_free(m.journal_add(entry("blocked", &["question"]))).unwrap().id);
        assert_eq!(more(MemoryOp::JournalBlock { id: second, by: first }).unwrap()["blocked_by"][0], first);
        assert_eq!(pollster_free(m.journal_get(second)).unwrap().unwrap().blocked_by, [first]);
        let refused = pollster_free(m.journal_close(second, "answered")).unwrap_err().to_string();
        assert!(refused.contains("blocked by"), "{refused}");
        assert_eq!(more(MemoryOp::JournalUnblock { id: second, by: first }).unwrap()["lifted"], true);
        pollster_free(m.journal_close(second, "answered")).unwrap();
        let third = JournalEntry { blocked_by: Some(first), ..entry("waits at birth", &["question"]) };
        let third = pollster_free(m.journal_add(third)).unwrap();
        assert_eq!(third.blocked_by, [first], "an entry says what holds it as soon as it is written");
        assert_eq!(more(MemoryOp::JournalAbandon { id: todo, resolution: "dropped".into() }).unwrap()["abandoned"][0], "todo");
        assert_eq!(more(MemoryOp::JournalReopen { id: todo, flags: vec![] }).unwrap()["reopened"][0], "todo");

        let map = pollster_free(m.map_new(MapKind::MindMap, "topic", None)).unwrap();
        let added = pollster_free(m.map_add(map.id, NewMapNode { text: "a".into(), ..Default::default() })).unwrap();
        let added = pollster_free(m.map_add(added.id, NewMapNode { text: "b".into(), ..Default::default() })).unwrap();
        let nodes: Vec<u64> = added.nodes.iter().filter(|n| n.text != "topic").map(|n| n.id).collect();
        more(MemoryOp::MapEdit { map: map.id, node: nodes[0], text: Some("a2".into()), kind: Some("fact".into()) }).unwrap();
        more(MemoryOp::MapNodeState { map: map.id, node: nodes[0], state: "done".into() }).unwrap();
        more(MemoryOp::MapLink { map: map.id, from: nodes[0], to: nodes[1], label: "leads to".into(), refs: vec![todo], to_map: None }).unwrap();
        assert_eq!(more(MemoryOp::MapRef { map: map.id, node: nodes[1], entries: vec![other] }).unwrap()["added"], 1);
        let read = pollster_free(m.map_read(map.id)).unwrap().unwrap();
        let first = read.nodes.iter().find(|n| n.id == nodes[0]).unwrap();
        assert_eq!((first.text.as_str(), first.state.as_str()), ("a2", "done"));
        assert_eq!(read.edges[0].label, "leads to");
        // CON-196: where two maps cross, a link joins their graphs; both maps show it.
        let other_map = pollster_free(m.map_new(MapKind::Flowchart, "flow", None)).unwrap();
        let step = pollster_free(m.map_add(other_map.id, NewMapNode { text: "step".into(), kind: "process".into(), ..Default::default() })).unwrap();
        let step = step.nodes.iter().find(|n| n.text == "step").unwrap().id;
        let linked = more(MemoryOp::MapLink { map: map.id, from: nodes[1], to: step, label: "is built by".into(), refs: vec![], to_map: Some(other_map.id) }).unwrap();
        assert_eq!(linked["to_map"], other_map.id);
        let (here, there) = (pollster_free(m.map_read(map.id)).unwrap().unwrap(), pollster_free(m.map_read(other_map.id)).unwrap().unwrap());
        let link = harness_api::MapCrossLink { from_map: map.id, from_node: nodes[1], to_map: other_map.id, to_node: step, label: "is built by".into() };
        assert_eq!((here.links.clone(), there.links.clone()), (vec![link.clone()], vec![link]), "both maps show it");
        assert_eq!(here.edges.len(), 1, "a cross link is not an edge of the map");
        assert!(more(MemoryOp::MapLink { map: map.id, from: nodes[1], to: nodes[0], label: "x".into(), refs: vec![], to_map: Some(other_map.id) }).is_err(), "the node must be in the map named");
        more(MemoryOp::MapClose { map: map.id }).unwrap();
        assert!(!pollster_free(m.map_list()).unwrap().iter().any(|(id, _)| *id == map.id), "a closed map is off the list");
    }
}
