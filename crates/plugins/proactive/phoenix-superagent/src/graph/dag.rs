//! Execution Graph and Dynamic DAG Orchestrator.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    Pending,
    Ready,
    Running,
    Completed,
    Failed,
    Skipped,
    Blocked,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DagNode {
    pub id: String,
    pub title: String,
    pub capability: String,
    pub status: TaskStatus,
    pub retry_count: u32,
    pub max_retries: u32,
    pub estimated_duration_seconds: u64,
    pub output_artifact_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DagEdge {
    pub from: String, // Upstream prerequisite
    pub to: String,   // Downstream dependent
    pub is_strict: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ExecutionDag {
    pub goal_id: String,
    pub nodes: HashMap<String, DagNode>,
    pub dependencies: HashMap<String, HashSet<String>>, // node_id -> set of prerequisite node_ids
    pub dependents: HashMap<String, HashSet<String>>,   // node_id -> set of downstream node_ids
}

impl ExecutionDag {
    pub fn new(goal_id: impl Into<String>) -> Self {
        Self {
            goal_id: goal_id.into(),
            nodes: HashMap::new(),
            dependencies: HashMap::new(),
            dependents: HashMap::new(),
        }
    }

    pub fn total_nodes(&self) -> usize {
        self.nodes.len()
    }

    pub fn get_ready_nodes(&self) -> Vec<String> {
        self.next_schedulable_tasks()
    }

    /// Adds a task node to the DAG.
    pub fn add_node(
        &mut self,
        id: impl Into<String>,
        title: impl Into<String>,
        capability: impl Into<String>,
    ) {
        let node_id = id.into();
        self.nodes.insert(
            node_id.clone(),
            DagNode {
                id: node_id.clone(),
                title: title.into(),
                capability: capability.into(),
                status: TaskStatus::Pending,
                retry_count: 0,
                max_retries: 3,
                estimated_duration_seconds: 60,
                output_artifact_id: None,
            },
        );
        self.dependencies.entry(node_id.clone()).or_default();
        self.dependents.entry(node_id).or_default();
    }

    /// Adds a dependency edge: `to` depends on `from` completing successfully.
    pub fn add_dependency(&mut self, from: &str, to: &str) -> Result<(), String> {
        if !self.nodes.contains_key(from) {
            return Err(format!("prerequisite node '{from}' does not exist in DAG"));
        }
        if !self.nodes.contains_key(to) {
            return Err(format!("dependent node '{to}' does not exist in DAG"));
        }

        self.dependencies
            .entry(to.to_string())
            .or_default()
            .insert(from.to_string());
        self.dependents
            .entry(from.to_string())
            .or_default()
            .insert(to.to_string());

        // Validate cycle freedom
        if self.detect_cycle() {
            // Roll back
            self.dependencies.get_mut(to).unwrap().remove(from);
            self.dependents.get_mut(from).unwrap().remove(to);
            return Err(format!(
                "adding edge {from} -> {to} introduces a cyclic deadlock"
            ));
        }

        Ok(())
    }

    /// DFS-based cycle detection.
    pub fn detect_cycle(&self) -> bool {
        let mut visited = HashSet::new();
        let mut on_stack = HashSet::new();

        for node_id in self.nodes.keys() {
            if !visited.contains(node_id) {
                if self.dfs_cycle(node_id, &mut visited, &mut on_stack) {
                    return true;
                }
            }
        }
        false
    }

    fn dfs_cycle(
        &self,
        node: &str,
        visited: &mut HashSet<String>,
        on_stack: &mut HashSet<String>,
    ) -> bool {
        visited.insert(node.to_string());
        on_stack.insert(node.to_string());

        if let Some(children) = self.dependents.get(node) {
            for child in children {
                if !visited.contains(child) {
                    if self.dfs_cycle(child, visited, on_stack) {
                        return true;
                    }
                } else if on_stack.contains(child) {
                    return true;
                }
            }
        }

        on_stack.remove(node);
        false
    }

    /// Returns all tasks whose prerequisites have completed successfully and are ready to run.
    pub fn next_schedulable_tasks(&self) -> Vec<String> {
        let mut ready = Vec::new();

        for (node_id, node) in &self.nodes {
            if node.status != TaskStatus::Pending {
                continue;
            }

            let prereqs = self.dependencies.get(node_id);
            let all_prereqs_completed = prereqs
                .map(|deps| {
                    deps.iter().all(|dep| {
                        self.nodes
                            .get(dep)
                            .map(|n| n.status == TaskStatus::Completed)
                            .unwrap_or(false)
                    })
                })
                .unwrap_or(true);

            if all_prereqs_completed {
                ready.push(node_id.clone());
            }
        }

        ready
    }

    /// Marks a task completed, potentially unlocking downstream tasks.
    pub fn mark_task_completed(&mut self, node_id: &str, artifact_id: Option<String>) {
        if let Some(node) = self.nodes.get_mut(node_id) {
            node.status = TaskStatus::Completed;
            node.output_artifact_id = artifact_id;
        }
    }

    /// Handles task failure: if retries exhausted, marks failed and propagates skip to dependents.
    pub fn mark_task_failed(&mut self, node_id: &str) -> bool {
        let should_retry = if let Some(node) = self.nodes.get_mut(node_id) {
            if node.retry_count < node.max_retries {
                node.retry_count += 1;
                node.status = TaskStatus::Pending; // Retry
                true
            } else {
                node.status = TaskStatus::Failed;
                false
            }
        } else {
            false
        };

        if !should_retry {
            self.propagate_failure(node_id);
        }

        should_retry
    }

    fn propagate_failure(&mut self, failed_node: &str) {
        let mut queue = VecDeque::new();
        queue.push_back(failed_node.to_string());

        while let Some(node_id) = queue.pop_front() {
            if let Some(children) = self.dependents.get(&node_id) {
                for child in children {
                    if let Some(child_node) = self.nodes.get_mut(child) {
                        if child_node.status == TaskStatus::Pending {
                            child_node.status = TaskStatus::Skipped;
                            queue.push_back(child.clone());
                        }
                    }
                }
            }
        }
    }

    /// Computes the critical path duration in seconds.
    pub fn critical_path_duration_seconds(&self) -> u64 {
        let mut memo = HashMap::new();
        let mut max_duration = 0;

        for node_id in self.nodes.keys() {
            let duration = self.longest_path_from(node_id, &mut memo);
            if duration > max_duration {
                max_duration = duration;
            }
        }

        max_duration
    }

    fn longest_path_from(&self, node_id: &str, memo: &mut HashMap<String, u64>) -> u64 {
        if let Some(&duration) = memo.get(node_id) {
            return duration;
        }

        let node_duration = self
            .nodes
            .get(node_id)
            .map(|n| n.estimated_duration_seconds)
            .unwrap_or(0);

        let mut child_max = 0;
        if let Some(children) = self.dependents.get(node_id) {
            for child in children {
                let d = self.longest_path_from(child, memo);
                if d > child_max {
                    child_max = d;
                }
            }
        }

        let total = node_duration + child_max;
        memo.insert(node_id.to_string(), total);
        total
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_dag_dependency_and_cycle_prevention() {
        let mut dag = ExecutionDag::new("goal-1");
        dag.add_node("research", "Research Market", "web.search");
        dag.add_node("analysis", "Analyze Data", "data.analytics");
        dag.add_node("report", "Generate Report", "documents.pdf");

        // research -> analysis -> report
        assert!(dag.add_dependency("research", "analysis").is_ok());
        assert!(dag.add_dependency("analysis", "report").is_ok());

        // Cycle attempt: report -> research (must fail)
        assert!(dag.add_dependency("report", "research").is_err());

        // Research is the only schedulable task initially
        assert_eq!(dag.next_schedulable_tasks(), vec!["research".to_string()]);

        // Complete research -> analysis becomes ready
        dag.mark_task_completed("research", Some("artifact-1".into()));
        assert_eq!(dag.next_schedulable_tasks(), vec!["analysis".to_string()]);

        // Complete analysis -> report becomes ready
        dag.mark_task_completed("analysis", Some("artifact-2".into()));
        assert_eq!(dag.next_schedulable_tasks(), vec!["report".to_string()]);
    }
}
