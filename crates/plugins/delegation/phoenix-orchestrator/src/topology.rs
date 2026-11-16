use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

pub const MIN_SWARM_NODES: usize = 3;

pub const COUPLING_THRESHOLD: f64 = 0.30;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DagFeatures {
    pub task_count: usize,
    pub edge_count: usize,
    pub depth: usize,
    pub max_width: usize,
    pub mean_width: f64,
    pub root_count: usize,
    pub leaf_count: usize,
    pub max_fan_out: usize,
    pub max_fan_in: usize,
    pub coupling: f64,
    pub width_depth_ratio: f64,
    pub component_count: usize,
    pub chain_ratio: f64,
    pub cyclic: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TopologyRoute {
    pub mode: &'static str,
    pub should_swarm: bool,
    pub confidence: f64,
    pub rationale: String,
    pub features: DagFeatures,
}

pub fn compute_dag_features(dependencies: &BTreeMap<String, Vec<String>>) -> DagFeatures {
    let known: BTreeSet<&String> = dependencies.keys().collect();

    let mut children: BTreeMap<String, Vec<String>> = dependencies
        .keys()
        .map(|key| (key.clone(), Vec::new()))
        .collect();
    let mut in_degree: BTreeMap<String, usize> = BTreeMap::new();
    let mut edge_count = 0usize;
    for (task_id, task_deps) in dependencies {
        let mut count = 0usize;
        for dep in task_deps {
            if known.contains(dep) && dep != task_id {
                children
                    .entry(dep.clone())
                    .or_default()
                    .push(task_id.clone());
                edge_count += 1;
                count += 1;
            }
        }
        in_degree.insert(task_id.clone(), count);
    }

    let mut level: BTreeMap<String, usize> = BTreeMap::new();
    let mut queue: VecDeque<String> = in_degree
        .iter()
        .filter(|(_, degree)| **degree == 0)
        .map(|(key, _)| key.clone())
        .collect();
    for key in &queue {
        level.insert(key.clone(), 0);
    }
    let mut processed = 0usize;
    while let Some(task_id) = queue.pop_front() {
        processed += 1;
        let mut next = children[&task_id].clone();
        next.sort();
        for child in next {
            let candidate = level[&task_id] + 1;
            let current = level.get(&child).copied().unwrap_or(0);
            if current < candidate {
                level.insert(child.clone(), candidate);
            }
            if let Some(degree) = in_degree.get_mut(&child) {
                *degree -= 1;
                if *degree == 0 {
                    queue.push_back(child.clone());
                }
            }
        }
    }
    let cyclic = processed != dependencies.len() && !dependencies.is_empty();
    for key in dependencies.keys() {
        level.entry(key.clone()).or_insert(0);
    }

    let mut per_level: BTreeMap<usize, usize> = BTreeMap::new();
    for key in dependencies.keys() {
        *per_level.entry(level[key]).or_insert(0) += 1;
    }

    let task_count = dependencies.len();
    let depth = per_level
        .keys()
        .next_back()
        .map(|deepest| deepest + 1)
        .unwrap_or(0);
    let max_width = per_level.values().copied().max().unwrap_or(0);
    let mean_width = if depth > 0 {
        task_count as f64 / depth as f64
    } else {
        0.0
    };
    let root_count = dependencies
        .iter()
        .filter(|(task_id, deps)| {
            let task_id = *task_id;
            !deps.iter().any(|dep| known.contains(dep) && dep != task_id)
        })
        .count();
    let leaf_count = children.values().filter(|values| values.is_empty()).count();
    let max_fan_out = children.values().map(Vec::len).max().unwrap_or(0);
    let max_fan_in = dependencies
        .iter()
        .map(|(task_id, deps)| {
            deps.iter()
                .filter(|dep| known.contains(*dep) && **dep != **task_id)
                .count()
        })
        .max()
        .unwrap_or(0);
    let possible = task_count.saturating_sub(1).saturating_mul(task_count);
    let coupling = if possible > 0 {
        edge_count as f64 / possible as f64
    } else {
        0.0
    };
    let width_depth_ratio = if depth > 0 {
        max_width as f64 / depth as f64
    } else {
        0.0
    };
    let chain_nodes = dependencies
        .iter()
        .filter(|(task_id, deps)| {
            let fan_in = deps
                .iter()
                .filter(|dep| known.contains(*dep) && **dep != **task_id)
                .count();
            fan_in <= 1 && children.get(*task_id).map(Vec::len).unwrap_or(0) <= 1
        })
        .count();
    let chain_ratio = if task_count > 0 {
        chain_nodes as f64 / task_count as f64
    } else {
        0.0
    };

    DagFeatures {
        task_count,
        edge_count,
        depth,
        max_width,
        mean_width: round3(mean_width),
        root_count,
        leaf_count,
        max_fan_out,
        max_fan_in,
        coupling: round4(coupling),
        width_depth_ratio: round4(width_depth_ratio),
        component_count: weakly_connected_components(dependencies, &children),
        chain_ratio: round4(chain_ratio),
        cyclic,
    }
}

fn weakly_connected_components(
    dependencies: &BTreeMap<String, Vec<String>>,
    children: &BTreeMap<String, Vec<String>>,
) -> usize {
    let mut undirected: BTreeMap<String, BTreeSet<String>> = dependencies
        .keys()
        .map(|key| (key.clone(), BTreeSet::new()))
        .collect();
    for (task_id, task_deps) in dependencies {
        for dep in task_deps {
            if undirected.contains_key(dep) {
                undirected
                    .entry(task_id.clone())
                    .or_default()
                    .insert(dep.clone());
                undirected
                    .entry(dep.clone())
                    .or_default()
                    .insert(task_id.clone());
            }
        }
    }
    for (task_id, child_list) in children {
        for child in child_list {
            undirected
                .entry(task_id.clone())
                .or_default()
                .insert(child.clone());
            undirected
                .entry(child.clone())
                .or_default()
                .insert(task_id.clone());
        }
    }

    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut components = 0usize;
    for start in undirected.keys() {
        if seen.contains(start) {
            continue;
        }
        components += 1;
        let mut stack = vec![start.clone()];
        seen.insert(start.clone());
        while let Some(current) = stack.pop() {
            if let Some(neighbours) = undirected.get(&current) {
                for neighbour in neighbours.clone() {
                    if !seen.contains(&neighbour) {
                        seen.insert(neighbour.clone());
                        stack.push(neighbour);
                    }
                }
            }
        }
    }
    components
}

pub fn route_topology(features: DagFeatures, items: Option<&[String]>) -> TopologyRoute {
    let f = features;

    if f.cyclic {
        return TopologyRoute {
            mode: "parallel",
            should_swarm: false,
            confidence: 0.0,
            rationale: "dependency graph is cyclic; structural routing is not measurable and falls back to parallel dispatch".to_string(),
            features: f,
        };
    }

    if f.task_count < MIN_SWARM_NODES {
        return TopologyRoute {
            mode: "parallel",
            should_swarm: false,
            confidence: 0.9,
            rationale: format!(
                "graph has {} node(s); coordination overhead exceeds any structural parallel gain",
                f.task_count
            ),
            features: f,
        };
    }

    if f.max_width == 1 && f.depth == f.task_count {
        return TopologyRoute {
            mode: "hierarchical",
            should_swarm: false,
            confidence: 0.95,
            rationale: format!(
                "pure chain: {} nodes at width 1 (depth {}); no stage can overlap, so a single leader-sequenced pipeline is the only faithful topology",
                f.task_count, f.depth
            ),
            features: f,
        };
    }

    if f.component_count >= 2 && f.max_width >= 2 {
        return TopologyRoute {
            mode: "scatter_gather",
            should_swarm: true,
            confidence: 0.8,
            rationale: format!(
                "{} disjoint components with max width {}; each is an independent sub-swarm so results scatter and gather without cross-component messaging",
                f.component_count, f.max_width
            ),
            features: f,
        };
    }

    if f.depth == 2 && f.leaf_count == 1 && f.root_count >= 2 {
        let (mode, detail) = match items {
            Some(items) => (
                "map_reduce",
                format!("item list present ({} entries)", items.len()),
            ),
            None => ("scatter_gather", "no explicit item list".to_string()),
        };
        return TopologyRoute {
            mode,
            should_swarm: true,
            confidence: 0.85,
            rationale: format!(
                "fan-in to a single sink: {} roots converge on 1 reducer at depth {} ({}); every root maps concurrently with no intermediate stage",
                f.root_count, f.depth, detail
            ),
            features: f,
        };
    }

    if f.coupling >= COUPLING_THRESHOLD {
        return TopologyRoute {
            mode: "hierarchical",
            should_swarm: true,
            confidence: 0.7,
            rationale: format!(
                "edge coupling {:.2} over {} nodes (acyclic ceiling ~0.33); densely coupled tasks need a single coordinating leader rather than peer fan-out",
                f.coupling, f.task_count
            ),
            features: f,
        };
    }

    if f.max_width >= 4 && f.depth <= 3 {
        let (mode, detail) = match items {
            Some(items) => (
                "map_reduce",
                format!("item list present ({} entries)", items.len()),
            ),
            None => ("scatter_gather", "no explicit item list".to_string()),
        };
        return TopologyRoute {
            mode,
            should_swarm: true,
            confidence: 0.85,
            rationale: format!(
                "fan-out/fan-in: width {} at depth {} ({}); independent leaves map concurrently into one reduce",
                f.max_width, f.depth, detail
            ),
            features: f,
        };
    }

    if f.max_width >= 3 && f.depth >= 4 {
        return TopologyRoute {
            mode: "hierarchical",
            should_swarm: true,
            confidence: 0.7,
            rationale: format!(
                "deep wide graph: depth {} with width {}; long dependency chains plus real fan-out favour a leader over a flat mesh",
                f.depth, f.max_width
            ),
            features: f,
        };
    }

    if f.root_count >= 3 || f.max_fan_out >= 3 {
        return TopologyRoute {
            mode: "parallel",
            should_swarm: true,
            confidence: 0.7,
            rationale: format!(
                "{} roots and max fan-out {} with no deeper structure; broadcast dispatch is the cheapest topology that covers every branch",
                f.root_count, f.max_fan_out
            ),
            features: f,
        };
    }

    if f.max_width >= 3 {
        return TopologyRoute {
            mode: "parallel",
            should_swarm: true,
            confidence: 0.65,
            rationale: format!(
                "width {} at depth {} ({:.2} width/depth); concurrent siblings with shallow coupling",
                f.max_width, f.depth, f.width_depth_ratio
            ),
            features: f,
        };
    }

    TopologyRoute {
        mode: "hierarchical",
        should_swarm: true,
        confidence: 0.5,
        rationale: format!(
            "width {} over depth {} with coupling {:.2}; narrow structure keeps a coordinating leader over a flat swarm",
            f.max_width, f.depth, f.coupling
        ),
        features: f,
    }
}

fn round3(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

fn round4(value: f64) -> f64 {
    (value * 10_000.0).round() / 10_000.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn graph(entries: &[(&str, &[&str])]) -> BTreeMap<String, Vec<String>> {
        entries
            .iter()
            .map(|(key, deps)| {
                (
                    (*key).to_string(),
                    deps.iter().map(|dep| (*dep).to_string()).collect(),
                )
            })
            .collect()
    }

    #[test]
    fn a_pure_chain_routes_hierarchical_without_a_swarm_claim() {
        let deps = graph(&[("a", &[]), ("b", &["a"]), ("c", &["b"]), ("d", &["c"])]);
        let features = compute_dag_features(&deps);
        assert_eq!(features.depth, 4);
        assert_eq!(features.max_width, 1);
        assert!(!features.cyclic);
        let route = route_topology(features, None);
        assert_eq!(route.mode, "hierarchical");
        assert!(!route.should_swarm);
        assert!((route.confidence - 0.95).abs() < 1e-9);
    }

    #[test]
    fn a_single_sink_fan_in_routes_map_reduce_only_with_items() {
        let deps = graph(&[
            ("a", &[]),
            ("b", &[]),
            ("c", &[]),
            ("reduce", &["a", "b", "c"]),
        ]);
        let features = compute_dag_features(&deps);
        assert_eq!(features.depth, 2);
        assert_eq!(features.leaf_count, 1);
        assert_eq!(features.root_count, 3);
        let with_items = route_topology(features.clone(), Some(&["x".to_string()]));
        assert_eq!(with_items.mode, "map_reduce");
        let without_items = route_topology(features, None);
        assert_eq!(without_items.mode, "scatter_gather");
        assert!(without_items.should_swarm);
    }

    #[test]
    fn disjoint_components_route_scatter_gather() {
        let deps = graph(&[
            ("a", &[]),
            ("b", &["a"]),
            ("c", &[]),
            ("d", &["c"]),
            ("e", &[]),
        ]);
        let features = compute_dag_features(&deps);
        assert_eq!(features.component_count, 3);
        let route = route_topology(features, None);
        assert_eq!(route.mode, "scatter_gather");
        assert!(route.should_swarm);
    }

    #[test]
    fn a_sub_minimal_graph_never_claims_a_benefit() {
        let deps = graph(&[("a", &[]), ("b", &["a"])]);
        let features = compute_dag_features(&deps);
        assert_eq!(features.task_count, 2);
        let route = route_topology(features, Some(&["x".to_string()]));
        assert!(!route.should_swarm);
        assert_eq!(route.mode, "parallel");
    }

    #[test]
    fn a_cycle_reports_cyclic_and_falls_back_to_parallel() {
        let deps = graph(&[("a", &["b"]), ("b", &["c"]), ("c", &["a"]), ("d", &[])]);
        let features = compute_dag_features(&deps);
        assert!(features.cyclic);
        let route = route_topology(features, Some(&["x".to_string()]));
        assert_eq!(route.mode, "parallel");
        assert!(!route.should_swarm);
    }

    #[test]
    fn a_dense_acyclic_mesh_routes_hierarchical() {
        let deps = graph(&[
            ("a", &["d", "e", "f"]),
            ("b", &["d", "e", "f"]),
            ("c", &["d", "e", "f"]),
            ("d", &[]),
            ("e", &[]),
            ("f", &[]),
        ]);
        let features = compute_dag_features(&deps);
        assert!(
            features.coupling >= COUPLING_THRESHOLD,
            "coupling {}",
            features.coupling
        );
        let route = route_topology(features, None);
        assert_eq!(route.mode, "hierarchical");
        assert!(route.should_swarm);
    }

    #[test]
    fn fan_out_fan_in_routes_by_item_presence() {
        let deps = graph(&[
            ("a", &[]),
            ("b", &[]),
            ("c", &[]),
            ("d", &[]),
            ("sink", &["a", "b", "c", "d"]),
        ]);
        let features = compute_dag_features(&deps);
        let with_items = route_topology(features.clone(), Some(&["x".to_string()]));
        assert_eq!(with_items.mode, "map_reduce");
        let without_items = route_topology(features, None);
        assert_eq!(without_items.mode, "scatter_gather");
    }
}
