//! Recovered backend-neutral contracts; no database implementation.

use serde::{Deserialize, Serialize};

pub const MAX_BRIEF_BYTES: usize = 32 * 1024;

pub const STAGES: &[&str] = &[
    "enrolled",
    "recon",
    "planning",
    "planned",
    "awaiting_activation",
    "staffing",
    "running",
    "stalled",
    "done",
    "failed",
    "cancelled",
];

pub fn stage_is_terminal(stage: &str) -> bool {
    matches!(stage, "done" | "failed" | "cancelled")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AutopilotGoalRow {
    pub goal_id: String,
    pub owner_id: String,
    pub mode: String,
    pub stage: String,
    pub recon_notes: Option<String>,
    pub attempts: i64,
    pub replans: i64,
    pub last_event: Option<String>,
    pub last_error: Option<String>,
    pub enrolled_at: String,
    pub updated_at: String,
}
