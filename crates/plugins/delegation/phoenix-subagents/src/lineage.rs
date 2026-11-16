use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, RwLock};

use phoenix_core::RunId;
use serde::{Deserialize, Serialize};

use crate::error::{SubagentError, SubagentResult};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lineage {
    pub run_id: String,
    pub parent_run_id: Option<String>,
    pub root_run_id: String,
    pub ancestry: Vec<String>,
    pub depth: u32,
}

impl Lineage {
    pub fn root(run_id: &RunId) -> Self {
        Self {
            run_id: run_id.to_string(),
            parent_run_id: None,
            root_run_id: run_id.to_string(),
            ancestry: Vec::new(),
            depth: 0,
        }
    }

    pub fn child(parent: &Lineage, run_id: &RunId) -> Self {
        let mut ancestry = parent.ancestry.clone();
        ancestry.push(parent.run_id.clone());
        Self {
            run_id: run_id.to_string(),
            parent_run_id: Some(parent.run_id.clone()),
            root_run_id: parent.root_run_id.clone(),
            ancestry,
            depth: parent.depth + 1,
        }
    }

    pub fn reconstruct(
        run_id: &RunId,
        parent_run_id: Option<&str>,
        root_run_id: &str,
        ancestry: Vec<String>,
        depth: u32,
    ) -> Self {
        Self {
            run_id: run_id.to_string(),
            parent_run_id: parent_run_id.map(str::to_string),
            root_run_id: root_run_id.to_string(),
            ancestry,
            depth,
        }
    }

    pub fn is_root(&self) -> bool {
        self.parent_run_id.is_none()
    }

    pub fn descends_from(&self, ancestor_id: &str) -> bool {
        self.root_run_id == ancestor_id
            || self.parent_run_id.as_deref() == Some(ancestor_id)
            || self.ancestry.iter().any(|id| id == ancestor_id)
    }

    pub fn may_spawn_child(&self, max_depth: Option<u32>) -> SubagentResult<()> {
        match max_depth {
            Some(max) if self.depth >= max => Err(SubagentError::BudgetExceeded(format!(
                "lineage depth {} reached the budget's maximum of {max}; no child may spawn",
                self.depth + 1
            ))),
            _ => Ok(()),
        }
    }
}

#[derive(Default)]
pub struct LineageTracker {
    nodes: RwLock<BTreeMap<String, LineageNode>>,
}

#[derive(Debug, Clone)]
struct LineageNode {
    lineage: Lineage,
    children: Vec<String>,
}

impl LineageTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&self, lineage: Lineage) {
        let run_id = lineage.run_id.clone();
        self.nodes
            .write()
            .unwrap_or_else(|error| error.into_inner())
            .insert(
                run_id,
                LineageNode {
                    lineage,
                    children: Vec::new(),
                },
            );
    }

    pub fn attach_child(&self, parent: &str, child: &str) {
        let mut nodes = self
            .nodes
            .write()
            .unwrap_or_else(|error| error.into_inner());
        if let Some(node) = nodes.get_mut(&parent.to_string()) {
            let child_id = child.to_string();
            if !node.children.contains(&child_id) {
                node.children.push(child_id);
            }
        }
    }

    pub fn detach(&self, run_id: &str) -> Option<Lineage> {
        let mut nodes = self
            .nodes
            .write()
            .unwrap_or_else(|error| error.into_inner());
        let node = nodes.remove(&run_id.to_string())?;
        if let Some(parent_id) = &node.lineage.parent_run_id {
            if let Some(parent) = nodes.get_mut(parent_id) {
                parent.children.retain(|id| id != &run_id.to_string());
            }
        }
        Some(node.lineage)
    }

    pub fn lineage_of(&self, run_id: &str) -> Option<Lineage> {
        self.nodes
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .get(&run_id.to_string())
            .map(|node| node.lineage.clone())
    }

    pub fn live_children(&self, run_id: &str) -> Vec<String> {
        self.nodes
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .get(&run_id.to_string())
            .map(|node| node.children.clone())
            .unwrap_or_default()
    }

    pub fn descendants(&self, run_id: &str) -> Vec<String> {
        let nodes = self.nodes.read().unwrap_or_else(|error| error.into_inner());
        let mut queue: VecDeque<String> = nodes
            .get(&run_id.to_string())
            .map(|node| node.children.iter().cloned().collect())
            .unwrap_or_default();
        let mut seen: Vec<String> = Vec::new();
        while let Some(id) = queue.pop_front() {
            if seen.contains(&id) {
                continue;
            }
            if let Some(node) = nodes.get(&id) {
                queue.extend(node.children.iter().cloned());
            }
            seen.push(id);
        }
        seen
    }

    pub fn len(&self) -> usize {
        self.nodes
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

pub type SharedLineageTracker = Arc<LineageTracker>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_child_chain_carries_its_ancestry_and_shrinking_depth() {
        let root_id = RunId::new();
        let root = Lineage::root(&root_id);
        assert!(root.is_root());
        assert_eq!(root.depth, 0);
        assert_eq!(root.run_id, root.root_run_id);

        let mid_id = RunId::new();
        let mid = Lineage::child(&root, &mid_id);
        assert_eq!(mid.depth, 1);
        assert_eq!(mid.parent_run_id.as_deref(), Some(root.run_id.as_str()));
        assert_eq!(mid.ancestry, vec![root.run_id.clone()]);
        assert!(mid.descends_from(&root.run_id));

        let leaf_id = RunId::new();
        let leaf = Lineage::child(&mid, &leaf_id);
        assert_eq!(leaf.depth, 2);
        assert_eq!(leaf.ancestry, vec![root.run_id.clone(), mid.run_id.clone()]);
        assert!(leaf.descends_from(&mid.run_id));
        assert!(leaf.descends_from(&root.run_id));
        assert!(!root.descends_from(&leaf.run_id));
    }

    #[test]
    fn depth_budget_refuses_deeper_children() {
        let root = Lineage::root(&RunId::new());
        assert!(root.may_spawn_child(Some(1)).is_ok());
        let child = Lineage::child(&root, &RunId::new());
        let error = child
            .may_spawn_child(Some(1))
            .expect_err("depth 2 exceeds a budget of 1");
        assert!(error.to_string().contains("no child may spawn"), "{error}");
        assert!(child.may_spawn_child(Some(2)).is_ok());
        assert!(child.may_spawn_child(None).is_ok());
    }

    #[test]
    fn the_tracker_answers_children_and_cascades() {
        let tracker = LineageTracker::new();
        let root = RunId::new();
        let a = RunId::new();
        let b = RunId::new();
        let a1 = RunId::new();

        tracker.register(Lineage::root(&root));
        tracker.register(Lineage::child(&Lineage::root(&root), &a));
        tracker.register(Lineage::child(&Lineage::root(&root), &b));
        tracker.register(Lineage::child(
            &tracker
                .lineage_of(&a.to_string())
                .expect("a was registered"),
            &a1,
        ));
        tracker.attach_child(&root.to_string(), &a.to_string());
        tracker.attach_child(&root.to_string(), &b.to_string());
        tracker.attach_child(&a.to_string(), &a1.to_string());

        assert_eq!(tracker.live_children(&root.to_string()).len(), 2);
        let mut cascade = tracker.descendants(&root.to_string());
        cascade.sort();
        assert_eq!(cascade.len(), 3, "a, b and a1 are all reachable");
        assert_eq!(
            tracker.lineage_of(&a1.to_string()).unwrap().depth,
            2,
            "the grandchild sits two levels down"
        );

        tracker.detach(&a1.to_string());
        assert!(tracker.live_children(&a.to_string()).is_empty());
        assert!(!tracker
            .descendants(&root.to_string())
            .iter()
            .any(|entry| *entry == a1.to_string()));
        assert_eq!(tracker.len(), 3);
    }

    #[test]
    fn detached_trees_are_empty_again() {
        let tracker = LineageTracker::new();
        assert!(tracker.is_empty());
        let run = RunId::new();
        tracker.register(Lineage::root(&run));
        assert_eq!(tracker.len(), 1);
        tracker.detach(&run.to_string());
        assert!(tracker.is_empty());
        assert!(tracker.lineage_of(&run.to_string()).is_none());
    }

    #[test]
    fn reconstruction_restores_a_stored_position() {
        let run = RunId::new();
        let rebuilt =
            Lineage::reconstruct(&run, Some("parent-x"), "root-x", vec!["root-x".into()], 1);
        assert!(rebuilt.descends_from("parent-x"));
        assert!(rebuilt.descends_from("root-x"));
        assert!(!rebuilt.is_root());
    }
}
