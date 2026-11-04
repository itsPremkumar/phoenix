//! Workflow plans, run state, events, triggers, and quarantine record types.

#[derive(Debug, Clone, PartialEq, Eq, serde :: Serialize, serde :: Deserialize)]
pub struct WorkflowRow {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub graph: String,
    pub executor: String,
    pub state: String,
    pub owner_id: Option<String>,
    pub created_at: String,
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde :: Serialize, serde :: Deserialize)]
pub struct WorkflowPlanRow {
    pub id: String,
    pub workflow_id: String,
    pub version: i64,
    pub graph: String,
    pub criteria: String,
    pub state: String,
    pub author: Option<String>,
    pub created_at: String,
    pub approved_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde :: Serialize, serde :: Deserialize)]
pub struct WorkflowRunRow {
    pub id: String,
    pub workflow_id: String,
    pub plan_version: i64,
    pub project_id: Option<String>,
    pub state: String,
    pub current_node: Option<String>,
    pub results: String,
    pub signals: String,
    pub events: String,
    pub drift: String,
    pub error: Option<String>,
    pub created_at: String,
    pub updated_at: Option<String>,
    pub started_at: Option<String>,
    pub ended_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde :: Serialize, serde :: Deserialize)]
pub struct WorkflowRunEventRow {
    pub id: String,
    pub run_id: String,
    pub seq: i64,
    pub kind: String,
    pub node: Option<String>,
    pub message: Option<String>,
    pub payload: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde :: Serialize, serde :: Deserialize)]
pub struct WorkflowTriggerRow {
    pub id: String,
    pub workflow_id: String,
    pub kind: String,
    pub pattern: String,
    pub enabled: bool,
    pub due_at: Option<String>,
    pub last_fired_at: Option<String>,
    pub state: String,
    pub payload: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde :: Serialize, serde :: Deserialize)]
pub struct WorkflowQuarantineRow {
    pub id: String,
    pub workflow_id: Option<String>,
    pub run_id: Option<String>,
    pub kind: String,
    pub reason: String,
    pub payload: String,
    pub state: String,
    pub created_at: String,
    pub resolved_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde :: Serialize, serde :: Deserialize)]
pub struct WorkflowWorktreeRow {
    pub id: String,
    pub run_id: String,
    pub node: String,
    pub path: String,
    pub state: String,
    pub created_at: String,
    pub released_at: Option<String>,
}
