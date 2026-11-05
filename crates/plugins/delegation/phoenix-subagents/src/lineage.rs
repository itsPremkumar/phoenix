//! Run lineage: who spawned whom, how deep the tree grows, and what a cascade
//! cancellation reaches.
//!
//! Every subagent carries its lineage — its own id, the parent run, the full
//! ancestry from the root, and its children as they are spawned. Three
//! invariants make the tree safe:
//!
//! 1. **Depth is budgeted.** A child may only spawn when its parent's resolved
//!    budget still has depth left; the depth shrinks by one per generation
//!    ([`Budget::child_budget`]), so an infinite regress is impossible without
//!    any explicit per-run bookkeeping.
//! 2. **Cancellation flows down.** Cancelling a parent cancels every live
//!    descendant, because a child whose ancestor is cancelled is working on a
//!    goal nobody will collect.
//! 3. **Ancestry is append-only history.** The ancestry chain is immutable once
//!    written; children are added as they are spawned and never removed, so the
//!    record always answers "what ran under this run?".
//!
//! The tracker is intentionally free of I/O: the runtime owns the store and
//! applies these decisions to it.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, RwLock};

use phoenix_core::RunId;
use serde::{Deserialize, Serialize};

use crate::error::{SubagentError, SubagentResult};

/// The recorded family position of one run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lineage {
    /// The id of the run this lineage describes.
    pub run_id: String,
    /// The run that spawned this one, if it has a parent. `None` is a root.
    pub parent_run_id: Option<String>,
    /// The root of this run's tree: itself for a root, else the parent's root.
    pub root_run_id: String,
    /// The ancestry above this run, from the tree root down to the parent.
    pub ancestry: Vec<String>,
    /// How deep this run sits: 0 for a root, parent depth + 1 otherwise.
    pub depth: u32,
}

impl Lineage {
    /// The lineage of a tree root.
    pub fn root(run_id: &RunId) -> Self {
        Self {
            run_id: run_id.to_string(),
            parent_run_id: None,
            root_run_id: run_id.to_string(),
            ancestry: Vec::new(),
            depth: 0,
        }
    }

    /// The lineage of a child spawned by the given parent.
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

    /// The lineage of a run rebuilt from stored facts (the recovery path), when
    /// the parent record is available.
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

    /// Whether this lineage is a tree root.
    pub fn is_root(&self) -> bool {
        self.parent_run_id.is_none()
    }

    /// Whether `ancestor_id` appears anywhere above this run.
    pub fn descends_from(&self, ancestor_id: &str) -> bool {
        self.root_run_id == ancestor_id
            || self.parent_run_id.as_deref() == Some(ancestor_id)
            || self.ancestry.iter().any(|id| id == ancestor_id)
    }

    /// Whether the run may spawn a child given its resolved depth budget.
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

/// The live family tree the runtime keeps in memory: every run's lineage plus
/// its live children, so a cascade cancellation and parent-child listings are
/// one lookup, not a store scan.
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

    /// Register a run's lineage. Registering the same id twice replaces the
    /// entry (the resume path does this deliberately).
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

    /// Record that `child` is a live child of `parent`.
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

    /// Remove a run from the live tree (it closed); its history lives in the
    /// store, not here.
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

    /// The recorded lineage of one run, if it is still live here.
    pub fn lineage_of(&self, run_id: &str) -> Option<Lineage> {
        self.nodes
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .get(&run_id.to_string())
            .map(|node| node.lineage.clone())
    }

    /// The live child ids of one run.
    pub fn live_children(&self, run_id: &str) -> Vec<String> {
        self.nodes
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .get(&run_id.to_string())
            .map(|node| node.children.clone())
            .unwrap_or_default()
    }

    /// Every live descendant of the run, breadth-first: the exact set a cascade
    /// cancellation must reach. The run itself is not included.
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

    /// How many runs are live in the tree.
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

/// The shared tracker handle the runtime and its strategies hold.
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
