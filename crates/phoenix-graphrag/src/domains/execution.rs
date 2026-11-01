//! Execution Graph Domain (EG) Specification.
//!
//! Models what Phoenix is doing: Goals, Plans, Tasks, AgentRuns, Checkpoints, and Artifacts.
//! Enforces durable state transitions and idempotency guarantees.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskExecutionState {
    Planned,
    Queued,
    Running,
    WaitingForApproval,
    WaitingForEvent,
    Completed,
    Failed,
    Cancelled,
    Compensated,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GoalNode {
    pub id: String,
    pub title: String,
    pub intent: String,
    pub active_plan_id: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskNode {
    pub id: String,
    pub goal_id: String,
    pub title: String,
    pub capability: String,
    pub state: TaskExecutionState,
    pub idempotency_key: String,
    pub retry_count: u32,
    pub max_retries: u32,
    pub estimated_duration_seconds: u64,
    pub assigned_agent_id: Option<String>,
    pub checkpoint: Option<Value>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskDependencyEdge {
    pub from_task_id: String,
    pub to_task_id: String,
    pub is_strict: bool,
    pub condition_expression: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckpointNode {
    pub id: String,
    pub task_id: String,
    pub step_index: usize,
    pub state_snapshot: Value,
    pub timestamp: DateTime<Utc>,
}
