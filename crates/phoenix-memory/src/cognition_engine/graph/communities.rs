//! Community detection over the fact graph: label propagation, persistence,
//! rendering.
//!
//! Cognitive maps are not flat: entities cluster into contexts (a project, a team,
//! an incident) and recall is better served by naming the cluster than by listing
//! members. Label propagation is the community algorithm that scales to graphs the
//! size of a working memory: every node starts as its own community and iteratively
//! adopts the label most of its neighbors already wear, so dense regions agree and
//! sparse bridges stay separate. SurrealQL cannot express the iteration, so the
//! propagation runs in Rust over one loaded snapshot and the *results* are written
//! back through the repo.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::cognition_engine::repo::CognitionRepo;
use crate::cognition_engine::types::{CommunityRecord, CognitionResult, GraphSnapshot, OwnerScope};

/// The knobs of one detection run.
#[derive(Debug, Clone)]
pub struct CommunityConfig {
    /// Communities smaller than this are discarded: a single member is not a
    /// community, it is an entity.
    pub min_size: usize,
    /// The iteration cap; propagation usually converges in a handful of passes.
    pub max_iterations: usize,
    /// The node cap handed to the graph loader, so a runaway graph cannot take the
    /// process down.
    pub node_cap: usize,
}

impl Default for CommunityConfig {
    fn default() -> Self {
        Self {
            min_size: 2,
            max_iterations: 20,
            node_cap: 2000,
        }
    }
}

/// Deterministic label propagation over a graph snapshot.
///
/// Every node starts labeled with its own id. Nodes are updated in snapshot index
/// order (in-place, so information travels one hop per pass); each adopts the most
/// frequent label among its neighbors, ties resolving to the smallest
/// lexicographic label — the tie-break is what makes the run reproducible, a
/// requirement a memory system iterated by tests and dreams cannot waive. The walk
/// stops when a full pass changes nothing or at `max_iterations`. Returns the
/// communities with at least `min_size` members, members sorted lexicographically,
/// the largest communities first.
pub fn label_propagation(
    snapshot: &GraphSnapshot,
    config: &CommunityConfig,
) -> Vec<Vec<String>> {
    if snapshot.nodes.is_empty() {
        return Vec::new();
    }
    let index: HashMap<&str, usize> = snapshot
        .nodes
        .iter()
        .enumerate()
        .map(|(position, node)| (node.id.as_str(), position))
        .collect();
    // The undirected view: association, like acquaintance, is mutual.
    let mut adjacency: Vec<Vec<usize>> = vec![Vec::new(); snapshot.nodes.len()];
    for edge in &snapshot.edges {
        let (Some(&from), Some(&to)) = (
            index.get(edge.from.as_str()),
            index.get(edge.to.as_str()),
        ) else {
            continue;
        };
        if from == to {
            continue;
        }
        adjacency[from].push(to);
        adjacency[to].push(from);
    }

    let mut labels: Vec<String> = snapshot
        .nodes
        .iter()
        .map(|node| node.id.clone())
        .collect();
    for _ in 0..config.max_iterations {
        let mut changed = false;
        for node in 0..snapshot.nodes.len() {
            // BTreeMap iterates labels in lexicographic order, so "strictly more
            // frequent wins" doubles as the smallest-label tie-break.
            let chosen = {
                let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
                for &neighbor in &adjacency[node] {
                    *counts.entry(labels[neighbor].as_str()).or_insert(0) += 1;
                }
                let mut best: Option<(&str, usize)> = None;
                for (label, count) in &counts {
                    if *count > best.map_or(0, |(_, best_count)| best_count) {
                        best = Some((*label, *count));
                    }
                }
                best.map(|(label, _)| label.to_string())
            };
            if let Some(label) = chosen {
                if labels[node] != label {
                    labels[node] = label;
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }

    let mut groups: HashMap<String, Vec<String>> = HashMap::new();
    for (position, label) in labels.iter().enumerate() {
        groups
            .entry(label.clone())
            .or_default()
            .push(snapshot.nodes[position].id.clone());
    }
    let mut communities: Vec<Vec<String>> = groups
        .into_values()
        .filter(|members| members.len() >= config.min_size)
        .collect();
    for members in &mut communities {
        members.sort();
    }
    communities.sort_by(|left, right| right.len().cmp(&left.len()).then_with(|| left.cmp(right)));
    communities
}

/// Detect communities over the current fact graph and persist them.
///
/// Each community is labeled with its most salient member's normalized name — the
/// entity a reader would recognize the cluster by — and scored with its cohesion,
/// the internal edge density: how much of the community's possible connective
/// tissue actually exists. Cohesion separates a genuine clique from a chain of
/// coincidental links. Runs are versioned by `generation` so the previous run's
/// communities remain queryable until the new run replaces them.
pub async fn detect_and_store(
    repo: &CognitionRepo,
    owner: &OwnerScope,
    config: &CommunityConfig,
) -> CognitionResult<Vec<CommunityRecord>> {
    let snapshot = repo.load_graph(owner, config.node_cap).await?;
    let communities = label_propagation(&snapshot, config);
    let salience: HashMap<&str, f64> = snapshot
        .nodes
        .iter()
        .map(|node| (node.id.as_str(), node.salience))
        .collect();
    let names: HashMap<&str, &str> = snapshot
        .nodes
        .iter()
        .map(|node| (node.id.as_str(), node.name_normalized.as_str()))
        .collect();
    let generation = repo
        .list_communities(owner, 1)
        .await?
        .first()
        .map(|community| community.generation + 1)
        .unwrap_or(1);
    let computed_at = chrono::Utc::now().to_rfc3339();
    let mut records = Vec::with_capacity(communities.len());
    for members in communities {
        // Members arrive sorted, so scanning with a strict improvement keeps the
        // lexicographically-first member on salience ties.
        let mut label: Option<String> = None;
        let mut best_salience = f64::NEG_INFINITY;
        for member in &members {
            let member_salience = salience.get(member.as_str()).copied().unwrap_or(0.0);
            if member_salience > best_salience {
                best_salience = member_salience;
                label = names.get(member.as_str()).map(|name| (*name).to_string());
            }
        }
        let label = label.unwrap_or_else(|| {
            members
                .first()
                .cloned()
                .unwrap_or_default()
        });
        let member_set: HashSet<&str> = members.iter().map(|member| member.as_str()).collect();
        let internal_edges = snapshot
            .edges
            .iter()
            .filter(|edge| {
                member_set.contains(edge.from.as_str()) && member_set.contains(edge.to.as_str())
            })
            .count();
        let size = members.len();
        let cohesion = if size < 2 {
            0.0
        } else {
            (internal_edges as f64 * 2.0 / (size * (size - 1)) as f64).clamp(0.0, 1.0)
        };
        records.push(CommunityRecord {
            record_id: uuid::Uuid::new_v4().to_string(),
            label,
            summary: None,
            members,
            cohesion,
            generation,
            computed_at: computed_at.clone(),
        });
    }
    repo.save_communities(owner, records.clone()).await?;
    Ok(records)
}

/// Render communities for a recall context or the health report: one line each.
pub fn render(communities: &[CommunityRecord], max: usize) -> String {
    communities
        .iter()
        .take(max)
        .map(|community| {
            format!(
                "- {} ({} members, cohesion {:.2})",
                community.label,
                community.members.len(),
                community.cohesion
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cognition_engine::types::{FactKind, GraphEdge, GraphNode};

    fn node(id: &str) -> GraphNode {
        GraphNode {
            id: id.to_string(),
            name_normalized: id.to_string(),
            salience: 0.5,
        }
    }

    fn edge(from: &str, to: &str) -> GraphEdge {
        GraphEdge {
            from: from.to_string(),
            to: to.to_string(),
            kind: FactKind::Related,
            weight: 1.0,
            fact_id: format!("{from}->{to}"),
        }
    }

    #[test]
    fn label_propagation_finds_two_cliques() {
        let snapshot = GraphSnapshot {
            nodes: vec![
                node("a"),
                node("b"),
                node("c"),
                node("d"),
                node("e"),
                node("f"),
                // An isolated entity is not a community.
                node("g"),
            ],
            edges: vec![
                edge("a", "b"),
                edge("b", "c"),
                edge("a", "c"),
                edge("d", "e"),
                edge("e", "f"),
                edge("d", "f"),
            ],
        };
        let communities = label_propagation(&snapshot, &CommunityConfig::default());
        assert_eq!(communities.len(), 2);
        assert!(communities.iter().all(|members| members.len() == 3));
        let mut all: Vec<&str> = communities
            .iter()
            .flatten()
            .map(|member| member.as_str())
            .collect();
        all.sort();
        assert_eq!(all, vec!["a", "b", "c", "d", "e", "f"]);
        // Members come out sorted; communities come out largest first.
        for members in &communities {
            let mut sorted = members.clone();
            sorted.sort();
            assert_eq!(members, &sorted);
        }
        assert!(communities[0].len() >= communities[1].len());
    }

    #[test]
    fn label_propagation_is_deterministic() {
        let snapshot = GraphSnapshot {
            nodes: vec![node("a"), node("b"), node("c"), node("d")],
            edges: vec![edge("a", "b"), edge("b", "c"), edge("c", "d")],
        };
        let config = CommunityConfig::default();
        let first = label_propagation(&snapshot, &config);
        let second = label_propagation(&snapshot, &config);
        assert_eq!(first, second);
        assert!(!first.is_empty());
    }
}
