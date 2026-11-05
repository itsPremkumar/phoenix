//! HippoRAG 2 Neurobiologically Inspired Associative Memory.
//!
//! Implements artificial hippocampal memory consolidation and recall using
//! Personalized PageRank (PPR) over bipartite Entity-Passage knowledge graphs.
//!
//! Solves multi-hop cross-document reasoning in a single matrix-vector pass
//! by discovering associative conceptual bridges without chained LLM prompts.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssociativeHit {
    pub node_id: String,
    pub node_type: String, // "Entity" | "Passage"
    pub ppr_score: f64,
    pub is_direct_seed: bool,
}

pub struct HippoMemoryGraph {
    nodes: HashMap<String, String>, // Node ID -> Node Type ("Entity", "Passage")
    adjacency: HashMap<String, Vec<String>>,
    reverse_adjacency: HashMap<String, Vec<String>>,
}

impl Default for HippoMemoryGraph {
    fn default() -> Self {
        Self::new()
    }
}

impl HippoMemoryGraph {
    pub fn new() -> Self {
        Self {
            nodes: HashMap::new(),
            adjacency: HashMap::new(),
            reverse_adjacency: HashMap::new(),
        }
    }

    pub fn add_entity(&mut self, entity_id: impl Into<String>) {
        let id = entity_id.into();
        self.nodes.insert(id.clone(), "Entity".to_string());
        self.adjacency.entry(id.clone()).or_default();
        self.reverse_adjacency.entry(id).or_default();
    }

    pub fn add_passage(&mut self, passage_id: impl Into<String>) {
        let id = passage_id.into();
        self.nodes.insert(id.clone(), "Passage".to_string());
        self.adjacency.entry(id.clone()).or_default();
        self.reverse_adjacency.entry(id).or_default();
    }

    /// Links an entity to a passage (bidirectional bipartite association).
    pub fn link_entity_to_passage(&mut self, entity_id: &str, passage_id: &str) {
        if self.nodes.contains_key(entity_id) && self.nodes.contains_key(passage_id) {
            self.adjacency
                .entry(entity_id.to_string())
                .or_default()
                .push(passage_id.to_string());
            self.adjacency
                .entry(passage_id.to_string())
                .or_default()
                .push(entity_id.to_string());

            self.reverse_adjacency
                .entry(passage_id.to_string())
                .or_default()
                .push(entity_id.to_string());
            self.reverse_adjacency
                .entry(entity_id.to_string())
                .or_default()
                .push(passage_id.to_string());
        }
    }

    /// Links two entities directly (knowledge relation).
    pub fn link_entities(&mut self, entity_a: &str, entity_b: &str) {
        if self.nodes.contains_key(entity_a) && self.nodes.contains_key(entity_b) {
            self.adjacency
                .entry(entity_a.to_string())
                .or_default()
                .push(entity_b.to_string());
            self.adjacency
                .entry(entity_b.to_string())
                .or_default()
                .push(entity_a.to_string());

            self.reverse_adjacency
                .entry(entity_b.to_string())
                .or_default()
                .push(entity_a.to_string());
            self.reverse_adjacency
                .entry(entity_a.to_string())
                .or_default()
                .push(entity_b.to_string());
        }
    }

    /// Executes Personalized PageRank (PPR) starting with probability mass
    /// concentrated exclusively on the query seed entities.
    pub fn personalized_pagerank(
        &self,
        seed_entity_ids: &[String],
        damping: f64,
        max_iterations: usize,
        tolerance: f64,
    ) -> Vec<AssociativeHit> {
        let n = self.nodes.len();
        if n == 0 || seed_entity_ids.is_empty() {
            return Vec::new();
        }

        // Build personalization teleport vector: uniform probability over seed entities
        let mut p_vector: HashMap<String, f64> = HashMap::new();
        let seed_prob = 1.0 / seed_entity_ids.len() as f64;
        for seed in seed_entity_ids {
            if self.nodes.contains_key(seed) {
                p_vector.insert(seed.clone(), seed_prob);
            }
        }

        // Initial state equals personalization vector
        let mut ranks: HashMap<String, f64> = HashMap::new();
        for node in self.nodes.keys() {
            ranks.insert(node.clone(), *p_vector.get(node).unwrap_or(&0.0));
        }

        // Power iteration
        for _ in 0..max_iterations {
            let mut new_ranks: HashMap<String, f64> = HashMap::new();
            let mut diff = 0.0;

            for node in self.nodes.keys() {
                let mut incoming_sum = 0.0;

                if let Some(incoming) = self.reverse_adjacency.get(node) {
                    for neighbor in incoming {
                        let out_deg = self.adjacency.get(neighbor).map(|e| e.len()).unwrap_or(1);
                        let neighbor_rank = ranks.get(neighbor).copied().unwrap_or(0.0);
                        incoming_sum += neighbor_rank / out_deg.max(1) as f64;
                    }
                }

                let teleport = *p_vector.get(node).unwrap_or(&0.0);
                let new_rank = (1.0 - damping) * teleport + damping * incoming_sum;
                let old_rank = ranks.get(node).copied().unwrap_or(0.0);
                diff += (new_rank - old_rank).abs();
                new_ranks.insert(node.clone(), new_rank);
            }

            ranks = new_ranks;
            if diff < tolerance {
                break;
            }
        }

        let mut hits: Vec<AssociativeHit> = ranks
            .into_iter()
            .map(|(id, score)| {
                let node_type = self
                    .nodes
                    .get(&id)
                    .cloned()
                    .unwrap_or_else(|| "Unknown".into());
                let is_seed = seed_entity_ids.iter().any(|s| s == &id);
                AssociativeHit {
                    node_id: id,
                    node_type,
                    ppr_score: score,
                    is_direct_seed: is_seed,
                }
            })
            .collect();

        // Sort descending by associative score
        hits.sort_by(|a, b| {
            b.ppr_score
                .partial_cmp(&a.ppr_score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        hits
    }
}
