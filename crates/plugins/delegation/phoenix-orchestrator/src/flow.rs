//! Compile compact parallel/sequential flow expressions into Phoenix task plans.
//!
//! The stage-and-group grammar is adapted from `AgentRearrange` in Swarms-RS
//! (`swarms-rs/src/structs/rearrange.rs`, commit
//! `ee1e74cb6e2c94775db88dddb311f2235e3fe9e3`). Upstream describes `->` as a
//! sequential stage separator and `,` as parallel agents within a stage. This
//! Phoenix adaptation emits durable task dependencies instead of running
//! in-memory agents. Copyright (c) The Swarm Corporation. Licensed under the
//! Apache License, Version 2.0; see `THIRD_PARTY_NOTICES.md`.

use std::collections::{BTreeMap, BTreeSet};

use phoenix_core::{PhoenixError, Result};
use serde::{Deserialize, Serialize};

pub const MAX_FLOW_BYTES: usize = 4096;
pub const MAX_FLOW_STAGES: usize = 32;
pub const MAX_FLOW_TASKS: usize = 64;
pub const MAX_FLOW_NAME_BYTES: usize = 64;

/// Phoenix-owned task metadata supplied for each name referenced by a flow.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FlowTaskDefinition {
    pub title: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub acceptance: Option<String>,
    #[serde(default)]
    pub priority: i64,
}

/// A task in the shape accepted by Phoenix's goal-plan validation path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlowTask {
    pub key: String,
    pub title: String,
    pub description: Option<String>,
    pub role: Option<String>,
    pub depends_on: Vec<String>,
    pub acceptance: Option<String>,
    pub priority: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompiledFlow {
    pub tasks: Vec<FlowTask>,
    pub analysis: FlowGraphAnalysis,
}

/// Bounded, deterministic structure report adapted from Swarms-RS graph workflow inspection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlowGraphAnalysis {
    pub node_count: usize,
    pub edge_count: usize,
    pub roots: Vec<String>,
    pub terminals: Vec<String>,
    pub topological_layers: Vec<Vec<String>>,
    pub paths: Vec<Vec<String>>,
    pub paths_truncated: bool,
    pub dot: String,
}

/// Parse a Swarms-style expression and compile it to a deterministic Phoenix DAG.
///
/// Example: `research, fact_check -> draft -> review` makes `draft` depend on
/// both first-stage tasks, and `review` depend on `draft`.
pub fn compile_flow(
    expression: &str,
    definitions: &BTreeMap<String, FlowTaskDefinition>,
) -> Result<CompiledFlow> {
    if expression.len() > MAX_FLOW_BYTES {
        return Err(invalid(format!("flow exceeds {MAX_FLOW_BYTES} bytes")));
    }
    if expression.trim().is_empty() {
        return Err(invalid("flow cannot be empty"));
    }

    let raw_stages: Vec<&str> = expression.split("->").collect();
    if raw_stages.len() > MAX_FLOW_STAGES {
        return Err(invalid(format!("flow exceeds {MAX_FLOW_STAGES} stages")));
    }

    let mut stages: Vec<Vec<(String, String)>> = Vec::with_capacity(raw_stages.len());
    let mut used = BTreeSet::new();
    for raw_stage in raw_stages {
        if raw_stage.trim().is_empty() {
            return Err(invalid("flow contains an empty stage"));
        }
        let mut stage = Vec::new();
        for raw_name in raw_stage.split(',') {
            let name = raw_name.trim();
            if !valid_name(name) {
                return Err(invalid(format!("invalid flow name `{name}`")));
            }
            let key = name.to_ascii_lowercase();
            if !used.insert(key.clone()) {
                return Err(invalid(format!("flow name `{name}` is repeated")));
            }
            if !definitions.contains_key(name) {
                return Err(invalid(format!(
                    "flow name `{name}` has no task definition"
                )));
            }
            stage.push((name.to_string(), key));
            if used.len() > MAX_FLOW_TASKS {
                return Err(invalid(format!("flow exceeds {MAX_FLOW_TASKS} tasks")));
            }
        }
        stages.push(stage);
    }

    if let Some(unused) = definitions
        .keys()
        .find(|name| !stages.iter().flatten().any(|(n, _)| n == *name))
    {
        return Err(invalid(format!(
            "task definition `{unused}` is not used by the flow"
        )));
    }

    let mut tasks = Vec::with_capacity(used.len());
    let mut previous = Vec::new();
    for stage in stages {
        if previous.len() > 50 {
            return Err(invalid(
                "a stage may not depend on more than 50 tasks from the previous stage",
            ));
        }
        let mut current = Vec::with_capacity(stage.len());
        for (name, key) in stage {
            let definition = definitions.get(&name).ok_or_else(|| {
                invalid(format!(
                    "task definition `{name}` disappeared during compilation"
                ))
            })?;
            let title = definition.title.trim();
            if title.is_empty() || title.len() > 512 {
                return Err(invalid(format!("task `{name}` title must be 1..512 bytes")));
            }
            if !(-100..=100).contains(&definition.priority) {
                return Err(invalid(format!("task `{name}` priority must be -100..100")));
            }
            if definition
                .description
                .as_ref()
                .is_some_and(|value| value.len() > 16 * 1024)
                || definition
                    .acceptance
                    .as_ref()
                    .is_some_and(|value| value.len() > 16 * 1024)
            {
                return Err(invalid(format!(
                    "task `{name}` description and acceptance must be at most 16384 bytes"
                )));
            }
            if definition
                .role
                .as_deref()
                .is_some_and(|role| phoenix_core::SpecialistRole::parse(role).is_none())
            {
                return Err(invalid(format!(
                    "task `{name}` has an unknown specialist role"
                )));
            }
            tasks.push(FlowTask {
                key: key.clone(),
                title: title.to_string(),
                description: definition.description.clone(),
                role: definition.role.clone(),
                depends_on: previous.clone(),
                acceptance: definition.acceptance.clone(),
                priority: definition.priority,
            });
            current.push(key);
        }
        previous = current;
    }
    let analysis = analyze_task_graph(&tasks)?;
    Ok(CompiledFlow { tasks, analysis })
}

const MAX_REPORTED_PATHS: usize = 256;

/// Analyze a bounded task DAG using the deterministic rules used by flow compilation.
/// Persisted plans use this with all nodes and dependency edges from the same goal. Conditional
/// routes are represented by their dependency edges; predicates remain an execution concern.
pub fn analyze_task_graph(tasks: &[FlowTask]) -> Result<FlowGraphAnalysis> {
    if tasks.is_empty() || tasks.len() > MAX_FLOW_TASKS {
        return Err(invalid("graph must contain 1..64 task nodes"));
    }
    let nodes = tasks
        .iter()
        .map(|task| task.key.as_str())
        .collect::<BTreeSet<_>>();
    if nodes.len() != tasks.len() {
        return Err(invalid("graph node keys must be unique"));
    }
    let mut outgoing = tasks
        .iter()
        .map(|task| (task.key.clone(), BTreeSet::<String>::new()))
        .collect::<BTreeMap<_, _>>();
    let mut indegree = tasks
        .iter()
        .map(|task| (task.key.clone(), 0usize))
        .collect::<BTreeMap<_, _>>();
    let mut edge_count = 0usize;
    for task in tasks {
        let mut dependencies = BTreeSet::new();
        for dependency in &task.depends_on {
            if !nodes.contains(dependency.as_str()) || dependency == &task.key {
                return Err(invalid(format!("invalid graph dependency `{dependency}`")));
            }
            if !dependencies.insert(dependency.as_str()) {
                return Err(invalid(format!("duplicate dependency `{dependency}`")));
            }
            outgoing
                .get_mut(dependency)
                .ok_or_else(|| invalid("graph dependency is missing"))?
                .insert(task.key.clone());
            *indegree
                .get_mut(&task.key)
                .ok_or_else(|| invalid("graph node is missing"))? += 1;
            edge_count += 1;
        }
    }
    if edge_count > 512 {
        return Err(invalid("graph exceeds 512 edges"));
    }

    let roots = indegree
        .iter()
        .filter_map(|(node, degree)| (*degree == 0).then_some(node.clone()))
        .collect::<Vec<_>>();
    let mut frontier = roots.clone();
    let mut remaining = indegree;
    let mut layers = Vec::new();
    let mut visited = 0usize;
    while !frontier.is_empty() {
        frontier.sort();
        visited += frontier.len();
        let mut next = BTreeSet::new();
        for node in &frontier {
            for target in outgoing.get(node).into_iter().flatten() {
                let degree = remaining
                    .get_mut(target)
                    .ok_or_else(|| invalid("graph target is missing"))?;
                *degree -= 1;
                if *degree == 0 {
                    next.insert(target.clone());
                }
            }
        }
        layers.push(frontier);
        frontier = next.into_iter().collect();
    }
    if visited != tasks.len() {
        return Err(invalid("graph contains a cycle"));
    }
    let terminals = outgoing
        .iter()
        .filter_map(|(node, targets)| targets.is_empty().then_some(node.clone()))
        .collect::<Vec<_>>();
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
    let mut dot = String::from("digraph workflow {\n");
    for task in tasks {
        dot.push_str(&format!("  \"{}\";\n", dot_escape(&task.key)));
    }
    for (source, targets) in &outgoing {
        for target in targets {
            dot.push_str(&format!(
                "  \"{}\" -> \"{}\";\n",
                dot_escape(source),
                dot_escape(target)
            ));
        }
    }
    dot.push_str("}\n");
    Ok(FlowGraphAnalysis {
        node_count: tasks.len(),
        edge_count,
        roots,
        terminals,
        topological_layers: layers,
        paths,
        paths_truncated,
        dot,
    })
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

fn dot_escape(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_FLOW_NAME_BYTES
        && name.as_bytes()[0].is_ascii_alphabetic()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}

fn invalid(message: impl Into<String>) -> PhoenixError {
    PhoenixError::Invalid(format!("invalid workflow flow: {}", message.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn definitions(names: &[&str]) -> BTreeMap<String, FlowTaskDefinition> {
        names
            .iter()
            .map(|name| {
                (
                    (*name).to_string(),
                    FlowTaskDefinition {
                        title: format!("{name} task"),
                        ..FlowTaskDefinition::default()
                    },
                )
            })
            .collect()
    }

    #[test]
    fn compiles_parallel_and_sequential_stages_to_join_dependencies() {
        let compiled = compile_flow(
            "research, fact_check -> draft -> review",
            &definitions(&["research", "fact_check", "draft", "review"]),
        )
        .unwrap();
        assert_eq!(compiled.tasks.len(), 4);
        assert!(compiled.tasks[0].depends_on.is_empty());
        assert!(compiled.tasks[1].depends_on.is_empty());
        assert_eq!(compiled.tasks[2].depends_on, ["research", "fact_check"]);
        assert_eq!(compiled.tasks[3].depends_on, ["draft"]);
    }

    #[test]
    fn accepts_parallel_only_flow_and_normalizes_keys() {
        let compiled =
            compile_flow("Research, review", &definitions(&["Research", "review"])).unwrap();
        assert_eq!(compiled.tasks[0].key, "research");
        assert!(compiled.tasks.iter().all(|task| task.depends_on.is_empty()));
    }

    #[test]
    fn rejects_empty_duplicate_unknown_and_unused_entries() {
        assert!(compile_flow("a -> -> b", &definitions(&["a", "b"])).is_err());
        assert!(compile_flow("a,", &definitions(&["a"])).is_err());
        assert!(compile_flow("a -> a", &definitions(&["a"])).is_err());
        assert!(compile_flow("missing", &definitions(&["other"])).is_err());
        assert!(compile_flow("a", &definitions(&["a", "unused"])).is_err());
        assert!(compile_flow("a b", &definitions(&["a b"])).is_err());
    }

    #[test]
    fn enforces_stage_task_title_and_priority_bounds() {
        let many = (0..=MAX_FLOW_STAGES)
            .map(|i| format!("a{i}"))
            .collect::<Vec<_>>();
        let expression = many.join(" -> ");
        let defs = many.iter().map(String::as_str).collect::<Vec<_>>();
        assert!(compile_flow(&expression, &definitions(&defs)).is_err());

        let mut defs = definitions(&["a"]);
        defs.get_mut("a").unwrap().priority = 101;
        assert!(compile_flow("a", &defs).is_err());
        defs.get_mut("a").unwrap().priority = 0;
        defs.get_mut("a").unwrap().title = " ".into();
        assert!(compile_flow("a", &defs).is_err());
    }

    #[test]
    fn enforces_expression_task_fan_in_role_and_metadata_bounds() {
        let names = (0..MAX_FLOW_TASKS)
            .map(|index| format!("agent{index}"))
            .collect::<Vec<_>>();
        let borrowed = names.iter().map(String::as_str).collect::<Vec<_>>();
        let expression = names.join(",");
        assert_eq!(
            compile_flow(&expression, &definitions(&borrowed))
                .unwrap()
                .tasks
                .len(),
            MAX_FLOW_TASKS
        );

        let too_many_names = (0..=MAX_FLOW_TASKS)
            .map(|index| format!("agent{index}"))
            .collect::<Vec<_>>();
        let borrowed = too_many_names
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>();
        assert!(compile_flow(&too_many_names.join(","), &definitions(&borrowed)).is_err());
        assert!(compile_flow(&"a".repeat(MAX_FLOW_BYTES + 1), &BTreeMap::new()).is_err());

        let names = (0..51).map(|index| format!("a{index}")).collect::<Vec<_>>();
        let borrowed = names.iter().map(String::as_str).collect::<Vec<_>>();
        let mut defs = definitions(&borrowed);
        defs.insert(
            "last".into(),
            FlowTaskDefinition {
                title: "Last stage".into(),
                ..FlowTaskDefinition::default()
            },
        );
        let expression = format!("{} -> last", names.join(","));
        assert!(compile_flow(&expression, &defs).is_err());

        let mut defs = definitions(&["a"]);
        defs.get_mut("a").unwrap().role = Some("unknown".into());
        assert!(compile_flow("a", &defs).is_err());
        defs.get_mut("a").unwrap().role = Some("coder".into());
        defs.get_mut("a").unwrap().description = Some("x".repeat(16 * 1024 + 1));
        assert!(compile_flow("a", &defs).is_err());
    }

    #[test]
    fn compiler_output_is_deterministic() {
        let defs = definitions(&["a", "b", "c"]);
        assert_eq!(
            compile_flow("a,b -> c", &defs).unwrap(),
            compile_flow("a,b -> c", &defs).unwrap()
        );
    }

    #[test]
    fn graph_analysis_reports_layers_paths_roots_and_terminals() {
        let flow = compile_flow(
            "research,check -> draft -> review",
            &definitions(&["research", "check", "draft", "review"]),
        )
        .unwrap();
        let report = flow.analysis;
        assert_eq!(report.node_count, 4);
        assert_eq!(report.edge_count, 3);
        assert_eq!(report.roots, ["check", "research"]);
        assert_eq!(report.terminals, ["review"]);
        assert_eq!(report.topological_layers.len(), 3);
        assert_eq!(report.paths.len(), 2);
        assert!(!report.paths_truncated);
        assert!(report.dot.contains("\"research\" -> \"draft\""));
    }

    #[test]
    fn graph_analysis_rejects_cycles_and_caps_path_enumeration() {
        let task = |key: &str, depends_on: &[&str]| FlowTask {
            key: key.into(),
            title: key.into(),
            description: None,
            role: None,
            depends_on: depends_on.iter().map(|value| (*value).into()).collect(),
            acceptance: None,
            priority: 0,
        };
        assert!(analyze_task_graph(&[task("a", &["b"]), task("b", &["a"])]).is_err());

        let mut nodes = vec![task("a0", &[]), task("a1", &[])];
        let mut previous = vec!["a0".to_string(), "a1".to_string()];
        for stage in 1..=8 {
            let current = vec![format!("b{stage}x"), format!("b{stage}y")];
            nodes.extend(
                current
                    .iter()
                    .map(|key| task(key, &[previous[0].as_str(), previous[1].as_str()])),
            );
            previous = current;
        }
        let report = analyze_task_graph(&nodes).unwrap();
        assert_eq!(report.paths.len(), MAX_REPORTED_PATHS);
        assert!(report.paths_truncated);
    }
}
