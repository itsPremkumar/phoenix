#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubagentBatch {
    pub id: String,
    pub goal_id: Option<String>,
    pub worker_id: Option<String>,
    pub state: String,
    pub task_count: i64,
    pub completed: i64,
    pub failed: i64,
    /// Tasks settled as cancelled. Together with `completed` and `failed` it
    /// accounts for every settled task, so the three counters sum to
    /// `task_count` once no task is pending or running.
    pub cancelled: i64,
    pub budget_json: Option<String>,
    pub created_at: String,
    pub started_at: Option<String>,
    pub ended_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubagentBatchTask {
    pub id: String,
    pub batch_id: String,
    pub prompt: String,
    pub state: String,
    pub result: Option<String>,
    pub error: Option<String>,
    pub created_at: String,
    pub started_at: Option<String>,
    pub ended_at: Option<String>,
}

/// Durable batch rows grouped by their persisted state. Every field is a
/// measured count from the owner-scoped store, never a default.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BatchStateCounts {
    pub planning: i64,
    pub running: i64,
    pub completed: i64,
    pub failed: i64,
    pub cancelled: i64,
}

impl BatchStateCounts {
    pub fn total(&self) -> i64 {
        self.planning + self.running + self.completed + self.failed + self.cancelled
    }

    /// Add one persisted state name. Unknown states are a storage error, not
    /// silently dropped: a count that hides rows would be a lie.
    pub fn add_state(&mut self, state: &str, total: i64) -> Result<(), String> {
        let field = match state {
            "planning" => &mut self.planning,
            "running" => &mut self.running,
            "completed" => &mut self.completed,
            "failed" => &mut self.failed,
            "cancelled" => &mut self.cancelled,
            other => return Err(format!("unknown persisted batch state `{other}`")),
        };
        *field = field.saturating_add(total);
        Ok(())
    }
}

#[async_trait::async_trait]
pub trait BatchRepository: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn BatchRepository>;
    /// Count the owner's batches by persisted state in one durable query.
    async fn state_counts(&self) -> phoenix_core::Result<BatchStateCounts>;
    async fn create(
        &self,
        goal_id: Option<phoenix_core::GoalId>,
        prompts: &[String],
        budget_json: Option<&str>,
    ) -> phoenix_core::Result<SubagentBatch>;
    async fn set_state(
        &self,
        id: &str,
        state: &str,
        worker_id: Option<&str>,
    ) -> phoenix_core::Result<bool>;
    async fn tasks(
        &self,
        batch_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<SubagentBatchTask>>;
    async fn start_task(&self, id: &str, batch_id: &str) -> phoenix_core::Result<bool>;
    async fn finish_task(
        &self,
        id: &str,
        batch_id: &str,
        result: &str,
        failed: bool,
        error: Option<&str>,
    ) -> phoenix_core::Result<bool>;
    /// Cancel one open task. A cancelled task is neither a completion nor a
    /// failure: it increments the batch's `cancelled` counter, so the
    /// aggregate still equals the settled rows. The batch ends when no open
    /// task remains, and ends as `cancelled` (not `completed`) when the last
    /// open task was the cancelled one.
    async fn cancel_task(&self, id: &str, batch_id: &str) -> phoenix_core::Result<bool>;
    async fn list(
        &self,
        state: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<SubagentBatch>>;
    async fn get(&self, id: &str) -> phoenix_core::Result<Option<SubagentBatch>>;
}
