//! Recovered backend-neutral contracts; no database implementation.

pub const OUTCOME_PASSED: &str = "passed";

pub const OUTCOME_FAILED: &str = "failed";

pub const OUTCOME_ERROR: &str = "error";

pub const HANDOFF_OPEN: &str = "open";

pub const HANDOFF_RESOLVED: &str = "resolved";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepairAttempt {
    pub id: String,
    pub loop_id: String,
    pub iteration: i64,
    pub command: String,
    pub outcome: String,
    pub failure_class: Option<String>,
    pub detail: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepairHandoff {
    pub id: String,
    pub loop_id: String,
    pub reason: String,
    pub summary: String,
    pub attempts: i64,
    pub state: String,
    pub owner_id: Option<String>,
    pub created_at: String,
    pub resolved_at: Option<String>,
    pub resolution: Option<String>,
}
