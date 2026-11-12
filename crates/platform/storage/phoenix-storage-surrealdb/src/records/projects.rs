//! Project collaboration, decisions, locks, handoffs, and evidence record types.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectRow {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub constitution: String,
    pub phase: String,
    pub state: String,
    pub owner_id: Option<String>,
    pub created_at: String,
    pub updated_at: Option<String>,
    pub archived_at: Option<String>,
    /// The company the project belongs to, when a company owns it.
    #[serde(default)]
    pub company_id: Option<String>,
    /// The folder the project's work lives in on this machine.
    #[serde(default)]
    pub folder: Option<String>,
    /// The board's presentation settings, as JSON.
    #[serde(default)]
    pub presentation: Option<String>,
}

#[derive(Debug, Clone, Default, serde :: Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ProjectPatch {
    pub name: Option<String>,
    pub description: Option<String>,
    pub constitution: Option<String>,
    pub phase: Option<String>,
    pub state: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectDecisionRow {
    pub id: String,
    pub project_id: String,
    pub title: String,
    pub detail: Option<String>,
    pub options: String,
    pub state: String,
    pub author: Option<String>,
    pub created_at: String,
    pub decided_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectLockRow {
    pub id: String,
    pub project_id: String,
    pub resource: String,
    pub holder: String,
    pub state: String,
    pub detail: Option<String>,
    pub created_at: String,
    pub released_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectLockRequestRow {
    pub id: String,
    pub project_id: String,
    pub resource: String,
    pub requester: String,
    pub state: String,
    pub reason: Option<String>,
    pub created_at: String,
    pub resolved_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectHandoffRow {
    pub id: String,
    pub project_id: String,
    pub from_agent: String,
    pub to_agent: String,
    pub summary: String,
    pub context: String,
    pub state: String,
    pub created_at: String,
    pub accepted_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectConflictRow {
    pub id: String,
    pub project_id: String,
    pub kind: String,
    pub subject: String,
    pub detail: String,
    pub state: String,
    pub resolution: Option<String>,
    pub created_at: String,
    pub resolved_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectCheckpointRow {
    pub id: String,
    pub project_id: String,
    pub label: Option<String>,
    pub state: String,
    pub diff: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectClaimRow {
    pub id: String,
    pub project_id: String,
    pub claim: String,
    pub detail: String,
    pub state: String,
    pub author: Option<String>,
    pub created_at: String,
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectEvidenceRow {
    pub id: String,
    pub project_id: String,
    pub claim_id: String,
    pub kind: String,
    pub detail: String,
    pub author: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectApprovalRow {
    pub id: String,
    pub project_id: String,
    pub kind: String,
    pub subject: String,
    pub detail: String,
    pub state: String,
    pub decided_by: Option<String>,
    pub decision: Option<String>,
    pub created_at: String,
    pub decided_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectCrewRow {
    pub project_id: String,
    pub agent: String,
    pub role: Option<String>,
    pub state: String,
    pub joined_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectPresenceRow {
    pub project_id: String,
    pub agent: String,
    pub status: String,
    pub last_seen_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectEventRow {
    pub id: String,
    pub project_id: String,
    pub seq: i64,
    pub kind: String,
    pub actor: Option<String>,
    pub message: Option<String>,
    pub payload: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectGoalRow {
    pub id: String,
    pub project_id: String,
    pub title: String,
    pub description: Option<String>,
    pub state: String,
    pub parent_id: Option<String>,
    pub created_at: String,
    pub updated_at: Option<String>,
    pub completed_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectTrajectoryRow {
    pub id: String,
    pub project_id: String,
    pub goal_id: String,
    pub step: i64,
    pub state: String,
    pub created_at: String,
}
