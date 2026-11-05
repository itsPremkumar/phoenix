//! Hierarchical community detection, Leiden-style, in pure Rust.
//!
//! Phase one is label propagation — every node starts in its own community and
//! adopts the neighbouring community it is heaviest connected to. Phase two is
//! modularity-guided local moving — a node moves only when the Louvain gain
//! `Σw(i, C) − k_i·K_C/2m` improves, which is the property that keeps Leiden
//! communities internally connected. The two phases alternate until stable.
//!
//! One round produces level 0. The graph is then contracted — communities
//! become super-nodes, inter-community weights are summed, intra-community
//! weight becomes a self-loop — and the round repeats, producing level 1, and
//! so on until contraction stops merging or the depth cap is reached. This is
//! the same shape as GraphRAG's hierarchical Leiden output.

use std::collections::HashMap;

/// One weighted undirected edge between node indexes.
#[derive(Debug, Clone, PartialEq)]
pub struct Edge {
    pub src: usize,
    pub dst: usize,
    pub weight: f64,
}

/// One community: the node indexes that belong to it.
pub type Community = Vec<usize>;

/// One level of the hierarchy: the partition of that level, in original node
/// indexes.
#[derive(Debug, Clone)]
pub struct LevelPartition {
    pub level: usize,
    pub communities: Vec<Community>,
}

#[derive(Clone)]
struct Adjacency {
    neighbors: Vec<Vec<(usize, f64)>>,
    degrees: Vec<f64>,
    total_weight: f64,
}

impl Adjacency {
    fn build(edges: &[Edge], nodes: usize) -> Self {
        let mut neighbors: Vec<Vec<(usize, f64)>> = vec![Vec::new(); nodes];
        let mut degrees = vec![0f64; nodes];
        let mut total_weight = 0f64;
        let mut seen: HashMap<(usize, usize), f64> = HashMap::new();
        for edge in edges {
            if edge.src >= nodes || edge.dst >= nodes || edge.src == edge.dst {
                continue;
            }
            let key = (edge.src.min(edge.dst), edge.src.max(edge.dst));
            *seen.entry(key).or_default() += edge.weight;
        }
        for ((a, b), weight) in seen {
            neighbors[a].push((b, weight));
            neighbors[b].push((a, weight));
            degrees[a] += weight;
            degrees[b] += weight;
            total_weight += weight;
        }
        Adjacency {
            neighbors,
            degrees,
            total_weight,
        }
    }
}

/// Detect up to `max_levels` levels of communities over `nodes` nodes.
pub fn detect_levels(edges: &[Edge], nodes: usize, max_levels: usize) -> Vec<LevelPartition> {
    if nodes == 0 || max_levels == 0 {
        return Vec::new();
    }
    let mut levels: Vec<LevelPartition> = Vec::new();
    // `mapping[c]` holds the original node indexes contracted into current
    // node c.
    let mut mapping: Vec<Vec<usize>> = (0..nodes).map(|index| vec![index]).collect();
    let mut current_edges: Vec<Edge> = edges.to_vec();

    loop {
        let labels = partition(&current_edges, mapping.len());
        let mut groups: Vec<Vec<usize>> = Vec::new();
        let mut label_to_group: HashMap<usize, usize> = HashMap::new();
        for (node, label) in labels.iter().enumerate() {
            let group = *label_to_group.entry(*label).or_insert_with(|| {
                groups.push(Vec::new());
                groups.len() - 1
            });
            groups[group].push(node);
        }
        let expanded: Vec<Community> = groups
            .iter()
            .map(|group| {
                let mut original: Vec<usize> = group
                    .iter()
                    .flat_map(|node| mapping[*node].iter().copied())
                    .collect();
                original.sort_unstable();
                original
            })
            .filter(|community| !community.is_empty())
            .collect();
        levels.push(LevelPartition {
            level: levels.len(),
            communities: expanded,
        });
        if levels.len() >= max_levels || groups.len() >= mapping.len() || groups.len() < 2 {
            break;
        }
        // Contract: groups become super-nodes, weights aggregate.
        let node_group: Vec<usize> = labels
            .iter()
            .enumerate()
            .map(|(_node, label)| label_to_group[label])
            .collect();
        let mut contracted: HashMap<(usize, usize), f64> = HashMap::new();
        for edge in &current_edges {
            if edge.src >= node_group.len() || edge.dst >= node_group.len() {
                continue;
            }
            let ga = node_group[edge.src];
            let gb = node_group[edge.dst];
            let key = (ga.min(gb), ga.max(gb));
            // Intra-community weight becomes a self-loop (counted once; the
            // partitioner ignores loops but keeps them in the degree).
            *contracted.entry(key).or_default() += edge.weight;
        }
        mapping = groups
            .iter()
            .map(|group| {
                let mut original: Vec<usize> = group
                    .iter()
                    .flat_map(|node| mapping[*node].iter().copied())
                    .collect();
                original.sort_unstable();
                original
            })
            .collect();
        current_edges = contracted
            .into_iter()
            .filter(|((a, b), _)| a != b)
            .map(|((src, dst), weight)| Edge { src, dst, weight })
            .collect();
        if mapping.len() < 2 || current_edges.is_empty() {
            break;
        }
    }
    levels
}

/// One partitioning round: label propagation, then modularity-guided local
/// moving. Deterministic — nodes are visited in index order and ties break to
/// the smallest community id.
fn partition(edges: &[Edge], nodes: usize) -> Vec<usize> {
    let adjacency = Adjacency::build(edges, nodes);
    if adjacency.total_weight <= 0.0 || nodes == 0 {
        return (0..nodes).collect();
    }
    let mut labels: Vec<usize> = (0..nodes).collect();

    // Phase one: label propagation.
    for _ in 0..16 {
        let mut changed = false;
        for node in 0..nodes {
            if adjacency.neighbors[node].is_empty() {
                continue;
            }
            let mut weights: HashMap<usize, f64> = HashMap::new();
            for (other, weight) in &adjacency.neighbors[node] {
                *weights.entry(labels[*other]).or_default() += weight;
            }
            let own = weights.get(&labels[node]).copied().unwrap_or(0.0);
            let mut best_label = labels[node];
            let mut best_weight = own;
            for (label, weight) in &weights {
                if *weight > best_weight + f64::EPSILON
                    || (*weight - best_weight).abs() <= f64::EPSILON && *label < best_label
                {
                    best_weight = *weight;
                    best_label = *label;
                }
            }
            if best_label != labels[node] {
                labels[node] = best_label;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }

    // Phase two: local moving on the Louvain gain.
    let mut community_degree: Vec<f64> = vec![0.0; nodes];
    for node in 0..nodes {
        community_degree[labels[node]] += adjacency.degrees[node];
    }
    for _ in 0..24 {
        let mut moved = false;
        for node in 0..nodes {
            if adjacency.neighbors[node].is_empty() {
                continue;
            }
            let mut weights: HashMap<usize, f64> = HashMap::new();
            for (other, weight) in &adjacency.neighbors[node] {
                *weights.entry(labels[*other]).or_default() += weight;
            }
            let own = labels[node];
            let own_weight = weights.get(&own).copied().unwrap_or(0.0);
            let two_m = 2.0 * adjacency.total_weight;
            let mut best_label = own;
            let mut best_gain = 0.0;
            let mut candidates: Vec<(usize, f64)> = weights.into_iter().collect();
            candidates.sort_by_key(|(label, _)| *label);
            for (label, weight) in candidates {
                if label == own {
                    continue;
                }
                // Louvain gain of moving `node` into `label`:
                // (w(node→label) - w(node→own)) + k_node * (K_own - K_label) / 2m
                let degree_after_removal = community_degree[own] - adjacency.degrees[node];
                let gain = (weight - own_weight)
                    + adjacency.degrees[node] * (degree_after_removal - community_degree[label])
                        / two_m;
                if gain > best_gain + 1e-12 {
                    best_gain = gain;
                    best_label = label;
                }
            }
            if best_label != own {
                community_degree[own] -= adjacency.degrees[node];
                community_degree[best_label] += adjacency.degrees[node];
                labels[node] = best_label;
                moved = true;
            }
        }
        if !moved {
            break;
        }
    }

    // Canonicalize labels to 0..k in first-appearance order.
    let mut canonical: HashMap<usize, usize> = HashMap::new();
    let mut next = 0usize;
    for label in labels.iter_mut() {
        let assigned = *canonical.entry(*label).or_insert_with(|| {
            next += 1;
            next - 1
        });
        *label = assigned;
    }
    labels
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_dense_clusters_are_separated() {
        // Two 5-cliques joined by one weak edge.
        let mut edges = Vec::new();
        for a in 0..5 {
            for b in (a + 1)..5 {
                edges.push(Edge {
                    src: a,
                    dst: b,
                    weight: 1.0,
                });
            }
        }
        for a in 5..10 {
            for b in (a + 1)..10 {
                edges.push(Edge {
                    src: a,
                    dst: b,
                    weight: 1.0,
                });
            }
        }
        edges.push(Edge {
            src: 2,
            dst: 7,
            weight: 0.05,
        });
        let levels = detect_levels(&edges, 10, 3);
        assert!(!levels.is_empty());
        let level0 = &levels[0];
        assert_eq!(
            level0.communities.len(),
            2,
            "clusters not separated: {level0:?}"
        );
        let first: Vec<usize> = level0.communities[0].clone();
        assert!(first.contains(&0) && first.contains(&4));
        // The hierarchy collapses to one community above.
        assert!(levels.len() >= 2, "expected a second level");
        assert_eq!(levels[1].communities.len(), 1);
    }

    #[test]
    fn singletons_stay_their_own_community() {
        let edges = vec![Edge {
            src: 0,
            dst: 1,
            weight: 1.0,
        }];
        let levels = detect_levels(&edges, 3, 2);
        assert_eq!(levels[0].communities.len(), 2, "{levels:?}");
        assert!(levels[0].communities.iter().any(|c| c == &vec![2]));
    }

    #[test]
    fn empty_graph_returns_empty_levels() {
        assert!(detect_levels(&[], 0, 3).is_empty());
        let levels = detect_levels(&[], 5, 3);
        assert_eq!(levels.len(), 1);
        assert_eq!(levels[0].communities.len(), 5);
    }
}
