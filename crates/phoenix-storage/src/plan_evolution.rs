//! Versioned plan evolution during execution.
//!
//! A goal's plan is a DAG of phases, lanes and tasks. As execution proceeds the
//! plan changes: a phase is split, a lane is reprioritised, a task is added, an
//! edge is rewired. Every such change is captured as an immutable *revision* with
//! a parent link, so the plan has a full, auditable history and any revision can
//! be restored. Applying a revision validates that the resulting DAG stays
//! acyclic before the change is accepted ("safe DAG updates").

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// A single planned work item inside a plan DAG.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PlanNode {
    /// Stable node id, unique within the goal's plan (e.g. `phase:auth`,
    /// `lane:backend`, `task:impl-token`).
    pub id: String,
    /// `phase` | `lane` | `task`.
    pub kind: String,
    /// Human-readable title.
    pub title: String,
    /// Optional parent node id (a task belongs to a lane belongs to a phase).
    pub parent: Option<String>,
    /// Free-form status used by the agent workflow.
    pub status: Option<String>,
}

/// A directed dependency between two plan nodes.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PlanEdge {
    /// Source node id.
    pub from: String,
    /// Target node id (target depends on source, or source must finish first).
    pub to: String,
    /// `blocks` | `parallel` | `after`.
    pub relation: String,
}

/// The concrete delta captured by one revision.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct PlanChangeSet {
    /// Nodes added by this revision.
    pub added: Vec<PlanNode>,
    /// Node ids removed by this revision.
    pub removed: Vec<String>,
    /// Nodes whose title/status/parent changed.
    pub updated: Vec<PlanNode>,
    /// Edges added.
    pub edges_added: Vec<PlanEdge>,
    /// Edges removed (by `from`/`to` pair).
    pub edges_removed: Vec<PlanEdge>,
    /// Free-text rationale, surfaced in history.
    pub note: Option<String>,
}

impl PlanChangeSet {
    /// True when the change set carries no additions, removals or edge changes.
    pub fn is_empty(&self) -> bool {
        self.added.is_empty()
            && self.removed.is_empty()
            && self.updated.is_empty()
            && self.edges_added.is_empty()
            && self.edges_removed.is_empty()
    }
}

/// Lifecycle state of a revision.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum PlanRevisionStatus {
    /// Proposed but not yet applied to live plan state.
    Proposed,
    /// Applied; live plan DAG reflects these changes.
    Applied,
    /// Rejected during review.
    Rejected,
    /// Superseded by a later applied revision.
    Superseded,
}

impl PlanRevisionStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Proposed => "proposed",
            Self::Applied => "applied",
            Self::Rejected => "rejected",
            Self::Superseded => "superseded",
        }
    }

    pub fn from_str(value: &str) -> Self {
        match value {
            "applied" => Self::Applied,
            "rejected" => Self::Rejected,
            "superseded" => Self::Superseded,
            _ => Self::Proposed,
        }
    }
}

/// An immutable, versioned plan change.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanRevision {
    /// Phoenix record id (`plan_revision:<uuid>`).
    pub record_id: String,
    /// The goal this revision belongs to.
    pub goal_id: String,
    /// Parent revision id, if any (forms the revision history chain).
    pub parent_revision_id: Option<String>,
    /// Monotonic per-goal revision number.
    pub revision_no: i64,
    /// Lifecycle status.
    pub status: String,
    /// Serialised [`PlanChangeSet`].
    pub changes: String,
    /// Whether the resulting DAG was validated acyclic on apply.
    pub dag_valid: bool,
    /// When the revision was applied, if it was.
    pub applied_at: Option<String>,
    /// ISO timestamp of creation.
    pub created_at: String,
    /// Rationale captured at propose time.
    pub note: Option<String>,
}

/// Owner-bound, versioned plan evolution.
#[async_trait]
pub trait PlanEvolutionRepository: Send + Sync {
    /// Return an owner-scoped view of this repository.
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn PlanEvolutionRepository>;

    /// Propose a new revision for `goal_id`, chaining from the latest applied
    /// revision when `parent_revision_id` is `None`.
    async fn propose_revision(
        &self,
        goal_id: &str,
        parent_revision_id: Option<&str>,
        changes: &PlanChangeSet,
    ) -> Result<PlanRevision>;

    /// Apply a proposed revision. The resulting DAG is validated for acyclicity
    /// before the status flips to `applied`; on a cycle the revision is rejected
    /// and an error is returned.
    async fn apply_revision(&self, revision_id: &str) -> Result<PlanRevision>;

    /// Reject a proposed revision during review.
    async fn reject_revision(
        &self,
        revision_id: &str,
        reason: Option<&str>,
    ) -> Result<PlanRevision>;

    /// Fetch a single revision.
    async fn get_revision(&self, revision_id: &str) -> Result<Option<PlanRevision>>;

    /// List revisions for a goal, newest first.
    async fn list_revisions(&self, goal_id: &str, limit: usize) -> Result<Vec<PlanRevision>>;

    /// Return the applied revision chain for a goal, oldest first, for history.
    async fn history(&self, goal_id: &str, limit: usize) -> Result<Vec<PlanRevision>>;
}

/// Validate that a set of edges over a set of nodes forms a directed acyclic
/// graph. Returns `false` when a cycle is present.
pub fn is_dag_acyclic(nodes: &[String], edges: &[PlanEdge]) -> bool {
    let mut adjacency: std::collections::HashMap<String, Vec<String>> =
        std::collections::HashMap::new();
    for node in nodes {
        adjacency.entry(node.clone()).or_default();
    }
    for edge in edges {
        adjacency
            .entry(edge.from.clone())
            .or_default()
            .push(edge.to.clone());
    }
    let mut visited: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut on_stack: std::collections::HashSet<String> = std::collections::HashSet::new();
    for node in nodes {
        if !visited.contains(node) {
            if has_cycle(node, &adjacency, &mut visited, &mut on_stack) {
                return false;
            }
        }
    }
    true
}

fn has_cycle(
    node: &str,
    adjacency: &std::collections::HashMap<String, Vec<String>>,
    visited: &mut std::collections::HashSet<String>,
    on_stack: &mut std::collections::HashSet<String>,
) -> bool {
    visited.insert(node.to_string());
    on_stack.insert(node.to_string());
    if let Some(neighbors) = adjacency.get(node) {
        for next in neighbors {
            if on_stack.contains(next) {
                return true;
            }
            if !visited.contains(next) && has_cycle(next, adjacency, visited, on_stack) {
                return true;
            }
        }
    }
    on_stack.remove(node);
    false
}

impl PlanRevision {
    /// Parse the stored change set back into a typed value.
    pub fn change_set(&self) -> Result<PlanChangeSet> {
        serde_json::from_str(&self.changes)
            .map_err(|error| PhoenixError::Invalid(format!("invalid plan change set: {error}")))
    }
}
