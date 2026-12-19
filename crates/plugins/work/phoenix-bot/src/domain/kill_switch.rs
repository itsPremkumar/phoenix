use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KillSwitchState {
    pub engaged: bool,
    pub reason: Option<String>,
    pub engaged_at: Option<DateTime<Utc>>,
    /// Why `engaged_at` is unknown while the switch is engaged: the stored
    /// `changed_at` was missing or unreadable. `None` when the switch is
    /// released or the date was read - an engaged switch is never silently
    /// undated.
    #[serde(default)]
    pub engaged_at_error: Option<String>,
}

impl Default for KillSwitchState {
    fn default() -> Self {
        Self {
            engaged: false,
            reason: None,
            engaged_at: None,
            engaged_at_error: None,
        }
    }
}
