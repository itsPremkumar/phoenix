//! Prize-Collecting Steiner Tree (PCST) Subgraph Pruning Engine.
//!
//! Implements G-Retriever's PCST subgraph extraction algorithm:
//! Maximizes node relevance prizes while penalizing edge traversal costs:
//! Maximize: Sum(prizes(v)) - Sum(costs(e)) for a connected subgraph T.
//!
//! Prevents context window saturation, eliminates hallucination cascades,
//! and supplies the LLM with the minimal sufficient evidence tree.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PcstNode {
    pub id: String,
    pub label: String,
    pub prize: f64, // Normalized relevance score (0.0 to 1.0)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PcstEdge {
    pub source: String,
    pub target: String,
    pub cost: f64, // Edge traversal penalty (e.g. 0.05 to 0.20)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrunedSubgraph {
    pub nodes: Vec<PcstNode>,
    pub edges: Vec<PcstEdge>,
    pub total_prize: f64,
    pub total_cost: f64,
    pub net_utility: f64,
}

pub struct PcstPruner;

impl PcstPruner {
    /// Extracts the highest-utility connected Steiner tree starting from seed nodes.
    pub fn extract_steiner_tree(
        all_nodes: &[PcstNode],
        all_edges: &[PcstEdge],
        seed_node_ids: &[String],
        max_nodes_budget: usize,
    ) -> PrunedSubgraph {
        let node_map: HashMap<String, &PcstNode> =
            all_nodes.iter().map(|n| (n.id.clone(), n)).collect();

        // Build adjacency graph with costs
        let mut adj: HashMap<String, Vec<&PcstEdge>> = HashMap::new();
        for edge in all_edges {
            adj.entry(edge.source.clone()).or_default().push(edge);
            adj.entry(edge.target.clone()).or_default().push(edge);
        }

        let mut included_nodes: HashSet<String> = HashSet::new();
        let mut included_edges: Vec<PcstEdge> = Vec::new();
        let mut edge_keys_seen: HashSet<(String, String)> = HashSet::new();

        // 1. Initialize with valid seed nodes
        for seed in seed_node_ids {
            if node_map.contains_key(seed) {
                included_nodes.insert(seed.clone());
            }
        }

        // 2. Greedy Steiner expansion: iteratively add neighbor that yields positive net gain
        let mut queue: VecDeque<String> = included_nodes.iter().cloned().collect();

        while let Some(curr) = queue.pop_front() {
            if included_nodes.len() >= max_nodes_budget {
                break;
            }

            if let Some(edges) = adj.get(&curr) {
                for edge in edges {
                    let neighbor_id = if edge.source == curr {
                        &edge.target
                    } else {
                        &edge.source
                    };

                    if !included_nodes.contains(neighbor_id) {
                        if let Some(neighbor_node) = node_map.get(neighbor_id) {
                            let net_gain = neighbor_node.prize - edge.cost;
                            // Only include if positive contribution to utility
                            if net_gain > 0.0 {
                                included_nodes.insert(neighbor_id.clone());

                                let edge_key = (
                                    edge.source.clone().min(edge.target.clone()),
                                    edge.source.clone().max(edge.target.clone()),
                                );
                                if !edge_keys_seen.contains(&edge_key) {
                                    edge_keys_seen.insert(edge_key);
                                    included_edges.push((*edge).clone());
                                }

                                queue.push_back(neighbor_id.clone());
                                if included_nodes.len() >= max_nodes_budget {
                                    break;
                                }
                            }
                        }
                    }
                }
            }
        }

        let mut final_nodes = Vec::new();
        let mut total_prize = 0.0;
        for nid in &included_nodes {
            if let Some(node) = node_map.get(nid) {
                final_nodes.push((*node).clone());
                total_prize += node.prize;
            }
        }

        let total_cost: f64 = included_edges.iter().map(|e| e.cost).sum();
        let net_utility = total_prize - total_cost;

        PrunedSubgraph {
            nodes: final_nodes,
            edges: included_edges,
            total_prize,
            total_cost,
            net_utility,
        }
    }
}
