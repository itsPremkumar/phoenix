//! External side-effects journal and reconciliation markers.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum EffectStatus {
    Pending,
    Executed,
    Reconciled,
    RolledBack,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SideEffect {
    pub effect_id: String,
    pub run_id: String,
    pub tool_name: String,
    pub description: String,
    pub status: EffectStatus,
    pub timestamp: DateTime<Utc>,
    pub rollback_payload: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Default)]
pub struct EffectsLedger {}

impl EffectsLedger {
    pub fn new() -> Self {
        Self {}
    }
}
