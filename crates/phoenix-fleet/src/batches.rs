//! Batch execution and barrier synchronization.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubagentBatchTask {
    pub task_id: String,
    pub subagent_type: String,
    pub prompt: String,
    pub completed: bool,
    pub result: Option<serde_json::Value>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubagentBatch {
    pub batch_id: String,
    pub parent_thread_id: String,
    pub tasks: Vec<SubagentBatchTask>,
    pub barrier_reached: bool,
    pub created_at: DateTime<Utc>,
}
