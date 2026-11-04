//! Versioned execution-plan changes and owner-scoped repository contract.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PlanNode {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub parent: Option<String>,
    pub status: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PlanEdge {
    pub from: String,
    pub to: String,
    pub relation: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct PlanChangeSet {
    pub added: Vec<PlanNode>,
    pub removed: Vec<String>,
    pub updated: Vec<PlanNode>,
    pub edges_added: Vec<PlanEdge>,
    pub edges_removed: Vec<PlanEdge>,
    pub note: Option<String>,
}

impl PlanChangeSet {
    pub fn is_empty(&self) -> bool {
        self.added.is_empty()
            && self.removed.is_empty()
            && self.updated.is_empty()
            && self.edges_added.is_empty()
            && self.edges_removed.is_empty()
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum PlanRevisionStatus {
    Proposed,
    Applied,
    Rejected,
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanRevision {
    pub record_id: String,
    pub goal_id: String,
    pub parent_revision_id: Option<String>,
    pub revision_no: i64,
    pub status: String,
    pub changes: String,
    pub dag_valid: bool,
    pub applied_at: Option<String>,
    pub created_at: String,
    pub note: Option<String>,
}

#[async_trait]
pub trait PlanEvolutionRepository: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn PlanEvolutionRepository>;
    async fn propose_revision(
        &self,
        goal_id: &str,
        parent_revision_id: Option<&str>,
        changes: &PlanChangeSet,
    ) -> Result<PlanRevision>;
    async fn apply_revision(&self, revision_id: &str) -> Result<PlanRevision>;
    async fn reject_revision(
        &self,
        revision_id: &str,
        reason: Option<&str>,
    ) -> Result<PlanRevision>;
    async fn get_revision(&self, revision_id: &str) -> Result<Option<PlanRevision>>;
    async fn list_revisions(&self, goal_id: &str, limit: usize) -> Result<Vec<PlanRevision>>;
    async fn history(&self, goal_id: &str, limit: usize) -> Result<Vec<PlanRevision>>;
}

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
    pub fn change_set(&self) -> Result<PlanChangeSet> {
        serde_json::from_str(&self.changes)
            .map_err(|error| PhoenixError::Invalid(format!("invalid plan change set: {error}")))
    }
}
