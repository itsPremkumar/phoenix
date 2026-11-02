//! Project resource and concurrency locks.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectLock {
    pub id: String,
    pub project_id: String,
    pub resource: String,
    pub holder_agent: String,
    pub acquired_at: DateTime<Utc>,
    pub expires_at: Option<DateTime<Utc>>,
}

impl ProjectLock {
    pub fn new(
        id: impl Into<String>,
        project_id: impl Into<String>,
        resource: impl Into<String>,
        holder: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            project_id: project_id.into(),
            resource: resource.into(),
            holder_agent: holder.into(),
            acquired_at: Utc::now(),
            expires_at: None,
        }
    }
}
