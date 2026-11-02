//! Room activity log model.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoomActivity {
    pub id: String,
    pub room_name: String,
    pub activity_type: String,
    pub actor: String,
    pub summary: String,
    pub payload: serde_json::Value,
    pub timestamp: DateTime<Utc>,
}

impl RoomActivity {
    pub fn new(
        room: impl Into<String>,
        activity_type: impl Into<String>,
        actor: impl Into<String>,
        summary: impl Into<String>,
    ) -> Self {
        Self {
            id: format!("act-{}", uuid::Uuid::new_v4()),
            room_name: room.into(),
            activity_type: activity_type.into(),
            actor: actor.into(),
            summary: summary.into(),
            payload: serde_json::json!({}),
            timestamp: Utc::now(),
        }
    }
}
