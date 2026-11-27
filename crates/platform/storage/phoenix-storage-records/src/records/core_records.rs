use phoenix_core::TaskId;

#[derive(Debug, Clone, PartialEq, Eq, serde :: Deserialize, serde :: Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum TaskRouteCondition {
    Always,
    Contains { value: String },
    NotContains { value: String },
    Equals { value: String },
}

impl TaskRouteCondition {
    pub fn describe(&self) -> String {
        match self {
            Self::Always => "always".to_string(),
            Self::Contains { value } => format!("contains:{value}"),
            Self::NotContains { value } => format!("not_contains:{value}"),
            Self::Equals { value } => format!("equals:{value}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskRoute {
    pub source: TaskId,
    pub target: TaskId,
    pub condition: TaskRouteCondition,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskRouteRow {
    pub source: String,
    pub target: String,
    pub condition: TaskRouteCondition,
    pub resolved: bool,
    pub taken: Option<bool>,
    pub evaluated_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskGraphRow {
    pub id: String,
    pub title: String,
    pub role: Option<String>,
    pub state: String,
    pub assigned_bot: Option<String>,
    pub attempts: i64,
}

#[derive(Debug, Clone)]
pub struct ThreadRow {
    pub id: String,
    pub title: Option<String>,
    pub workspace: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone)]
pub struct MessageRow {
    pub id: String,
    pub thread_id: String,
    pub role: String,
    pub parts: String,
    pub tool_calls: Option<String>,
    pub tool_call_id: Option<String>,
    pub name: Option<String>,
    pub created_at: String,
    pub run_id: Option<String>,
}

#[derive(Debug, Clone)]
pub struct RunRow {
    pub id: String,
    pub thread_id: String,
    pub goal_id: Option<String>,
    pub parent_run_id: Option<String>,
    pub agent_id: Option<String>,
    pub state: String,
    pub input: String,
    pub output: Option<String>,
    pub error: Option<String>,
    pub model: Option<String>,
    pub created_at: String,
    pub started_at: Option<String>,
    pub ended_at: Option<String>,
    pub steps: i64,
    pub tokens_in: i64,
    pub tokens_out: i64,
    pub cost_micros: i64,
    pub cancel_requested: bool,
    pub checkpoint: Option<String>,
    pub failure_class: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ChildRunActivity {
    pub run: RunRow,
    pub latest_progress_payload: Option<String>,
    pub latest_progress_at: Option<String>,
}

#[derive(Debug, Clone)]
pub struct EventRow {
    pub id: String,
    pub run_id: String,
    pub seq: i64,
    pub kind: String,
    pub severity: String,
    pub message: String,
    pub payload: String,
    pub created_at: String,
}

#[derive(Debug, Clone)]
pub struct ApprovalRow {
    pub id: String,
    pub run_id: String,
    pub thread_id: Option<String>,
    pub call_id: Option<String>,
    pub tool: String,
    pub args_json: Option<String>,
    pub argument_digest: Option<String>,
    pub risk: String,
    pub reason: Option<String>,
    pub state: String,
    pub decision_scope: Option<String>,
    pub created_at: Option<String>,
    pub expires_at: Option<String>,
    pub decided_at: Option<String>,
    pub actor: Option<String>,
    pub consumed_at: Option<String>,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct TaskRow {
    pub id: String,
    pub goal_id: String,
    pub parent_id: Option<String>,
    pub title: String,
    pub description: Option<String>,
    pub role: Option<String>,
    pub state: String,
    pub priority: i64,
    pub acceptance: Option<String>,
    pub result: Option<String>,
    pub error: Option<String>,
    pub attempts: i64,
    pub max_attempts: i64,
    pub model: Option<String>,
    pub created_at: String,
    pub updated_at: Option<String>,
    pub started_at: Option<String>,
    pub ended_at: Option<String>,
    pub tokens_in: i64,
    pub tokens_out: i64,
    pub cost_micros: i64,
    pub owner_agent: Option<String>,
    pub board_id: String,
    pub column_id: String,
    pub project_id: Option<String>,
    pub project_name: Option<String>,
    pub company_id: Option<String>,
    pub blocked_reason: Option<String>,
    pub evidence: Option<String>,
    pub deadline: Option<String>,
    pub progress: Option<f64>,
    pub payload: Option<String>,
}

#[derive(Debug, Clone)]
pub struct TaskClaim {
    pub task: TaskRow,
    pub lease_expires_at: String,
}

#[derive(Debug, Clone)]
pub struct TaskCommentRow {
    pub id: String,
    pub task_id: String,
    pub author: String,
    pub kind: String,
    pub body: String,
    pub created_at: String,
}

#[derive(Debug, Clone)]
pub struct TaskAttachmentRow {
    pub id: String,
    pub task_id: String,
    pub kind: String,
    pub reference: String,
    pub note: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone)]
pub struct TaskDependencyResult {
    pub id: TaskId,
    pub title: String,
    pub result: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde :: Serialize)]
pub struct RunRecoverySummary {
    pub failed: usize,
    pub cancelled: usize,
    pub resumable: usize,
}

impl RunRecoverySummary {
    pub fn total(&self) -> usize {
        self.failed + self.cancelled + self.resumable
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskCancellationStatus {
    Requested,
    Cancelled,
    AlreadyCancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde :: Serialize, serde :: Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskReviewDecision {
    Accept,
    Reject,
}

impl TaskReviewDecision {
    pub fn as_str(&self) -> &'static str {
        match self {
            TaskReviewDecision::Accept => "accept",
            TaskReviewDecision::Reject => "reject",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "accept" => Some(TaskReviewDecision::Accept),
            "reject" => Some(TaskReviewDecision::Reject),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct TaskEventRow {
    pub id: String,
    pub task_id: String,
    pub seq: i64,
    pub kind: String,
    pub from_state: Option<String>,
    pub to_state: Option<String>,
    pub worker_id: Option<String>,
    pub detail: String,
    pub created_at: String,
}

#[derive(Debug, Clone)]
pub struct GoalRow {
    pub id: String,
    pub title: String,
    pub description: Option<String>,
    pub state: String,
    pub plan: Option<String>,
    pub created_at: String,
    pub updated_at: Option<String>,
    pub completed_at: Option<String>,
    pub budget: Option<String>,
    pub result: Option<String>,
}

#[derive(Debug, Clone)]
pub struct UsageRecord {
    pub id: String,
    pub ts: String,
    pub provider: String,
    pub model: String,
    pub run_id: Option<String>,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cached: Option<i64>,
    pub reasoning: Option<i64>,
    /// `None` means pricing was unavailable — never a measured zero (AL-06).
    pub cost_micros: Option<i64>,
    /// Explicit marker so a `Some(0)` ("free/priced at zero") stays
    /// distinguishable from an unpriced observation.
    pub cost_unknown: bool,
    pub latency_ms: i64,
    pub ok: bool,
    pub error_kind: Option<String>,
}

impl UsageRecord {
    /// AL-06: consistency helper — the marker must agree with the nullable
    /// cost so callers never have to guess which field to trust.
    pub fn with_cost_micros(mut self, cost_micros: Option<i64>) -> Self {
        self.cost_unknown = cost_micros.is_none();
        self.cost_micros = cost_micros;
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde :: Serialize)]
pub struct UsageTotals {
    pub requests: i64,
    pub failures: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cached_input_tokens: i64,
    pub reasoning_output_tokens: i64,
    /// Sum over observations with a known price. Zero is not an assertion
    /// that the work was free; see `cost_unknown`.
    pub cost_micros: i64,
    /// True when at least one observation had no known price.
    pub cost_unknown: bool,
}
