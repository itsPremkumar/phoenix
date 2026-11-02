//! Global and per-bot kill switch states.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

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
