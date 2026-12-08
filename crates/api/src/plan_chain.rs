//! A plan's chart as a chain of its todos (CON-226): shared by the daemon, which runs the pipeline,
//! and by plan mode's exit, which checks the chart before the person is asked.

use crate::MapData;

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
