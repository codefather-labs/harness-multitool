//! The search benchmark (CON-227 S0, journal#2343): a project's exported graph loaded into a
//! journal of its own, and a fixed set of queries run against it, each with the entries that answer
//! it. It measures what an agent's journal_search finds: recall@10, MRR@10, and reach (the answer
//! is a hit, or linked from a hit one hop away).

use std::collections::BTreeMap;

use anyhow::{Context, Result};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::journal;

/// One query of the set.
#[derive(Debug, Clone, Deserialize)]
pub struct Query {
    pub q: String,
    pub kind: String,
    pub query: String,
    pub expected: Vec<i64>,
    /// What an agent passes as `also` (S1): other wordings of the same question.
    #[serde(default)]
    pub also: Vec<String>,
}

/// How the queries are searched.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mode {
    /// The query alone, as journal_search ran before CON-227.
    Lexical,
    /// The query and its `also`, fused (S1), the query weighted as given.
    Expansion(f64),
}

/// One query's outcome.
#[derive(Debug, Clone, Serialize)]
pub struct Outcome {
    pub q: String,
    pub kind: String,
    /// The rank (1-based) of the first expected entry among the hits, if found.
    pub rank: Option<usize>,
    /// An expected entry is a hit or linked one hop from a hit.
    pub reached: bool,
}

/// Recall@10, MRR@10 and reach over some outcomes.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Scores {
    pub queries: usize,
    pub recall_at_10: f64,
    pub mrr_at_10: f64,
    pub reach: f64,
}

pub fn scores(outcomes: &[&Outcome]) -> Scores {
    let n = outcomes.len().max(1) as f64;
    let found = outcomes.iter().filter(|o| o.rank.is_some()).count() as f64;
    let mrr: f64 = outcomes.iter().filter_map(|o| o.rank).map(|r| 1.0 / r as f64).sum();
    let reached = outcomes.iter().filter(|o| o.reached).count() as f64;
    // An empty f64 sum is -0.0: + 0.0 makes it 0.
    let round = |x: f64| (x * 1000.0).round() / 1000.0 + 0.0;
    Scores { queries: outcomes.len(), recall_at_10: round(found / n), mrr_at_10: round(mrr / n), reach: round(reached / n) }
}

/// The graph export's entries and their written links, loaded into `conn` with their own ids
/// (the export's ids run from 1 with no gap). `deprecated` is kept, since search ranks by it.
pub fn load_graph(conn: &mut Connection, graph: &Value) -> Result<usize> {
    let mut entries: Vec<&Value> = graph["items"].as_array().context("a graph export has items")?.iter().filter(|i| i["t"] == "entry").map(|i| &i["entry"]).collect();
    entries.sort_by_key(|e| e["id"].as_i64().unwrap_or(0));
    for (n, e) in entries.iter().enumerate() {
        let id = e["id"].as_i64().context("an entry has an id")?;
        anyhow::ensure!(id == n as i64 + 1, "the export's ids are not 1..N: {id} at {}", n + 1);
        let deprecated = e["flags"].as_array().is_some_and(|f| f.iter().any(|f| f["flag"] == "deprecated"));
        let tags: Vec<String> = e["tags"].as_array().map(|t| t.iter().filter_map(|t| t.as_str().map(str::to_string)).collect()).filter(|t: &Vec<String>| !t.is_empty()).unwrap_or_else(|| vec!["bench".to_string()]);
        let entry = journal::NewEntry {
            body: e["body"].as_str().unwrap_or_default().to_string(),
            category: e["category"].as_str().unwrap_or("note").to_string(),
            tags,
            salience: e["salience"].as_str().unwrap_or("medium").to_string(),
            flags: if deprecated { vec!["deprecated".to_string()] } else { Vec::new() },
            foreign: true,
            ..Default::default()
        };
        // Each at its own time, a second apart, so no two count as one written twice.
        let (_, got) = journal::add(conn, &entry, e["created_at"].as_i64().unwrap_or(0) + n as i64)?;
        anyhow::ensure!(got == id, "entry {id} was stored as {got}");
    }
    for e in &entries {
        let id = e["id"].as_i64().unwrap_or(0);
        for l in e["links"].as_array().into_iter().flatten() {
            let kind = l["kind"].as_str().unwrap_or_default();
            if l["dir"] == "out" && journal::LINK_KINDS.contains(&kind) {
                journal::link(conn, id, l["id"].as_i64().unwrap_or(0), kind)?;
            }
        }
    }
    Ok(entries.len())
}

/// The hits for one query, as journal_search finds them in `mode`.
pub fn hits(conn: &Connection, q: &Query, mode: Mode) -> Result<Vec<i64>> {
    let filter = journal::Filter::default();
    let ids = match mode {
        Mode::Lexical => journal::search(conn, &q.query, None, journal::SearchMode::Lexical, &filter, 10)?.1.into_iter().map(|h| h.entry.id).collect(),
        Mode::Expansion(weight) => journal::search_weighted(conn, &q.query, &q.also, weight, &filter, 10)?.into_iter().map(|h| h.entry.id).collect(),
    };
    Ok(ids)
}

/// Runs every query; answers each outcome and the scores per kind and in all.
/// `mentions`: the hits' derived mentions count toward reach (S2), as journal_search shows them.
pub fn run(conn: &Connection, queries: &[Query], mode: Mode, mentions: bool) -> Result<(Vec<Outcome>, BTreeMap<String, Scores>)> {
    let mut outcomes = Vec::new();
    for q in queries {
        let found = hits(conn, q, mode)?;
        let rank = found.iter().position(|id| q.expected.contains(id)).map(|p| p + 1);
        let near = journal::graph_with(conn, &found, 1, 0, 0, mentions)?.linked.into_iter().map(|n| n.id).collect::<Vec<_>>();
        let reached = rank.is_some() || near.iter().any(|id| q.expected.contains(id));
        outcomes.push(Outcome { q: q.q.clone(), kind: q.kind.clone(), rank, reached });
    }
    let mut by_kind = BTreeMap::new();
    let kinds: Vec<String> = outcomes.iter().map(|o| o.kind.clone()).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
    for kind in kinds {
        by_kind.insert(kind.clone(), scores(&outcomes.iter().filter(|o| o.kind == kind).collect::<Vec<_>>()));
    }
    by_kind.insert("all".to_string(), scores(&outcomes.iter().collect::<Vec<_>>()));
    Ok((outcomes, by_kind))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scores_count_as_they_should() {
        let o = |rank: Option<usize>, reached: bool| Outcome { q: "q".into(), kind: "k".into(), rank, reached };
        let all = [o(Some(1), true), o(Some(4), true), o(None, true), o(None, false)];
        let s = scores(&all.iter().collect::<Vec<_>>());
        assert_eq!(s, Scores { queries: 4, recall_at_10: 0.5, mrr_at_10: 0.313, reach: 0.75 });
    }
}
