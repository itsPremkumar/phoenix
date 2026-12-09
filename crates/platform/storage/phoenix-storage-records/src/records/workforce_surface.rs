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
pub struct BotSectionRow {
    pub id: String,
    pub name: String,
    pub sort_order: i64,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BotRosterRow {
    pub bot_name: String,
    pub section_id: Option<String>,
    pub hidden: bool,
    pub pinned: bool,
    pub sort_order: i64,
    pub is_default: bool,
    pub title: Option<String>,
    pub description: Option<String>,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BotSettingsRow {
    pub bot_name: String,
    pub bot_id: String,
    pub section: String,
    pub value: serde_json::Value,
    pub version: i64,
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
    pub objective: Option<String>,
    pub bot_name: Option<String>,
    pub parent_run_id: Option<String>,
    pub state: String,
    pub checkpoint: String,
    pub result: String,
    pub last_heartbeat_at: Option<String>,
    pub created_at: String,
    pub updated_at: Option<String>,
}
