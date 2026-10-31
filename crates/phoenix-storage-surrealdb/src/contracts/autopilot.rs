//! Autopilot goal enrollment, execution stages, and attempt counters.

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

/// Owner-scoped bookkeeping for the bounded goal-autopilot pipeline.
#[async_trait::async_trait]
pub trait AutopilotRepository: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn AutopilotRepository>;
    async fn enroll(&self, goal_id: &str, mode: &str) -> phoenix_core::Result<AutopilotGoalRow>;
    async fn unenroll(&self, goal_id: &str) -> phoenix_core::Result<()>;
    async fn get(&self, goal_id: &str) -> phoenix_core::Result<Option<AutopilotGoalRow>>;
    async fn list(
        &self,
        active_only: bool,
        limit: usize,
    ) -> phoenix_core::Result<Vec<AutopilotGoalRow>>;
    async fn set_stage(
        &self,
        goal_id: &str,
        stage: &str,
        event: Option<&str>,
        error: Option<&str>,
    ) -> phoenix_core::Result<()>;
    async fn set_brief(&self, goal_id: &str, brief: Option<&str>) -> phoenix_core::Result<()>;
    async fn bump(
        &self,
        goal_id: &str,
        attempts: bool,
        replans: bool,
    ) -> phoenix_core::Result<(i64, i64)>;
}
