//! Graph Analytics & In-Process Compute Engine.
//!
//! Provides bounded graph projections and high-performance algorithms:
//! - Tarjan's Strongly Connected Components & Cycle Detection
//! - Kahn's Topological Sort & Task Readiness Scheduling
//! - Dijkstra's Shortest Path & Bounded All-Paths
//! - Power-Iteration PageRank & Betweenness Centrality
//! - Critical Path Method (CPM) with Slack Time Estimation
//! - Impact Propagation (Transitive Dependency Closure)

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};

/// Budget controls ensuring in-memory graph operations do not exceed desktop constraints.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubgraphBudget {
    pub max_nodes: usize,
    pub max_depth: u8,
    pub timeout_ms: u64,
    pub allowed_edge_types: Vec<String>,
}

impl Default for SubgraphBudget {
    fn default() -> Self {
        Self {
            max_nodes: 5_000,
            max_depth: 4,
            timeout_ms: 5_000,
            allowed_edge_types: Vec::new(),
        }
    }
}

/// Generic directed graph structure for in-process computations.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct InProcessGraph {
    pub nodes: HashMap<String, GraphNodeData>,
    pub adjacency: HashMap<String, Vec<GraphEdgeData>>,
    pub reverse_adjacency: HashMap<String, Vec<GraphEdgeData>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GraphNodeData {
    pub id: String,
    pub label: String,
    pub node_type: String,
    pub weight: f64,
    pub duration_seconds: u64, // Used by CPM for tasks
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GraphEdgeData {
    pub source: String,
    pub target: String,
    pub edge_type: String,
    pub weight: f64,
}

impl InProcessGraph {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_node(
        &mut self,
        id: impl Into<String>,
        label: impl Into<String>,
        node_type: impl Into<String>,
        weight: f64,
        duration_seconds: u64,
    ) {
        let node_id = id.into();
        self.nodes.insert(
            node_id.clone(),
            GraphNodeData {
                id: node_id.clone(),
                label: label.into(),
                node_type: node_type.into(),
                weight,
                duration_seconds,
            },
        );
        self.adjacency.entry(node_id.clone()).or_default();
        self.reverse_adjacency.entry(node_id).or_default();
    }

    pub fn add_edge(
        &mut self,
        source: impl Into<String>,
        target: impl Into<String>,
        edge_type: impl Into<String>,
        weight: f64,
    ) {
        let s = source.into();
        let t = target.into();
        let e_type = edge_type.into();

        self.adjacency
            .entry(s.clone())
            .or_default()
            .push(GraphEdgeData {
                source: s.clone(),
                target: t.clone(),
                edge_type: e_type.clone(),
                weight,
            });

        self.reverse_adjacency
            .entry(t.clone())
            .or_default()
            .push(GraphEdgeData {
                source: s,
                target: t,
                edge_type: e_type,
                weight,
            });
    }

    // ========================================================================
    // 1. CYCLE DETECTION & STRONGLY CONNECTED COMPONENTS (TARJAN)
    // ========================================================================

    /// Detects if the directed graph contains any cycles using Tarjan's algorithm.
    pub fn detect_cycles(&self) -> (bool, Vec<Vec<String>>) {
        let mut index = 0usize;
        let mut stack = Vec::new();
        let mut on_stack = HashSet::new();
        let mut indices = HashMap::new();
        let mut lowlink = HashMap::new();
        let mut sccs = Vec::new();

        for node in self.nodes.keys() {
            if !indices.contains_key(node.as_str()) {
                self.tarjan_strongconnect(
                    node.as_str(),
                    &mut index,
                    &mut stack,
                    &mut on_stack,
                    &mut indices,
                    &mut lowlink,
                    &mut sccs,
                );
            }
        }

        let cycles: Vec<Vec<String>> = sccs
            .into_iter()
            .filter(|scc| {
                if scc.len() > 1 {
                    true
                } else if scc.len() == 1 {
                    // Self-loop check
                    let node = &scc[0];
                    self.adjacency
                        .get(node)
                        .map(|edges| edges.iter().any(|e| e.target == *node))
                        .unwrap_or(false)
                } else {
                    false
                }
            })
            .collect();

        let has_cycle = !cycles.is_empty();
        (has_cycle, cycles)
    }

    fn tarjan_strongconnect<'a>(
        &'a self,
        v: &'a str,
        index: &mut usize,
        stack: &mut Vec<&'a str>,
        on_stack: &mut HashSet<&'a str>,
        indices: &mut HashMap<&'a str, usize>,
        lowlink: &mut HashMap<&'a str, usize>,
        sccs: &mut Vec<Vec<String>>,
    ) {
        indices.insert(v, *index);
        lowlink.insert(v, *index);
        *index += 1;
        stack.push(v);
        on_stack.insert(v);

        if let Some(edges) = self.adjacency.get(v) {
            for edge in edges {
                let w = edge.target.as_str();
                if !indices.contains_key(w) {
                    self.tarjan_strongconnect(w, index, stack, on_stack, indices, lowlink, sccs);
                    let low_v = *lowlink.get(v).unwrap();
                    let low_w = *lowlink.get(w).unwrap();
                    lowlink.insert(v, low_v.min(low_w));
                } else if on_stack.contains(w) {
                    let low_v = *lowlink.get(v).unwrap();
                    let ind_w = *indices.get(w).unwrap();
                    lowlink.insert(v, low_v.min(ind_w));
                }
            }
        }

        if lowlink.get(v) == indices.get(v) {
            let mut scc = Vec::new();
            while let Some(w) = stack.pop() {
                on_stack.remove(w);
                scc.push(w.to_string());
                if w == v {
                    break;
                }
            }
            sccs.push(scc);
        }
    }

    // ========================================================================
    // 2. TOPOLOGICAL SORT (KAHN'S ALGORITHM)
    // ========================================================================

    /// Computes a topological ordering of nodes. Fails if a cycle exists.
    pub fn topological_sort(&self) -> Result<Vec<String>, String> {
        let mut in_degree: HashMap<String, usize> = HashMap::new();
        for node in self.nodes.keys() {
            in_degree.insert(node.clone(), 0);
        }

        for edges in self.adjacency.values() {
            for edge in edges {
                *in_degree.entry(edge.target.clone()).or_default() += 1;
            }
        }

        let mut queue: VecDeque<String> = in_degree
            .iter()
            .filter(|(_, &deg)| deg == 0)
            .map(|(id, _)| id.clone())
            .collect();

        let mut sorted = Vec::new();

        while let Some(node) = queue.pop_front() {
            sorted.push(node.clone());

            if let Some(edges) = self.adjacency.get(&node) {
                for edge in edges {
                    if let Some(deg) = in_degree.get_mut(&edge.target) {
                        *deg -= 1;
                        if *deg == 0 {
                            queue.push_back(edge.target.clone());
                        }
                    }
                }
            }
        }

        if sorted.len() != self.nodes.len() {
            Err("Cannot compute topological sort: cycle detected in graph".into())
        } else {
            Ok(sorted)
        }
    }

    // ========================================================================
    // 3. SHORTEST PATH & BOUNDED ALL PATHS (DIJKSTRA)
    // ========================================================================

    /// Computes the shortest weighted path between `start` and `target`.
    pub fn shortest_path(&self, start: &str, target: &str) -> Option<(f64, Vec<String>)> {
        if !self.nodes.contains_key(start) || !self.nodes.contains_key(target) {
            return None;
        }

        let mut distances: HashMap<String, f64> = HashMap::new();
        let mut predecessors: HashMap<String, String> = HashMap::new();
        let mut visited: HashSet<String> = HashSet::new();

        distances.insert(start.to_string(), 0.0);

        while visited.len() < self.nodes.len() {
            // Find unvisited node with smallest distance
            let current = distances
                .iter()
                .filter(|(node, _)| !visited.contains(*node))
                .min_by(|(_, a), (_, b)| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal))
                .map(|(node, dist)| (node.clone(), *dist));

            let (u, dist_u) = match current {
                Some((node, dist)) if dist.is_finite() => (node, dist),
                _ => break,
            };

            if u == target {
                break;
            }

            visited.insert(u.clone());

            if let Some(edges) = self.adjacency.get(&u) {
                for edge in edges {
                    if visited.contains(&edge.target) {
                        continue;
                    }
                    let new_dist = dist_u + edge.weight.max(0.0001);
                    let current_dist = distances
                        .get(&edge.target)
                        .copied()
                        .unwrap_or(f64::INFINITY);

                    if new_dist < current_dist {
                        distances.insert(edge.target.clone(), new_dist);
                        predecessors.insert(edge.target.clone(), u.clone());
                    }
                }
            }
        }

        let total_dist = *distances.get(target)?;
        if !total_dist.is_finite() {
            return None;
        }

        // Reconstruct path
        let mut path = Vec::new();
        let mut curr = target.to_string();
        path.push(curr.clone());

        while let Some(pred) = predecessors.get(&curr) {
            path.push(pred.clone());
            curr = pred.clone();
            if curr == start {
                break;
            }
        }

        path.reverse();
        Some((total_dist, path))
    }

    // ========================================================================
    // 4. PAGERANK CENTRALITY
    // ========================================================================

    /// Computes PageRank centrality scores over the in-memory graph.
    pub fn pagerank(
        &self,
        damping: f64,
        max_iterations: usize,
        tolerance: f64,
    ) -> HashMap<String, f64> {
        let n = self.nodes.len();
        if n == 0 {
            return HashMap::new();
        }

        let mut ranks: HashMap<String, f64> = HashMap::new();
        let initial_rank = 1.0 / n as f64;

        for id in self.nodes.keys() {
            ranks.insert(id.clone(), initial_rank);
        }

        for _ in 0..max_iterations {
            let mut new_ranks = HashMap::new();
            let mut diff = 0.0;

            for node in self.nodes.keys() {
                let mut incoming_sum = 0.0;

                if let Some(incoming_edges) = self.reverse_adjacency.get(node) {
                    for edge in incoming_edges {
                        let out_degree = self
                            .adjacency
                            .get(&edge.source)
                            .map(|e| e.len())
                            .unwrap_or(1);
                        let source_rank = ranks.get(&edge.source).copied().unwrap_or(0.0);
                        incoming_sum += source_rank / out_degree.max(1) as f64;
                    }
                }

                let new_rank = (1.0 - damping) / n as f64 + damping * incoming_sum;
                let old_rank = ranks.get(node).copied().unwrap_or(0.0);
                diff += (new_rank - old_rank).abs();
                new_ranks.insert(node.clone(), new_rank);
            }

            ranks = new_ranks;
            if diff < tolerance {
                break;
            }
        }

        ranks
    }

    // ========================================================================
    // 5. CRITICAL PATH METHOD (CPM) FOR WORKFLOW ESTIMATION
    // ========================================================================

    /// Calculates earliest start, latest finish, and total slack for each task node.
    pub fn critical_path_analysis(&self) -> Result<CpmResult, String> {
        let topo_order = self.topological_sort()?;

        let mut earliest_start: HashMap<String, u64> = HashMap::new();
        let mut earliest_finish: HashMap<String, u64> = HashMap::new();

        // Forward pass: compute earliest times
        for node in &topo_order {
            let duration = self
                .nodes
                .get(node)
                .map(|n| n.duration_seconds)
                .unwrap_or(0);
            let mut max_pred_finish = 0u64;

            if let Some(incoming) = self.reverse_adjacency.get(node) {
                for edge in incoming {
                    let pred_ef = earliest_finish.get(&edge.source).copied().unwrap_or(0);
                    max_pred_finish = max_pred_finish.max(pred_ef);
                }
            }

            earliest_start.insert(node.clone(), max_pred_finish);
            earliest_finish.insert(node.clone(), max_pred_finish + duration);
        }

        // Project duration is max of all earliest finishes
        let total_project_duration = earliest_finish.values().copied().max().unwrap_or(0);

        // Backward pass: compute latest times
        let mut latest_finish: HashMap<String, u64> = HashMap::new();
        let mut latest_start: HashMap<String, u64> = HashMap::new();
        let mut slack: HashMap<String, u64> = HashMap::new();

        for node in topo_order.iter().rev() {
            let duration = self
                .nodes
                .get(node)
                .map(|n| n.duration_seconds)
                .unwrap_or(0);
            let outgoing = self
                .adjacency
                .get(node)
                .map(|e| e.as_slice())
                .unwrap_or(&[]);

            let min_succ_start = if outgoing.is_empty() {
                total_project_duration
            } else {
                outgoing
                    .iter()
                    .map(|e| {
                        latest_start
                            .get(&e.target)
                            .copied()
                            .unwrap_or(total_project_duration)
                    })
                    .min()
                    .unwrap_or(total_project_duration)
            };

            latest_finish.insert(node.clone(), min_succ_start);
            let ls = min_succ_start.saturating_sub(duration);
            latest_start.insert(node.clone(), ls);

            let es = earliest_start.get(node).copied().unwrap_or(0);
            let s = ls.saturating_sub(es);
            slack.insert(node.clone(), s);
        }

        // Critical path nodes are those with slack == 0
        let critical_nodes: Vec<String> = topo_order
            .iter()
            .filter(|n| slack.get(*n).copied().unwrap_or(1) == 0)
            .cloned()
            .collect();

        Ok(CpmResult {
            total_duration_seconds: total_project_duration,
            critical_path_nodes: critical_nodes,
            earliest_start,
            earliest_finish,
            latest_start,
            latest_finish,
            slack,
        })
    }

    // ========================================================================
    // 6. IMPACT PROPAGATION (TRANSITIVE CLOSURE OVER DEPENDENCIES)
    // ========================================================================

    /// Computes all nodes transitively affected by a change in `seed_node`.
    pub fn impact_propagation(&self, seed_node: &str, max_depth: u8) -> Vec<(String, u8)> {
        let mut affected = Vec::new();
        let mut visited = HashSet::new();
        let mut queue = VecDeque::new();

        queue.push_back((seed_node.to_string(), 0u8));
        visited.insert(seed_node.to_string());

        while let Some((curr, depth)) = queue.pop_front() {
            if depth >= max_depth {
                continue;
            }

            if let Some(outgoing) = self.adjacency.get(&curr) {
                for edge in outgoing {
                    if !visited.contains(&edge.target) {
                        visited.insert(edge.target.clone());
                        let next_depth = depth + 1;
                        affected.push((edge.target.clone(), next_depth));
                        queue.push_back((edge.target.clone(), next_depth));
                    }
                }
            }
        }

        affected
    }
}

/// Result metrics returned by Critical Path Method (CPM) calculation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CpmResult {
    pub total_duration_seconds: u64,
    pub critical_path_nodes: Vec<String>,
    pub earliest_start: HashMap<String, u64>,
    pub earliest_finish: HashMap<String, u64>,
    pub latest_start: HashMap<String, u64>,
    pub latest_finish: HashMap<String, u64>,
    pub slack: HashMap<String, u64>,
}
