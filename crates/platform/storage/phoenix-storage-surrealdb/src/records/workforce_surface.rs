//! Workforce model overrides, routines, managed subagents, and incident records.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BotRoutineRow {
    pub id: String,
    pub bot_name: String,
    pub name: String,
    pub steps: String,
    pub trigger: String,
    pub state: String,
    pub runs: i64,
    pub created_at: String,
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BotModelConfigRow {
    pub bot_name: String,
    pub model: String,
    pub provider: Option<String>,
    pub params: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SwarmIncidentRow {
    pub id: String,
    pub swarm_id: String,
    pub kind: String,
    pub message: String,
    pub detail: String,
    pub state: String,
    pub resolution: Option<String>,
    pub created_at: String,
    pub resolved_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManagedSubagentRow {
    pub id: String,
    pub name: String,
    pub role: String,
    pub bot_name: Option<String>,
    pub parent_run_id: Option<String>,
    pub state: String,
    pub checkpoint: String,
    pub result: String,
    pub last_heartbeat_at: Option<String>,
    pub created_at: String,
    pub updated_at: Option<String>,
}
