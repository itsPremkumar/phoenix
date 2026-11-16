use std::collections::{HashMap, HashSet};

use crate::cognition_engine::repo::CognitionRepo;
use crate::cognition_engine::types::{CognitionResult, FactRecord, GraphSnapshot, OwnerScope};

#[derive(Debug, Clone)]
pub struct PprConfig {
    pub damping: f64,
    pub max_iterations: usize,
    pub tolerance: f64,
    pub top_k_seeds: usize,
}

impl Default for PprConfig {
    fn default() -> Self {
        Self {
            damping: 0.5,
            max_iterations: 24,
            tolerance: 1e-6,
            top_k_seeds: 8,
        }
    }
}

pub fn personalized_pagerank(
    snapshot: &GraphSnapshot,
    seeds: &[(String, f64)],
    config: &PprConfig,
) -> Vec<(String, f64)> {
    if snapshot.nodes.is_empty() || seeds.is_empty() {
        return Vec::new();
    }
    let index: HashMap<&str, usize> = snapshot
        .nodes
        .iter()
        .enumerate()
        .map(|(position, node)| (node.id.as_str(), position))
        .collect();
    let count = snapshot.nodes.len();

    let mut seed_vector = vec![0.0f64; count];
    let mut seed_total = 0.0f64;
    for (id, weight) in seeds {
        if let Some(&position) = index.get(id.as_str()) {
            let weight = weight.max(0.0);
            seed_vector[position] += weight;
            seed_total += weight;
        }
    }
    if seed_total <= 0.0 {
        for (id, _) in seeds {
            if let Some(&position) = index.get(id.as_str()) {
                seed_vector[position] += 1.0;
            }
        }
        seed_total = seed_vector.iter().sum();
    }
    if seed_total <= 0.0 {
        return Vec::new();
    }
    for weight in &mut seed_vector {
        *weight /= seed_total;
    }

    let mut directed: HashMap<(usize, usize), (f64, usize)> = HashMap::new();
    for edge in &snapshot.edges {
        let (Some(&from), Some(&to)) = (index.get(edge.from.as_str()), index.get(edge.to.as_str()))
        else {
            continue;
        };
        if from == to {
            continue;
        }
        let entry = directed.entry((from, to)).or_insert((0.0, 0));
        entry.0 += edge.weight.max(0.0);
        entry.1 += 1;
    }
    let mut pair_weights: HashMap<(usize, usize), Vec<f64>> = HashMap::new();
    for ((from, to), (sum, observations)) in &directed {
        if *observations == 0 {
            continue;
        }
        let key = if from < to {
            (*from, *to)
        } else {
            (*to, *from)
        };
        pair_weights
            .entry(key)
            .or_default()
            .push(sum / *observations as f64);
    }
    let mut adjacency: Vec<Vec<(usize, f64)>> = vec![Vec::new(); count];
    let mut out_weight = vec![0.0f64; count];
    for ((from, to), weights) in pair_weights {
        let weight = weights.iter().sum::<f64>() / weights.len() as f64;
        if weight <= 0.0 {
            continue;
        }
        adjacency[from].push((to, weight));
        adjacency[to].push((from, weight));
        out_weight[from] += weight;
        out_weight[to] += weight;
    }

    let damping = config.damping.clamp(0.0, 1.0);
    let mut ranks = seed_vector.clone();
    for _ in 0..config.max_iterations {
        let mut next = vec![0.0f64; count];
        let mut dangling = 0.0f64;
        for node in 0..count {
            if ranks[node] == 0.0 {
                continue;
            }
            let total = out_weight[node];
            if total > 0.0 {
                for (neighbor, weight) in &adjacency[node] {
                    next[*neighbor] += damping * ranks[node] * weight / total;
                }
            } else {
                dangling += ranks[node];
            }
        }
        let mut delta = 0.0f64;
        for node in 0..count {
            next[node] +=
                damping * dangling * seed_vector[node] + (1.0 - damping) * seed_vector[node];
            delta += (next[node] - ranks[node]).abs();
        }
        ranks = next;
        if delta < config.tolerance {
            break;
        }
    }

    let mut ranked: Vec<(String, f64)> = snapshot
        .nodes
        .iter()
        .map(|node| node.id.clone())
        .zip(ranks)
        .collect();
    ranked.sort_by(|left, right| {
        right
            .1
            .partial_cmp(&left.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| left.0.cmp(&right.0))
    });
    ranked
}

#[derive(Debug, Clone)]
pub struct PprResult {
    pub ranked: Vec<(String, String, f64)>,
    pub facts: Vec<FactRecord>,
}

pub async fn expand(
    repo: &CognitionRepo,
    owner: &OwnerScope,
    seed_entity_names: &[String],
    config: &PprConfig,
) -> CognitionResult<PprResult> {
    let mut seeds: Vec<(String, f64)> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for name in seed_entity_names {
        let resolved = match repo.get_entity_by_name(owner, name).await? {
            Some(entity) => Some(entity),
            None => {
                crate::cognition_engine::graph::fuzzy_find_entity(repo, owner, name, 0.45).await?
            }
        };
        if let Some(entity) = resolved {
            if seen.insert(entity.record_id.clone()) {
                seeds.push((entity.record_id, entity.salience.max(0.0)));
                if seeds.len() >= config.top_k_seeds {
                    break;
                }
            }
        }
    }
    if seeds.is_empty() {
        return Ok(PprResult {
            ranked: Vec::new(),
            facts: Vec::new(),
        });
    }
    let snapshot = repo.load_graph(owner, 2000).await?;
    let ranked_scores = personalized_pagerank(&snapshot, &seeds, config);
    let names: HashMap<&str, &str> = snapshot
        .nodes
        .iter()
        .map(|node| (node.id.as_str(), node.name_normalized.as_str()))
        .collect();
    let ranked: Vec<(String, String, f64)> = ranked_scores
        .iter()
        .map(|(id, score)| {
            (
                id.clone(),
                names.get(id.as_str()).copied().unwrap_or("").to_string(),
                *score,
            )
        })
        .collect();
    let mut facts: Vec<FactRecord> = Vec::new();
    let mut seen_facts: HashSet<String> = HashSet::new();
    'collect: for (id, _, _) in ranked.iter().take(12) {
        let outgoing = match repo.outgoing_facts(owner, id).await {
            Ok(outgoing) => outgoing,
            Err(error) => {
                tracing::warn!(
                    error = %error,
                    node = %id,
                    "cognition: ppr neighbor facts unavailable"
                );
                continue;
            }
        };
        for fact in outgoing {
            if seen_facts.insert(fact.fact_id.clone()) {
                facts.push(fact);
                if facts.len() >= 32 {
                    break 'collect;
                }
            }
        }
    }
    Ok(PprResult { ranked, facts })
}

pub fn render(result: &PprResult, max_nodes: usize, max_facts: usize) -> String {
    let names: HashMap<&str, &str> = result
        .ranked
        .iter()
        .map(|(id, name, _)| (id.as_str(), name.as_str()))
        .collect();
    fn name_of<'a>(
        names: &'a std::collections::HashMap<&'a str, &'a str>,
        record_id: &'a str,
    ) -> &'a str {
        names.get(record_id).copied().unwrap_or(record_id)
    }
    let mut lines: Vec<String> = Vec::new();
    for (_, name, score) in result.ranked.iter().take(max_nodes) {
        lines.push(format!("- {name} (score {score:.4})"));
    }
    for fact in result.facts.iter().take(max_facts) {
        lines.push(format!(
            "- {} --{}--> {}: {} (confidence {:.2})",
            name_of(&names, &fact.from_entity),
            fact.kind.as_str(),
            name_of(&names, &fact.to_entity),
            fact.fact_text,
            fact.confidence
        ));
    }
    lines.join("\n")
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
    fn ppr_ranks_the_seed_highest_on_a_chain() {
        let snapshot = GraphSnapshot {
            nodes: vec![node("a"), node("b"), node("c"), node("d")],
            edges: vec![edge("a", "b"), edge("b", "c"), edge("c", "d")],
        };
        let config = PprConfig {
            max_iterations: 128,
            tolerance: 1e-12,
            ..Default::default()
        };
        let ranked = personalized_pagerank(&snapshot, &[("a".to_string(), 1.0)], &config);
        assert_eq!(ranked.len(), 4);
        assert_eq!(ranked[0].0, "a");
        for window in ranked.windows(2) {
            assert!(window[0].1 >= window[1].1);
        }
    }

    #[test]
    fn ppr_normalizes_multiple_seeds_and_prefers_the_graph_core() {
        let snapshot = GraphSnapshot {
            nodes: vec![node("a"), node("b"), node("c"), node("d")],
            edges: vec![
                edge("a", "b"),
                edge("b", "c"),
                edge("c", "a"),
                edge("c", "d"),
            ],
        };
        let config = PprConfig {
            max_iterations: 128,
            tolerance: 1e-12,
            ..Default::default()
        };
        let ranked = personalized_pagerank(
            &snapshot,
            &[("a".to_string(), 100.0), ("c".to_string(), 50.0)],
            &config,
        );
        assert_eq!(ranked.len(), 4);
        let total: f64 = ranked.iter().map(|(_, score)| *score).sum();
        assert!((total - 1.0).abs() < 1e-6);
        assert_eq!(ranked[3].0, "d");
    }

    #[test]
    fn ppr_without_valid_seeds_is_empty() {
        let snapshot = GraphSnapshot {
            nodes: vec![node("a"), node("b")],
            edges: vec![edge("a", "b")],
        };
        let ranked = personalized_pagerank(
            &snapshot,
            &[("missing".to_string(), 1.0)],
            &PprConfig::default(),
        );
        assert!(ranked.is_empty());
    }
}
