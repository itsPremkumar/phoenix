//! Incident response war rooms and cross-agent emergency quorum.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WarRoomSession {
    pub room_id: String,
    pub title: String,
    pub incident_severity: String,
    pub participants: Vec<String>,
    pub created_at: DateTime<Utc>,
    pub resolved: bool,
}
