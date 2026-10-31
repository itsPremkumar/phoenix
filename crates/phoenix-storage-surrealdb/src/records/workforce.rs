//! Bot profiles, swarm plans, dispatch budgets, and workforce event record types.

use crate::store::TaskRow;
use phoenix_core::Budget;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const MAX_SWARM_MEMBERS: usize = 4_096;

pub const MAX_SWARM_CONCURRENCY: u32 = 16;

#[derive(Debug, Clone, Serialize)]
pub struct BotRow {
    pub id: String,
    pub name: String,
    pub display_name: Option<String>,
    pub role: String,
    pub state: String,
    pub model: Option<String>,
    pub soul: Option<String>,
    pub department: String,
    pub capabilities: String,
    pub toolsets: String,
    pub skills: String,
    pub budget: Option<String>,
    pub max_concurrency: i64,
    pub paused_reason: Option<String>,
    pub paused_at: Option<String>,
    pub last_heartbeat_at: Option<String>,
    pub heartbeat_task_id: Option<String>,
    pub heartbeat_details: Option<String>,
    pub version: i64,
    pub metadata: Option<String>,
    pub created_at: String,
    pub updated_at: Option<String>,
    pub archived_at: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct BotPatch {
    pub display_name: Option<String>,
    pub role: Option<String>,
    pub soul: Option<String>,
    pub model: Option<String>,
    pub department: Option<String>,
    pub capabilities: Option<Vec<String>>,
    pub toolsets: Option<Vec<String>>,
    pub skills: Option<Vec<String>>,
    pub budget: Option<Budget>,
    pub max_concurrency: Option<u32>,
    pub metadata: Option<Value>,
}

#[derive(Debug, Clone, Serialize)]
pub struct BotProfileRevisionRow {
    pub bot_id: String,
    pub revision: i64,
    pub soul: Option<String>,
    pub source: String,
    pub author: String,
    pub note: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct BotProfileProposalRow {
    pub id: String,
    pub bot_id: String,
    pub base_version: i64,
    pub proposed_soul: Option<String>,
    pub rationale: String,
    pub evidence: Option<String>,
    pub proposer: String,
    pub state: String,
    pub reviewer: Option<String>,
    pub review_note: Option<String>,
    pub created_at: String,
    pub reviewed_at: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SwarmStrategy {
    #[default]
    GoalDag,
    SequentialWorkflow,
    ConcurrentWorkflow,
    AgentRearrange,
}

impl SwarmStrategy {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::GoalDag => "goal_dag",
            Self::SequentialWorkflow => "sequential_workflow",
            Self::ConcurrentWorkflow => "concurrent_workflow",
            Self::AgentRearrange => "agent_rearrange",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct SwarmRow {
    pub id: String,
    pub goal_id: String,
    pub name: Option<String>,
    pub state: String,
    pub strategy: String,
    pub max_concurrency: i64,
    pub budget: Option<String>,
    pub plan_summary: Option<String>,
    pub result: Option<String>,
    pub error: Option<String>,
    pub terminal_reason: Option<String>,
    pub created_at: String,
    pub updated_at: Option<String>,
    pub started_at: Option<String>,
    pub ended_at: Option<String>,
}

#[derive(Debug, Clone)]
pub struct SwarmTaskRow {
    pub task: TaskRow,
    pub assigned_bot: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SwarmTaskHandoffRow {
    pub swarm_id: String,
    pub task_id: String,
    pub from_bot: Option<String>,
    pub to_bot: String,
    pub previous_state: String,
    pub state: String,
    pub attempts: i64,
    pub reason: String,
    pub handed_off_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SwarmPlanRevisionRow {
    pub id: String,
    pub swarm_id: String,
    pub version: i64,
    pub base_version: i64,
    pub state: String,
    pub plan_json: String,
    pub rationale: String,
    pub proposer: String,
    pub reviewer: Option<String>,
    pub review_note: Option<String>,
    pub created_at: String,
    pub reviewed_at: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SwarmMemberRow {
    pub swarm_id: String,
    pub bot_id: String,
    pub role: Option<String>,
    pub state: String,
    pub joined_at: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SwarmBudget {
    pub max_tasks: Option<u32>,
    #[serde(flatten)]
    pub run: Budget,
}

#[derive(Debug, Clone)]
pub struct SwarmBudgetState {
    pub swarm_id: String,
    pub budget: Budget,
    pub snapshot: phoenix_core::BudgetSnapshot,
}

#[derive(Debug, Clone, Serialize)]
pub struct WorkforceEventRow {
    pub id: String,
    pub entity_kind: String,
    pub entity_id: String,
    pub seq: i64,
    pub kind: String,
    pub from_state: Option<String>,
    pub to_state: Option<String>,
    pub actor: Option<String>,
    pub message: Option<String>,
    pub payload: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct AgentMessageRow {
    pub id: String,
    pub swarm_id: Option<String>,
    pub topic: Option<String>,
    pub from_bot: String,
    pub to_bot: Option<String>,
    pub kind: String,
    pub content: String,
    pub payload: String,
    pub correlation_id: Option<String>,
    pub status: String,
    pub read_at: Option<String>,
    pub acked_at: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct KillSwitchRow {
    pub active: bool,
    pub reason: Option<String>,
    pub changed_at: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, Serialize)]
pub struct BotUsageTotals {
    pub runs: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cost_micros: i64,
}
