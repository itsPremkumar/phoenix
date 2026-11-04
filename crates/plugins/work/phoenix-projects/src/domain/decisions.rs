//! Project architectural decisions (ADRs) and design consensus.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectDecision {
    pub id: String,
    pub project_id: String,
    pub title: String,
    pub context: String,
    pub decision: String,
    pub consequences: String,
    pub status: String,
    pub proposed_by: String,
    pub approved_by: Option<String>,
    pub created_at: DateTime<Utc>,
}

impl ProjectDecision {
    pub fn new(
        id: impl Into<String>,
        project_id: impl Into<String>,
        title: impl Into<String>,
        decision: impl Into<String>,
        proposed_by: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            project_id: project_id.into(),
            title: title.into(),
            context: String::new(),
            decision: decision.into(),
            consequences: String::new(),
            status: "accepted".into(),
            proposed_by: proposed_by.into(),
            approved_by: None,
            created_at: Utc::now(),
        }
    }
}
