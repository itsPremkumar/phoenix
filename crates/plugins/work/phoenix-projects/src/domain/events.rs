//! Project audit events and timeline records.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectEvent {
    pub id: String,
    pub project_id: String,
    pub event_type: String,
    pub actor: String,
    pub payload: serde_json::Value,
    pub timestamp: DateTime<Utc>,
}

impl ProjectEvent {
    pub fn new(
        project_id: impl Into<String>,
        event_type: impl Into<String>,
        actor: impl Into<String>,
        payload: serde_json::Value,
    ) -> Self {
        Self {
            id: format!("pevt-{}", uuid::Uuid::new_v4()),
            project_id: project_id.into(),
            event_type: event_type.into(),
            actor: actor.into(),
            payload,
            timestamp: Utc::now(),
        }
    }
}
