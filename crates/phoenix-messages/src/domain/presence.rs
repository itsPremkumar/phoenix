//! Member presence and typing states.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PresenceState {
    Active,
    Idle,
    Offline,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemberPresence {
    pub bot_name: String,
    pub status: PresenceState,
    pub last_seen_at: DateTime<Utc>,
    pub current_task: Option<String>,
}

impl MemberPresence {
    pub fn new(bot_name: impl Into<String>) -> Self {
        Self {
            bot_name: bot_name.into(),
            status: PresenceState::Active,
            last_seen_at: Utc::now(),
            current_task: None,
        }
    }
}
