//! Canonical Context Graph Model.
//!
//! Preserves typed entities, bi-temporal facts, decisions, commitments,
//! and provenance across heterogeneous platforms.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Type of entity represented in the context graph.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContextEntityKind {
    User,
    Agent,
    Workspace,
    Project,
    Repository,
    Channel,
    Thread,
    Document,
    Task,
    PullRequest,
    Issue,
    Commit,
}

/// Sensitivity classification for security and DLP filtering.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContextSensitivity {
    Public,
    Internal,
    Confidential,
    RestrictedPrivate,
}

/// A node in the context graph.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContextEntity {
    pub id: String,
    pub workspace_id: String,
    pub kind: ContextEntityKind,
    pub canonical_name: String,
    pub description: Option<String>,
    pub external_ref: Option<String>,
    pub sensitivity: ContextSensitivity,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// A bi-temporal extracted claim or factual statement.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContextFact {
    pub fact_id: String,
    pub workspace_id: String,
    pub subject_entity_id: String,
    pub predicate: String,
    pub object_value: String,
    pub confidence: f64,
    pub source_uri: String,
    pub sensitivity: ContextSensitivity,
    /// When the fact became true in reality.
    pub valid_from: DateTime<Utc>,
    /// When the fact ceased to be true, if superseded.
    pub valid_until: Option<DateTime<Utc>>,
    /// When Phoenix observed and ingested this fact.
    pub observed_at: DateTime<Utc>,
    pub verified_by_user: bool,
}

/// An extracted decision made during team discussions or meetings.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContextDecision {
    pub decision_id: String,
    pub workspace_id: String,
    pub project_id: String,
    pub title: String,
    pub rationale: String,
    pub owner_user_id: Option<String>,
    pub status: String, // 'proposed' | 'accepted' | 'deprecated' | 'superseded'
    pub source_thread_ref: String,
    pub decided_at: DateTime<Utc>,
}

/// An extracted action item or commitment made by an agent or person.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContextCommitment {
    pub commitment_id: String,
    pub workspace_id: String,
    pub task_title: String,
    pub assignee_user_id: Option<String>,
    pub due_date: Option<DateTime<Utc>>,
    pub is_fulfilled: bool,
    pub source_ref: String,
    pub created_at: DateTime<Utc>,
}

/// Directed typed relationship linking context nodes.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContextLink {
    pub link_id: String,
    pub from_entity_id: String,
    pub to_entity_id: String,
    pub relation: ContextRelationKind,
    pub weight: f64,
    pub confidence: f64,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContextRelationKind {
    BelongsTo,
    Informs,
    DerivedFrom,
    References,
    AssignedTo,
    DependsOn,
    Supersedes,
}
