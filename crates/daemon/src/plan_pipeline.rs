//! The plan pipeline (CON-226, journal#2300, journal#2305): an approved plan run task by task. Its
//! flowchart is a chain from a start node through one node per todo to an end node; each todo
//! closed with its verification moves it on. Kept in `<data>/pipelines/plan.json`, so a restart of
//! the daemon keeps it.

use std::path::{Path, PathBuf};

use harness_api::MapData;
use serde::{Deserialize, Serialize};

/// One task of the plan: its node on the chart and the todo it stands for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Task {
    pub node: u64,
    pub todo: u64,
    pub done: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "state")]
pub enum State {
    Running,
    Paused { why: String },
    Done,
}

/// A plan pipeline of one session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pipeline {
    pub session: String,
    pub root: String,
    pub map: u64,
    pub start: u64,
    pub end: u64,
    pub tasks: Vec<Task>,
    pub exit_at_end: bool,
    #[serde(flatten)]
    pub state: State,
}

impl Pipeline {
    /// The first task not done, in order.
    pub fn current(&self) -> Option<&Task> {
        self.tasks.iter().find(|t| !t.done)
    }

    /// The done tasks' nodes, for the chart's card.
    pub fn done_nodes(&self) -> Vec<u64> {
        self.tasks.iter().filter(|t| t.done).map(|t| t.node).collect()
    }
}

/// A plan's chain: its start node, its end node, and its tasks in order as (node, todo).
pub type Chain = (u64, u64, Vec<(u64, u64)>);

/// The chain a plan's flowchart is: its start, its end, and its tasks in order, each a node with one
/// todo in its refs. Anything else is refused, saying why.
pub fn chain(map: &MapData) -> Result<Chain, String> {
    let of_kind = |kind: &str| map.nodes.iter().filter(|n| n.kind == kind && n.id != map.root).map(|n| n.id).collect::<Vec<_>>();
    let (starts, ends) = (of_kind("start"), of_kind("end"));
    let [start] = starts[..] else { return Err(format!("flowchart #{} needs one start node, it has {}", map.id, starts.len())) };
    let [end] = ends[..] else { return Err(format!("flowchart #{} needs one end node, it has {}", map.id, ends.len())) };
    let out = |from: u64| map.edges.iter().filter(|e| e.from == from).map(|e| e.to).collect::<Vec<_>>();
    let mut tasks = Vec::new();
    let mut at = start;
    let mut seen = vec![start];
    while at != end {
        let next = out(at);
        let [next] = next[..] else {
            return Err(if next.is_empty() { format!("node {at} leads nowhere: a plan's chart goes from start to end") } else { format!("node {at} has {} arrows out: a plan's chart is a chain, one task after another", next.len()) });
        };
        if seen.contains(&next) {
            return Err(format!("node {next} is reached twice: a plan's chart has no loop"));
        }
        seen.push(next);
        if next != end {
            let node = map.nodes.iter().find(|n| n.id == next).ok_or(format!("node {next} is not on the chart"))?;
            let [todo] = node.refs[..] else { return Err(format!("node {next} ('{}') must name its one todo in its refs, it has {}", node.text, node.refs.len())) };
            tasks.push((next, todo));
        }
        at = next;
    }
    if tasks.is_empty() {
        return Err("the plan's chart has no task between its start and its end".to_string());
    }
    if let Some(stray) = map.nodes.iter().find(|n| n.id != map.root && !seen.contains(&n.id)) {
        return Err(format!("node {} ('{}') is not on the chain from start to end", stray.id, stray.text));
    }
    Ok((start, end, tasks))
}

/// Where the pipelines are kept.
pub fn path(data_dir: &Path) -> PathBuf {
    data_dir.join("pipelines").join("plan.json")
}

pub fn load(data_dir: &Path) -> Vec<Pipeline> {
    std::fs::read_to_string(path(data_dir)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

/// Written whole, through a file beside it, so a crash leaves the old or the new.
pub fn save(data_dir: &Path, pipelines: &[Pipeline]) -> Result<(), String> {
    let file = path(data_dir);
    std::fs::create_dir_all(file.parent().expect("a folder")).map_err(|e| e.to_string())?;
    let next = file.with_extension("json.next");
    std::fs::write(&next, serde_json::to_string_pretty(pipelines).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    std::fs::rename(&next, &file).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use harness_api::{MapEdge, MapKind, MapNode};

    fn node(id: u64, kind: &str, refs: &[u64]) -> MapNode {
        MapNode { id, parent: Some(1), kind: kind.into(), text: format!("n{id}"), state: "open".into(), refs: refs.to_vec(), member: None }
    }

    fn edge(from: u64, to: u64) -> MapEdge {
        MapEdge { from, to, label: String::new(), refs: vec![] }
    }

    fn map(nodes: Vec<MapNode>, edges: Vec<MapEdge>) -> MapData {
        let mut all = vec![MapNode { id: 1, parent: None, kind: "topic".into(), text: "plan".into(), state: "open".into(), refs: vec![], member: None }];
        all.extend(nodes);
        MapData { id: 9, title: "plan".into(), kind: MapKind::Flowchart, direction: "right".into(), root: 1, nodes: all, edges, links: vec![] }
    }

    #[test]
    fn a_chain_of_todos_is_read_in_order() {
        let m = map(vec![node(2, "start", &[]), node(3, "process", &[100]), node(4, "process", &[101]), node(5, "end", &[])], vec![edge(1, 2), edge(2, 3), edge(3, 4), edge(4, 5)]);
        assert_eq!(chain(&m), Ok((2, 5, vec![(3, 100), (4, 101)])));
    }

    #[test]
    fn what_is_no_chain_is_refused() {
        let branch = map(vec![node(2, "start", &[]), node(3, "process", &[100]), node(4, "process", &[101]), node(5, "end", &[])], vec![edge(2, 3), edge(3, 4), edge(3, 5), edge(4, 5)]);
        assert!(chain(&branch).unwrap_err().contains("arrows out"));
        let no_ref = map(vec![node(2, "start", &[]), node(3, "process", &[]), node(5, "end", &[])], vec![edge(2, 3), edge(3, 5)]);
        assert!(chain(&no_ref).unwrap_err().contains("one todo"));
        let stray = map(vec![node(2, "start", &[]), node(3, "process", &[100]), node(5, "end", &[]), node(6, "note", &[])], vec![edge(2, 3), edge(3, 5)]);
        assert!(chain(&stray).unwrap_err().contains("not on the chain"));
        let empty = map(vec![node(2, "start", &[]), node(5, "end", &[])], vec![edge(2, 5)]);
        assert!(chain(&empty).unwrap_err().contains("no task"));
        let two_starts = map(vec![node(2, "start", &[]), node(3, "start", &[]), node(5, "end", &[])], vec![]);
        assert!(chain(&two_starts).unwrap_err().contains("one start"));
    }

    #[test]
    fn pipelines_are_kept_across_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let p = Pipeline { session: "s".into(), root: "/r".into(), map: 9, start: 2, end: 5, tasks: vec![Task { node: 3, todo: 100, done: true }, Task { node: 4, todo: 101, done: false }], exit_at_end: true, state: State::Paused { why: "x".into() } };
        save(dir.path(), std::slice::from_ref(&p)).unwrap();
        let back = load(dir.path());
        assert_eq!(back, vec![p.clone()]);
        assert_eq!(back[0].current().map(|t| t.todo), Some(101));
    }
}
