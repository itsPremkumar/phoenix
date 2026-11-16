use std::collections::HashMap;

pub const DAMPING: f64 = 0.85;
pub const EPSILON: f64 = 1e-6;
pub const MAX_ITERATIONS: usize = 100;

#[derive(Debug, Clone)]
pub struct RankEdge {
    pub src: usize,
    pub dst: usize,
    pub weight: f64,
}

pub fn pagerank(nodes: usize, edges: &[RankEdge]) -> Vec<f64> {
    let teleport = vec![1.0 / nodes.max(1) as f64; nodes];
    iterate(nodes, edges, &teleport)
}

pub fn personalized(nodes: usize, edges: &[RankEdge], seeds: &HashMap<usize, f64>) -> Vec<f64> {
    let mut total: f64 = seeds.values().sum();
    if total <= 0.0 {
        total = 1.0;
    }
    let teleport: Vec<f64> = {
        let mut distribution = vec![0f64; nodes];
        for (node, weight) in seeds {
            if *node < nodes {
                distribution[*node] = *weight / total;
            }
        }
        distribution
    };
    iterate(nodes, edges, &teleport)
}

fn iterate(nodes: usize, edges: &[RankEdge], teleport: &[f64]) -> Vec<f64> {
    if nodes == 0 {
        return Vec::new();
    }
    let mut out_weight = vec![0f64; nodes];
    let mut incoming: Vec<Vec<(usize, f64)>> = vec![Vec::new(); nodes];
    for edge in edges {
        if edge.src >= nodes || edge.dst >= nodes || edge.weight <= 0.0 {
            continue;
        }
        out_weight[edge.src] += edge.weight;
        incoming[edge.dst].push((edge.src, edge.weight));
    }
    let damping = DAMPING;
    let mut rank: Vec<f64> = teleport.to_vec();
    for _ in 0..MAX_ITERATIONS {
        let mut next = vec![0f64; nodes];
        let mut dangling = 0f64;
        for node in 0..nodes {
            if out_weight[node] <= 0.0 {
                dangling += rank[node];
                continue;
            }
            let share = damping * rank[node];
            for (target, weight) in &incoming[node] {
                next[*target] += share * weight / out_weight[node];
            }
        }
        for node in 0..nodes {
            next[node] += (1.0 - damping) * teleport[node] + damping * dangling * teleport[node];
        }
        let delta: f64 = (0..nodes).map(|node| (next[node] - rank[node]).abs()).sum();
        rank = next;
        if delta < EPSILON {
            break;
        }
    }
    rank
}

pub fn top_k(rank: &[f64], k: usize) -> Vec<(usize, f64)> {
    let mut indexed: Vec<(usize, f64)> = rank
        .iter()
        .enumerate()
        .map(|(index, score)| (index, *score))
        .collect();
    indexed.sort_by(|a, b| {
        b.1.partial_cmp(&a.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.0.cmp(&b.0))
    });
    indexed.truncate(k);
    indexed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edge(src: usize, dst: usize) -> RankEdge {
        RankEdge {
            src,
            dst,
            weight: 1.0,
        }
    }

    #[test]
    fn hub_dominates_global_rank() {
        let edges: Vec<RankEdge> = vec![edge(1, 0), edge(2, 0), edge(3, 0), edge(0, 1)];
        let rank = pagerank(4, &edges);
        let top = top_k(&rank, 4);
        assert_eq!(top[0].0, 0, "the hub should lead: {rank:?}");
        let sum: f64 = rank.iter().sum();
        assert!((sum - 1.0).abs() < 1e-3, "rank must sum to 1, was {sum}");
    }

    #[test]
    fn personalized_stays_near_its_seeds() {
        let edges: Vec<RankEdge> = vec![
            edge(0, 1),
            edge(1, 0),
            edge(2, 3),
            edge(3, 2),
            edge(0, 2),
            edge(2, 0),
        ];
        let mut seeds = HashMap::new();
        seeds.insert(0usize, 1.0);
        let rank = personalized(4, &edges, &seeds);
        assert!(
            rank[1] > rank[3],
            "seed's partner should outrank the far pair: {rank:?}"
        );
        assert!(rank[0] >= rank[2]);
    }

    #[test]
    fn multi_hop_activation_spreads() {
        let edges: Vec<RankEdge> = vec![
            edge(0, 1),
            edge(1, 0),
            edge(1, 2),
            edge(2, 1),
            edge(2, 3),
            edge(3, 2),
        ];
        let mut seeds = HashMap::new();
        seeds.insert(0usize, 1.0);
        let rank = personalized(4, &edges, &seeds);
        assert!(
            rank[1] > rank[2] && rank[2] > rank[3],
            "chain decay: {rank:?}"
        );
        assert!(rank[3] > 0.0, "two hops away still activates");
    }
}
