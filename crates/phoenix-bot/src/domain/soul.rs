//! Bot personality, system prompt revisions, proposals, and rollbacks.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileRevision {
    pub id: String,
    pub revision: i64,
    pub soul: Option<String>,
    pub source: String,
    pub author: String,
    pub note: Option<String>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileProposal {
    pub id: String,
    pub bot_id: String,
    pub proposed_soul: String,
    pub rationale: String,
    pub author: String,
    pub status: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RollbackRequest {
    pub target_revision: i64,
    pub reason: Option<String>,
}
