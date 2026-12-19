//! The plan pipeline (CON-226, journal#2300, journal#2305): an approved plan run task by task. Its
//! flowchart is a chain from a start node through one node per todo to an end node; each todo
//! closed with its verification moves it on. Kept in `<data>/pipelines/plan.json`, so a restart of
//! the daemon keeps it.

use std::path::{Path, PathBuf};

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

/// Live state machine phase of an optional terminal Verifier-Subagent Gate (CON-244).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case", tag = "phase")]
pub enum VerifyPhase {
    /// Earlier implementation tasks are still running; the Verifier has not spawned yet.
    #[default]
    Pending,
    /// Terminal node reached; harness is spawning the sibling Verifier tab.
    Spawning,
    /// Verifier subagent is inspecting the work in round `round`.
    InReview { round: u32 },
    /// Verifier rejected round `round` with structured defects; Implementer must fix & resubmit.
    ReworkRequested { round: u32, defects: String },
    /// Verifier approved & closed the gate via `pipeline_verify_approve`.
    Approved { round: u32, proof: String },
}

/// Configuration and live state of a pipeline's optional terminal Verifier-Subagent Gate (CON-244).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifierGate {
    pub todo: u64,
    pub node: u64,
    #[serde(default)]
    pub protocol: Option<String>,
    #[serde(default)]
    pub criteria: String,
    #[serde(default)]
    pub adapter: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub verifier_session: Option<String>,
    #[serde(default)]
    pub verifier_nick: Option<String>,
    #[serde(default)]
    pub phase: VerifyPhase,
}

impl VerifierGate {
    /// Current review round number (0 before review begins).
    pub fn round(&self) -> u32 {
        match &self.phase {
            VerifyPhase::Pending | VerifyPhase::Spawning => 0,
            VerifyPhase::InReview { round }
            | VerifyPhase::ReworkRequested { round, .. }
            | VerifyPhase::Approved { round, .. } => *round,
        }
    }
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verifier: Option<VerifierGate>,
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

pub use harness_api::plan_chain::{Chain, chain};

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
    use harness_api::{MapData, MapEdge, MapKind, MapNode};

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
        let p = Pipeline { session: "s".into(), root: "/r".into(), map: 9, start: 2, end: 5, tasks: vec![Task { node: 3, todo: 100, done: true }, Task { node: 4, todo: 101, done: false }], exit_at_end: true, verifier: None, state: State::Paused { why: "x".into() } };
        save(dir.path(), std::slice::from_ref(&p)).unwrap();
        let back = load(dir.path());
        assert_eq!(back, vec![p.clone()]);
        assert_eq!(back[0].current().map(|t| t.todo), Some(101));
    }

    #[test]
    fn verifier_gate_persists_across_daemon_restart() {
        let dir = tempfile::tempdir().unwrap();
        let gate = VerifierGate {
            todo: 202,
            node: 4,
            protocol: Some("strict-qa".into()),
            criteria: "All 3D meshes watertight and unit tests green".into(),
            adapter: Some("claude-code".into()),
            model: Some("claude-sonnet-4-6".into()),
            verifier_session: Some("sess-verifier-1".into()),
            verifier_nick: Some("verifier-f9".into()),
            phase: VerifyPhase::ReworkRequested { round: 2, defects: "Missing bevel on handle".into() },
        };
        let p = Pipeline {
            session: "sess-impl".into(),
            root: "/proj".into(),
            map: 9,
            start: 2,
            end: 5,
            tasks: vec![Task { node: 3, todo: 201, done: true }, Task { node: 4, todo: 202, done: false }],
            exit_at_end: false,
            verifier: Some(gate.clone()),
            state: State::Running,
        };
        save(dir.path(), std::slice::from_ref(&p)).unwrap();
        let back = load(dir.path());
        assert_eq!(back, vec![p]);
        assert_eq!(back[0].verifier.as_ref().map(|v| v.round()), Some(2));
        assert_eq!(back[0].verifier, Some(gate));
    }
}
