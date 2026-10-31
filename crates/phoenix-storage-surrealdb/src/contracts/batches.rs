//! Subagent batch execution and per-task result record types.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubagentBatch {
    pub id: String,
    pub goal_id: Option<String>,
    pub worker_id: Option<String>,
    pub state: String,
    pub task_count: i64,
    pub completed: i64,
    pub failed: i64,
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

/// Batch/task updates and aggregate counters must commit together.
#[async_trait::async_trait]
pub trait BatchRepository: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn BatchRepository>;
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
    async fn list(
        &self,
        state: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<SubagentBatch>>;
    async fn get(&self, id: &str) -> phoenix_core::Result<Option<SubagentBatch>>;
}
