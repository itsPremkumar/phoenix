//! Recovered backend-neutral contracts; no database implementation.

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
