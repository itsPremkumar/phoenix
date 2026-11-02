//! Workforce bot profile and kill switch state machines.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BotProfile {
    pub id: String,
    pub name: String,
    pub role: String,
    pub description: String,
    pub dispatchable: bool,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KillSwitchState {
    pub engaged: bool,
    pub reason: Option<String>,
    pub engaged_at: Option<DateTime<Utc>>,
}

impl Default for KillSwitchState {
    fn default() -> Self {
        Self {
            engaged: false,
            reason: None,
            engaged_at: None,
        }
    }
}
