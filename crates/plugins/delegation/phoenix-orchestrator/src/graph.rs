//! Deterministic inspection of a persisted Phoenix task plan.
//!
//! [`crate::flow`] reports the shape of an expression it has just compiled. This module answers
//! the same questions about a plan that already exists in SQLite: which tasks are roots, how do
//! branches join, what is on the critical path, which edges are still undecided and which nodes
//! can no longer run. It performs no execution and no persistence, so the API, the CLI and the
//! scheduler can all read the same analysis without a second source of truth.
//!
//! The graph model is deliberately independent of the storage rows: the caller maps persisted
//! tasks and edges onto [`PlanNode`] and [`PlanEdge`], and this module only reasons about the
//! resulting DAG. That keeps the analysis testable without a database and keeps the storage
//! schema out of the orchestration contract.

use std::collections::{BTreeMap, BTreeSet};

use phoenix_core::{PhoenixError, Result};
use serde::{Deserialize, Serialize};

/// Upper bound on the number of task nodes in one inspected plan.
pub const MAX_GRAPH_NODES: usize = 512;
/// Upper bound on the number of dependency edges in one inspected plan.
pub const MAX_GRAPH_EDGES: usize = 4096;
/// Upper bound on the number of enumerated root-to-terminal paths.
pub const MAX_REPORTED_PATHS: usize = 256;
/// Upper bound on the generated DOT document.
pub const MAX_DOT_BYTES: usize = 256 * 1024;

/// A task of the inspected plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanNode {
    pub id: String,
    pub title: String,
    pub role: Option<String>,
    /// Persisted task state, e.g. `pending`, `running`, `completed`, `failed`, `skipped`.
    pub state: String,
    pub assigned_bot: Option<String>,
    pub attempts: i64,
}

/// Persisted branch decision of one conditional edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EdgeOutcome {
    /// The condition selected the branch.
    Taken,
    /// The condition rejected the branch.
    Rejected,
    /// The source task has not finished, so the condition was not evaluated yet.
    Undecided,
}

/// A dependency edge of the inspected plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanEdge {
    pub from: String,
    pub to: String,
    /// Bounded, declarative condition text. `None` marks an unconditional edge.
    pub condition: Option<String>,
    pub outcome: Option<EdgeOutcome>,
}

impl PlanEdge {
    /// Whether the edge carries a branch condition.
    pub fn is_conditional(&self) -> bool {
        self.condition.is_some()
    }
}

/// Task states that satisfy a dependency without a branch condition.
const SATISFIED_STATES: [&str; 2] = ["completed", "skipped"];

/// Counted task states in the inspected plan.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GraphProgress {
    /// Number of tasks per persisted state.
    pub by_state: BTreeMap<String, usize>,
    pub completed: usize,
    pub failed: usize,
    pub skipped: usize,
    pub running: usize,
    pub pending: usize,
    /// Tasks whose every incoming branch was rejected, so they can no longer run.
    pub blocked: usize,
    /// Tasks whose prerequisites are satisfied right now.
    pub ready: usize,
    /// Conditional edges whose source task has not finished yet.
    pub undecided_edges: usize,
}

/// Structural report of one inspected plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GraphAnalysis {
    pub node_count: usize,
    pub edge_count: usize,
    pub roots: Vec<String>,
    pub terminals: Vec<String>,
    pub topological_layers: Vec<Vec<String>>,
    pub paths: Vec<Vec<String>>,
    pub paths_truncated: bool,
    /// The longest dependency chain in the plan. Its length bounds the plan's runtime.
    pub critical_path: Vec<String>,
    pub critical_path_length: usize,
    /// Tasks that can run right now.
    pub ready_nodes: Vec<String>,
    /// Tasks that can no longer run because every incoming branch was rejected.
    pub blocked_nodes: Vec<String>,
    pub progress: GraphProgress,
    /// Graphviz DOT rendering of the plan.
    pub dot: String,
    pub dot_truncated: bool,
}

/// A plan and its structural report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanGraph {
    pub nodes: Vec<PlanNode>,
    pub edges: Vec<PlanEdge>,
    pub analysis: GraphAnalysis,
}

/// Analyze a persisted plan.
///
/// The plan must be a DAG: a cycle is reported as an error instead of being silently pruned,
/// because Phoenix validates the DAG when the plan is written and a cycle here means the
/// persisted rows disagree with that validation.
pub fn analyze_plan(nodes: &[PlanNode], edges: &[PlanEdge]) -> Result<PlanGraph> {
    if nodes.is_empty() || nodes.len() > MAX_GRAPH_NODES {
        return Err(invalid(format!(
            "plan must contain 1..{MAX_GRAPH_NODES} task nodes"
        )));
    }
    if edges.len() > MAX_GRAPH_EDGES {
        return Err(invalid(format!(
            "plan exceeds {MAX_GRAPH_EDGES} dependency edges"
        )));
    }
    let mut known = BTreeSet::new();
    for node in nodes {
        if node.id.trim().is_empty() {
            return Err(invalid("task node ids cannot be empty"));
        }
        if !known.insert(node.id.clone()) {
            return Err(invalid(format!("duplicate task node id `{}`", node.id)));
        }
    }
    let mut outgoing: BTreeMap<String, BTreeSet<String>> = nodes
        .iter()
        .map(|node| (node.id.clone(), BTreeSet::new()))
        .collect();
    let mut indegree: BTreeMap<String, usize> =
        nodes.iter().map(|node| (node.id.clone(), 0usize)).collect();
    let mut seen_edges = BTreeSet::new();
    for edge in edges {
        if !known.contains(&edge.from) || !known.contains(&edge.to) {
            return Err(invalid(format!(
                "dependency edge `{}` -> `{}` references an unknown task",
                edge.from, edge.to
            )));
        }
        if edge.from == edge.to {
            return Err(invalid(format!(
                "dependency edge `{}` -> `{}` is a self dependency",
                edge.from, edge.to
            )));
        }
        if !seen_edges.insert((edge.from.clone(), edge.to.clone())) {
            return Err(invalid(format!(
                "duplicate dependency edge `{}` -> `{}`",
                edge.from, edge.to
            )));
        }
        outgoing
            .get_mut(&edge.from)
            .ok_or_else(|| invalid("dependency source is missing"))?
            .insert(edge.to.clone());
        *indegree
            .get_mut(&edge.to)
            .ok_or_else(|| invalid("dependency target is missing"))? += 1;
    }

    let roots = indegree
        .iter()
        .filter_map(|(node, degree)| (*degree == 0).then_some(node.clone()))
        .collect::<Vec<_>>();
    let terminals = outgoing
        .iter()
        .filter_map(|(node, targets)| targets.is_empty().then_some(node.clone()))
        .collect::<Vec<_>>();

    // Kahn layering also proves the plan is acyclic.
    let mut frontier = roots.clone();
    let mut remaining = indegree.clone();
    let mut layers: Vec<Vec<String>> = Vec::new();
    let mut order: Vec<String> = Vec::with_capacity(nodes.len());
    while !frontier.is_empty() {
        frontier.sort();
        order.extend(frontier.iter().cloned());
        let mut next = BTreeSet::new();
        for node in &frontier {
            for target in outgoing.get(node).into_iter().flatten() {
                let degree = remaining
                    .get_mut(target)
                    .ok_or_else(|| invalid("dependency target is missing"))?;
                *degree -= 1;
                if *degree == 0 {
                    next.insert(target.clone());
                }
            }
        }
        layers.push(frontier);
        frontier = next.into_iter().collect();
    }
    if order.len() != nodes.len() {
        return Err(invalid("plan contains a dependency cycle"));
    }

    let incoming = build_incoming(edges);
    let node_states = nodes
        .iter()
        .map(|node| (node.id.clone(), node.state.clone()))
        .collect::<BTreeMap<_, _>>();
    let (ready_nodes, blocked_nodes) = partition_readiness(nodes, &incoming, &node_states);

    let critical_path = longest_chain(&order, &incoming);
    let progress = count_progress(nodes, edges, &blocked_nodes);
    let (dot, dot_truncated) = render_dot(nodes, edges);

    let mut paths = Vec::new();
    let mut path = Vec::new();
    let mut paths_truncated = false;
    for root in &roots {
        collect_paths(
            root,
            &outgoing,
            &terminals,
            &mut path,
            &mut paths,
            &mut paths_truncated,
        );
        if paths_truncated {
            break;
        }
    }

    Ok(PlanGraph {
        nodes: nodes.to_vec(),
        edges: edges.to_vec(),
        analysis: GraphAnalysis {
            node_count: nodes.len(),
            edge_count: edges.len(),
            roots,
            terminals,
            topological_layers: layers,
            paths,
            paths_truncated,
            critical_path_length: critical_path.len(),
            critical_path,
            ready_nodes,
            blocked_nodes,
            progress,
            dot,
            dot_truncated,
        },
    })
}

fn build_incoming(edges: &[PlanEdge]) -> BTreeMap<String, Vec<PlanEdge>> {
    let mut incoming: BTreeMap<String, Vec<PlanEdge>> = BTreeMap::new();
    for edge in edges {
        incoming
            .entry(edge.to.clone())
            .or_default()
            .push(edge.clone());
    }
    incoming
}

/// Split the tasks into the ones that can run now and the ones that can no longer run.
///
/// A task with conditional edges waits for every incoming branch decision: it becomes ready when
/// all of them are decided and at least one was taken, and blocked when all of them were
/// rejected. A task with unconditional edges waits for every source task to have completed or
/// been skipped. A task that already reached a terminal state is never reported, because it
/// cannot run again and its branch outcome is already recorded.
fn partition_readiness(
    nodes: &[PlanNode],
    incoming: &BTreeMap<String, Vec<PlanEdge>>,
    node_states: &BTreeMap<String, String>,
) -> (Vec<String>, Vec<String>) {
    let mut ready = Vec::new();
    let mut blocked = Vec::new();
    for node in nodes {
        if is_terminal_state(&node.state) {
            continue;
        }
        let incoming_edges = incoming.get(&node.id).map(Vec::as_slice).unwrap_or(&[]);
        if incoming_edges.is_empty() {
            ready.push(node.id.clone());
            continue;
        }
        let conditional = incoming_edges.iter().any(PlanEdge::is_conditional);
        if conditional {
            let all_decided = incoming_edges.iter().all(|edge| {
                edge.outcome
                    .is_some_and(|outcome| outcome != EdgeOutcome::Undecided)
            });
            let any_taken = incoming_edges
                .iter()
                .any(|edge| edge.outcome == Some(EdgeOutcome::Taken));
            if all_decided && !any_taken {
                blocked.push(node.id.clone());
                continue;
            }
            let sources_satisfied = incoming_edges.iter().all(|edge| {
                edge.is_conditional()
                    || node_states
                        .get(&edge.from)
                        .is_some_and(|state| SATISFIED_STATES.contains(&state.as_str()))
            });
            if all_decided && any_taken && sources_satisfied {
                ready.push(node.id.clone());
            }
            continue;
        }
        let sources_satisfied = incoming_edges.iter().all(|edge| {
            node_states
                .get(&edge.from)
                .is_some_and(|state| SATISFIED_STATES.contains(&state.as_str()))
        });
        if sources_satisfied {
            ready.push(node.id.clone());
        }
    }
    (ready, blocked)
}

/// Task states after which a task cannot run again.
fn is_terminal_state(state: &str) -> bool {
    matches!(
        state,
        "completed" | "failed" | "skipped" | "cancelled" | "blocked"
    )
}

/// The longest dependency chain, which bounds how long the plan can take.
///
/// Only unconditional dependencies extend the chain: a conditional branch may never be taken, so
/// it is not guaranteed serial work.
fn longest_chain(order: &[String], incoming: &BTreeMap<String, Vec<PlanEdge>>) -> Vec<String> {
    let mut best_length: BTreeMap<String, usize> = BTreeMap::new();
    let mut best_end = String::new();
    for node in order {
        let mut length = 1usize;
        if let Some(edges) = incoming.get(node) {
            for edge in edges {
                if edge.is_conditional() {
                    continue;
                }
                let predecessor = best_length.get(&edge.from).copied().unwrap_or(0);
                length = length.max(predecessor + 1);
            }
        }
        best_length.insert(node.clone(), length);
        if length > best_length.get(&best_end).copied().unwrap_or(0) {
            best_end = node.clone();
        }
    }
    if best_end.is_empty() {
        return Vec::new();
    }
    // Walk the chain backwards through the longest unconditional predecessor.
    let mut chain = vec![best_end.clone()];
    let mut current = best_end;
    loop {
        let mut predecessor: Option<String> = None;
        if let Some(edges) = incoming.get(&current) {
            for edge in edges {
                if edge.is_conditional() {
                    continue;
                }
                let candidate = best_length.get(&edge.from).copied().unwrap_or(0);
                let best = predecessor
                    .as_ref()
                    .and_then(|value| best_length.get(value).copied())
                    .unwrap_or(0);
                if candidate > best {
                    predecessor = Some(edge.from.clone());
                }
            }
        }
        match predecessor {
            Some(node) => {
                chain.push(node.clone());
                current = node;
            }
            None => break,
        }
    }
    chain.reverse();
    chain
}

fn count_progress(
    nodes: &[PlanNode],
    edges: &[PlanEdge],
    blocked_nodes: &[String],
) -> GraphProgress {
    let mut progress = GraphProgress::default();
    for node in nodes {
        *progress.by_state.entry(node.state.clone()).or_insert(0) += 1;
        match node.state.as_str() {
            "completed" => progress.completed += 1,
            "failed" => progress.failed += 1,
            "skipped" => progress.skipped += 1,
            "running" => progress.running += 1,
            _ => progress.pending += 1,
        }
    }
    progress.blocked = blocked_nodes.len();
    progress.undecided_edges = edges
        .iter()
        .filter(|edge| {
            edge.is_conditional()
                && edge
                    .outcome
                    .is_none_or(|outcome| outcome == EdgeOutcome::Undecided)
        })
        .count();
    progress
}

fn collect_paths(
    node: &str,
    outgoing: &BTreeMap<String, BTreeSet<String>>,
    terminals: &[String],
    path: &mut Vec<String>,
    paths: &mut Vec<Vec<String>>,
    truncated: &mut bool,
) {
    if paths.len() >= MAX_REPORTED_PATHS {
        *truncated = true;
        return;
    }
    path.push(node.to_owned());
    if terminals.iter().any(|terminal| terminal == node) {
        paths.push(path.clone());
    } else if let Some(targets) = outgoing.get(node) {
        for target in targets {
            collect_paths(target, outgoing, terminals, path, paths, truncated);
            if *truncated {
                break;
            }
        }
    }
    path.pop();
}

/// Render the plan as a Graphviz DOT document.
fn render_dot(nodes: &[PlanNode], edges: &[PlanEdge]) -> (String, bool) {
    let mut dot = String::from("digraph phoenix_plan {\n");
    for node in nodes {
        // The label is escaped field by field so the DOT newline escape survives.
        let label = format!("{}\\n{}", dot_escape(&node.title), dot_escape(&node.state));
        dot.push_str(&format!(
            "  \"{}\" [label=\"{}\"];\n",
            dot_escape(&node.id),
            label
        ));
    }
    for edge in edges {
        match (&edge.condition, edge.outcome) {
            (None, _) => dot.push_str(&format!(
                "  \"{}\" -> \"{}\";\n",
                dot_escape(&edge.from),
                dot_escape(&edge.to)
            )),
            (Some(condition), outcome) => {
                let suffix = match outcome {
                    Some(EdgeOutcome::Taken) => " [taken]",
                    Some(EdgeOutcome::Rejected) => " [rejected]",
                    _ => "",
                };
                dot.push_str(&format!(
                    "  \"{}\" -> \"{}\" [label=\"{}{}\"];\n",
                    dot_escape(&edge.from),
                    dot_escape(&edge.to),
                    dot_escape(condition),
                    suffix
                ));
            }
        }
    }
    dot.push_str("}\n");
    if dot.len() <= MAX_DOT_BYTES {
        (dot, false)
    } else {
        let mut end = MAX_DOT_BYTES;
        while end > 0 && !dot.is_char_boundary(end) {
            end -= 1;
        }
        dot.truncate(end);
        (dot, true)
    }
}

fn dot_escape(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

fn invalid(message: impl Into<String>) -> PhoenixError {
    PhoenixError::Invalid(format!("invalid plan graph: {}", message.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(id: &str, state: &str) -> PlanNode {
        PlanNode {
            id: id.into(),
            title: format!("{id} title"),
            role: Some("general".into()),
            state: state.into(),
            assigned_bot: None,
            attempts: 0,
        }
    }

    fn edge(from: &str, to: &str) -> PlanEdge {
        PlanEdge {
            from: from.into(),
            to: to.into(),
            condition: None,
            outcome: None,
        }
    }

    fn conditional(from: &str, to: &str, outcome: Option<EdgeOutcome>) -> PlanEdge {
        PlanEdge {
            from: from.into(),
            to: to.into(),
            condition: Some("contains:ok".into()),
            outcome,
        }
    }

    #[test]
    fn reports_roots_terminals_layers_and_paths() {
        let nodes = vec![
            node("a", "completed"),
            node("b", "completed"),
            node("c", "pending"),
            node("d", "pending"),
        ];
        let edges = vec![edge("a", "c"), edge("b", "c"), edge("c", "d")];
        let graph = analyze_plan(&nodes, &edges).unwrap();
        assert_eq!(graph.analysis.node_count, 4);
        assert_eq!(graph.analysis.edge_count, 3);
        assert_eq!(graph.analysis.roots, ["a", "b"]);
        assert_eq!(graph.analysis.terminals, ["d"]);
        assert_eq!(graph.analysis.topological_layers.len(), 3);
        assert_eq!(graph.analysis.paths.len(), 2);
        assert!(!graph.analysis.paths_truncated);
        assert!(graph.analysis.dot.contains("\"a\" -> \"c\""));
    }

    #[test]
    fn reports_the_critical_path() {
        let nodes = vec![
            node("a", "completed"),
            node("b", "completed"),
            node("c", "pending"),
            node("d", "pending"),
        ];
        let edges = vec![edge("a", "c"), edge("b", "c"), edge("c", "d")];
        let graph = analyze_plan(&nodes, &edges).unwrap();
        assert_eq!(graph.analysis.critical_path, ["a", "c", "d"]);
        assert_eq!(graph.analysis.critical_path_length, 3);
    }

    #[test]
    fn separates_ready_and_blocked_tasks_for_conditional_branches() {
        let nodes = vec![
            node("root", "completed"),
            node("taken", "pending"),
            node("rejected", "skipped"),
            node("join", "pending"),
        ];
        let edges = vec![
            conditional("root", "taken", Some(EdgeOutcome::Taken)),
            conditional("root", "rejected", Some(EdgeOutcome::Rejected)),
            conditional("taken", "join", Some(EdgeOutcome::Undecided)),
            conditional("rejected", "join", Some(EdgeOutcome::Rejected)),
        ];
        let graph = analyze_plan(&nodes, &edges).unwrap();
        // Only the taken branch can run; the join still waits for an undecided edge.
        assert_eq!(graph.analysis.ready_nodes, ["taken"]);
        assert!(graph.analysis.blocked_nodes.is_empty());
        assert_eq!(graph.analysis.progress.undecided_edges, 1);
    }

    #[test]
    fn reports_a_task_whose_every_branch_was_rejected_as_blocked() {
        let nodes = vec![node("root", "completed"), node("dead", "pending")];
        let edges = vec![conditional("root", "dead", Some(EdgeOutcome::Rejected))];
        let graph = analyze_plan(&nodes, &edges).unwrap();
        assert_eq!(graph.analysis.blocked_nodes, ["dead"]);
        assert!(graph.analysis.ready_nodes.is_empty());
    }

    #[test]
    fn the_critical_path_ignores_conditional_branches() {
        let nodes = vec![
            node("root", "completed"),
            node("branch", "pending"),
            node("after", "pending"),
        ];
        let edges = vec![
            conditional("root", "branch", Some(EdgeOutcome::Undecided)),
            edge("branch", "after"),
        ];
        let graph = analyze_plan(&nodes, &edges).unwrap();
        assert_eq!(
            graph.analysis.critical_path,
            ["branch", "after"],
            "a branch that may never be taken is not guaranteed serial work"
        );
        assert_eq!(graph.analysis.critical_path_length, 2);
    }

    #[test]
    fn counts_progress_by_state() {
        let nodes = vec![
            node("a", "completed"),
            node("b", "failed"),
            node("c", "running"),
            node("d", "pending"),
            node("e", "skipped"),
        ];
        let graph = analyze_plan(&nodes, &[]).unwrap();
        assert_eq!(graph.analysis.progress.completed, 1);
        assert_eq!(graph.analysis.progress.failed, 1);
        assert_eq!(graph.analysis.progress.running, 1);
        assert_eq!(graph.analysis.progress.pending, 1);
        assert_eq!(graph.analysis.progress.skipped, 1);
        assert_eq!(graph.analysis.progress.by_state.get("pending"), Some(&1));
    }

    #[test]
    fn the_dot_export_escapes_labels_and_marks_branch_outcomes() {
        let mut quoted = node("a", "pending");
        quoted.title = "He said \"go\"".into();
        let nodes = vec![quoted, node("b", "completed")];
        let edges = vec![conditional("a", "b", Some(EdgeOutcome::Taken))];
        let graph = analyze_plan(&nodes, &edges).unwrap();
        assert!(graph
            .analysis
            .dot
            .contains(r#"label="He said \"go\"\npending""#));
        assert!(graph
            .analysis
            .dot
            .contains(r#"label="contains:ok [taken]""#));
        assert!(!graph.analysis.dot_truncated);
    }

    #[test]
    fn rejects_cycles_unknown_nodes_and_duplicate_edges() {
        assert!(analyze_plan(
            &[node("a", "pending"), node("b", "pending")],
            &[edge("a", "b"), edge("b", "a")]
        )
        .is_err());
        assert!(analyze_plan(&[node("a", "pending")], &[edge("a", "missing")]).is_err());
        assert!(analyze_plan(&[node("a", "pending")], &[edge("a", "a")]).is_err());
        assert!(analyze_plan(&[node("a", "pending")], &[edge("a", "a")]).is_err());
        let duplicated = vec![node("a", "pending"), node("b", "pending")];
        assert!(analyze_plan(&duplicated, &[edge("a", "b"), edge("a", "b")]).is_err());
        assert!(analyze_plan(&[], &[]).is_err());
        assert!(analyze_plan(&[node("a", "pending"), node("a", "pending")], &[]).is_err());
    }

    #[test]
    fn caps_enumerated_paths() {
        let mut nodes = vec![node("a0", "pending"), node("a1", "pending")];
        let mut edges = Vec::new();
        let mut previous = vec!["a0".to_string(), "a1".to_string()];
        for stage in 1..=8 {
            let current = vec![format!("b{stage}x"), format!("b{stage}y")];
            for key in &current {
                nodes.push(node(key, "pending"));
            }
            for key in &current {
                edges.push(edge(&previous[0], key));
                edges.push(edge(&previous[1], key));
            }
            previous = current;
        }
        let graph = analyze_plan(&nodes, &edges).unwrap();
        assert_eq!(graph.analysis.paths.len(), MAX_REPORTED_PATHS);
        assert!(graph.analysis.paths_truncated);
    }
}
