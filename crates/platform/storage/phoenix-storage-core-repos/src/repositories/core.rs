use serde::{Deserialize, Serialize};
use surrealdb::types::{Datetime, RecordId, SurrealValue};

use crate::engine::{optional, value, SurrealEngine};
use crate::error::{SurrealError, SurrealResult};
use crate::repositories::swarm_repository::{PlanVersionRecord, SwarmPlanRevisionRecord};

mod provider_key_repository;
pub use provider_key_repository::SurrealProviderKeyRepository;

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct ThreadRecord {
    pub id: RecordId,
    pub record_id: String,
    pub owner_id: String,
    pub title: Option<String>,
    pub workspace: Option<String>,
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub session_name: Option<String>,
    #[serde(default)]
    pub forked_from: Option<String>,
    #[serde(default)]
    pub forked_at_message_id: Option<String>,
    pub created_at: Datetime,
    pub updated_at: Datetime,
    pub history_seq: i64,
}

/// The thread-row columns list queries project: every field `ThreadRecord`
/// needs to decode except `session_name`, `forked_from` and
/// `forked_at_message_id`, which only the single-thread detail reads
/// (`get_thread*`, `SELECT *`) return.
const THREAD_LIST_FIELDS: &str = "id, record_id, owner_id, title, workspace, mode, \
     created_at, updated_at, history_seq";

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct MessageRecord {
    pub id: RecordId,
    pub record_id: String,
    pub owner_id: String,
    pub thread_id: RecordId,
    pub run_id: Option<RecordId>,
    pub role: String,
    pub parts: String,
    pub name: Option<String>,
    pub tool_call_id: Option<String>,
    pub tool_calls: Option<String>,
    pub created_at: Datetime,
}

/// Columns every message-list caller reads. `message.search_text` is a
/// schema-computed copy of `parts` (`VALUE parts`) kept only for the BM25
/// index, so `SELECT *` would ship every message body twice; single-message
/// reads keep `SELECT *`.
pub const MESSAGE_LIST_FIELDS: &str = "id, record_id, owner_id, thread_id, \
     run_id, role, parts, name, tool_call_id, tool_calls, created_at";

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct RunRecord {
    pub id: RecordId,
    pub record_id: String,
    pub owner_id: String,
    pub thread_id: Option<RecordId>,
    pub goal_id: Option<RecordId>,
    pub parent_run_id: Option<RecordId>,
    pub agent_id: Option<String>,
    pub state: String,
    pub input: Option<String>,
    pub output: Option<String>,
    pub error: Option<String>,
    pub failure_class: Option<String>,
    pub model: Option<String>,
    pub created_at: Datetime,
    pub updated_at: Option<Datetime>,
    pub started_at: Datetime,
    pub ended_at: Option<Datetime>,
    pub finished_at: Option<Datetime>,
    pub steps: i64,
    pub tokens_in: i64,
    pub tokens_out: i64,
    pub cost_micros: i64,
    pub cancel_requested: bool,
    pub checkpoint: Option<String>,
}

/// Expiry timestamp for a lease TTL, saturating at the representable range.
fn lease_expiry(ttl: std::time::Duration) -> Datetime {
    Datetime::from(
        chrono::Utc::now()
            + chrono::Duration::seconds(i64::try_from(ttl.as_secs()).unwrap_or(i64::MAX)),
    )
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct RunEventRecord {
    pub id: RecordId,
    pub record_id: String,
    pub owner_id: String,
    pub run_id: RecordId,
    pub seq: i64,
    pub kind: String,
    pub payload: Option<String>,
    pub created_at: Datetime,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct UsageRecordRow {
    pub id: RecordId,
    pub record_id: String,
    pub owner_id: String,
    pub run_id: Option<String>,
    pub provider: String,
    pub model: String,
    pub tokens_in: i64,
    pub tokens_out: i64,
    pub cached: Option<i64>,
    pub reasoning: Option<i64>,
    /// `None` means pricing was unavailable, never a measured zero (AL-06).
    pub cost_micros: Option<i64>,
    pub latency_ms: i64,
    pub ok: bool,
    pub error_kind: Option<String>,
    pub created_at: Datetime,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct RunParentRecord {
    parent_run_id: Option<RecordId>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, SurrealValue, Default)]
pub struct UsageTotalsRecord {
    pub requests: Option<i64>,
    pub failures: Option<i64>,
    pub input_tokens: Option<i64>,
    pub output_tokens: Option<i64>,
    pub cached_input_tokens: Option<i64>,
    pub reasoning_output_tokens: Option<i64>,
    pub cost_micros: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct TaskEventRecord {
    pub id: RecordId,
    pub record_id: String,
    pub owner_id: String,
    pub task_id: RecordId,
    pub seq: i64,
    pub kind: String,
    pub from_state: Option<String>,
    pub to_state: Option<String>,
    pub worker_id: Option<String>,
    pub detail: String,
    pub created_at: Datetime,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct TaskRouteRecord {
    pub id: RecordId,
    pub record_id: String,
    pub owner_id: String,
    pub goal_id: RecordId,
    pub source_task_id: RecordId,
    pub target_task_id: RecordId,
    pub condition_json: String,
    pub resolved: bool,
    pub taken: Option<bool>,
    pub evaluated_at: Option<Datetime>,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct TaskDependencyEdgeRecord {
    pub task: RecordId,
    pub dependency: RecordId,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct GoalRecord {
    pub id: RecordId,
    pub record_id: String,
    pub owner_id: String,
    pub title: String,
    pub description: Option<String>,
    pub state: String,
    pub plan: Option<String>,
    pub completed_at: Option<Datetime>,
    pub budget: Option<String>,
    pub result: Option<String>,
    pub created_at: Datetime,
    pub updated_at: Datetime,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct TaskRecord {
    pub id: RecordId,
    pub record_id: String,
    pub owner_id: String,
    pub goal_id: Option<RecordId>,
    pub parent_id: Option<RecordId>,
    pub title: String,
    pub description: Option<String>,
    pub state: String,
    pub role: Option<String>,
    // SurrealDB's SurrealValue decoder does not apply Serde defaults.
    // Legacy rows are normalized in task listing projections below.
    pub priority: i64,
    pub acceptance: Option<String>,
    pub lease_owner: Option<String>,
    pub lease_expires: Option<Datetime>,
    pub attempt: i64,
    pub max_attempts: i64,
    pub model: Option<String>,
    pub result: Option<String>,
    pub error: Option<String>,
    pub started_at: Option<Datetime>,
    pub ended_at: Option<Datetime>,
    pub tokens_in: i64,
    pub tokens_out: i64,
    pub cost_micros: i64,
    pub assigned_bot: Option<RecordId>,
    pub cancel_requested: bool,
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
    pub created_at: Datetime,
    pub updated_at: Datetime,
}

#[derive(Debug, Clone, SurrealValue)]
struct KillSwitchFlag {
    active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct RoutingDecisionRecord {
    pub id: RecordId,
    pub record_id: String,
    pub owner_id: String,
    pub run_id: Option<RecordId>,
    pub parent_run_id: Option<RecordId>,
    pub task_digest: String,
    pub required_capabilities: String,
    pub candidates_json: String,
    pub selected_bot_id: Option<String>,
    pub selected_bot_name: Option<String>,
    pub method: String,
    pub reason: Option<String>,
    pub created_at: Datetime,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct GoalLoopRecord {
    pub id: RecordId,
    pub record_id: String,
    pub owner_id: String,
    pub thread_id: RecordId,
    pub objective: String,
    pub acceptance: String,
    pub state: String,
    pub max_turns: i64,
    pub turns_used: i64,
    pub last_verdict: Option<String>,
    pub last_reason: Option<String>,
    pub created_at: Datetime,
    pub updated_at: Datetime,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct GoalLoopTurnRecord {
    pub id: RecordId,
    pub record_id: String,
    pub owner_id: String,
    pub goal_loop_id: RecordId,
    pub turn: i64,
    pub run_id: Option<RecordId>,
    pub verdict: String,
    pub reason: Option<String>,
    pub raw_verdict: Option<String>,
    pub created_at: Datetime,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct BotRecord {
    pub id: RecordId,
    pub record_id: String,
    pub owner_id: String,
    pub name: String,
    pub display_name: Option<String>,
    pub role: Option<String>,
    pub model: Option<String>,
    pub soul: Option<String>,
    pub department: String,
    pub capabilities: Vec<String>,
    pub toolsets: Vec<String>,
    pub skills: Vec<String>,
    pub budget: Option<String>,
    pub max_concurrency: i64,
    pub paused_reason: Option<String>,
    pub paused_at: Option<Datetime>,
    pub state: String,
    pub heartbeat_at: Option<Datetime>,
    pub heartbeat_task_id: Option<RecordId>,
    pub heartbeat_details: Option<String>,
    pub version: i64,
    pub event_seq: Option<i64>,
    pub metadata: Option<surrealdb::types::Value>,
    pub created_at: Datetime,
    pub updated_at: Datetime,
    pub archived_at: Option<Datetime>,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct SwarmRecord {
    pub id: RecordId,
    pub record_id: String,
    pub owner_id: String,
    pub goal_id: Option<RecordId>,
    pub name: Option<String>,
    pub state: String,
    pub strategy: String,
    pub max_concurrency: i64,
    pub budget: Option<String>,
    pub plan_summary: Option<String>,
    pub result: Option<String>,
    pub error: Option<String>,
    pub terminal_reason: Option<String>,
    #[serde(default)]
    pub event_seq: i64,
    pub created_at: Datetime,
    pub updated_at: Datetime,
    pub started_at: Option<Datetime>,
    pub ended_at: Option<Datetime>,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct ApprovalRecord {
    pub id: RecordId,
    pub record_id: String,
    pub owner_id: String,
    pub run_id: Option<RecordId>,
    pub thread_id: Option<RecordId>,
    pub call_id: String,
    pub tool_name: String,
    pub arguments: Option<String>,
    pub args_redacted: Option<String>,
    pub argument_digest: Option<String>,
    pub risk: Option<String>,
    pub state: String,
    pub decided_by: Option<String>,
    pub decided_at: Option<Datetime>,
    pub expires_at: Option<Datetime>,
    pub consumed_at: Option<Datetime>,
    pub decision_scope: Option<String>,
    pub note: Option<String>,
    pub reason: Option<String>,
    pub created_at: Datetime,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct ToolInvocationRecord {
    pub id: RecordId,
    pub record_id: String,
    pub owner_id: String,
    pub run_id: RecordId,
    pub call_id: String,
    pub tool_name: String,
    pub args_digest: String,
    pub retry_safe: bool,
    pub status: String,
    pub started_at: Datetime,
    pub finished_at: Option<Datetime>,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct ToolEffectReconciliationRecord {
    pub id: RecordId,
    pub record_id: String,
    pub owner_id: String,
    pub run_id: RecordId,
    pub call_id: String,
    pub disposition: String,
    pub reviewer: String,
    pub reason: String,
    pub evidence_json: String,
    pub created_at: Datetime,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct ProjectRecord {
    pub id: RecordId,
    pub record_id: String,
    pub owner_id: String,
    pub name: String,
    pub description: Option<String>,
    pub constitution: String,
    pub phase: String,
    pub state: String,
    pub created_at: Datetime,
    pub updated_at: Option<Datetime>,
    pub archived_at: Option<Datetime>,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct ProjectDecisionRecord {
    pub id: RecordId,
    pub record_id: String,
    pub owner_id: String,
    pub project_id: RecordId,
    pub title: String,
    pub detail: Option<String>,
    pub options: String,
    pub state: String,
    pub author: Option<String>,
    pub created_at: Datetime,
    pub decided_at: Option<Datetime>,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct ProjectLockRecord {
    pub id: RecordId,
    pub record_id: String,
    pub owner_id: String,
    pub project_id: RecordId,
    pub resource: String,
    pub holder: String,
    pub state: String,
    pub detail: Option<String>,
    pub created_at: Datetime,
    pub released_at: Option<Datetime>,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct ProjectLockRequestRecord {
    pub id: RecordId,
    pub record_id: String,
    pub owner_id: String,
    pub project_id: RecordId,
    pub resource: String,
    pub requester: String,
    pub state: String,
    pub reason: Option<String>,
    pub created_at: Datetime,
    pub resolved_at: Option<Datetime>,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct ProjectHandoffRecord {
    pub id: RecordId,
    pub record_id: String,
    pub owner_id: String,
    pub project_id: RecordId,
    pub from_agent: String,
    pub to_agent: String,
    pub summary: String,
    pub context: String,
    pub state: String,
    pub created_at: Datetime,
    pub accepted_at: Option<Datetime>,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct ProjectConflictRecord {
    pub id: RecordId,
    pub record_id: String,
    pub owner_id: String,
    pub project_id: RecordId,
    pub kind: String,
    pub subject: String,
    pub detail: String,
    pub state: String,
    pub resolution: Option<String>,
    pub created_at: Datetime,
    pub resolved_at: Option<Datetime>,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct ProjectCheckpointRecord {
    pub id: RecordId,
    pub record_id: String,
    pub owner_id: String,
    pub project_id: RecordId,
    pub label: Option<String>,
    pub state: String,
    pub diff: String,
    pub created_at: Datetime,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct ProjectCrewRecord {
    pub id: RecordId,
    pub record_id: String,
    pub owner_id: String,
    pub project_id: RecordId,
    pub agent: String,
    pub role: Option<String>,
    pub state: String,
    pub joined_at: Datetime,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct ProjectPresenceRecord {
    pub id: RecordId,
    pub record_id: String,
    pub owner_id: String,
    pub project_id: RecordId,
    pub agent: String,
    pub status: String,
    pub last_seen_at: Datetime,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct ProjectJournalRecord {
    pub id: RecordId,
    pub record_id: String,
    pub owner_id: String,
    pub project_id: RecordId,
    pub seq: i64,
    pub kind: String,
    pub actor: Option<String>,
    pub message: Option<String>,
    pub payload: String,
    pub created_at: Datetime,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct ProjectTrajectoryRecord {
    pub id: RecordId,
    pub record_id: String,
    pub owner_id: String,
    pub project_id: RecordId,
    pub goal_id: RecordId,
    pub step: i64,
    pub state: String,
    pub created_at: Datetime,
}

#[derive(Clone)]
pub struct SurrealCoreStore {
    engine: SurrealEngine,
}

#[derive(Deserialize, SurrealValue)]
struct RunEventCursor {
    seq: i64,
}

#[derive(Deserialize, SurrealValue)]
struct AuditCursor {
    seq: i64,
}

#[derive(Deserialize, SurrealValue)]
struct Count {
    total: i64,
}

#[derive(Deserialize, SurrealValue)]
struct GoalRunningCount {
    goal_id: RecordId,
    total: i64,
}

#[derive(Deserialize, SurrealValue)]
struct BotLimit {
    id: RecordId,
    max_concurrency: i64,
}

#[derive(Deserialize, SurrealValue)]
struct BotRunningCount {
    assigned_bot: RecordId,
    total: i64,
}

#[derive(Deserialize, SurrealValue)]
struct TaskSwarmAssignment {
    task_id: RecordId,
    swarm_id: String,
    max_concurrency: i64,
}

#[derive(Deserialize, SurrealValue)]
struct SwarmRunningCount {
    swarm: RecordId,
    total: i64,
}

#[derive(Deserialize, SurrealValue)]
struct TaskDependencyState {
    task: RecordId,
    state: String,
}

#[derive(Deserialize, SurrealValue)]
struct TaskDependencyIdentity {
    source: RecordId,
    target: RecordId,
}

#[derive(Debug, Clone, SurrealValue)]
struct TaskDependencyWrite {
    source: RecordId,
    target: RecordId,
}

#[derive(Debug, Clone, SurrealValue)]
struct TaskRouteWrite {
    id: RecordId,
    record_id: String,
    owner_id: String,
    goal_id: RecordId,
    source_task_id: RecordId,
    target_task_id: RecordId,
    condition_json: String,
}

#[derive(Debug, Clone)]
struct PreparedTaskPlanWrites {
    task_ids: std::collections::HashSet<String>,
    task_rows: Vec<TaskRecord>,
    dependency_rows: Vec<TaskDependencyWrite>,
    route_rows: Vec<TaskRouteWrite>,
}

#[derive(Deserialize, SurrealValue)]
struct RecoverySwarmAssignment {
    swarm_id: String,
    assigned_bot: Option<RecordId>,
}

#[derive(Deserialize, SurrealValue)]
struct RecoveryMemberBot {
    bot_id: String,
    member_role: Option<String>,
    bot_role: Option<String>,
    max_concurrency: i64,
}

#[derive(Deserialize, SurrealValue)]
struct RunOwner {
    owner_id: String,
}

#[derive(Debug, Clone, Deserialize, SurrealValue)]
struct ToolInvocationIdentity {
    record_id: String,
    tool_name: String,
    args_digest: String,
    retry_safe: bool,
}

#[derive(Deserialize, SurrealValue)]
struct ApprovalRunContext {
    state: String,
    cancel_requested: bool,
    thread_id: Option<RecordId>,
}

#[derive(Deserialize, SurrealValue)]
struct RunStateOnly {
    state: String,
}

async fn append_run_event_tx(
    transaction: &mut surrealdb::method::Transaction<surrealdb::engine::any::Any>,
    run_id: &RecordId,
    owner_id: &str,
    kind: &str,
    payload: serde_json::Value,
    created_at: Datetime,
) -> SurrealResult<()> {
    let mut cursor_response = transaction
        .query("SELECT seq FROM run_event WHERE run_id = $run ORDER BY seq DESC LIMIT 1;")
        .bind(("run", value(run_id.clone())))
        .await
        .map_err(|error| SurrealError::Query(format!("cannot read run journal cursor: {error}")))?
        .check()
        .map_err(|error| SurrealError::Query(format!("cannot read run journal cursor: {error}")))?;
    let prior: Vec<RunEventCursor> = cursor_response.take(0).map_err(|error| {
        SurrealError::Query(format!("cannot decode run journal cursor: {error}"))
    })?;
    let seq = prior.first().map_or(1, |entry| entry.seq + 1);
    let record_id = format!("event_{}", uuid::Uuid::now_v7());
    let event = RunEventRecord {
        id: RecordId::new("run_event", record_id.clone()),
        record_id: record_id.clone(),
        owner_id: owner_id.to_string(),
        run_id: run_id.clone(),
        seq,
        kind: kind.to_string(),
        payload: Some(payload.to_string()),
        created_at,
    };
    transaction
        .query("CREATE $id CONTENT $event;")
        .bind(("id", value(RecordId::new("run_event", record_id))))
        .bind(("event", value(event)))
        .await
        .map_err(|error| SurrealError::Query(format!("cannot append run journal event: {error}")))?
        .check()
        .map_err(|error| {
            SurrealError::Query(format!("cannot append run journal event: {error}"))
        })?;
    Ok(())
}

#[derive(Deserialize, SurrealValue)]
struct RecordIdentity {
    record_id: String,
}

#[derive(Deserialize, SurrealValue)]
struct TaskAttempt {
    attempt: i64,
}

#[derive(Deserialize, SurrealValue)]
struct TaskRunId {
    run_id: String,
    attempt: i64,
    created_at: Datetime,
}

fn parse_datetime(value: &str) -> SurrealResult<Datetime> {
    crate::repositories::common::parse_datetime(value)
}

/// Task plan to apply together with the swarm plan revision it approves.
#[derive(Debug, Clone)]
pub struct GoalTaskPlanApproval<'a> {
    pub owner_id: &'a str,
    pub goal_id: &'a str,
    pub swarm_id: &'a str,
    pub revision_id: &'a str,
    pub reviewer: &'a str,
    pub note: Option<&'a str>,
    pub plan_json: &'a str,
    pub tasks: &'a [TaskRecord],
    pub dependencies: &'a [(String, Vec<String>)],
    pub routes: &'a [(String, String, String)],
}

impl SurrealCoreStore {
    pub fn new(engine: SurrealEngine) -> Self {
        Self { engine }
    }

    pub fn engine(&self) -> &SurrealEngine {
        &self.engine
    }

    pub fn id(table: &str, identifier: &str) -> RecordId {
        RecordId::new(table, identifier)
    }

    pub fn run_record_id(&self, identifier: &str) -> RecordId {
        Self::id("run", identifier)
    }

    pub fn event_record_id(&self, identifier: &str) -> RecordId {
        Self::id("run_event", identifier)
    }

    fn validate_task_plan(
        owner_id: &str,
        goal_id: &RecordId,
        tasks: &[TaskRecord],
        dependencies: &[(String, Vec<String>)],
        routes: &[(String, String, String)],
    ) -> SurrealResult<std::collections::HashSet<String>> {
        let task_ids = tasks
            .iter()
            .map(|task| task.record_id.clone())
            .collect::<std::collections::HashSet<_>>();
        if task_ids.len() != tasks.len()
            || tasks
                .iter()
                .any(|task| task.owner_id != owner_id || task.goal_id.as_ref() != Some(goal_id))
        {
            return Err(SurrealError::Record(
                "task plan contains duplicate IDs or a task outside its owner/goal".into(),
            ));
        }
        if dependencies.len() > tasks.len() {
            return Err(SurrealError::Record(
                "task plan has more dependency rows than tasks".into(),
            ));
        }

        let mut graph = std::collections::HashMap::<String, Vec<String>>::new();
        let mut edge_set = std::collections::HashSet::new();
        let mut dependency_tasks = std::collections::HashSet::with_capacity(dependencies.len());
        for (task, parents) in dependencies {
            if !task_ids.contains(task)
                || parents.len() > 50
                || !dependency_tasks.insert(task.clone())
            {
                return Err(SurrealError::Record(
                    "task dependency is outside the plan or exceeds its limit".into(),
                ));
            }
            let unique = parents.iter().collect::<std::collections::HashSet<_>>();
            if unique.len() != parents.len()
                || parents
                    .iter()
                    .any(|parent| !task_ids.contains(parent) || parent == task)
            {
                return Err(SurrealError::Record(
                    "task plan has a duplicate, self, or external dependency".into(),
                ));
            }
            for parent in parents {
                edge_set.insert((parent.clone(), task.clone()));
            }
            graph.insert(task.clone(), parents.clone());
        }

        fn visit(
            node: &str,
            graph: &std::collections::HashMap<String, Vec<String>>,
            visiting: &mut std::collections::HashSet<String>,
            visited: &mut std::collections::HashSet<String>,
        ) -> bool {
            if visited.contains(node) {
                return true;
            }
            if !visiting.insert(node.to_string()) {
                return false;
            }
            if graph.get(node).is_some_and(|parents| {
                parents
                    .iter()
                    .any(|parent| !visit(parent, graph, visiting, visited))
            }) {
                return false;
            }
            visiting.remove(node);
            visited.insert(node.to_string());
            true
        }

        let mut visiting = std::collections::HashSet::new();
        let mut visited = std::collections::HashSet::new();
        if graph
            .keys()
            .any(|node| !visit(node, &graph, &mut visiting, &mut visited))
        {
            return Err(SurrealError::Record(
                "task dependency graph contains a cycle".into(),
            ));
        }
        if !routes.is_empty() {
            let route_edges = routes
                .iter()
                .map(|(from, to, _)| (from.clone(), to.clone()))
                .collect::<std::collections::HashSet<_>>();
            if route_edges.len() != routes.len() || route_edges != edge_set {
                return Err(SurrealError::Record(
                    "conditional route plans must describe each dependency edge exactly once"
                        .into(),
                ));
            }
        }
        Ok(task_ids)
    }

    fn prepare_task_plan_writes(
        owner_id: &str,
        goal_id: &RecordId,
        tasks: &[TaskRecord],
        dependencies: &[(String, Vec<String>)],
        routes: &[(String, String, String)],
    ) -> SurrealResult<PreparedTaskPlanWrites> {
        let task_ids = Self::validate_task_plan(owner_id, goal_id, tasks, dependencies, routes)?;
        let dependency_task_ids = dependencies
            .iter()
            .filter(|(_, parents)| !parents.is_empty())
            .map(|(task, _)| task.as_str())
            .collect::<std::collections::HashSet<_>>();
        let mut task_rows = Vec::with_capacity(tasks.len());
        for task in tasks {
            let mut task = task.clone();
            task.id = Self::id("task", &task.record_id);
            if dependency_task_ids.contains(task.record_id.as_str()) {
                task.state = "waiting_dependency".into();
            }
            task_rows.push(task);
        }

        let dependency_rows = dependencies
            .iter()
            .flat_map(|(target, parents)| {
                parents.iter().map(move |source| TaskDependencyWrite {
                    source: Self::id("task", source),
                    target: Self::id("task", target),
                })
            })
            .collect::<Vec<_>>();
        let route_rows = routes
            .iter()
            .map(|(source, target, condition_json)| {
                let record_id = format!("route_{}_{}", uuid::Uuid::now_v7(), uuid::Uuid::now_v7());
                TaskRouteWrite {
                    id: Self::id("task_route", &record_id),
                    record_id,
                    owner_id: owner_id.to_owned(),
                    goal_id: goal_id.clone(),
                    source_task_id: Self::id("task", source),
                    target_task_id: Self::id("task", target),
                    condition_json: condition_json.clone(),
                }
            })
            .collect::<Vec<_>>();

        Ok(PreparedTaskPlanWrites {
            task_ids,
            task_rows,
            dependency_rows,
            route_rows,
        })
    }

    pub async fn append_task_event_next(&self, event: &TaskEventRecord) -> SurrealResult<i64> {
        let event = event.clone();
        let event_key = Self::id("task_event", &event.record_id);
        self.engine.transaction(move |transaction| {
            Box::pin(async move {
                let mut task_response = transaction.query("SELECT owner_id FROM $task;")
                    .bind(("task", value(event.task_id.clone())))
                    .await.map_err(|error| SurrealError::Query(format!("cannot verify task owner: {error}")))?
                    .check().map_err(|error| SurrealError::Query(format!("cannot verify task owner: {error}")))?;
                let tasks: Vec<RunOwner> = task_response.take(0)
                    .map_err(|error| SurrealError::Query(format!("cannot decode task owner: {error}")))?;
                let Some(task) = tasks.first() else { return Err(SurrealError::Record("task does not exist".into())); };
                if task.owner_id != event.owner_id { return Err(SurrealError::Record("task owner mismatch".into())); }

                let mut cursor_response = transaction.query("SELECT seq FROM task_event WHERE task_id = $task ORDER BY seq DESC LIMIT 1;")
                    .bind(("task", value(event.task_id.clone())))
                    .await.map_err(|error| SurrealError::Query(format!("cannot read task event cursor: {error}")))?
                    .check().map_err(|error| SurrealError::Query(format!("cannot read task event cursor: {error}")))?;
                let prior: Vec<RunEventCursor> = cursor_response.take(0)
                    .map_err(|error| SurrealError::Query(format!("cannot decode task event cursor: {error}")))?;
                let seq = prior.first().map_or(0, |row| row.seq + 1);
                let mut body = event;
                body.id = event_key.clone();
                body.seq = seq;
                transaction.query("CREATE $id CONTENT $event;")
                    .bind(("id", value(event_key)))
                    .bind(("event", value(body)))
                    .await.map_err(|error| SurrealError::Query(format!("cannot create task event: {error}")))?
                    .check().map_err(|error| SurrealError::Query(format!("cannot create task event: {error}")))?;
                Ok(seq)
            })
        }).await
    }

    pub async fn link_task_run_claim_for_owner(
        &self,
        task_record_id: &str,
        owner_id: &str,
        worker_id: &str,
        run_record_id: &str,
    ) -> SurrealResult<()> {
        let worker_id = worker_id.trim().to_string();
        if worker_id.is_empty() || worker_id.len() > 128 {
            return Err(SurrealError::Record(
                "worker id must contain 1 to 128 bytes".into(),
            ));
        }
        let task_record_id = task_record_id.to_string();
        let owner_id = owner_id.to_string();
        let run_record_id = run_record_id.to_string();
        let task_id = Self::id("task", &task_record_id);
        let run_id = Self::id("run", &run_record_id);
        self.engine
            .transaction(move |transaction| {
                Box::pin(async move {
                    let mut task_response = transaction
                        .query(
                            "SELECT attempt FROM task WHERE record_id = $id AND owner_id = $owner \
                             AND state = 'running' AND lease_owner = $worker \
                             AND lease_expires > time::now();",
                        )
                        .bind(("id", value(task_record_id.clone())))
                        .bind(("owner", value(owner_id.clone())))
                        .bind(("worker", value(worker_id.clone())))
                        .await
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot verify task lease: {error}"))
                        })?
                        .check()
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot verify task lease: {error}"))
                        })?;
                    let attempts: Vec<TaskAttempt> = task_response.take(0).map_err(|error| {
                        SurrealError::Query(format!("cannot decode task lease: {error}"))
                    })?;
                    let Some(attempt) = attempts.first().map(|task| task.attempt) else {
                        return Err(SurrealError::Record(
                            "task lease is stale or owned by another worker".into(),
                        ));
                    };

                    let mut run_response = transaction
                        .query("SELECT owner_id FROM $id;")
                        .bind(("id", value(run_id.clone())))
                        .await
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot verify run owner: {error}"))
                        })?
                        .check()
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot verify run owner: {error}"))
                        })?;
                    let runs: Vec<RunOwner> = run_response.take(0).map_err(|error| {
                        SurrealError::Query(format!("cannot decode run owner: {error}"))
                    })?;
                    if !runs.first().is_some_and(|run| run.owner_id == owner_id) {
                        return Err(SurrealError::Record(
                            "run does not exist for task owner".into(),
                        ));
                    }

                    transaction
                        .query(
                            "RELATE $task->task_run->$run SET owner_id = $owner, \
                             attempt = $attempt, created_at = time::now();",
                        )
                        .bind(("task", value(task_id.clone())))
                        .bind(("run", value(run_id.clone())))
                        .bind(("owner", value(owner_id.clone())))
                        .bind(("attempt", value(attempt)))
                        .await
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot link task run: {error}"))
                        })?
                        .check()
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot link task run: {error}"))
                        })?;

                    let mut cursor_response = transaction
                        .query(
                            "SELECT seq FROM task_event WHERE task_id = $task \
                             ORDER BY seq DESC LIMIT 1;",
                        )
                        .bind(("task", value(task_id.clone())))
                        .await
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot read task event cursor: {error}"))
                        })?
                        .check()
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot read task event cursor: {error}"))
                        })?;
                    let prior: Vec<RunEventCursor> = cursor_response.take(0).map_err(|error| {
                        SurrealError::Query(format!("cannot decode task event cursor: {error}"))
                    })?;
                    let seq = prior.first().map_or(0, |row| row.seq + 1);
                    let event_id = format!("task_event_{}", uuid::Uuid::now_v7());
                    let event = TaskEventRecord {
                        id: Self::id("task_event", &event_id),
                        record_id: event_id,
                        owner_id: owner_id.clone(),
                        task_id: task_id.clone(),
                        seq,
                        kind: "task.run_linked".into(),
                        from_state: Some("running".into()),
                        to_state: Some("running".into()),
                        worker_id: Some(worker_id.clone()),
                        detail: serde_json::json!({
                            "run_id": run_record_id,
                            "attempt": attempt,
                        })
                        .to_string(),
                        created_at: Datetime::now(),
                    };
                    transaction
                        .query("CREATE $id CONTENT $event;")
                        .bind(("id", value(event.id.clone())))
                        .bind(("event", value(event)))
                        .await
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot journal task run link: {error}"))
                        })?
                        .check()
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot journal task run link: {error}"))
                        })?;
                    Ok(())
                })
            })
            .await
    }

    /// One bounded keyset page of a task's run links ordered by the run id.
    ///
    /// `(in, out)` is unique on `task_run`, so the `out` keyset cannot skip or
    /// repeat a link.
    async fn list_task_run_links_page(
        &self,
        task_record_id: &str,
        owner_id: &str,
        cursor: Option<&str>,
        limit: usize,
    ) -> SurrealResult<(Vec<TaskRunId>, Option<String>)> {
        let limit = limit.clamp(1, 500);
        // One row past the page tells us whether a next page exists.
        let fetch = limit.saturating_add(1);
        let mut statement = String::from(
            "SELECT out.record_id AS run_id, attempt, created_at FROM task_run \
             WHERE owner_id = $owner AND in = $task",
        );
        let mut bindings = vec![
            ("task", value(Self::id("task", task_record_id))),
            ("owner", value(owner_id)),
            ("limit", value(fetch as i64)),
        ];
        if let Some(cursor) = cursor {
            statement.push_str(" AND out > $cursor");
            bindings.push(("cursor", value(RecordId::new("run", cursor.to_owned()))));
        }
        statement.push_str(" ORDER BY out ASC LIMIT $limit;");
        let mut rows: Vec<TaskRunId> = self.engine.query_with(&statement, bindings).await?;
        let next = if rows.len() > limit {
            rows.truncate(limit);
            rows.last().map(|row| row.run_id.clone())
        } else {
            None
        };
        Ok((rows, next))
    }

    pub async fn list_task_run_ids_for_owner(
        &self,
        task_record_id: &str,
        owner_id: &str,
    ) -> SurrealResult<Vec<String>> {
        let mut links = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let (mut page, next) = self
                .list_task_run_links_page(
                    task_record_id,
                    owner_id,
                    cursor.as_deref(),
                    Self::CORE_LIST_PAGE_SIZE,
                )
                .await?;
            links.append(&mut page);
            match next {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        links.sort_by(|a, b| {
            b.attempt
                .cmp(&a.attempt)
                .then_with(|| a.created_at.cmp(&b.created_at))
                .then_with(|| a.run_id.cmp(&b.run_id))
        });
        Ok(links.into_iter().map(|link| link.run_id).collect())
    }

    pub async fn list_task_events_for_owner(
        &self,
        task_record_id: &str,
        owner_id: &str,
        limit: usize,
    ) -> SurrealResult<Vec<TaskEventRecord>> {
        self.engine
            .query_with(
                "SELECT * FROM task_event WHERE task_id = $task AND owner_id = $owner ORDER BY seq ASC LIMIT $limit;",
                vec![
                    ("task", value(Self::id("task", task_record_id))),
                    ("owner", value(owner_id)),
                    ("limit", value(limit.clamp(1, 500) as i64)),
                ],
            )
            .await
    }

    pub async fn claim_next_unassigned_task(
        &self,
        owner_id: &str,
        worker_id: &str,
        max_concurrency: usize,
        lease_seconds: u64,
    ) -> SurrealResult<Option<(TaskRecord, Datetime)>> {
        if owner_id.trim().is_empty() || worker_id.trim().is_empty() || worker_id.len() > 128 {
            return Err(SurrealError::Record(
                "owner and worker identifiers are required".into(),
            ));
        }
        if !(1..=128).contains(&max_concurrency) || !(5..=3600).contains(&lease_seconds) {
            return Err(SurrealError::Record(
                "task concurrency must be 1..128 and lease duration 5..3600 seconds".into(),
            ));
        }
        let owner_id = owner_id.to_string();
        let worker_id = worker_id.to_string();
        let mut attempt = 0;
        loop {
            let owner_id = owner_id.clone();
            let worker_id = worker_id.clone();
            let result = self.engine.transaction(move |transaction| {
            Box::pin(async move {
                let mut kill_response = transaction.query(
                    "SELECT active FROM $kill_switch LIMIT 1;"
                ).bind(("kill_switch", value(Self::id("kill_switch", "global")))).await
                    .map_err(|error| SurrealError::Query(format!("cannot read fleet kill switch: {error}")))?
                    .check()
                    .map_err(|error| SurrealError::Query(format!("cannot read fleet kill switch: {error}")))?;
                let kill: Vec<KillSwitchFlag> = kill_response.take(0)
                    .map_err(|error| SurrealError::Query(format!("cannot decode fleet kill switch: {error}")))?;
                if kill.iter().any(|row| row.active) { return Ok(None); }

                let mut active_response = transaction.query(
                    "SELECT count() AS total FROM task WHERE owner_id = $owner AND state = 'running' AND lease_expires > time::now() GROUP ALL;"
                ).bind(("owner", value(owner_id.clone()))).await
                    .map_err(|error| SurrealError::Query(format!("cannot count active tasks: {error}")))?
                    .check().map_err(|error| SurrealError::Query(format!("cannot count active tasks: {error}")))?;
                let active: Vec<Count> = active_response.take(0).map_err(|error| SurrealError::Query(format!("cannot decode active task count: {error}")))?;
                if active.first().is_some_and(|count| count.total >= max_concurrency as i64) { return Ok(None); }

                let mut candidates_response = transaction.query(
                    "SELECT *, priority ?? 0 AS priority, attempt ?? 0 AS attempt, max_attempts ?? 1 AS max_attempts, cancel_requested ?? false AS cancel_requested, tokens_in ?? 0 AS tokens_in, tokens_out ?? 0 AS tokens_out, cost_micros ?? 0 AS cost_micros FROM task WHERE owner_id = $owner AND goal_id.state = 'active' AND state IN ['pending','ready','waiting_dependency','retrying'] AND (cancel_requested ?? false) = false AND (attempt ?? 0) < (max_attempts ?? 1) ORDER BY priority DESC, created_at ASC LIMIT 64;"
                ).bind(("owner", value(owner_id.clone()))).await
                    .map_err(|error| SurrealError::Query(format!("cannot find ready tasks: {error}")))?
                    .check().map_err(|error| SurrealError::Query(format!("cannot find ready tasks: {error}")))?;
                let candidates: Vec<TaskRecord> = candidates_response.take(0).map_err(|error| SurrealError::Query(format!("cannot decode ready tasks: {error}")))?;

                // Batched prefetch: one statement per relation for the whole
                // candidate set instead of re-reading the same goal, bot and
                // swarm rows once per candidate.
                let mut goal_ids: Vec<RecordId> = Vec::new();
                let mut bot_ids: Vec<RecordId> = Vec::new();
                let mut candidate_ids: Vec<RecordId> = Vec::new();
                for candidate in &candidates {
                    candidate_ids.push(candidate.id.clone());
                    if let Some(goal_id) = &candidate.goal_id {
                        if !goal_ids.contains(goal_id) { goal_ids.push(goal_id.clone()); }
                    }
                    if let Some(bot_id) = &candidate.assigned_bot {
                        if !bot_ids.contains(bot_id) { bot_ids.push(bot_id.clone()); }
                    }
                }
                let mut goals: Vec<GoalRecord> = Vec::new();
                let mut running_per_goal: Vec<GoalRunningCount> = Vec::new();
                if !goal_ids.is_empty() {
                    let mut response = transaction.query(
                        "SELECT * FROM goal WHERE owner_id = $owner AND state = 'active' AND id IN $goals;"
                    ).bind(("owner", value(owner_id.clone()))).bind(("goals", value(goal_ids.clone()))).await
                        .map_err(|error| SurrealError::Query(format!("cannot read task goal budgets: {error}")))?
                        .check().map_err(|error| SurrealError::Query(format!("cannot read task goal budgets: {error}")))?;
                    goals = response.take(0).map_err(|error| SurrealError::Query(format!("cannot decode task goal budgets: {error}")))?;
                    let mut response = transaction.query(
                        "SELECT goal_id, count() AS total FROM task WHERE owner_id = $owner AND goal_id IN $goals AND state = 'running' AND lease_expires > time::now() GROUP BY goal_id;"
                    ).bind(("owner", value(owner_id.clone()))).bind(("goals", value(goal_ids))).await
                        .map_err(|error| SurrealError::Query(format!("cannot count goal tasks: {error}")))?
                        .check().map_err(|error| SurrealError::Query(format!("cannot count goal tasks: {error}")))?;
                    running_per_goal = response.take(0).map_err(|error| SurrealError::Query(format!("cannot decode goal task counts: {error}")))?;
                }
                let mut bots: Vec<BotLimit> = Vec::new();
                let mut running_per_bot: Vec<BotRunningCount> = Vec::new();
                if !bot_ids.is_empty() {
                    let mut response = transaction.query(
                        "SELECT id, max_concurrency FROM bot WHERE owner_id = $owner AND id IN $bots AND state IN ['active','sleeping'] AND paused_at = NONE;"
                    ).bind(("owner", value(owner_id.clone()))).bind(("bots", value(bot_ids.clone()))).await
                        .map_err(|error| SurrealError::Query(format!("cannot validate assigned bots: {error}")))?
                        .check().map_err(|error| SurrealError::Query(format!("cannot validate assigned bots: {error}")))?;
                    bots = response.take(0).map_err(|error| SurrealError::Query(format!("cannot decode assigned bots: {error}")))?;
                    let mut response = transaction.query(
                        "SELECT assigned_bot, count() AS total FROM task WHERE owner_id = $owner AND assigned_bot IN $bots AND state = 'running' AND lease_expires > time::now() GROUP BY assigned_bot;"
                    ).bind(("owner", value(owner_id.clone()))).bind(("bots", value(bot_ids))).await
                        .map_err(|error| SurrealError::Query(format!("cannot count assigned bot tasks: {error}")))?
                        .check().map_err(|error| SurrealError::Query(format!("cannot count assigned bot tasks: {error}")))?;
                    running_per_bot = response.take(0).map_err(|error| SurrealError::Query(format!("cannot decode assigned bot task counts: {error}")))?;
                }
                let mut swarm_by_task: Vec<(RecordId, String, i64)> = Vec::new();
                let mut running_per_swarm: Vec<SwarmRunningCount> = Vec::new();
                if !candidate_ids.is_empty() {
                    let mut response = transaction.query(
                        "SELECT out AS task_id, in.record_id AS swarm_id, in.max_concurrency AS max_concurrency FROM task_swarm WHERE out IN $tasks AND in.owner_id = $owner ORDER BY assigned_at DESC;"
                    ).bind(("tasks", value(candidate_ids.clone()))).bind(("owner", value(owner_id.clone()))).await
                        .map_err(|error| SurrealError::Query(format!("cannot resolve task swarms: {error}")))?
                        .check().map_err(|error| SurrealError::Query(format!("cannot resolve task swarms: {error}")))?;
                    let assignments: Vec<TaskSwarmAssignment> = response.take(0).map_err(|error| SurrealError::Query(format!("cannot decode task swarms: {error}")))?;
                    for assignment in assignments {
                        if !swarm_by_task.iter().any(|(task, _, _)| task == &assignment.task_id) {
                            swarm_by_task.push((assignment.task_id, assignment.swarm_id, assignment.max_concurrency));
                        }
                    }
                    let swarms: Vec<RecordId> = swarm_by_task.iter().map(|(_, swarm, _)| Self::id("swarm", swarm)).collect();
                    if !swarms.is_empty() {
                        let mut response = transaction.query(
                            "SELECT in AS swarm, count() AS total FROM task_swarm WHERE in IN $swarms AND in.owner_id = $owner AND out.state = 'running' AND out.lease_expires > time::now() GROUP BY in;"
                        ).bind(("swarms", value(swarms))).bind(("owner", value(owner_id.clone()))).await
                            .map_err(|error| SurrealError::Query(format!("cannot count active swarm tasks: {error}")))?
                            .check().map_err(|error| SurrealError::Query(format!("cannot count active swarm tasks: {error}")))?;
                        running_per_swarm = response.take(0).map_err(|error| SurrealError::Query(format!("cannot decode active swarm task counts: {error}")))?;
                    }
                }
                let mut dependency_states: Vec<TaskDependencyState> = Vec::new();
                if !candidate_ids.is_empty() {
                    let mut response = transaction.query(
                        "SELECT in AS task, out.state AS state FROM task_dep WHERE in IN $tasks;"
                    ).bind(("tasks", value(candidate_ids))).await
                        .map_err(|error| SurrealError::Query(format!("cannot read task dependencies: {error}")))?
                        .check().map_err(|error| SurrealError::Query(format!("cannot read task dependencies: {error}")))?;
                    dependency_states = response.take(0).map_err(|error| SurrealError::Query(format!("cannot decode task dependencies: {error}")))?;
                }

                // One kill-switch read and one goal read for the whole
                // candidate set; the rest of admission stays per task.
                let dispatch_checks =
                    super::task_dispatch::check_many(transaction, &candidates, &owner_id).await?;

                for candidate in candidates {
                    let dispatch = dispatch_checks.iter()
                        .find(|(id, _)| id == &candidate.id)
                        .map(|(_, check)| check.clone())
                        .unwrap_or_default();
                    if !dispatch.blockers.is_empty() { continue; }
                    let mut goal_budget_guard = None;
                    if let Some(goal_id) = candidate.goal_id.clone() {
                        if let Some(goal) = goals.iter().find(|goal| goal.id == goal_id) {
                            if let Some(budget_json) = goal.budget.as_deref() {
                                let budget: phoenix_core::Budget = serde_json::from_str(budget_json)
                                    .map_err(|error| SurrealError::Record(format!("invalid persisted goal budget: {error}")))?;
                                if !budget.is_unlimited() {
                                    let running = running_per_goal.iter()
                                        .find(|row| row.goal_id == goal_id)
                                        .map_or(0, |row| row.total);
                                    if running > 0 {
                                        continue;
                                    }
                                    goal_budget_guard = Some(goal_id);
                                }
                            }
                        }
                    }
                    if let Some(bot_id) = candidate.assigned_bot.as_ref() {
                        let Some(bot) = bots.iter().find(|bot| &bot.id == bot_id) else { continue; };
                        let active = running_per_bot.iter()
                            .find(|row| &row.assigned_bot == bot_id)
                            .map_or(0, |row| row.total);
                        if active >= bot.max_concurrency.max(1) { continue; }
                    }

                    if let Some((_, swarm_id, max_concurrency)) = swarm_by_task.iter().find(|(task, _, _)| task == &candidate.id) {
                        let swarm_record = Self::id("swarm", swarm_id);
                        let active = running_per_swarm.iter()
                            .find(|row| row.swarm == swarm_record)
                            .map_or(0, |row| row.total);
                        if active >= (*max_concurrency).max(1) { continue; }
                    }

                    if dependency_states.iter().any(|row| row.task == candidate.id && !matches!(row.state.as_str(), "completed" | "skipped")) { continue; }

                    let mut from = candidate.state.clone();
                    if matches!(from.as_str(), "pending" | "waiting_dependency") {
                        let previous = from.clone();
                        phoenix_core::TaskState::parse(&previous)
                            .ok_or_else(|| SurrealError::Record("invalid persisted task state".into()))?
                            .transition_to(phoenix_core::TaskState::Ready)
                            .map_err(|error| SurrealError::Record(error.to_string()))?;
                        transaction.query("UPDATE $id SET state = 'ready', updated_at = time::now() WHERE owner_id = $owner AND state = $previous;")
                            .bind(("id", value(candidate.id.clone()))).bind(("owner", value(owner_id.clone()))).bind(("previous", value(previous.clone()))).await
                            .map_err(|error| SurrealError::Query(format!("cannot promote dependency-ready task: {error}")))?
                            .check().map_err(|error| SurrealError::Query(format!("cannot promote dependency-ready task: {error}")))?;
                        let ready_event_id = format!("task_event_{}", uuid::Uuid::now_v7());
                        let mut ready_cursor = transaction.query("SELECT seq FROM task_event WHERE task_id = $task ORDER BY seq DESC LIMIT 1;")
                            .bind(("task", value(candidate.id.clone()))).await
                            .map_err(|error| SurrealError::Query(format!("cannot read task event cursor: {error}")))?
                            .check().map_err(|error| SurrealError::Query(format!("cannot read task event cursor: {error}")))?;
                        let ready_prior: Vec<RunEventCursor> = ready_cursor.take(0).map_err(|error| SurrealError::Query(format!("cannot decode task event cursor: {error}")))?;
                        let ready_event = TaskEventRecord {
                            id: Self::id("task_event", &ready_event_id), record_id: ready_event_id,
                            owner_id: owner_id.clone(), task_id: candidate.id.clone(),
                            seq: ready_prior.first().map_or(0, |event| event.seq + 1), kind: "task.ready".into(),
                            from_state: Some(previous), to_state: Some("ready".into()), worker_id: None,
                            detail: serde_json::json!({"reason":"dependencies satisfied"}).to_string(), created_at: Datetime::now(),
                        };
                        transaction.query("CREATE $id CONTENT $event;").bind(("id", value(ready_event.id.clone()))).bind(("event", value(ready_event))).await
                            .map_err(|error| SurrealError::Query(format!("cannot journal task readiness: {error}")))?
                            .check().map_err(|error| SurrealError::Query(format!("cannot journal task readiness: {error}")))?;
                        from = "ready".into();
                    }
                    let lease_until = Datetime::from(chrono::Utc::now() + chrono::Duration::seconds(lease_seconds as i64));
                    let mut updated_response = transaction.query(
                        "UPDATE $id SET state = 'running', lease_owner = $worker, lease_expires = $until, attempt += 1, started_at = time::now(), ended_at = NONE, error = NONE, cancel_requested = false, updated_at = time::now() WHERE owner_id = $owner AND state = $from AND attempt < max_attempts RETURN AFTER;"
                    ).bind(("id", value(candidate.id.clone())))
                        .bind(("worker", value(worker_id.clone())))
                        .bind(("until", value(lease_until)))
                        .bind(("owner", value(owner_id.clone())))
                        .bind(("from", value(from.clone())))
                        .await.map_err(|error| SurrealError::Query(format!("cannot claim task: {error}")))?
                        .check().map_err(|error| SurrealError::Query(format!("cannot claim task: {error}")))?;
                    let updated: Vec<TaskRecord> = updated_response.take(0).map_err(|error| SurrealError::Query(format!("cannot decode claimed task: {error}")))?;
                    let Some(task) = updated.into_iter().next() else { continue; };

                    for id in dispatch.fences {
                        let changed: Vec<Claimed> = super::task_dispatch::query(transaction,
                            "UPDATE $id SET updated_at = time::now() WHERE owner_id = $owner RETURN record_id;",
                            vec![("id", value(id)), ("owner", value(owner_id.clone()))],
                        ).await?;
                        if changed.is_empty() { return Err(SurrealError::Record("dispatch profile changed during admission".into())); }
                    }

                    if let Some(goal_id) = goal_budget_guard {
                        let mut guard = transaction.query(
                            "UPDATE $goal SET budget_dispatch_epoch = (budget_dispatch_epoch ?? 0) + 1 WHERE owner_id = $owner RETURN AFTER;"
                        ).bind(("goal", value(goal_id))).bind(("owner", value(owner_id.clone()))).await
                            .map_err(|error| SurrealError::Query(format!("cannot reserve goal execution budget: {error}")))?
                            .check().map_err(|error| SurrealError::Query(format!("cannot reserve goal execution budget: {error}")))?;
                        if guard.take::<Vec<GoalRecord>>(0)
                            .map_err(|error| SurrealError::Query(format!("cannot decode goal execution budget reservation: {error}")))?.is_empty() {
                            return Err(SurrealError::Record("goal budget reservation was rejected".into()));
                        }
                    }

                    let event_id = format!("task_event_{}", uuid::Uuid::now_v7());
                    let mut cursor_response = transaction.query("SELECT seq FROM task_event WHERE task_id = $task ORDER BY seq DESC LIMIT 1;")
                        .bind(("task", value(task.id.clone()))).await
                        .map_err(|error| SurrealError::Query(format!("cannot read task event cursor: {error}")))?
                        .check().map_err(|error| SurrealError::Query(format!("cannot read task event cursor: {error}")))?;
                    let prior: Vec<RunEventCursor> = cursor_response.take(0).map_err(|error| SurrealError::Query(format!("cannot decode task event cursor: {error}")))?;
                    let event = TaskEventRecord {
                        id: Self::id("task_event", &event_id), record_id: event_id.clone(), owner_id,
                        task_id: task.id.clone(), seq: prior.first().map_or(0, |event| event.seq + 1),
                        kind: "task.claimed".into(), from_state: Some(from), to_state: Some("running".into()),
                        worker_id: Some(worker_id), detail: serde_json::json!({"lease_expires_at": lease_until.to_string()}).to_string(),
                        created_at: Datetime::now(),
                    };
                    transaction.query("CREATE $id CONTENT $event;").bind(("id", value(event.id.clone())))
                        .bind(("event", value(event))).await
                        .map_err(|error| SurrealError::Query(format!("cannot journal task claim: {error}")))?
                        .check().map_err(|error| SurrealError::Query(format!("cannot journal task claim: {error}")))?;
                    return Ok(Some((task, lease_until)));
                }
                Ok(None)
            })
            }).await;
            match result {
                Ok(value) => return Ok(value),
                Err(error) if attempt < 3 && error.is_conflict() => {
                    tokio::time::sleep(std::time::Duration::from_millis(10_u64 << attempt)).await;
                    attempt += 1;
                }
                Err(error) if error.is_conflict() => {
                    return Err(SurrealError::Transaction(
                        "retry budget exhausted for task claim".into(),
                    ));
                }
                Err(error) => return Err(error),
            }
        }
    }

    pub async fn renew_task_lease_for_owner(
        &self,
        task_record_id: &str,
        owner_id: &str,
        worker_id: &str,
        lease_seconds: u64,
    ) -> SurrealResult<Option<Datetime>> {
        if !(5..=3600).contains(&lease_seconds) || worker_id.trim().is_empty() {
            return Err(SurrealError::Record(
                "invalid worker id or lease duration".into(),
            ));
        }
        let task_id = Self::id("task", task_record_id);
        let owner_id = owner_id.to_string();
        let worker_id = worker_id.to_string();
        // A concurrent completion of the same claim is a retryable write
        // conflict, not a lost lease.
        self.engine.transaction_with_retry(move || {
            let task_id = task_id.clone();
            let owner_id = owner_id.clone();
            let worker_id = worker_id.clone();
            move |transaction| {
            Box::pin(async move {
                let until = Datetime::from(chrono::Utc::now() + chrono::Duration::seconds(lease_seconds as i64));
                let mut response = transaction.query(
                    "UPDATE $id SET lease_expires = $until, updated_at = time::now() WHERE owner_id = $owner AND lease_owner = $worker AND state = 'running' AND cancel_requested = false AND lease_expires > time::now() RETURN AFTER;"
                ).bind(("id", value(task_id))).bind(("until", value(until)))
                    .bind(("owner", value(owner_id))).bind(("worker", value(worker_id)))
                    .await.map_err(|error| SurrealError::Query(format!("cannot renew task lease: {error}")))?
                    .check().map_err(|error| SurrealError::Query(format!("cannot renew task lease: {error}")))?;
                let updated: Vec<TaskRecord> = response.take(0).map_err(|error| SurrealError::Query(format!("cannot decode renewed task lease: {error}")))?;
                Ok((!updated.is_empty()).then_some(until))
            })
            }
        }).await
    }

    pub async fn recover_expired_task_leases_for_owner(
        &self,
        owner_id: &str,
    ) -> SurrealResult<usize> {
        if owner_id.trim().is_empty() {
            return Err(SurrealError::Record("owner id is required".into()));
        }
        let owner_id = owner_id.to_string();
        self.engine.transaction(move |transaction| {
            Box::pin(async move {
                let mut response = transaction.query("SELECT * FROM task WHERE owner_id = $owner AND state = 'running' AND (lease_expires = NONE OR lease_expires <= time::now());")
                    .bind(("owner", value(owner_id.clone()))).await
                    .map_err(|error| SurrealError::Query(format!("cannot find expired task leases: {error}")))?
                    .check().map_err(|error| SurrealError::Query(format!("cannot find expired task leases: {error}")))?;
                let expired: Vec<TaskRecord> = response.take(0).map_err(|error| SurrealError::Query(format!("cannot decode expired task leases: {error}")))?;
                let mut recovered = 0usize;
                for task in expired {
                    let from = phoenix_core::TaskState::parse(&task.state).ok_or_else(|| SurrealError::Record("invalid persisted task state".into()))?;
                    let next = if task.cancel_requested { phoenix_core::TaskState::Cancelled }
                        else if task.attempt < task.max_attempts { phoenix_core::TaskState::Retrying }
                        else { phoenix_core::TaskState::Failed };
                    from.transition_to(next).map_err(|error| SurrealError::Record(error.to_string()))?;
                    let previous_bot = task.assigned_bot.as_ref().map(crate::repositories::common::record_key_from_id);
                    let mut assignment_response = transaction.query("SELECT in.record_id AS swarm_id, assigned_bot FROM task_swarm WHERE out = $task AND in.owner_id = $owner ORDER BY assigned_at DESC LIMIT 1;")
                        .bind(("task", value(task.id.clone()))).bind(("owner", value(owner_id.clone()))).await
                        .map_err(|error| SurrealError::Query(format!("cannot resolve recovered task swarm: {error}")))?
                        .check().map_err(|error| SurrealError::Query(format!("cannot resolve recovered task swarm: {error}")))?;
                    let assignments: Vec<RecoverySwarmAssignment> = assignment_response.take(0).map_err(|error| SurrealError::Query(error.to_string()))?;
                    let assignment = assignments.first();
                    let mut replacement_bot = previous_bot.clone();
                    if next == phoenix_core::TaskState::Retrying {
                        if let Some(assignment) = assignment {
                            let swarm_record = Self::id("swarm", &assignment.swarm_id);
                            let mut members_response = transaction.query("SELECT out.record_id AS bot_id, role AS member_role, out.role AS bot_role, out.max_concurrency AS max_concurrency FROM swarm_member WHERE in = $swarm AND in.owner_id = $owner AND state = 'active' AND out.owner_id = $owner AND out.state IN ['active','sleeping'] AND out.paused_at = NONE;")
                                .bind(("swarm", value(swarm_record))).bind(("owner", value(owner_id.clone()))).await
                                .map_err(|error| SurrealError::Query(format!("cannot find recovery member bots: {error}")))?
                                .check().map_err(|error| SurrealError::Query(format!("cannot find recovery member bots: {error}")))?;
                            let members: Vec<RecoveryMemberBot> = members_response.take(0).map_err(|error| SurrealError::Query(error.to_string()))?;
                            let mut choices = Vec::<(bool, i64, String, RecordId)>::new();
                            for member in members {
                                if previous_bot.as_deref() == Some(member.bot_id.as_str()) { continue; }
                                let bot_record = Self::id("bot", &member.bot_id);
                                let mut load_response = transaction.query("SELECT count() AS total FROM task WHERE owner_id = $owner AND assigned_bot = $bot AND state = 'running' AND lease_expires > time::now() GROUP ALL;")
                                    .bind(("owner", value(owner_id.clone()))).bind(("bot", value(bot_record.clone()))).await
                                    .map_err(|error| SurrealError::Query(format!("cannot count replacement bot tasks: {error}")))?
                                    .check().map_err(|error| SurrealError::Query(format!("cannot count replacement bot tasks: {error}")))?;
                                let loads: Vec<Count> = load_response.take(0).map_err(|error| SurrealError::Query(error.to_string()))?;
                                let load = loads.first().map_or(0, |row| row.total);
                                if load >= member.max_concurrency.max(1) { continue; }
                                let effective_role = member.member_role.as_ref().or(member.bot_role.as_ref());
                                let role_mismatch = task.role.as_ref().is_some_and(|role| effective_role != Some(role));
                                choices.push((role_mismatch, load, member.bot_id, bot_record));
                            }
                            choices.sort_by(|left, right| left.0.cmp(&right.0).then(left.1.cmp(&right.1)).then(left.2.cmp(&right.2)));
                            replacement_bot = choices.first().map(|choice| choice.2.clone());
                        }
                    }
                    let replacement_record = replacement_bot.as_deref().map(|bot| Self::id("bot", bot));
                    let message = if task.cancel_requested { "cancelled by operator after worker lease expired" } else { "worker lease expired" };
                    transaction.query("UPDATE $id SET state = $state, assigned_bot = $replacement, error = $message, lease_owner = NONE, lease_expires = NONE, updated_at = time::now(), ended_at = IF $terminal THEN time::now() ELSE ended_at END WHERE owner_id = $owner AND state = 'running' AND (lease_expires = NONE OR lease_expires <= time::now());")
                        .bind(("id", value(task.id.clone()))).bind(("owner", value(owner_id.clone())))
                        .bind(("state", value(next.as_str()))).bind(("message", value(message)))
                        .bind(("replacement", crate::engine::optional(replacement_record.clone())))
                        .bind(("terminal", value(next.is_terminal()))).await
                        .map_err(|error| SurrealError::Query(format!("cannot recover expired task: {error}")))?
                        .check().map_err(|error| SurrealError::Query(format!("cannot recover expired task: {error}")))?;
                    if let Some(assignment) = assignment.filter(|_| next == phoenix_core::TaskState::Retrying) {
                        transaction.query("UPDATE task_swarm SET assigned_bot = $replacement, assigned_at = time::now() WHERE in = $swarm AND out = $task AND in.owner_id = $owner;")
                            .bind(("replacement", crate::engine::optional(replacement_record.clone())))
                            .bind(("swarm", value(Self::id("swarm", &assignment.swarm_id))))
                            .bind(("task", value(task.id.clone()))).bind(("owner", value(owner_id.clone()))).await
                            .map_err(|error| SurrealError::Query(format!("cannot update recovered swarm assignment: {error}")))?
                            .check().map_err(|error| SurrealError::Query(format!("cannot update recovered swarm assignment: {error}")))?;
                    }
                    let event_id = format!("task_event_{}", uuid::Uuid::now_v7());
                    let mut cursor = transaction.query("SELECT seq FROM task_event WHERE task_id = $task ORDER BY seq DESC LIMIT 1;")
                        .bind(("task", value(task.id.clone()))).await
                        .map_err(|error| SurrealError::Query(format!("cannot read task event cursor: {error}")))?
                        .check().map_err(|error| SurrealError::Query(format!("cannot read task event cursor: {error}")))?;
                    let prior: Vec<RunEventCursor> = cursor.take(0).map_err(|error| SurrealError::Query(format!("cannot decode task event cursor: {error}")))?;
                    let event = TaskEventRecord {
                        id: Self::id("task_event", &event_id), record_id: event_id, owner_id: owner_id.clone(), task_id: task.id.clone(),
                        seq: prior.first().map_or(0, |event| event.seq + 1), kind: "task.lease_reclaimed".into(),
                        from_state: Some(from.as_str().into()), to_state: Some(next.as_str().into()), worker_id: None,
                        detail: serde_json::json!({"attempt":task.attempt,"max_attempts":task.max_attempts,"cancel_requested":task.cancel_requested,"reclaimed_by":"recovery","from_bot":previous_bot,"to_bot":replacement_bot,"worker_reassigned":previous_bot != replacement_bot}).to_string(),
                        created_at: Datetime::now(),
                    };
                    transaction.query("CREATE $id CONTENT $event;").bind(("id", value(event.id.clone()))).bind(("event", value(event))).await
                        .map_err(|error| SurrealError::Query(format!("cannot journal lease recovery: {error}")))?
                        .check().map_err(|error| SurrealError::Query(format!("cannot journal lease recovery: {error}")))?;
                    if previous_bot != replacement_bot {
                        if let Some(assignment) = assignment {
                            let recovery_event_id = uuid::Uuid::now_v7().to_string();
                            let mut updated_swarm = transaction.query("UPDATE $swarm SET event_seq = event_seq + 1, updated_at = time::now() WHERE owner_id = $owner RETURN AFTER;")
                                .bind(("swarm", value(Self::id("swarm", &assignment.swarm_id)))).bind(("owner", value(owner_id.clone()))).await
                                .map_err(|error| SurrealError::Query(format!("cannot advance recovery swarm event sequence: {error}")))?
                                .check().map_err(|error| SurrealError::Query(format!("cannot advance recovery swarm event sequence: {error}")))?;
                            let updated_rows: Vec<SwarmRecord> = updated_swarm.take(0).map_err(|error| SurrealError::Query(error.to_string()))?;
                            if let Some(swarm_row) = updated_rows.first() {
                                let payload = serde_json::json!({"task_id":task.record_id,"from_bot":previous_bot,"to_bot":replacement_bot,"reason":"worker lease expired","attempt":task.attempt,"max_attempts":task.max_attempts}).to_string();
                                let mut event = surrealdb::types::Object::new();
                                event.insert("record_id", value(recovery_event_id.clone())); event.insert("owner_id", value(owner_id.clone()));
                                event.insert("entity_kind", value("swarm")); event.insert("entity_id", value(assignment.swarm_id.clone()));
                                event.insert("seq", value(swarm_row.event_seq)); event.insert("kind", value("task.worker_reassigned"));
                                event.insert("from_state", value(from.as_str())); event.insert("to_state", value(next.as_str()));
                                event.insert("actor", value("lease_recovery")); event.insert("message", value("worker lease expired"));
                                event.insert("payload", value(payload)); event.insert("created_at", value(Datetime::now()));
                                transaction.query("CREATE $id CONTENT $event;").bind(("id", value(Self::id("workforce_event", &recovery_event_id)))).bind(("event", surrealdb::types::Value::from(event))).await
                                    .map_err(|error| SurrealError::Query(format!("cannot journal worker replacement: {error}")))?
                                    .check().map_err(|error| SurrealError::Query(format!("cannot journal worker replacement: {error}")))?;
                            }
                        }
                    }
                    recovered += 1;
                }
                Ok(recovered)
            })
        }).await
    }

    pub async fn fail_task_claim_for_owner(
        &self,
        task_record_id: &str,
        owner_id: &str,
        worker_id: &str,
        reason: &str,
    ) -> SurrealResult<Option<String>> {
        if reason.trim().is_empty() || reason.len() > 4096 || worker_id.trim().is_empty() {
            return Err(SurrealError::Record(
                "failure reason and worker id must be valid".into(),
            ));
        }
        let task_id = Self::id("task", task_record_id);
        let owner_id = owner_id.to_string();
        let worker_id = worker_id.to_string();
        let reason = reason.to_string();
        // A heartbeat renewal can commit while this transaction reads and
        // writes the same task row; a retryable write conflict must not be
        // reported as a failed attempt.
        self.engine.transaction_with_retry(move || {
            let task_id = task_id.clone();
            let owner_id = owner_id.clone();
            let worker_id = worker_id.clone();
            let reason = reason.clone();
            move |transaction| {
            Box::pin(async move {
                let mut response = transaction.query(
                    "SELECT * FROM $id WHERE owner_id = $owner AND lease_owner = $worker AND state = 'running' AND cancel_requested = false AND lease_expires > time::now();"
                ).bind(("id", value(task_id.clone()))).bind(("owner", value(owner_id.clone())))
                    .bind(("worker", value(worker_id.clone()))).await
                    .map_err(|error| SurrealError::Query(format!("cannot verify task lease: {error}")))?
                    .check().map_err(|error| SurrealError::Query(format!("cannot verify task lease: {error}")))?;
                let rows: Vec<TaskRecord> = response.take(0).map_err(|error| SurrealError::Query(format!("cannot decode claimed task: {error}")))?;
                let Some(task) = rows.into_iter().next() else { return Err(SurrealError::Record("task lease is stale or owned by another worker".into())); };
                let from = phoenix_core::TaskState::parse(&task.state).ok_or_else(|| SurrealError::Record("invalid persisted task state".into()))?;
                let next = if task.attempt < task.max_attempts { phoenix_core::TaskState::Retrying } else { phoenix_core::TaskState::Failed };
                from.transition_to(next).map_err(|error| SurrealError::Record(error.to_string()))?;
                transaction.query("UPDATE $id SET state = $state, error = $reason, lease_owner = NONE, lease_expires = NONE, updated_at = time::now(), ended_at = IF $state = 'failed' THEN time::now() ELSE ended_at END WHERE owner_id = $owner AND lease_owner = $worker;")
                    .bind(("id", value(task_id.clone()))).bind(("state", value(next.as_str())))
                    .bind(("reason", value(reason.clone()))).bind(("owner", value(owner_id.clone())))
                    .bind(("worker", value(worker_id.clone()))).await
                    .map_err(|error| SurrealError::Query(format!("cannot persist failed task attempt: {error}")))?
                    .check().map_err(|error| SurrealError::Query(format!("cannot persist failed task attempt: {error}")))?;
                let event_id = format!("task_event_{}", uuid::Uuid::now_v7());
                let mut cursor = transaction.query("SELECT seq FROM task_event WHERE task_id = $task ORDER BY seq DESC LIMIT 1;")
                    .bind(("task", value(task_id.clone()))).await
                    .map_err(|error| SurrealError::Query(format!("cannot read task event cursor: {error}")))?
                    .check().map_err(|error| SurrealError::Query(format!("cannot read task event cursor: {error}")))?;
                let prior: Vec<RunEventCursor> = cursor.take(0).map_err(|error| SurrealError::Query(format!("cannot decode task event cursor: {error}")))?;
                let event = TaskEventRecord {
                    id: Self::id("task_event", &event_id), record_id: event_id, owner_id,
                    task_id, seq: prior.first().map_or(0, |event| event.seq + 1),
                    kind: "task.attempt_failed".into(), from_state: Some(from.as_str().into()), to_state: Some(next.as_str().into()),
                    worker_id: Some(worker_id), detail: serde_json::json!({"reason": reason, "attempt": task.attempt, "max_attempts": task.max_attempts}).to_string(), created_at: Datetime::now(),
                };
                transaction.query("CREATE $id CONTENT $event;").bind(("id", value(event.id.clone()))).bind(("event", value(event)))
                    .await.map_err(|error| SurrealError::Query(format!("cannot journal failed task attempt: {error}")))?
                    .check().map_err(|error| SurrealError::Query(format!("cannot journal failed task attempt: {error}")))?;
                Ok(Some(next.as_str().to_string()))
            })
            }
        }).await
    }

    /// Return an owned lease to the queue without a terminal outcome.
    ///
    /// The attempt counter is deliberately not decremented: it is the fence,
    /// and a released attempt must never be reusable. A pending cancellation
    /// request settles the task as cancelled instead of making it claimable
    /// again.
    pub async fn release_task_claim_for_owner(
        &self,
        task_record_id: &str,
        owner_id: &str,
        worker_id: &str,
    ) -> SurrealResult<()> {
        if worker_id.trim().is_empty() || worker_id.len() > 128 {
            return Err(SurrealError::Record("worker id is required".into()));
        }
        let task_id = Self::id("task", task_record_id);
        let owner_id = owner_id.to_string();
        let worker_id = worker_id.to_string();
        self.engine
            .transaction_with_retry(move || {
                let task_id = task_id.clone();
                let owner_id = owner_id.clone();
                let worker_id = worker_id.clone();
                move |transaction| {
                Box::pin(async move {
                    let mut response = transaction.query(
                        "SELECT * FROM $id WHERE owner_id = $owner AND lease_owner = $worker AND state = 'running';",
                    )
                    .bind(("id", value(task_id.clone())))
                    .bind(("owner", value(owner_id.clone())))
                    .bind(("worker", value(worker_id.clone())))
                    .await
                    .map_err(|error| SurrealError::Query(format!("cannot verify task lease: {error}")))?
                    .check()
                    .map_err(|error| SurrealError::Query(format!("cannot verify task lease: {error}")))?;
                    let rows: Vec<TaskRecord> = response.take(0).map_err(|error| {
                        SurrealError::Query(format!("cannot decode claimed task: {error}"))
                    })?;
                    let Some(task) = rows.into_iter().next() else {
                        return Err(SurrealError::Record(
                            "task lease is stale or owned by another worker".into(),
                        ));
                    };
                    let from = phoenix_core::TaskState::parse(&task.state)
                        .ok_or_else(|| SurrealError::Record("invalid persisted task state".into()))?;
                    let next = if task.cancel_requested {
                        phoenix_core::TaskState::Cancelled
                    } else {
                        phoenix_core::TaskState::Retrying
                    };
                    from.transition_to(next)
                        .map_err(|error| SurrealError::Record(error.to_string()))?;
                    let message = if task.cancel_requested {
                        "cancelled by operator"
                    } else {
                        "claim released by worker"
                    };
                    transaction.query(
                        "UPDATE $id SET state = $state, lease_owner = NONE, lease_expires = NONE, error = $message, updated_at = time::now(), ended_at = IF $state = 'cancelled' THEN time::now() ELSE ended_at END WHERE owner_id = $owner AND lease_owner = $worker;",
                    )
                    .bind(("id", value(task_id.clone())))
                    .bind(("state", value(next.as_str())))
                    .bind(("message", value(message)))
                    .bind(("owner", value(owner_id.clone())))
                    .bind(("worker", value(worker_id.clone())))
                    .await
                    .map_err(|error| SurrealError::Query(format!("cannot release task claim: {error}")))?
                    .check()
                    .map_err(|error| SurrealError::Query(format!("cannot release task claim: {error}")))?;
                    let event_id = format!("task_event_{}", uuid::Uuid::now_v7());
                    let mut cursor = transaction
                        .query("SELECT seq FROM task_event WHERE task_id = $task ORDER BY seq DESC LIMIT 1;")
                        .bind(("task", value(task_id.clone())))
                        .await
                        .map_err(|error| SurrealError::Query(format!("cannot read task event cursor: {error}")))?
                        .check()
                        .map_err(|error| SurrealError::Query(format!("cannot read task event cursor: {error}")))?;
                    let prior: Vec<RunEventCursor> = cursor.take(0).map_err(|error| {
                        SurrealError::Query(format!("cannot decode task event cursor: {error}"))
                    })?;
                    let event = TaskEventRecord {
                        id: Self::id("task_event", &event_id),
                        record_id: event_id,
                        owner_id,
                        task_id,
                        seq: prior.first().map_or(0, |event| event.seq + 1),
                        kind: if next == phoenix_core::TaskState::Cancelled {
                            "task.cancelled".into()
                        } else {
                            "task.released".into()
                        },
                        from_state: Some(from.as_str().into()),
                        to_state: Some(next.as_str().into()),
                        worker_id: Some(worker_id),
                        detail: serde_json::json!({"attempt": task.attempt, "max_attempts": task.max_attempts}).to_string(),
                        created_at: Datetime::now(),
                    };
                    transaction
                        .query("CREATE $id CONTENT $event;")
                        .bind(("id", value(event.id.clone())))
                        .bind(("event", value(event)))
                        .await
                        .map_err(|error| SurrealError::Query(format!("cannot journal claim release: {error}")))?
                        .check()
                        .map_err(|error| SurrealError::Query(format!("cannot journal claim release: {error}")))?;
                    Ok(())
                })
                }
            })
            .await
    }

    pub async fn park_task_claim_for_verification_for_owner(
        &self,
        task_record_id: &str,
        owner_id: &str,
        worker_id: &str,
        result: &str,
        report: &serde_json::Value,
    ) -> SurrealResult<()> {
        let report_json = serde_json::to_string(report)
            .map_err(|error| SurrealError::Record(error.to_string()))?;
        if worker_id.trim().is_empty()
            || result.trim().is_empty()
            || result.len() > 64 * 1024
            || report.is_null()
            || report_json.len() > 16 * 1024
        {
            return Err(SurrealError::Record(
                "worker, result, or verification report is invalid".into(),
            ));
        }
        let task_id = Self::id("task", task_record_id);
        let owner_id = owner_id.to_string();
        let worker_id = worker_id.to_string();
        let result = result.to_string();
        let report = report.clone();
        // A heartbeat renewal can commit while this transaction reads and
        // writes the same task row; a retryable write conflict must not be
        // reported as a failed attempt.
        self.engine.transaction_with_retry(move || {
            let task_id = task_id.clone();
            let owner_id = owner_id.clone();
            let worker_id = worker_id.clone();
            let result = result.clone();
            let report = report.clone();
            move |transaction| {
            Box::pin(async move {
                let mut response = transaction.query("SELECT * FROM $id WHERE owner_id = $owner AND lease_owner = $worker AND state = 'running' AND cancel_requested = false AND lease_expires > time::now();")
                    .bind(("id", value(task_id.clone()))).bind(("owner", value(owner_id.clone()))).bind(("worker", value(worker_id.clone()))).await
                    .map_err(|error| SurrealError::Query(format!("cannot verify task lease for verification: {error}")))?
                    .check().map_err(|error| SurrealError::Query(format!("cannot verify task lease for verification: {error}")))?;
                let rows: Vec<TaskRecord> = response.take(0).map_err(|error| SurrealError::Query(format!("cannot decode task for verification: {error}")))?;
                let Some(task) = rows.into_iter().next() else { return Err(SurrealError::Record("task lease is stale or owned by another worker".into())); };
                let from = phoenix_core::TaskState::parse(&task.state).ok_or_else(|| SurrealError::Record("invalid persisted task state".into()))?;
                let next = from.transition_to(phoenix_core::TaskState::Verifying).map_err(|error| SurrealError::Record(error.to_string()))?;
                transaction.query("UPDATE $id SET state = 'verifying', result = $result, error = NONE, lease_owner = NONE, lease_expires = NONE, updated_at = time::now() WHERE owner_id = $owner AND lease_owner = $worker;")
                    .bind(("id", value(task_id.clone()))).bind(("result", value(result.clone()))).bind(("owner", value(owner_id.clone()))).bind(("worker", value(worker_id.clone()))).await
                    .map_err(|error| SurrealError::Query(format!("cannot park task for verification: {error}")))?
                    .check().map_err(|error| SurrealError::Query(format!("cannot park task for verification: {error}")))?;
                let event_id = format!("task_event_{}", uuid::Uuid::now_v7());
                let mut cursor = transaction.query("SELECT seq FROM task_event WHERE task_id = $task ORDER BY seq DESC LIMIT 1;")
                    .bind(("task", value(task_id.clone()))).await
                    .map_err(|error| SurrealError::Query(format!("cannot read task event cursor: {error}")))?
                    .check().map_err(|error| SurrealError::Query(format!("cannot read task event cursor: {error}")))?;
                let prior: Vec<RunEventCursor> = cursor.take(0).map_err(|error| SurrealError::Query(format!("cannot decode task event cursor: {error}")))?;
                let event = TaskEventRecord {
                    id: Self::id("task_event", &event_id), record_id: event_id, owner_id,
                    task_id, seq: prior.first().map_or(0, |event| event.seq + 1),
                    kind: "task.awaiting_verification".into(), from_state: Some(from.as_str().into()), to_state: Some(next.as_str().into()),
                    worker_id: Some(worker_id), detail: serde_json::json!({"result": result, "verification_report": report}).to_string(), created_at: Datetime::now(),
                };
                transaction.query("CREATE $id CONTENT $event;").bind(("id", value(event.id.clone()))).bind(("event", value(event))).await
                    .map_err(|error| SurrealError::Query(format!("cannot journal verification request: {error}")))?
                    .check().map_err(|error| SurrealError::Query(format!("cannot journal verification request: {error}")))?;
                Ok(())
            })
            }
        }).await
    }

    pub async fn complete_task_claim_for_owner(
        &self,
        task_record_id: &str,
        owner_id: &str,
        worker_id: &str,
        result: &str,
        evidence: &serde_json::Value,
    ) -> SurrealResult<()> {
        let evidence_json = serde_json::to_string(evidence)
            .map_err(|error| SurrealError::Record(error.to_string()))?;
        if worker_id.trim().is_empty()
            || result.trim().is_empty()
            || result.len() > 64 * 1024
            || evidence.is_null()
            || evidence_json.len() > 16 * 1024
        {
            return Err(SurrealError::Record(
                "worker, result, or verification evidence is invalid".into(),
            ));
        }
        let task_id = Self::id("task", task_record_id);
        let owner_id = owner_id.to_string();
        let worker_id = worker_id.to_string();
        let result = result.to_string();
        let evidence = evidence.clone();
        // A heartbeat renewal can commit while this transaction reads and
        // writes the same task row; a retryable write conflict must not be
        // reported as a failed attempt.
        self.engine.transaction_with_retry(move || {
            let task_id = task_id.clone();
            let owner_id = owner_id.clone();
            let worker_id = worker_id.clone();
            let result = result.clone();
            let evidence = evidence.clone();
            move |transaction| {
            Box::pin(async move {
                let mut response = transaction.query("SELECT * FROM $id WHERE owner_id = $owner AND lease_owner = $worker AND state = 'running' AND cancel_requested = false AND lease_expires > time::now();")
                    .bind(("id", value(task_id.clone()))).bind(("owner", value(owner_id.clone()))).bind(("worker", value(worker_id.clone()))).await
                    .map_err(|error| SurrealError::Query(format!("cannot verify task lease for completion: {error}")))?
                    .check().map_err(|error| SurrealError::Query(format!("cannot verify task lease for completion: {error}")))?;
                let rows: Vec<TaskRecord> = response.take(0).map_err(|error| SurrealError::Query(format!("cannot decode task for completion: {error}")))?;
                let Some(task) = rows.into_iter().next() else { return Err(SurrealError::Record("task lease is stale or owned by another worker".into())); };
                let from = phoenix_core::TaskState::parse(&task.state).ok_or_else(|| SurrealError::Record("invalid persisted task state".into()))?;
                let verifying = from.transition_to(phoenix_core::TaskState::Verifying).map_err(|error| SurrealError::Record(error.to_string()))?;
                let completed = verifying.transition_to(phoenix_core::TaskState::Completed).map_err(|error| SurrealError::Record(error.to_string()))?;
                transaction.query("UPDATE $id SET state = 'verifying', result = $result, error = NONE, updated_at = time::now() WHERE owner_id = $owner AND lease_owner = $worker;")
                    .bind(("id", value(task_id.clone()))).bind(("result", value(result.clone()))).bind(("owner", value(owner_id.clone()))).bind(("worker", value(worker_id.clone()))).await
                    .map_err(|error| SurrealError::Query(format!("cannot record verification state: {error}")))?
                    .check().map_err(|error| SurrealError::Query(format!("cannot record verification state: {error}")))?;
                let mut cursor = transaction.query("SELECT seq FROM task_event WHERE task_id = $task ORDER BY seq DESC LIMIT 1;")
                    .bind(("task", value(task_id.clone()))).await
                    .map_err(|error| SurrealError::Query(format!("cannot read task event cursor: {error}")))?
                    .check().map_err(|error| SurrealError::Query(format!("cannot read task event cursor: {error}")))?;
                let prior: Vec<RunEventCursor> = cursor.take(0).map_err(|error| SurrealError::Query(format!("cannot decode task event cursor: {error}")))?;
                let first_seq = prior.first().map_or(0, |event| event.seq + 1);
                let first_id = format!("task_event_{}", uuid::Uuid::now_v7());
                let first = TaskEventRecord { id: Self::id("task_event", &first_id), record_id: first_id, owner_id: owner_id.clone(), task_id: task_id.clone(), seq: first_seq, kind: "task.verifying".into(), from_state: Some(from.as_str().into()), to_state: Some(verifying.as_str().into()), worker_id: Some(worker_id.clone()), detail: serde_json::json!({"result": result}).to_string(), created_at: Datetime::now() };
                transaction.query("CREATE $id CONTENT $event;").bind(("id", value(first.id.clone()))).bind(("event", value(first))).await
                    .map_err(|error| SurrealError::Query(format!("cannot journal verification state: {error}")))?
                    .check().map_err(|error| SurrealError::Query(format!("cannot journal verification state: {error}")))?;
                transaction.query("UPDATE $id SET state = 'completed', lease_owner = NONE, lease_expires = NONE, updated_at = time::now(), ended_at = time::now() WHERE owner_id = $owner AND lease_owner = $worker;")
                    .bind(("id", value(task_id.clone()))).bind(("owner", value(owner_id.clone()))).bind(("worker", value(worker_id.clone()))).await
                    .map_err(|error| SurrealError::Query(format!("cannot complete verified task: {error}")))?
                    .check().map_err(|error| SurrealError::Query(format!("cannot complete verified task: {error}")))?;
                let second_id = format!("task_event_{}", uuid::Uuid::now_v7());
                let second = TaskEventRecord { id: Self::id("task_event", &second_id), record_id: second_id, owner_id, task_id, seq: first_seq + 1, kind: "task.completed".into(), from_state: Some(verifying.as_str().into()), to_state: Some(completed.as_str().into()), worker_id: Some(worker_id), detail: serde_json::json!({"result": result, "verification_evidence": evidence}).to_string(), created_at: Datetime::now() };
                transaction.query("CREATE $id CONTENT $event;").bind(("id", value(second.id.clone()))).bind(("event", value(second))).await
                    .map_err(|error| SurrealError::Query(format!("cannot journal task completion: {error}")))?
                    .check().map_err(|error| SurrealError::Query(format!("cannot journal task completion: {error}")))?;
                Ok(())
            })
            }
        }).await
    }

    pub async fn resolve_task_review_for_owner(
        &self,
        task_record_id: &str,
        owner_id: &str,
        decision: crate::TaskReviewDecision,
        reviewer: &str,
        reason: &str,
        evidence: &serde_json::Value,
    ) -> SurrealResult<phoenix_core::TaskState> {
        let reviewer = reviewer.trim();
        let reason = reason.trim();
        let evidence_json = serde_json::to_string(evidence)
            .map_err(|error| SurrealError::Record(error.to_string()))?;
        if reviewer.is_empty()
            || reviewer.len() > 128
            || reason.len() > 4096
            || (decision == crate::TaskReviewDecision::Reject && reason.is_empty())
            || evidence.is_null()
            || evidence_json.len() > 16 * 1024
        {
            return Err(SurrealError::Record(
                "reviewer, reason, or evidence is invalid".into(),
            ));
        }
        let task_id = Self::id("task", task_record_id);
        let owner_id = owner_id.to_string();
        let reviewer = reviewer.to_string();
        let reason = reason.to_string();
        let evidence = evidence.clone();
        self.engine.transaction(move |transaction| {
            Box::pin(async move {
                let mut response = transaction.query("SELECT * FROM $id WHERE owner_id = $owner AND state = 'verifying';")
                    .bind(("id", value(task_id.clone()))).bind(("owner", value(owner_id.clone()))).await
                    .map_err(|error| SurrealError::Query(format!("cannot read task for review: {error}")))?
                    .check().map_err(|error| SurrealError::Query(format!("cannot read task for review: {error}")))?;
                let rows: Vec<TaskRecord> = response.take(0).map_err(|error| SurrealError::Query(format!("cannot decode task for review: {error}")))?;
                let Some(task) = rows.into_iter().next() else { return Err(SurrealError::Record("task is not awaiting review for owner".into())); };
                let from = phoenix_core::TaskState::Verifying;
                let next = match decision {
                    crate::TaskReviewDecision::Accept => from.transition_to(phoenix_core::TaskState::Completed),
                    crate::TaskReviewDecision::Reject if task.cancel_requested => from.transition_to(phoenix_core::TaskState::Cancelled),
                    crate::TaskReviewDecision::Reject if task.attempt < task.max_attempts => from.transition_to(phoenix_core::TaskState::Retrying),
                    crate::TaskReviewDecision::Reject => from.transition_to(phoenix_core::TaskState::Failed),
                }.map_err(|error| SurrealError::Record(error.to_string()))?;
                let detail = serde_json::json!({"decision": decision.as_str(), "reviewer": reviewer, "reason": reason, "evidence": evidence}).to_string();
                transaction.query("UPDATE $id SET state = $state, error = $error, cancel_requested = false, updated_at = time::now(), ended_at = IF $state IN ['completed','failed','cancelled'] THEN time::now() ELSE ended_at END WHERE owner_id = $owner AND state = 'verifying';")
                    .bind(("id", value(task_id.clone()))).bind(("state", value(next.as_str()))).bind(("owner", value(owner_id.clone())))
                    .bind(("error", match next { phoenix_core::TaskState::Failed => value(reason.clone()), phoenix_core::TaskState::Retrying => value("review rejected; retry scheduled"), phoenix_core::TaskState::Cancelled => value("cancelled by reviewer"), _ => surrealdb::types::Value::None })).await
                    .map_err(|error| SurrealError::Query(format!("cannot resolve reviewed task: {error}")))?
                    .check().map_err(|error| SurrealError::Query(format!("cannot resolve reviewed task: {error}")))?;
                let mut cursor = transaction.query("SELECT seq FROM task_event WHERE task_id = $task ORDER BY seq DESC LIMIT 1;")
                    .bind(("task", value(task_id.clone()))).await
                    .map_err(|error| SurrealError::Query(format!("cannot read task event cursor: {error}")))?
                    .check().map_err(|error| SurrealError::Query(format!("cannot read task event cursor: {error}")))?;
                let prior: Vec<RunEventCursor> = cursor.take(0).map_err(|error| SurrealError::Query(format!("cannot decode task event cursor: {error}")))?;
                let event_id = format!("task_event_{}", uuid::Uuid::now_v7());
                let event = TaskEventRecord { id: Self::id("task_event", &event_id), record_id: event_id, owner_id, task_id: task_id.clone(), seq: prior.first().map_or(0, |event| event.seq + 1), kind: "task.review_resolved".into(), from_state: Some(from.as_str().into()), to_state: Some(next.as_str().into()), worker_id: Some(reviewer), detail, created_at: Datetime::now() };
                transaction.query("CREATE $id CONTENT $event;").bind(("id", value(event.id.clone()))).bind(("event", value(event))).await
                    .map_err(|error| SurrealError::Query(format!("cannot journal task review: {error}")))?
                    .check().map_err(|error| SurrealError::Query(format!("cannot journal task review: {error}")))?;
                Ok(next)
            })
        }).await
    }

    pub async fn request_task_cancellation_for_owner(
        &self,
        task_record_id: &str,
        owner_id: &str,
    ) -> SurrealResult<String> {
        let task_id = Self::id("task", task_record_id);
        let owner_id = owner_id.to_string();
        // A live worker renews its lease while the cascade reads the task
        // table, so a commit conflict is an expected transient outcome here.
        self.engine.transaction_with_retry(move || {
            let task_id = task_id.clone();
            let owner_id = owner_id.clone();
            move |transaction| {
            Box::pin(async move {
                let mut response = transaction.query("SELECT * FROM $id WHERE owner_id = $owner;")
                    .bind(("id", value(task_id.clone()))).bind(("owner", value(owner_id.clone()))).await
                    .map_err(|error| SurrealError::Query(format!("cannot read task for cancellation: {error}")))?
                    .check().map_err(|error| SurrealError::Query(format!("cannot read task for cancellation: {error}")))?;
                let rows: Vec<TaskRecord> = response.take(0).map_err(|error| SurrealError::Query(format!("cannot decode task for cancellation: {error}")))?;
                let Some(task) = rows.into_iter().next() else { return Err(SurrealError::Record("task does not exist for owner".into())); };
                let current = phoenix_core::TaskState::parse(&task.state).ok_or_else(|| SurrealError::Record("invalid persisted task state".into()))?;
                if current == phoenix_core::TaskState::Cancelled { return Ok("already_cancelled".into()); }
                if current.is_terminal() { return Err(SurrealError::Record("cannot cancel a terminal task".into())); }
                if task.cancel_requested { return Ok("requested".into()); }
                let (next, status, event_kind, detail) = if current == phoenix_core::TaskState::Running {
                    (current, "requested", "task.cancel_requested", serde_json::json!({"status":"requested"}))
                } else {
                    (current.transition_to(phoenix_core::TaskState::Cancelled).map_err(|error| SurrealError::Record(error.to_string()))?, "cancelled", "task.cancelled", serde_json::json!({"status":"cancelled_before_execution"}))
                };
                transaction.query("UPDATE $id SET state = $state, cancel_requested = true, error = IF $state = 'cancelled' THEN 'cancelled by operator' ELSE error END, lease_owner = IF $state = 'cancelled' THEN NONE ELSE lease_owner END, lease_expires = IF $state = 'cancelled' THEN NONE ELSE lease_expires END, updated_at = time::now(), ended_at = IF $state = 'cancelled' THEN time::now() ELSE ended_at END WHERE owner_id = $owner;")
                    .bind(("id", value(task_id.clone()))).bind(("owner", value(owner_id.clone()))).bind(("state", value(next.as_str()))).await
                    .map_err(|error| SurrealError::Query(format!("cannot persist task cancellation: {error}")))?
                    .check().map_err(|error| SurrealError::Query(format!("cannot persist task cancellation: {error}")))?;
                // A cancelled parent must not leave claimable descendants.
                // Running children keep their lease but get a cancellation
                // request so the fenced worker poll settles them; every other
                // non-terminal child transitions to cancelled now. The walk is
                // bounded in depth and total rows so a corrupt cycle cannot
                // spin, and compare-and-set updates never clobber a worker
                // that moved the row concurrently.
                const CASCADE_MAX_DEPTH: usize = 64;
                const CASCADE_MAX_TASKS: usize = 10_000;
                let mut frontier = vec![task.id.clone()];
                let mut seen = vec![task.record_id.clone()];
                let mut visited = 0usize;
                for _depth in 0..CASCADE_MAX_DEPTH {
                    if frontier.is_empty() || visited >= CASCADE_MAX_TASKS { break; }
                    let mut children_response = transaction.query(
                        "SELECT * FROM task WHERE owner_id = $owner AND parent_id IN $parents;",
                    )
                    .bind(("owner", value(owner_id.clone())))
                    .bind(("parents", value(frontier.clone())))
                    .await
                    .map_err(|error| SurrealError::Query(format!("cannot read task descendants: {error}")))?
                    .check()
                    .map_err(|error| SurrealError::Query(format!("cannot read task descendants: {error}")))?;
                    let children: Vec<TaskRecord> = children_response.take(0).map_err(|error| {
                        SurrealError::Query(format!("cannot decode task descendants: {error}"))
                    })?;
                    let mut next_frontier = Vec::new();
                    for child in children {
                        if visited >= CASCADE_MAX_TASKS { break; }
                        if seen.iter().any(|id| id == &child.record_id) { continue; }
                        seen.push(child.record_id.clone());
                        next_frontier.push(child.id.clone());
                        visited = visited.saturating_add(1);
                        let from = phoenix_core::TaskState::parse(&child.state)
                            .ok_or_else(|| SurrealError::Record("invalid persisted task state".into()))?;
                        if from.is_terminal() { continue; }
                        let (to, kind, status) = if from == phoenix_core::TaskState::Running {
                            (from, "task.cancel_requested", "requested")
                        } else {
                            (
                                from.transition_to(phoenix_core::TaskState::Cancelled)
                                    .map_err(|error| SurrealError::Record(error.to_string()))?,
                                "task.cancelled",
                                "cancelled_by_parent",
                            )
                        };
                        transaction.query(
                            "UPDATE $id SET state = $state, cancel_requested = true, error = IF $state = 'cancelled' THEN 'cancelled by parent task' ELSE error END, lease_owner = IF $state = 'cancelled' THEN NONE ELSE lease_owner END, lease_expires = IF $state = 'cancelled' THEN NONE ELSE lease_expires END, updated_at = time::now(), ended_at = IF $state = 'cancelled' THEN time::now() ELSE ended_at END WHERE owner_id = $owner AND state = $from;",
                        )
                        .bind(("id", value(child.id.clone())))
                        .bind(("state", value(to.as_str())))
                        .bind(("owner", value(owner_id.clone())))
                        .bind(("from", value(from.as_str())))
                        .await
                        .map_err(|error| SurrealError::Query(format!("cannot cascade task cancellation: {error}")))?
                        .check()
                        .map_err(|error| SurrealError::Query(format!("cannot cascade task cancellation: {error}")))?;
                        let cascade_event_id = format!("task_event_{}", uuid::Uuid::now_v7());
                        let mut cascade_cursor = transaction.query("SELECT seq FROM task_event WHERE task_id = $task ORDER BY seq DESC LIMIT 1;")
                            .bind(("task", value(child.id.clone()))).await
                            .map_err(|error| SurrealError::Query(format!("cannot read task event cursor: {error}")))?
                            .check().map_err(|error| SurrealError::Query(format!("cannot read task event cursor: {error}")))?;
                        let cascade_prior: Vec<RunEventCursor> = cascade_cursor.take(0).map_err(|error| SurrealError::Query(format!("cannot decode task event cursor: {error}")))?;
                        let cascade_event = TaskEventRecord {
                            id: Self::id("task_event", &cascade_event_id),
                            record_id: cascade_event_id,
                            owner_id: owner_id.clone(),
                            task_id: child.id.clone(),
                            seq: cascade_prior.first().map_or(0, |event| event.seq + 1),
                            kind: kind.into(),
                            from_state: Some(from.as_str().into()),
                            to_state: Some(to.as_str().into()),
                            worker_id: None,
                            detail: serde_json::json!({"status": status, "cascade_from": task.record_id}).to_string(),
                            created_at: Datetime::now(),
                        };
                        transaction.query("CREATE $id CONTENT $event;")
                            .bind(("id", value(cascade_event.id.clone())))
                            .bind(("event", value(cascade_event))).await
                            .map_err(|error| SurrealError::Query(format!("cannot journal cascaded task cancellation: {error}")))?
                            .check().map_err(|error| SurrealError::Query(format!("cannot journal cascaded task cancellation: {error}")))?;
                    }
                    frontier = next_frontier;
                }
                let event_id = format!("task_event_{}", uuid::Uuid::now_v7());
                let mut cursor = transaction.query("SELECT seq FROM task_event WHERE task_id = $task ORDER BY seq DESC LIMIT 1;")
                    .bind(("task", value(task_id.clone()))).await
                    .map_err(|error| SurrealError::Query(format!("cannot read task event cursor: {error}")))?
                    .check().map_err(|error| SurrealError::Query(format!("cannot read task event cursor: {error}")))?;
                let prior: Vec<RunEventCursor> = cursor.take(0).map_err(|error| SurrealError::Query(format!("cannot decode task event cursor: {error}")))?;
                let event = TaskEventRecord { id: Self::id("task_event", &event_id), record_id: event_id, owner_id, task_id, seq: prior.first().map_or(0, |event| event.seq + 1), kind: event_kind.into(), from_state: Some(current.as_str().into()), to_state: Some(next.as_str().into()), worker_id: None, detail: detail.to_string(), created_at: Datetime::now() };
                transaction.query("CREATE $id CONTENT $event;").bind(("id", value(event.id.clone()))).bind(("event", value(event))).await
                    .map_err(|error| SurrealError::Query(format!("cannot journal task cancellation: {error}")))?
                    .check().map_err(|error| SurrealError::Query(format!("cannot journal task cancellation: {error}")))?;
                Ok(status.into())
            })
            }
        }).await
    }

    pub async fn task_cancellation_requested_for_owner(
        &self,
        task_record_id: &str,
        owner_id: &str,
        worker_id: &str,
        attempt: i64,
    ) -> SurrealResult<bool> {
        let rows: Vec<TaskRecord> = self.engine.query_with(
            "SELECT * FROM task WHERE record_id = $id AND owner_id = $owner AND state = 'running' AND lease_owner = $worker AND attempt = $attempt LIMIT 1;",
            vec![("id", value(task_record_id)), ("owner", value(owner_id)), ("worker", value(worker_id)), ("attempt", value(attempt))],
        ).await?;
        Ok(rows.first().is_some_and(|task| task.cancel_requested))
    }

    pub async fn finish_task_cancellation_for_owner(
        &self,
        task_record_id: &str,
        owner_id: &str,
        worker_id: &str,
        attempt: i64,
    ) -> SurrealResult<()> {
        let task_id = Self::id("task", task_record_id);
        let owner_id = owner_id.to_string();
        let worker_id = worker_id.to_string();
        self.engine.transaction(move |transaction| Box::pin(async move {
            let mut response = transaction.query("SELECT * FROM $id WHERE owner_id = $owner AND state = 'running' AND lease_owner = $worker AND attempt = $attempt AND cancel_requested = true;")
                .bind(("id", value(task_id.clone()))).bind(("owner", value(owner_id.clone()))).bind(("worker", value(worker_id.clone()))).bind(("attempt", value(attempt))).await
                .map_err(|error| SurrealError::Query(format!("cannot check task cancellation fence: {error}")))?
                .check().map_err(|error| SurrealError::Query(format!("cannot check task cancellation fence: {error}")))?;
            let rows: Vec<TaskRecord> = response.take(0).map_err(|error| SurrealError::Query(format!("cannot decode task cancellation fence: {error}")))?;
            let Some(task) = rows.into_iter().next() else { return Err(SurrealError::Record("task cancellation is stale or owned by another worker".into())); };
            let from = phoenix_core::TaskState::Running;
            let next = from.transition_to(phoenix_core::TaskState::Cancelled).map_err(|error| SurrealError::Record(error.to_string()))?;
            transaction.query("UPDATE $id SET state = 'cancelled', error = 'cancelled by operator', lease_owner = NONE, lease_expires = NONE, updated_at = time::now(), ended_at = time::now() WHERE owner_id = $owner AND lease_owner = $worker AND attempt = $attempt AND cancel_requested = true;")
                .bind(("id", value(task_id.clone()))).bind(("owner", value(owner_id.clone()))).bind(("worker", value(worker_id.clone()))).bind(("attempt", value(attempt))).await
                .map_err(|error| SurrealError::Query(format!("cannot finalize task cancellation: {error}")))?
                .check().map_err(|error| SurrealError::Query(format!("cannot finalize task cancellation: {error}")))?;
            let event_id = format!("task_event_{}", uuid::Uuid::now_v7());
            let mut cursor = transaction.query("SELECT seq FROM task_event WHERE task_id = $task ORDER BY seq DESC LIMIT 1;").bind(("task", value(task_id.clone()))).await
                .map_err(|error| SurrealError::Query(format!("cannot read task event cursor: {error}")))?
                .check().map_err(|error| SurrealError::Query(format!("cannot read task event cursor: {error}")))?;
            let prior: Vec<RunEventCursor> = cursor.take(0).map_err(|error| SurrealError::Query(format!("cannot decode task event cursor: {error}")))?;
            let event = TaskEventRecord { id: Self::id("task_event", &event_id), record_id: event_id, owner_id, task_id: task.id, seq: prior.first().map_or(0, |event| event.seq + 1), kind: "task.cancelled".into(), from_state: Some(from.as_str().into()), to_state: Some(next.as_str().into()), worker_id: Some(worker_id), detail: serde_json::json!({"status":"executor_stopped"}).to_string(), created_at: Datetime::now() };
            transaction.query("CREATE $id CONTENT $event;").bind(("id", value(event.id.clone()))).bind(("event", value(event))).await
                .map_err(|error| SurrealError::Query(format!("cannot journal task cancellation: {error}")))?
                .check().map_err(|error| SurrealError::Query(format!("cannot journal task cancellation: {error}")))?;
            Ok(())
        })).await
    }

    pub async fn create_thread(&self, thread: &ThreadRecord) -> SurrealResult<()> {
        let id = Self::id("thread", &thread.record_id);
        let mut body = thread.clone();
        body.id = id.clone();
        self.upsert(id, body).await
    }

    /// Copy a forked thread and all its messages in ONE transaction.
    ///
    /// The origin thread is verified once for the owner instead of once per
    /// message, the messages are written with a single statement, and any
    /// failure leaves no half-copied fork behind. Returns `false` when the
    /// origin thread is missing or belongs to another owner.
    pub async fn fork_thread_with_messages(
        &self,
        fork: &ThreadRecord,
        messages: &[MessageRecord],
        owner_id: &str,
    ) -> SurrealResult<bool> {
        let fork = fork.clone();
        let messages: Vec<MessageRecord> = messages.to_vec();
        let owner_id = owner_id.to_string();
        let origin = fork.forked_from.as_deref().map(|id| Self::id("thread", id));
        self.engine
            .transaction_with_retry(move || {
                let fork = fork.clone();
                let messages = messages.clone();
                let owner_id = owner_id.clone();
                let origin = origin.clone();
                move |transaction| {
                    Box::pin(async move {
                        if let Some(origin) = &origin {
                            let mut response = transaction
                                .query("SELECT * FROM $origin WHERE owner_id = $owner LIMIT 1;")
                                .bind(("origin", value(origin.clone())))
                                .bind(("owner", value(owner_id.clone())))
                                .await
                                .map_err(|error| {
                                    SurrealError::Query(format!(
                                        "cannot verify fork origin: {error}"
                                    ))
                                })?
                                .check()
                                .map_err(|error| {
                                    SurrealError::Query(format!(
                                        "cannot verify fork origin: {error}"
                                    ))
                                })?;
                            let origins: Vec<ThreadRecord> = response.take(0).map_err(|error| {
                                SurrealError::Query(format!("cannot decode fork origin: {error}"))
                            })?;
                            if origins.is_empty() {
                                return Ok(false);
                            }
                        }
                        transaction
                            .query("CREATE $id CONTENT $thread;")
                            .bind(("id", value(fork.id.clone())))
                            .bind(("thread", value(fork)))
                            .await
                            .map_err(|error| {
                                SurrealError::Query(format!("cannot create fork thread: {error}"))
                            })?
                            .check()
                            .map_err(|error| {
                                SurrealError::Query(format!("cannot create fork thread: {error}"))
                            })?;
                        if !messages.is_empty() {
                            transaction
                                .query(
                                    "FOR $message IN $messages { CREATE $message.id CONTENT $message; };",
                                )
                                .bind(("messages", value(messages)))
                                .await
                                .map_err(|error| {
                                    SurrealError::Query(format!(
                                        "cannot copy fork messages: {error}"
                                    ))
                                })?
                                .check()
                                .map_err(|error| {
                                    SurrealError::Query(format!(
                                        "cannot copy fork messages: {error}"
                                    ))
                                })?;
                        }
                        Ok(true)
                    })
                }
            })
            .await
    }

    pub async fn get_thread(&self, record_id: &str) -> SurrealResult<Option<ThreadRecord>> {
        self.fetch(
            "SELECT * FROM $id",
            vec![("id", value(Self::id("thread", record_id)))],
        )
        .await
    }

    pub async fn get_thread_for_owner(
        &self,
        record_id: &str,
        owner_id: &str,
    ) -> SurrealResult<Option<ThreadRecord>> {
        self.fetch(
            "SELECT * FROM thread WHERE id = $id AND owner_id = $owner LIMIT 1;",
            vec![
                ("id", value(Self::id("thread", record_id))),
                ("owner", value(owner_id)),
            ],
        )
        .await
    }

    /// Opaque keyset cursor: the ordering tuple `(created_at, record_id)` of the
    /// last row of a page, joined by a unit separator that cannot appear in a
    /// record id or an RFC 3339 timestamp.
    const CURSOR_SEPARATOR: char = '\u{1f}';

    /// Rows per keyset page when a list method drains its whole result.
    const CORE_LIST_PAGE_SIZE: usize = 500;

    fn page_cursor(created_at: &Datetime, record_id: &str) -> String {
        format!("{created_at}{}{record_id}", Self::CURSOR_SEPARATOR)
    }

    fn parse_page_cursor(raw: &str) -> SurrealResult<(Datetime, String)> {
        let (created_at, record_id) = raw
            .split_once(Self::CURSOR_SEPARATOR)
            .ok_or_else(|| SurrealError::Record("invalid page cursor".to_owned()))?;
        let created_at = created_at.parse::<Datetime>().map_err(|error| {
            SurrealError::Record(format!("invalid page cursor timestamp: {error}"))
        })?;
        Ok((created_at, record_id.to_owned()))
    }

    pub async fn list_threads(
        &self,
        owner_id: &str,
        limit: usize,
    ) -> SurrealResult<Vec<ThreadRecord>> {
        let statement = format!(
            "SELECT {THREAD_LIST_FIELDS} FROM thread WHERE owner_id = $owner \
             ORDER BY created_at DESC, id DESC LIMIT $limit;"
        );
        self.engine
            .query_with(
                &statement,
                vec![("owner", value(owner_id)), ("limit", value(limit as i64))],
            )
            .await
    }

    /// One keyset page of threads, newest first.
    ///
    /// Same ordering tuple as the historical query, but the cursor makes each
    /// statement bounded instead of scanning with `START`.
    pub async fn list_threads_keyset(
        &self,
        owner_id: &str,
        cursor: Option<&str>,
        limit: usize,
    ) -> SurrealResult<Vec<ThreadRecord>> {
        let limit = limit.clamp(1, 500);
        let mut statement = String::from("SELECT * FROM thread WHERE owner_id = $owner");
        let mut bindings = vec![("owner", value(owner_id)), ("limit", value(limit as i64))];
        if let Some(cursor) = cursor {
            let (created_at, record_id) = Self::parse_page_cursor(cursor)?;
            // Same ordering tuple as ORDER BY: strictly after the cursor row.
            statement.push_str(
                " AND (created_at < $cursor_created OR \
                 (created_at = $cursor_created AND record_id < $cursor_id))",
            );
            bindings.push(("cursor_created", value(created_at)));
            bindings.push(("cursor_id", value(record_id)));
        }
        statement.push_str(" ORDER BY created_at DESC, record_id DESC LIMIT $limit;");
        self.engine.query_with(&statement, bindings).await
    }

    pub async fn list_threads_page(
        &self,
        owner_id: &str,
        offset: usize,
        limit: usize,
    ) -> SurrealResult<Vec<ThreadRecord>> {
        let limit = limit.clamp(1, 500);
        let mut skip = offset;
        let mut collected = Vec::with_capacity(limit);
        let mut cursor: Option<String> = None;
        loop {
            let page = self
                .list_threads_keyset(owner_id, cursor.as_deref(), limit)
                .await?;
            let exhausted = page.len() < limit;
            for row in page {
                cursor = Some(Self::page_cursor(&row.created_at, &row.record_id));
                if skip > 0 {
                    skip -= 1;
                    continue;
                }
                if collected.len() == limit {
                    return Ok(collected);
                }
                collected.push(row);
            }
            if exhausted || collected.len() == limit {
                return Ok(collected);
            }
        }
    }

    pub async fn delete_thread(&self, record_id: &str) -> SurrealResult<()> {
        self.engine
            .execute_with(
                "DELETE $id;",
                vec![("id", value(Self::id("thread", record_id)))],
            )
            .await
    }

    pub async fn delete_thread_for_owner(
        &self,
        record_id: &str,
        owner_id: &str,
    ) -> SurrealResult<bool> {
        let deleted = self
            .engine
            .query_with::<ThreadRecord>(
                "DELETE thread WHERE record_id = $id AND owner_id = $owner RETURN BEFORE;",
                vec![("id", value(record_id)), ("owner", value(owner_id))],
            )
            .await?;
        Ok(!deleted.is_empty())
    }

    pub async fn append_message(&self, message: &MessageRecord) -> SurrealResult<()> {
        let id = Self::id("message", &message.record_id);
        let mut body = message.clone();
        body.id = id.clone();
        self.upsert(id, body).await
    }

    pub async fn append_message_for_owner(
        &self,
        message: &MessageRecord,
        owner_id: &str,
    ) -> SurrealResult<bool> {
        let owner_id = owner_id.to_string();
        let message = message.clone();
        let mut body = message.clone();
        let id = Self::id("message", &message.record_id);
        body.id = id.clone();
        self.engine
            .transaction(move |transaction| {
                Box::pin(async move {
                    let mut response = transaction
                        .query("SELECT * FROM $id WHERE owner_id = $owner;")
                        .bind(("id", value(message.thread_id.clone())))
                        .bind(("owner", value(owner_id.clone())))
                        .await
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot verify thread owner: {error}"))
                        })?
                        .check()
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot verify thread owner: {error}"))
                        })?;
                    let threads: Vec<ThreadRecord> = response.take(0).map_err(|error| {
                        SurrealError::Query(format!("cannot read owner-bound thread: {error}"))
                    })?;
                    let Some(thread) = threads.into_iter().next() else {
                        return Ok(false);
                    };
                    if message.owner_id != thread.owner_id {
                        return Ok(false);
                    }

                    transaction
                        .query("UPSERT $id CONTENT $message;")
                        .bind(("id", value(id)))
                        .bind(("message", value(body)))
                        .await
                        .map_err(|error| {
                            SurrealError::Query(format!(
                                "cannot append owner-bound message: {error}"
                            ))
                        })?
                        .check()
                        .map_err(|error| {
                            SurrealError::Query(format!(
                                "cannot append owner-bound message: {error}"
                            ))
                        })?;
                    Ok(true)
                })
            })
            .await
    }

    pub async fn list_messages(
        &self,
        thread_id: &str,
        limit: usize,
    ) -> SurrealResult<Vec<MessageRecord>> {
        let statement = format!(
            "SELECT {MESSAGE_LIST_FIELDS} FROM message WHERE thread_id = $thread \
             ORDER BY created_at ASC LIMIT $limit;"
        );
        self.engine
            .query_with(
                &statement,
                vec![
                    ("thread", value(Self::id("thread", thread_id))),
                    ("limit", value(limit as i64)),
                ],
            )
            .await
    }

    pub async fn list_messages_for_owner(
        &self,
        thread_id: &str,
        owner_id: &str,
        limit: usize,
    ) -> SurrealResult<Vec<MessageRecord>> {
        let statement = format!(
            "SELECT {MESSAGE_LIST_FIELDS} FROM message WHERE thread_id = $thread AND owner_id = $owner \
             AND thread_id IN (SELECT VALUE id FROM thread WHERE record_id = $thread_id \
                               AND owner_id = $owner) \
             ORDER BY created_at ASC LIMIT $limit;"
        );
        self.engine
            .query_with(
                &statement,
                vec![
                    ("thread", value(Self::id("thread", thread_id))),
                    ("thread_id", value(thread_id)),
                    ("owner", value(owner_id)),
                    ("limit", value(limit as i64)),
                ],
            )
            .await
    }

    pub async fn list_recent_messages_for_owner(
        &self,
        thread_id: &str,
        owner_id: &str,
        limit: usize,
    ) -> SurrealResult<Vec<MessageRecord>> {
        let statement = format!(
            "SELECT {MESSAGE_LIST_FIELDS} FROM (SELECT {MESSAGE_LIST_FIELDS} FROM message WHERE thread_id = $thread AND owner_id = $owner AND thread_id IN (SELECT VALUE id FROM thread WHERE record_id = $thread_id AND owner_id = $owner) ORDER BY created_at DESC, record_id DESC LIMIT $limit) ORDER BY created_at ASC, record_id ASC;"
        );
        self.engine
            .query_with(
                &statement,
                vec![
                    ("thread", value(Self::id("thread", thread_id))),
                    ("thread_id", value(thread_id)),
                    ("owner", value(owner_id)),
                    ("limit", value(limit.clamp(1, 5000) as i64)),
                ],
            )
            .await
    }

    pub async fn list_run_messages_for_owner(
        &self,
        run_id: &str,
        owner_id: &str,
        limit: usize,
    ) -> SurrealResult<Vec<MessageRecord>> {
        let statement = format!(
            "SELECT {MESSAGE_LIST_FIELDS} FROM message WHERE run_id = $run AND owner_id = $owner \
             AND thread_id IN (SELECT VALUE thread_id FROM run \
                              WHERE record_id = $run_id AND owner_id = $owner) \
             ORDER BY created_at ASC LIMIT $limit;"
        );
        self.engine
            .query_with(
                &statement,
                vec![
                    ("run", value(Self::id("run", run_id))),
                    ("run_id", value(run_id)),
                    ("owner", value(owner_id)),
                    ("limit", value(limit.clamp(1, 5000) as i64)),
                ],
            )
            .await
    }

    pub async fn create_run_with_parent_for_owner(
        &self,
        record_id: &str,
        owner_id: &str,
        thread_id: &str,
        input: &str,
        parent_run_id: Option<&str>,
    ) -> SurrealResult<()> {
        let record_id = record_id.to_string();
        let owner_id = owner_id.to_string();
        let thread_record_id = thread_id.to_string();
        let input = input.to_string();
        let parent_record_id = parent_run_id.map(str::to_string);
        let run_key = Self::id("run", &record_id);
        let thread_key = Self::id("thread", &thread_record_id);
        let parent_key = parent_record_id.as_deref().map(|id| Self::id("run", id));
        let event_id = format!("event_{}", uuid::Uuid::now_v7());
        let event_key = Self::id("run_event", &event_id);

        self.engine
            .transaction(move |transaction| {
                Box::pin(async move {
                    let mut thread_response = transaction
                        .query("SELECT owner_id FROM $thread;")
                        .bind(("thread", value(thread_key.clone())))
                        .await
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot verify run thread owner: {error}"))
                        })?
                        .check()
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot verify run thread owner: {error}"))
                        })?;
                    let threads: Vec<RunOwner> = thread_response.take(0).map_err(|error| {
                        SurrealError::Query(format!("cannot decode run thread owner: {error}"))
                    })?;
                    if !threads
                        .first()
                        .is_some_and(|thread| thread.owner_id == owner_id)
                    {
                        return Err(SurrealError::Record(
                            "thread does not exist for run owner".into(),
                        ));
                    }

                    if let Some(parent_key) = parent_key.as_ref() {
                        let mut parent_response = transaction
                            .query("SELECT owner_id FROM $parent;")
                            .bind(("parent", value(parent_key.clone())))
                            .await
                            .map_err(|error| {
                                SurrealError::Query(format!(
                                    "cannot verify parent run owner: {error}"
                                ))
                            })?
                            .check()
                            .map_err(|error| {
                                SurrealError::Query(format!(
                                    "cannot verify parent run owner: {error}"
                                ))
                            })?;
                        let parents: Vec<RunOwner> = parent_response.take(0).map_err(|error| {
                            SurrealError::Query(format!("cannot decode parent run owner: {error}"))
                        })?;
                        if !parents
                            .first()
                            .is_some_and(|parent| parent.owner_id == owner_id)
                        {
                            return Err(SurrealError::Record(
                                "parent run does not exist for run owner".into(),
                            ));
                        }
                    }

                    let now = Datetime::now();
                    let run = RunRecord {
                        id: run_key.clone(),
                        record_id: record_id.clone(),
                        owner_id: owner_id.clone(),
                        thread_id: Some(thread_key.clone()),
                        goal_id: None,
                        parent_run_id: parent_key,
                        agent_id: None,
                        state: phoenix_core::RunState::Created.as_str().to_string(),
                        input: Some(input),
                        output: None,
                        error: None,
                        failure_class: None,
                        model: None,
                        created_at: now,
                        updated_at: None,
                        started_at: now,
                        ended_at: None,
                        finished_at: None,
                        steps: 0,
                        tokens_in: 0,
                        tokens_out: 0,
                        cost_micros: 0,
                        cancel_requested: false,
                        checkpoint: None,
                    };
                    transaction
                        .query("CREATE $id CONTENT $run;")
                        .bind(("id", value(run_key)))
                        .bind(("run", value(run)))
                        .await
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot create run: {error}"))
                        })?
                        .check()
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot create run: {error}"))
                        })?;

                    let event = RunEventRecord {
                        id: event_key.clone(),
                        record_id: event_id,
                        owner_id,
                        run_id: Self::id("run", &record_id),
                        seq: 0,
                        kind: "run.created".into(),
                        payload: Some(
                            serde_json::json!({
                                "severity": "info",
                                "message": "Run created",
                                "payload": {}
                            })
                            .to_string(),
                        ),
                        created_at: now,
                    };
                    transaction
                        .query("CREATE $id CONTENT $event;")
                        .bind(("id", value(event_key)))
                        .bind(("event", value(event)))
                        .await
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot create initial run event: {error}"))
                        })?
                        .check()
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot create initial run event: {error}"))
                        })?;
                    Ok(())
                })
            })
            .await
    }

    pub async fn start_run(&self, run: &RunRecord) -> SurrealResult<()> {
        let id = Self::id("run", &run.record_id);
        let mut body = run.clone();
        body.id = id.clone();
        self.upsert(id, body).await
    }

    pub async fn get_run(&self, record_id: &str) -> SurrealResult<Option<RunRecord>> {
        self.fetch(
            "SELECT * FROM $id",
            vec![("id", value(Self::id("run", record_id)))],
        )
        .await
    }

    pub async fn get_run_for_owner(
        &self,
        record_id: &str,
        owner_id: &str,
    ) -> SurrealResult<Option<RunRecord>> {
        self.fetch(
            "SELECT * FROM run WHERE id = $id AND owner_id = $owner LIMIT 1;",
            vec![
                ("id", value(Self::id("run", record_id))),
                ("owner", value(owner_id)),
            ],
        )
        .await
    }

    pub async fn recover_all_in_flight_runs(&self) -> SurrealResult<crate::RunRecoverySummary> {
        #[derive(Deserialize, SurrealValue)]
        struct RunOwnerId {
            owner_id: String,
        }
        let rows: Vec<RunOwnerId> = self
            .engine
            .query("SELECT owner_id FROM run WHERE state NOT IN ['completed','failed','cancelled','paused'];")
            .await?;
        let mut owners = rows
            .into_iter()
            .map(|row| row.owner_id)
            .collect::<std::collections::BTreeSet<_>>();
        let mut total = crate::RunRecoverySummary::default();
        for owner in std::mem::take(&mut owners) {
            let summary = self.recover_in_flight_runs_for_owner(&owner).await?;
            total.failed += summary.failed;
            total.cancelled += summary.cancelled;
            total.resumable += summary.resumable;
        }
        Ok(total)
    }

    /// Claims the executor lease for an in-flight run.
    ///
    /// The lease marks the process currently driving the run so the periodic
    /// recovery pass never settles a run whose executor is still alive (see
    /// `recover_in_flight_runs_for_owner`). Takeover is safe without reading
    /// the previous owner: the run state machine rejects `running -> running`,
    /// so only the process that transitioned the run into an active state can
    /// be executing it. A settled run is never claimable.
    pub async fn claim_run_lease_for_owner(
        &self,
        record_id: &str,
        owner_id: &str,
        lease_owner: &str,
        ttl: std::time::Duration,
    ) -> SurrealResult<bool> {
        #[derive(Deserialize, SurrealValue)]
        struct ClaimedLease {
            id: RecordId,
        }
        let rows: Vec<ClaimedLease> = self
            .engine
            .query_with(
                "UPDATE $id SET lease_owner = $lease, lease_expires = $until \
                 WHERE owner_id = $owner AND state NOT IN ['completed','failed','cancelled'] \
                 RETURN AFTER;",
                vec![
                    ("id", value(Self::id("run", record_id))),
                    ("owner", value(owner_id.to_string())),
                    ("lease", value(lease_owner.to_string())),
                    ("until", value(lease_expiry(ttl))),
                ],
            )
            .await
            .map_err(|error| SurrealError::Query(format!("cannot claim run lease: {error}")))?;
        Ok(!rows.is_empty())
    }

    /// Extends a lease this executor still holds. Returns `false` once the run
    /// settled or another executor took the lease over.
    pub async fn renew_run_lease_for_owner(
        &self,
        record_id: &str,
        owner_id: &str,
        lease_owner: &str,
        ttl: std::time::Duration,
    ) -> SurrealResult<bool> {
        #[derive(Deserialize, SurrealValue)]
        struct RenewedLease {
            id: RecordId,
        }
        let rows: Vec<RenewedLease> = self
            .engine
            .query_with(
                "UPDATE $id SET lease_expires = $until \
                 WHERE owner_id = $owner AND lease_owner = $lease \
                   AND state NOT IN ['completed','failed','cancelled'] \
                 RETURN AFTER;",
                vec![
                    ("id", value(Self::id("run", record_id))),
                    ("owner", value(owner_id.to_string())),
                    ("lease", value(lease_owner.to_string())),
                    ("until", value(lease_expiry(ttl))),
                ],
            )
            .await
            .map_err(|error| SurrealError::Query(format!("cannot renew run lease: {error}")))?;
        Ok(!rows.is_empty())
    }

    /// Clears the lease only while `lease_owner` still holds it, so a stale
    /// release can never erase a newer executor's lease.
    pub async fn release_run_lease_for_owner(
        &self,
        record_id: &str,
        owner_id: &str,
        lease_owner: &str,
    ) -> SurrealResult<()> {
        self.engine
            .query_with::<RunRecord>(
                "UPDATE $id SET lease_owner = NONE, lease_expires = NONE \
                 WHERE owner_id = $owner AND lease_owner = $lease RETURN NONE;",
                vec![
                    ("id", value(Self::id("run", record_id))),
                    ("owner", value(owner_id.to_string())),
                    ("lease", value(lease_owner.to_string())),
                ],
            )
            .await
            .map_err(|error| SurrealError::Query(format!("cannot release run lease: {error}")))?;
        Ok(())
    }

    pub async fn recover_in_flight_runs_for_owner(
        &self,
        owner_id: &str,
    ) -> SurrealResult<crate::RunRecoverySummary> {
        /// One classified candidate: the settled target is fixed before any
        /// write so that no run is judged against a half-updated chain.
        struct Decision {
            run: RunRecord,
            from: phoenix_core::RunState,
            target: phoenix_core::RunState,
            reason: &'static str,
            resumable: bool,
        }
        #[derive(Deserialize, SurrealValue)]
        struct RunCount {
            run_id: RecordId,
            total: i64,
        }
        #[derive(Deserialize, SurrealValue)]
        struct ThreadRunCount {
            thread_id: RecordId,
            run_id: RecordId,
            total: i64,
        }
        #[derive(Deserialize, SurrealValue)]
        struct RunSeq {
            run_id: RecordId,
            seq: i64,
        }

        let owner = owner_id.to_string();
        self.engine
            .transaction_with_retry(move || {
                let owner = owner.clone();
                move |transaction| {
                    Box::pin(async move {
                        let mut response = transaction
                            .query("SELECT * FROM run WHERE owner_id = $owner AND state NOT IN ['completed','failed','cancelled','paused'] ORDER BY created_at ASC;")
                            .bind(("owner", value(owner.clone())))
                            .await
                            .map_err(|error| SurrealError::Query(format!("cannot list interrupted runs: {error}")))?
                            .check()
                            .map_err(|error| SurrealError::Query(format!("cannot list interrupted runs: {error}")))?;
                        let runs: Vec<InterruptedRun> = response.take(0).map_err(|error| SurrealError::Query(format!("cannot decode interrupted runs: {error}")))?;
                        if runs.is_empty() {
                            return Ok(crate::RunRecoverySummary::default());
                        }
                        let run_ids: Vec<RecordId> = runs.iter().map(|run| run.id.clone()).collect();

                        // One aggregate per table for the whole run set instead
                        // of three queries per run.
                        let mut response = transaction
                            .query("SELECT run_id, count() AS total FROM approval WHERE owner_id = $owner AND run_id IN $runs AND state IN ['pending','approved'] GROUP BY run_id;")
                            .bind(("owner", value(owner.clone())))
                            .bind(("runs", value(run_ids.clone())))
                            .await
                            .map_err(|error| SurrealError::Query(format!("cannot re-read interrupted run: {error}")))?
                            .check()
                            .map_err(|error| SurrealError::Query(format!("cannot inspect interrupted run approvals: {error}")))?;
                        let blocked: Vec<RunCount> = response.take(0).map_err(|error| SurrealError::Query(format!("cannot decode interrupted run approvals: {error}")))?;

                        let mut thread_ids: Vec<RecordId> = Vec::new();
                        for run in &runs {
                            if !Self::recovery_candidate(run.state.as_str(), run.cancel_requested, &run.parent_run_id, &run.goal_id, &run.agent_id) {
                                continue;
                            }
                            if let Some(thread) = &run.thread_id {
                                if !thread_ids.contains(thread) {
                                    thread_ids.push(thread.clone());
                                }
                            }
                        }
                        let mut user_messages: Vec<ThreadRunCount> = Vec::new();
                        let mut task_links: Vec<RunCount> = Vec::new();
                        if !thread_ids.is_empty() {
                            let mut response = transaction
                                .query("SELECT thread_id, run_id, count() AS total FROM message WHERE owner_id = $owner AND thread_id IN $threads AND run_id IN $runs AND role = 'user' GROUP BY thread_id, run_id;")
                                .bind(("owner", value(owner.clone())))
                                .bind(("threads", value(thread_ids)))
                                .bind(("runs", value(run_ids.clone())))
                                .await
                                .map_err(|error| SurrealError::Query(format!("cannot inspect interrupted run transcript: {error}")))?
                                .check()
                                .map_err(|error| SurrealError::Query(format!("cannot inspect interrupted run transcript: {error}")))?;
                            user_messages = response.take(0).map_err(|error| SurrealError::Query(format!("cannot decode interrupted run transcript: {error}")))?;
                            let mut response = transaction
                                .query("SELECT out AS run_id, count() AS total FROM task_run WHERE owner_id = $owner AND out IN $runs GROUP BY out;")
                                .bind(("owner", value(owner.clone())))
                                .bind(("runs", value(run_ids.clone())))
                                .await
                                .map_err(|error| SurrealError::Query(format!("cannot inspect interrupted run task links: {error}")))?
                                .check()
                                .map_err(|error| SurrealError::Query(format!("cannot inspect interrupted run task links: {error}")))?;
                            task_links = response.take(0).map_err(|error| SurrealError::Query(format!("cannot decode interrupted run task links: {error}")))?;
                        }

                        let mut summary = crate::RunRecoverySummary::default();
                        let mut by_target: Vec<(&str, &str, Vec<RecordId>)> = Vec::new();
                        let mut recovered_events: Vec<(RecordId, serde_json::Value)> = Vec::new();
                        for run in runs {
                            if blocked.iter().any(|row| row.run_id == run.id) {
                                continue;
                            }
                            let state = phoenix_core::RunState::parse(&run.state)
                                .ok_or_else(|| SurrealError::Record(format!("invalid persisted run state: {}", run.state)))?;
                            let resumable = Self::recovery_candidate(run.state.as_str(), run.cancel_requested, &run.parent_run_id, &run.goal_id, &run.agent_id)
                                && run.thread_id.as_ref().is_some_and(|thread| {
                                    user_messages.iter().any(|row| &row.thread_id == thread && row.run_id == run.id && row.total > 0)
                                        && !task_links.iter().any(|row| row.run_id == run.id && row.total > 0)
                                });
                            let target = if resumable {
                                phoenix_core::RunState::Paused
                            } else if run.cancel_requested {
                                phoenix_core::RunState::Cancelled
                            } else {
                                phoenix_core::RunState::Failed
                            };
                            state.transition_to(target).map_err(|error| SurrealError::Record(error.to_string()))?;
                            let reason = if resumable {
                                "process stopped during a resumable root chat run"
                            } else if run.cancel_requested {
                                "cancellation was requested before the process stopped"
                            } else {
                                "process stopped while the run was in flight"
                            };
                            if target == phoenix_core::RunState::Paused { summary.resumable += 1; }
                            else if target == phoenix_core::RunState::Cancelled { summary.cancelled += 1; }
                            else { summary.failed += 1; }
                            if let Some(slot) = by_target.iter_mut().find(|(name, _, _)| *name == target.as_str()) {
                                slot.2.push(run.id.clone());
                            } else {
                                by_target.push((target.as_str(), reason, vec![run.id.clone()]));
                            }
                            recovered_events.push((run.id, serde_json::json!({
                                "from": state.as_str(),
                                "to": target.as_str(),
                                "reason": reason,
                                "resumable": resumable,
                                "run_id": run.record_id,
                            })));
                        }
                        let mut non_paused: Vec<RecordId> = Vec::new();
                        for (target, reason, ids) in &by_target {
                            if *target != "paused" {
                                non_paused.extend(ids.iter().cloned());
                            }
                            transaction
                                .query(
                                    "UPDATE run SET state = $target, updated_at = time::now(), \
                                     ended_at = IF $target = 'paused' THEN NONE ELSE time::now() END, \
                                     finished_at = IF $target = 'paused' THEN NONE ELSE time::now() END, \
                                     error = IF $target = 'paused' OR error != NONE THEN error ELSE $reason END, \
                                     checkpoint = IF $target = 'paused' THEN checkpoint ELSE NONE END \
                                     WHERE owner_id = $owner AND id IN $ids;",
                                )
                                .bind(("target", value((*target).to_string())))
                                .bind(("reason", value(reason.to_string())))
                                .bind(("owner", value(owner.clone())))
                                .bind(("ids", value(ids.clone())))
                                .await
                                .map_err(|error| SurrealError::Query(format!("cannot recover interrupted runs: {error}")))?
                                .check()
                                .map_err(|error| SurrealError::Query(format!("cannot recover interrupted runs: {error}")))?;
                        }
                        if !non_paused.is_empty() {
                            transaction
                                .query("UPDATE approval SET state = 'expired', arguments = NONE WHERE owner_id = $owner AND run_id IN $runs AND state IN ['pending','approved'] RETURN NONE;")
                                .bind(("owner", value(owner.clone())))
                                .bind(("runs", value(non_paused.clone())))
                                .await
                                .map_err(|error| SurrealError::Query(format!("cannot expire interrupted run approvals: {error}")))?
                                .check()
                                .map_err(|error| SurrealError::Query(format!("cannot expire interrupted run approvals: {error}")))?;
                            transaction
                                .query("UPDATE tool_invocation SET status = 'indeterminate', finished_at = time::now() WHERE owner_id = $owner AND run_id IN $runs AND status = 'pending' RETURN NONE;")
                                .bind(("owner", value(owner.clone())))
                                .bind(("runs", value(non_paused)))
                                .await
                                .map_err(|error| SurrealError::Query(format!("cannot reconcile interrupted tool intents: {error}")))?
                                .check()
                                .map_err(|error| SurrealError::Query(format!("cannot reconcile interrupted tool intents: {error}")))?;
                        }

                        // Journal events: one grouped cursor read plus one bulk
                        // create, keeping (run_id, seq) unique.
                        if !recovered_events.is_empty() {
                            let mut response = transaction
                                .query("SELECT run_id, math::max(seq) AS seq FROM run_event WHERE run_id IN $runs GROUP BY run_id;")
                                .bind(("runs", value(run_ids.clone())))
                                .await
                                .map_err(|error| SurrealError::Query(format!("cannot read run journal cursors: {error}")))?
                                .check()
                                .map_err(|error| SurrealError::Query(format!("cannot read run journal cursors: {error}")))?;
                            let cursors: Vec<RunSeq> = response.take(0).map_err(|error| SurrealError::Query(format!("cannot decode run journal cursors: {error}")))?;
                            let events: Vec<RunEventRecord> = recovered_events
                                .into_iter()
                                .map(|(run_id, payload)| {
                                    let seq = cursors
                                        .iter()
                                        .find(|row| row.run_id == run_id)
                                        .map_or(1, |row| row.seq + 1);
                                    let record_id = format!("event_{}", uuid::Uuid::now_v7());
                                    RunEventRecord {
                                        id: RecordId::new("run_event", record_id.clone()),
                                        record_id,
                                        owner_id: owner.clone(),
                                        run_id,
                                        seq,
                                        kind: "run.recovered".into(),
                                        payload: Some(payload.to_string()),
                                        created_at: Datetime::now(),
                                    }
                                })
                                .collect();
                            transaction
                                .query("FOR $event IN $events { CREATE $event.id CONTENT $event; };")
                                .bind(("events", value(events)))
                                .await
                                .map_err(|error| SurrealError::Query(format!("cannot append run journal events: {error}")))?
                                .check()
                                .map_err(|error| SurrealError::Query(format!("cannot append run journal events: {error}")))?;
                        }
                        Ok(summary)
                    })
                }
            })
            .await
    }

    /// A run is a recovery candidate when it is still running, not cancelled and
    /// has no parent run, goal or agent: only a plain root chat run can resume.
    fn recovery_candidate(
        state: &str,
        cancel_requested: bool,
        parent_run_id: &Option<RecordId>,
        goal_id: &Option<RecordId>,
        agent_id: &Option<String>,
    ) -> bool {
        phoenix_core::RunState::parse(state) == Some(phoenix_core::RunState::Running)
            && !cancel_requested
            && parent_run_id.is_none()
            && goal_id.is_none()
            && agent_id.is_none()
    }

    pub async fn transition_run_state_for_owner(
        &self,
        record_id: &str,
        owner_id: &str,
        next_state: &str,
        error: Option<&str>,
    ) -> SurrealResult<()> {
        let record_id = record_id.to_string();
        let owner_id = owner_id.to_string();
        let next_state = next_state.to_string();
        let error = error.map(str::to_string);
        if error.as_ref().is_some_and(|message| message.len() > 4096) {
            return Err(SurrealError::Record(
                "run error message exceeds 4096 bytes".into(),
            ));
        }
        let run_id = Self::id("run", &record_id);
        self.engine
            .transaction(move |transaction| {
                Box::pin(async move {
                    let mut response = transaction
                        .query("SELECT * FROM $id WHERE owner_id = $owner;")
                        .bind(("id", value(run_id.clone())))
                        .bind(("owner", value(owner_id.clone())))
                        .await
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot read run before transition: {error}"))
                        })?
                        .check()
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot read run before transition: {error}"))
                        })?;
                    let runs: Vec<RunRecord> = response.take(0).map_err(|error| {
                        SurrealError::Query(format!("cannot decode run before transition: {error}"))
                    })?;
                    let Some(current) = runs.into_iter().next() else {
                        return Err(SurrealError::Record("run does not exist for owner".into()));
                    };
                    let current_state = phoenix_core::RunState::parse(&current.state)
                        .ok_or_else(|| SurrealError::Record("invalid persisted run state".into()))?;
                    let target_state = phoenix_core::RunState::parse(&next_state)
                        .ok_or_else(|| SurrealError::Record("invalid target run state".into()))?;
                    current_state.transition_to(target_state).map_err(|error| {
                        SurrealError::Record(format!("invalid run state transition: {error}"))
                    })?;

                    let statement = if target_state.is_terminal() {
                        "UPDATE $id SET state = $state, updated_at = time::now(), \
                         ended_at = time::now(), finished_at = time::now(), error = $error \
                         WHERE owner_id = $owner;"
                    } else {
                        "UPDATE $id SET state = $state, updated_at = time::now(), error = $error \
                         WHERE owner_id = $owner;"
                    };
                    transaction
                        .query(statement)
                        .bind(("id", value(run_id.clone())))
                        .bind(("state", value(next_state.clone())))
                        .bind(("error", optional(error.clone())))
                        .bind(("owner", value(owner_id.clone())))
                        .await
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot update run state: {error}"))
                        })?
                        .check()
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot update run state: {error}"))
                        })?;

                    let mut cursor_response = transaction
                        .query("SELECT seq FROM run_event WHERE run_id = $run ORDER BY seq DESC LIMIT 1;")
                        .bind(("run", value(run_id.clone())))
                        .await
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot read run event cursor: {error}"))
                        })?
                        .check()
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot read run event cursor: {error}"))
                        })?;
                    let prior: Vec<RunEventCursor> = cursor_response.take(0).map_err(|error| {
                        SurrealError::Query(format!("cannot decode run event cursor: {error}"))
                    })?;
                    let seq = prior.first().map_or(1, |row| row.seq + 1);
                    let event_id = format!("event_{}", uuid::Uuid::now_v7());
                    let event = RunEventRecord {
                        id: Self::id("run_event", &event_id),
                        record_id: event_id.clone(),
                        owner_id: owner_id.clone(),
                        run_id: run_id.clone(),
                        seq,
                        kind: "run.state_changed".to_string(),
                        payload: Some(serde_json::json!({
                            "from": current_state.as_str(),
                            "to": target_state.as_str(),
                            "error": error,
                        }).to_string()),
                        created_at: Datetime::now(),
                    };
                    transaction
                        .query("CREATE $id CONTENT $event;")
                        .bind(("id", value(Self::id("run_event", &event_id))))
                        .bind(("event", value(event)))
                        .await
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot append state transition event: {error}"))
                        })?
                        .check()
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot append state transition event: {error}"))
                        })?;
                    Ok(())
                })
            })
            .await
    }

    pub async fn set_run_agent_for_owner(
        &self,
        record_id: &str,
        owner_id: &str,
        agent_id: &str,
    ) -> SurrealResult<()> {
        let updated: Vec<Claimed> = self
            .engine
            .query_with(
                "UPDATE run SET agent_id = $agent WHERE record_id = $id \
                 AND owner_id = $owner RETURN record_id;",
                vec![
                    ("id", value(record_id)),
                    ("owner", value(owner_id)),
                    ("agent", value(agent_id)),
                ],
            )
            .await?;
        if updated.is_empty() {
            return Err(SurrealError::Record("run does not exist for owner".into()));
        }
        Ok(())
    }

    pub async fn classify_run_failure_for_owner(
        &self,
        record_id: &str,
        owner_id: &str,
        class: &str,
    ) -> SurrealResult<bool> {
        let class = class.trim();
        if class.is_empty() || class.len() > 64 {
            return Err(SurrealError::Record(
                "a failure class must be 1-64 bytes".into(),
            ));
        }
        let updated: Vec<Claimed> = self
            .engine
            .query_with(
                "UPDATE run SET failure_class = $class, updated_at = time::now() \
                 WHERE record_id = $id AND owner_id = $owner \
                 AND state IN ['failed', 'cancelled'] RETURN record_id;",
                vec![
                    ("id", value(record_id)),
                    ("owner", value(owner_id)),
                    ("class", value(class)),
                ],
            )
            .await?;
        Ok(!updated.is_empty())
    }

    pub async fn apply_provider_usage_for_owner(
        &self,
        owner_id: &str,
        record: &crate::UsageRecord,
        steps: u64,
    ) -> SurrealResult<()> {
        let owner_id = owner_id.to_string();
        let created_at = parse_datetime(&record.ts)?;
        let record = record.clone();
        let steps = steps.min(i64::MAX as u64) as i64;
        self.engine
            .transaction(move |transaction| {
                Box::pin(async move {
                    let run_id = match record.run_id.as_deref() {
                        Some(run_id) => {
                            let mut response = transaction
                                .query(
                                    "SELECT record_id FROM run WHERE record_id = $run \
                                     AND owner_id = $owner LIMIT 1;",
                                )
                                .bind(("run", value(run_id)))
                                .bind(("owner", value(owner_id.clone())))
                                .await
                                .map_err(|error| {
                                    SurrealError::Query(format!(
                                        "cannot verify usage run owner: {error}"
                                    ))
                                })?
                                .check()
                                .map_err(|error| {
                                    SurrealError::Query(format!(
                                        "cannot verify usage run owner: {error}"
                                    ))
                                })?;
                            let runs: Vec<Claimed> = response.take(0).map_err(|error| {
                                SurrealError::Query(format!(
                                    "cannot decode usage run owner: {error}"
                                ))
                            })?;
                            if runs.is_empty() {
                                return Err(SurrealError::Record(
                                    "run does not exist for usage owner".into(),
                                ));
                            }
                            Some(Self::id("run", run_id))
                        }
                        None => None,
                    };
                    transaction
                        .query(
                            "CREATE usage_record CONTENT { \
                             record_id: $record_id, owner_id: $owner, run_id: $run_id, \
                             provider: $provider, model: $model, tokens_in: $tokens_in, \
                             tokens_out: $tokens_out, cached: $cached, reasoning: $reasoning, \
                             cost_micros: $cost_micros, latency_ms: $latency_ms, ok: $ok, \
                             error_kind: $error_kind, created_at: $created_at };",
                        )
                        .bind(("record_id", value(record.id.clone())))
                        .bind(("owner", value(owner_id.clone())))
                        .bind(("run_id", optional(record.run_id.clone())))
                        .bind(("provider", value(record.provider.clone())))
                        .bind(("model", value(record.model.clone())))
                        .bind(("tokens_in", value(record.input_tokens.max(0))))
                        .bind(("tokens_out", value(record.output_tokens.max(0))))
                        .bind(("cached", optional(record.cached)))
                        .bind(("reasoning", optional(record.reasoning)))
                        .bind(("cost_micros", optional(record.cost_micros)))
                        .bind(("latency_ms", value(record.latency_ms.max(0))))
                        .bind(("ok", value(record.ok)))
                        .bind(("error_kind", optional(record.error_kind.clone())))
                        .bind(("created_at", value(created_at)))
                        .await
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot record provider usage: {error}"))
                        })?
                        .check()
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot record provider usage: {error}"))
                        })?;

                    let Some(mut current) = run_id else {
                        return Ok(());
                    };
                    let mut visited: Vec<String> = Vec::new();
                    while visited.len() < 64 {
                        let key = format!("{current:?}");
                        if visited.contains(&key) {
                            break;
                        }
                        visited.push(key);
                        let mut response = transaction
                            .query(
                                "UPDATE $run SET model = IF $is_leaf AND $ok AND model = NONE THEN $model ELSE model END, \
                                 tokens_in = tokens_in + $tokens_in, \
                                 tokens_out = tokens_out + $tokens_out, \
                                 cost_micros = cost_micros + ($cost_micros ?? 0), \
                                 steps = steps + $steps, updated_at = time::now() \
                                 WHERE owner_id = $owner RETURN parent_run_id;",
                            )
                            .bind(("run", value(current.clone())))
                            .bind(("owner", value(owner_id.clone())))
                            .bind(("is_leaf", value(visited.len() == 1)))
                            .bind(("ok", value(record.ok)))
                            .bind(("model", value(record.model.clone())))
                            .bind(("tokens_in", value(record.input_tokens.max(0))))
                            .bind(("tokens_out", value(record.output_tokens.max(0))))
                            .bind(("cost_micros", optional(record.cost_micros)))
                            .bind(("steps", value(steps)))
                            .await
                            .map_err(|error| {
                                SurrealError::Query(format!(
                                    "cannot fold provider usage into run: {error}"
                                ))
                            })?
                            .check()
                            .map_err(|error| {
                                SurrealError::Query(format!(
                                    "cannot fold provider usage into run: {error}"
                                ))
                            })?;
                        let parents: Vec<RunParentRecord> = response.take(0).map_err(|error| {
                            SurrealError::Query(format!(
                                "cannot decode run parent for usage: {error}"
                            ))
                        })?;
                        match parents.into_iter().next().and_then(|row| row.parent_run_id) {
                            Some(parent) => current = parent,
                            None => break,
                        }
                    }
                    Ok(())
                })
            })
            .await
    }

    pub async fn list_usage_records_for_owner(
        &self,
        owner_id: &str,
        run_id: Option<&str>,
        limit: usize,
    ) -> SurrealResult<Vec<UsageRecordRow>> {
        let limit = limit.clamp(1, 500) as i64;
        let sql = match run_id {
            Some(_) => {
                "SELECT * FROM usage_record WHERE owner_id = $owner AND run_id = $run \
                 ORDER BY created_at DESC, record_id DESC LIMIT $limit;"
            }
            None => {
                "SELECT * FROM usage_record WHERE owner_id = $owner \
                 ORDER BY created_at DESC, record_id DESC LIMIT $limit;"
            }
        };
        let mut bindings = vec![("owner", value(owner_id)), ("limit", value(limit))];
        if let Some(run_id) = run_id {
            bindings.push(("run", value(run_id)));
        }
        self.engine.query_with(sql, bindings).await
    }

    pub async fn usage_totals_for_owner(
        &self,
        owner_id: &str,
        run_id: Option<&str>,
    ) -> SurrealResult<UsageTotalsRecord> {
        let sql = match run_id {
            Some(_) => {
                "SELECT count() AS requests, \
                 math::sum(IF ok THEN 0 ELSE 1 END) AS failures, \
                 math::sum(tokens_in) AS input_tokens, \
                 math::sum(tokens_out) AS output_tokens, \
                 math::sum(cached ?? 0) AS cached_input_tokens, \
                 math::sum(reasoning ?? 0) AS reasoning_output_tokens, \
                 math::sum(cost_micros) AS cost_micros \
                 FROM usage_record WHERE owner_id = $owner AND run_id = $run GROUP ALL;"
            }
            None => {
                "SELECT count() AS requests, \
                 math::sum(IF ok THEN 0 ELSE 1 END) AS failures, \
                 math::sum(tokens_in) AS input_tokens, \
                 math::sum(tokens_out) AS output_tokens, \
                 math::sum(cached ?? 0) AS cached_input_tokens, \
                 math::sum(reasoning ?? 0) AS reasoning_output_tokens, \
                 math::sum(cost_micros) AS cost_micros \
                 FROM usage_record WHERE owner_id = $owner GROUP ALL;"
            }
        };
        let mut bindings = vec![("owner", value(owner_id))];
        if let Some(run_id) = run_id {
            bindings.push(("run", value(run_id)));
        }
        let rows: Vec<UsageTotalsRecord> = self.engine.query_with(sql, bindings).await?;
        Ok(rows.into_iter().next().unwrap_or_default())
    }

    pub async fn complete_run_with_output_for_owner(
        &self,
        record_id: &str,
        owner_id: &str,
        output: &str,
    ) -> SurrealResult<()> {
        if output.len() > 64 * 1024 {
            return Err(SurrealError::Record(
                "run output must be at most 64 KiB".into(),
            ));
        }
        let record_id = record_id.to_string();
        let owner_id = owner_id.to_string();
        let output = output.to_string();
        let run_id = Self::id("run", &record_id);
        self.engine
            .transaction(move |transaction| {
                Box::pin(async move {
                    let mut response = transaction
                        .query("SELECT * FROM $id WHERE owner_id = $owner;")
                        .bind(("id", value(run_id.clone())))
                        .bind(("owner", value(owner_id.clone())))
                        .await
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot read run before completion: {error}"))
                        })?
                        .check()
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot read run before completion: {error}"))
                        })?;
                    let runs: Vec<RunRecord> = response.take(0).map_err(|error| {
                        SurrealError::Query(format!("cannot decode run before completion: {error}"))
                    })?;
                    let Some(current) = runs.into_iter().next() else {
                        return Err(SurrealError::Record("run does not exist for owner".into()));
                    };
                    let current_state = phoenix_core::RunState::parse(&current.state)
                        .ok_or_else(|| SurrealError::Record("invalid persisted run state".into()))?;
                    current_state
                        .transition_to(phoenix_core::RunState::Completed)
                        .map_err(|error| {
                            SurrealError::Record(format!("invalid run state transition: {error}"))
                        })?;
                    transaction
                        .query(
                            "UPDATE $id SET state = 'completed', output = $output, \
                             updated_at = time::now(), ended_at = time::now(), \
                             finished_at = time::now(), checkpoint = NONE \
                             WHERE owner_id = $owner;",
                        )
                        .bind(("id", value(run_id.clone())))
                        .bind(("owner", value(owner_id.clone())))
                        .bind(("output", value(output.clone())))
                        .await
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot complete run: {error}"))
                        })?
                        .check()
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot complete run: {error}"))
                        })?;

                    let mut cursor_response = transaction
                        .query("SELECT seq FROM run_event WHERE run_id = $run ORDER BY seq DESC LIMIT 1;")
                        .bind(("run", value(run_id.clone())))
                        .await
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot read run event cursor: {error}"))
                        })?
                        .check()
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot read run event cursor: {error}"))
                        })?;
                    let prior: Vec<RunEventCursor> = cursor_response.take(0).map_err(|error| {
                        SurrealError::Query(format!("cannot decode run event cursor: {error}"))
                    })?;
                    let seq = prior.first().map_or(1, |row| row.seq + 1);
                    let event_id = format!("event_{}", uuid::Uuid::now_v7());
                    let event = RunEventRecord {
                        id: Self::id("run_event", &event_id),
                        record_id: event_id.clone(),
                        owner_id: owner_id.clone(),
                        run_id: run_id.clone(),
                        seq,
                        kind: "run.state_changed".into(),
                        payload: Some(serde_json::json!({
                            "from": current_state.as_str(),
                            "to": "completed",
                            "has_output": true,
                        }).to_string()),
                        created_at: Datetime::now(),
                    };
                    transaction
                        .query("CREATE $id CONTENT $event;")
                        .bind(("id", value(Self::id("run_event", &event_id))))
                        .bind(("event", value(event)))
                        .await
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot append completion event: {error}"))
                        })?
                        .check()
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot append completion event: {error}"))
                        })?;
                    Ok(())
                })
            })
            .await
    }

    pub async fn request_run_cancellation_for_owner(
        &self,
        record_id: &str,
        owner_id: &str,
    ) -> SurrealResult<()> {
        let record_id = record_id.to_string();
        let owner_id = owner_id.to_string();
        let run_id = Self::id("run", &record_id);
        self.engine
            .transaction(move |transaction| {
                Box::pin(async move {
                    let mut response = transaction
                        .query("SELECT * FROM $id WHERE owner_id = $owner;")
                        .bind(("id", value(run_id.clone())))
                        .bind(("owner", value(owner_id.clone())))
                        .await
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot read run before cancellation: {error}"))
                        })?
                        .check()
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot read run before cancellation: {error}"))
                        })?;
                    let runs: Vec<RunRecord> = response.take(0).map_err(|error| {
                        SurrealError::Query(format!("cannot decode run before cancellation: {error}"))
                    })?;
                    let Some(current) = runs.into_iter().next() else {
                        return Err(SurrealError::Record("run does not exist for owner".into()));
                    };
                    if current.cancel_requested {
                        return Ok(());
                    }
                    let current_state = phoenix_core::RunState::parse(&current.state)
                        .ok_or_else(|| SurrealError::Record("invalid persisted run state".into()))?;
                    if current_state.is_terminal() {
                        return Err(SurrealError::Record(
                            "cannot cancel a terminal run".into(),
                        ));
                    }
                    let parked =
                        matches!(current_state, phoenix_core::RunState::AwaitingApproval | phoenix_core::RunState::Ready);
                    if parked {
                        current_state
                            .transition_to(phoenix_core::RunState::Cancelled)
                            .map_err(|error| {
                                SurrealError::Record(format!(
                                    "invalid run state transition: {error}"
                                ))
                            })?;
                        transaction
                            .query(
                                "UPDATE $id SET cancel_requested = true, state = 'cancelled', \
                                 updated_at = time::now(), ended_at = time::now(), \
                                 finished_at = time::now(), \
                                 error = IF error = NONE THEN 'run cancelled while awaiting resumption' ELSE error END \
                                 WHERE owner_id = $owner;",
                            )
                            .bind(("id", value(run_id.clone())))
                            .bind(("owner", value(owner_id.clone())))
                            .await
                            .map_err(|error| {
                                SurrealError::Query(format!("cannot cancel parked run: {error}"))
                            })?
                            .check()
                            .map_err(|error| {
                                SurrealError::Query(format!("cannot cancel parked run: {error}"))
                            })?;
                        transaction
                            .query(
                                "UPDATE approval SET state = 'expired', arguments = NONE, \
                                 args_redacted = NONE \
                                 WHERE run_id = $run AND state IN ['pending','approved'];",
                            )
                            .bind(("run", value(run_id.clone())))
                            .await
                            .map_err(|error| {
                                SurrealError::Query(format!("cannot expire run approvals: {error}"))
                            })?
                            .check()
                            .map_err(|error| {
                                SurrealError::Query(format!("cannot expire run approvals: {error}"))
                            })?;
                    } else {
                        transaction
                            .query(
                                "UPDATE $id SET cancel_requested = true, updated_at = time::now() \
                                 WHERE owner_id = $owner;",
                            )
                            .bind(("id", value(run_id.clone())))
                            .bind(("owner", value(owner_id.clone())))
                            .await
                            .map_err(|error| {
                                SurrealError::Query(format!("cannot request run cancellation: {error}"))
                            })?
                            .check()
                            .map_err(|error| {
                                SurrealError::Query(format!("cannot request run cancellation: {error}"))
                            })?;
                    }

                    let mut cursor_response = transaction
                        .query("SELECT seq FROM run_event WHERE run_id = $run ORDER BY seq DESC LIMIT 1;")
                        .bind(("run", value(run_id.clone())))
                        .await
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot read run event cursor: {error}"))
                        })?
                        .check()
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot read run event cursor: {error}"))
                        })?;
                    let prior: Vec<RunEventCursor> = cursor_response.take(0).map_err(|error| {
                        SurrealError::Query(format!("cannot decode run event cursor: {error}"))
                    })?;
                    let mut seq = prior.first().map_or(1, |row| row.seq + 1);
                    if parked {
                        let event_id = format!("event_{}", uuid::Uuid::now_v7());
                        let event = RunEventRecord {
                            id: Self::id("run_event", &event_id),
                            record_id: event_id.clone(),
                            owner_id: owner_id.clone(),
                            run_id: run_id.clone(),
                            seq,
                            kind: "run.state_changed".into(),
                            payload: Some(serde_json::json!({
                                "from": current_state.as_str(),
                                "to": "cancelled",
                                "error": "run cancelled while awaiting resumption",
                            }).to_string()),
                            created_at: Datetime::now(),
                        };
                        transaction
                            .query("CREATE $id CONTENT $event;")
                            .bind(("id", value(Self::id("run_event", &event_id))))
                            .bind(("event", value(event)))
                            .await
                            .map_err(|error| {
                                SurrealError::Query(format!("cannot append cancellation event: {error}"))
                            })?
                            .check()
                            .map_err(|error| {
                                SurrealError::Query(format!("cannot append cancellation event: {error}"))
                            })?;
                        seq += 1;
                    }
                    let cancel_id = format!("event_{}", uuid::Uuid::now_v7());
                    let cancel = RunEventRecord {
                        id: Self::id("run_event", &cancel_id),
                        record_id: cancel_id.clone(),
                        owner_id,
                        run_id,
                        seq,
                        kind: "run.cancel_requested".into(),
                        payload: Some(serde_json::json!({
                            "severity": "warn",
                            "message": "Run cancellation requested",
                            "payload": {},
                        }).to_string()),
                        created_at: Datetime::now(),
                    };
                    transaction
                        .query("CREATE $id CONTENT $event;")
                        .bind(("id", value(Self::id("run_event", &cancel_id))))
                        .bind(("event", value(cancel)))
                        .await
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot journal cancellation request: {error}"))
                        })?
                        .check()
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot journal cancellation request: {error}"))
                        })?;
                    Ok(())
                })
            })
            .await
    }

    pub async fn append_run_event(&self, event: &RunEventRecord) -> SurrealResult<()> {
        let id = Self::id("run_event", &event.record_id);
        let mut body = event.clone();
        body.id = id.clone();
        self.upsert(id, body).await
    }

    pub async fn append_run_event_next(&self, event: &RunEventRecord) -> SurrealResult<i64> {
        let event = event.clone();
        let event_id = Self::id("run_event", &event.record_id);
        // The event sequence is assigned by a read-then-create transaction, so
        // concurrent writers of the same run can make the commit lose a write
        // race. A lost commit changed nothing and re-running the body reads the
        // winning sequence, so the engine's bounded conflict retry is used
        // instead of surfacing a conflict the engine itself marks retryable.
        self.engine
            .transaction_with_retry(move || {
                let event = event.clone();
                let event_id = event_id.clone();
                move |transaction| {
                Box::pin(async move {
                    let mut run_response = transaction
                        .query("SELECT owner_id FROM $run;")
                        .bind(("run", value(event.run_id.clone())))
                        .await
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot verify run ownership: {error}"))
                        })?
                        .check()
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot verify run ownership: {error}"))
                        })?;
                    let runs: Vec<RunOwner> = run_response.take(0).map_err(|error| {
                        SurrealError::Query(format!("cannot decode run owner: {error}"))
                    })?;
                    let Some(run) = runs.into_iter().next() else {
                        return Err(SurrealError::Record("run does not exist".into()));
                    };
                    if run.owner_id != event.owner_id {
                        return Err(SurrealError::Record("run owner mismatch".into()));
                    }

                    let mut response = transaction
                        .query("SELECT seq FROM run_event WHERE run_id = $run ORDER BY seq DESC LIMIT 1;")
                        .bind(("run", value(event.run_id.clone())))
                        .await
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot read run event cursor: {error}"))
                        })?
                        .check()
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot read run event cursor: {error}"))
                        })?;
                    let prior: Vec<RunEventCursor> = response.take(0).map_err(|error| {
                        SurrealError::Query(format!("cannot decode run event cursor: {error}"))
                    })?;
                    let seq = prior.first().map_or(1, |row| row.seq + 1);
                    let mut body = event.clone();
                    body.id = event_id.clone();
                    body.seq = seq;

                    transaction
                        .query("CREATE $id CONTENT $event;")
                        .bind(("id", value(event_id)))
                        .bind(("event", value(body)))
                        .await
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot append run event: {error}"))
                        })?
                        .check()
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot append run event: {error}"))
                        })?;
                    Ok(seq)
                })
                }
            })
            .await
    }

    pub async fn list_run_events(
        &self,
        run_id: &str,
        after_seq: i64,
        limit: usize,
    ) -> SurrealResult<Vec<RunEventRecord>> {
        self.engine
            .query_with(
                "SELECT * FROM run_event WHERE run_id = $run AND seq > $after \
                 ORDER BY seq ASC LIMIT $limit;",
                vec![
                    ("run", value(Self::id("run", run_id))),
                    ("after", value(after_seq)),
                    ("limit", value(limit as i64)),
                ],
            )
            .await
    }

    pub async fn list_run_events_for_owner(
        &self,
        run_id: &str,
        owner_id: &str,
        after_seq: i64,
        limit: usize,
    ) -> SurrealResult<Vec<RunEventRecord>> {
        self.engine
            .query_with(
                "SELECT * FROM run_event WHERE run_id = $run AND owner_id = $owner \
                 AND run_id IN (SELECT VALUE id FROM run WHERE record_id = $run_id \
                               AND owner_id = $owner) \
                 AND seq > $after ORDER BY seq ASC LIMIT $limit;",
                vec![
                    ("run", value(Self::id("run", run_id))),
                    ("run_id", value(run_id)),
                    ("owner", value(owner_id)),
                    ("after", value(after_seq)),
                    ("limit", value(limit as i64)),
                ],
            )
            .await
    }

    pub async fn latest_run_event_seq_for_owner(
        &self,
        run_id: &str,
        owner_id: &str,
    ) -> SurrealResult<i64> {
        let Some(_) = self.get_run_for_owner(run_id, owner_id).await? else {
            return Err(SurrealError::Record("run does not exist for owner".into()));
        };
        let rows: Vec<RunEventCursor> = self
            .engine
            .query_with(
                "SELECT seq FROM run_event WHERE run_id = $run AND owner_id = $owner \
                 ORDER BY seq DESC LIMIT 1;",
                vec![
                    ("run", value(Self::id("run", run_id))),
                    ("owner", value(owner_id)),
                ],
            )
            .await?;
        Ok(rows.first().map_or(0, |row| row.seq))
    }

    pub async fn latest_run_event_kind_for_owner(
        &self,
        run_id: &str,
        owner_id: &str,
        kind: &str,
    ) -> SurrealResult<Option<RunEventRecord>> {
        let rows: Vec<RunEventRecord> = self
            .engine
            .query_with(
                "SELECT * FROM run_event WHERE run_id = $run AND owner_id = $owner AND run_id IN (SELECT VALUE id FROM run WHERE record_id = $run_id AND owner_id = $owner) AND kind = $kind ORDER BY seq DESC LIMIT 1;",
                vec![
                    ("run", value(Self::id("run", run_id))),
                    ("run_id", value(run_id)),
                    ("owner", value(owner_id)),
                    ("kind", value(kind)),
                ],
            )
            .await?;
        Ok(rows.into_iter().next())
    }

    pub async fn run_event_changes(
        &self,
        since: &str,
        limit: usize,
    ) -> SurrealResult<Vec<surrealdb::types::Value>> {
        let versionstamp = since.parse::<u64>().map_err(|error| {
            SurrealError::Query(format!("invalid changefeed versionstamp: {error}"))
        })?;
        let statement = format!(
            "SHOW CHANGES FOR TABLE run_event SINCE {versionstamp} LIMIT {};",
            limit.clamp(1, 4096)
        );
        self.engine.query(&statement).await
    }

    pub async fn create_goal(&self, goal: &GoalRecord) -> SurrealResult<()> {
        let id = Self::id("goal", &goal.record_id);
        let mut body = goal.clone();
        body.id = id.clone();
        self.upsert(id, body).await
    }

    pub async fn get_goal(&self, record_id: &str) -> SurrealResult<Option<GoalRecord>> {
        self.fetch(
            "SELECT * FROM $id",
            vec![("id", value(Self::id("goal", record_id)))],
        )
        .await
    }

    pub async fn get_goal_for_owner(
        &self,
        record_id: &str,
        owner_id: &str,
    ) -> SurrealResult<Option<GoalRecord>> {
        let rows: Vec<GoalRecord> = self
            .engine
            .query_with(
                "SELECT * FROM goal WHERE record_id = $id AND owner_id = $owner LIMIT 1;",
                vec![("id", value(record_id)), ("owner", value(owner_id))],
            )
            .await?;
        Ok(rows.into_iter().next())
    }

    pub async fn update_goal_state_for_owner(
        &self,
        record_id: &str,
        owner_id: &str,
        state: &str,
    ) -> SurrealResult<bool> {
        if !matches!(
            state,
            "draft" | "planning" | "active" | "completed" | "cancelled"
        ) {
            return Err(SurrealError::Record("invalid goal state".into()));
        }
        let id = Self::id("goal", record_id);
        let updated: Vec<GoalRecord> = self.engine.query_with(
            "UPDATE $id SET state = $state, updated_at = time::now(), completed_at = IF $state = 'completed' THEN time::now() ELSE completed_at END WHERE owner_id = $owner RETURN AFTER;",
            vec![("id", value(id)), ("state", value(state)), ("owner", value(owner_id))],
        ).await?;
        Ok(!updated.is_empty())
    }

    pub async fn list_goals_for_owner(
        &self,
        owner_id: &str,
        limit: usize,
    ) -> SurrealResult<Vec<GoalRecord>> {
        self.engine
            .query_with(
                "SELECT * FROM goal WHERE owner_id = $owner ORDER BY created_at DESC LIMIT $limit;",
                vec![
                    ("owner", value(owner_id)),
                    ("limit", value(limit.clamp(1, 500) as i64)),
                ],
            )
            .await
    }

    /// One bounded keyset page of a goal's tasks ordered by `record_id`.
    async fn list_tasks_for_goal_owner_page(
        &self,
        goal_id: &str,
        owner_id: &str,
        cursor: Option<&str>,
        limit: usize,
    ) -> SurrealResult<(Vec<TaskRecord>, Option<String>)> {
        let limit = limit.clamp(1, 500);
        // One row past the page tells us whether a next page exists.
        let fetch = limit.saturating_add(1);
        let mut statement =
            String::from("SELECT * FROM task WHERE goal_id = $goal AND owner_id = $owner");
        let mut bindings = vec![
            ("goal", value(Self::id("goal", goal_id))),
            ("owner", value(owner_id)),
            ("limit", value(fetch as i64)),
        ];
        if let Some(cursor) = cursor {
            statement.push_str(" AND record_id > $cursor");
            bindings.push(("cursor", value(cursor.to_owned())));
        }
        statement.push_str(" ORDER BY record_id ASC LIMIT $limit;");
        let mut rows: Vec<TaskRecord> = self.engine.query_with(&statement, bindings).await?;
        let next = if rows.len() > limit {
            rows.truncate(limit);
            rows.last().map(|row| row.record_id.clone())
        } else {
            None
        };
        Ok((rows, next))
    }

    pub async fn list_tasks_for_goal_owner(
        &self,
        goal_id: &str,
        owner_id: &str,
    ) -> SurrealResult<Vec<TaskRecord>> {
        let mut rows = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let (mut page, next) = self
                .list_tasks_for_goal_owner_page(
                    goal_id,
                    owner_id,
                    cursor.as_deref(),
                    Self::CORE_LIST_PAGE_SIZE,
                )
                .await?;
            rows.append(&mut page);
            match next {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        rows.sort_by(|a, b| {
            b.priority
                .cmp(&a.priority)
                .then_with(|| a.created_at.cmp(&b.created_at))
                .then_with(|| a.record_id.cmp(&b.record_id))
        });
        Ok(rows)
    }

    pub async fn list_tasks_for_owner_state(
        &self,
        owner_id: &str,
        state: &str,
        limit: usize,
    ) -> SurrealResult<Vec<TaskRecord>> {
        self.engine.query_with(
            "SELECT * FROM task WHERE owner_id = $owner AND state = $state ORDER BY updated_at DESC LIMIT $limit;",
            vec![
                ("owner", value(owner_id)),
                ("state", value(state)),
                ("limit", value(limit.clamp(1, 500) as i64)),
            ],
        ).await
    }

    pub async fn delete_task(&self, owner_id: &str, task_record_id: &str) -> SurrealResult<bool> {
        let deleted: Vec<TaskRecord> = self
            .engine
            .query_with(
                "DELETE $id WHERE owner_id = $owner RETURN BEFORE;",
                vec![
                    ("id", value(Self::id("task", task_record_id))),
                    ("owner", value(owner_id)),
                ],
            )
            .await?;
        Ok(!deleted.is_empty())
    }

    pub async fn list_owner_task_events(
        &self,
        owner_id: &str,
        limit: usize,
    ) -> SurrealResult<Vec<TaskEventRecord>> {
        self.engine
            .query_with(
                "SELECT * FROM task_event WHERE owner_id = $owner ORDER BY created_at DESC, record_id DESC LIMIT $limit;",
                vec![
                    ("owner", value(owner_id)),
                    ("limit", value(limit.clamp(1, 500) as i64)),
                ],
            )
            .await
    }

    pub async fn list_tasks_for_owner_board(
        &self,
        owner_id: &str,
        board_id: &str,
        limit: usize,
    ) -> SurrealResult<Vec<TaskRecord>> {
        self.engine
            .query_with(
                "SELECT *, priority ?? 0 AS priority, attempt ?? 0 AS attempt, max_attempts ?? 3 AS max_attempts, \
                    tokens_in ?? 0 AS tokens_in, tokens_out ?? 0 AS tokens_out, cost_micros ?? 0 AS cost_micros, \
                    cancel_requested ?? false AS cancel_requested \
             FROM task WHERE owner_id = $owner AND board_id = $board \
             ORDER BY priority DESC, created_at ASC LIMIT $limit;",
                vec![
                    ("owner", value(owner_id)),
                    ("board", value(board_id)),
                    ("limit", value(limit.clamp(1, 500) as i64)),
                ],
            )
            .await
    }

    pub async fn create_task(&self, task: &TaskRecord) -> SurrealResult<()> {
        let id = Self::id("task", &task.record_id);
        let mut body = task.clone();
        body.id = id.clone();
        self.upsert(id, body).await
    }

    pub async fn apply_goal_task_plan(
        &self,
        owner_id: &str,
        goal_id: &str,
        plan_json: &str,
        tasks: &[TaskRecord],
        dependencies: &[(String, Vec<String>)],
        routes: &[(String, String, String)],
    ) -> SurrealResult<()> {
        if owner_id.trim().is_empty()
            || tasks.is_empty()
            || tasks.len() > 64
            || plan_json.len() > 64 * 1024
            || routes.len() > 512
        {
            return Err(SurrealError::Record(
                "task plan exceeds its owner, size, or node limits".into(),
            ));
        }
        let goal_record = Self::id("goal", goal_id);
        let response = self.engine.query_with(
            "SELECT * FROM $id WHERE owner_id = $owner AND state IN ['draft','planning'] LIMIT 1;",
            vec![("id", value(goal_record.clone())), ("owner", value(owner_id))],
        ).await?;
        let goals: Vec<GoalRecord> = response;
        if goals.is_empty() {
            return Err(SurrealError::Record(
                "goal is missing, foreign-owned, or not planning".into(),
            ));
        }
        let prepared =
            Self::prepare_task_plan_writes(owner_id, &goal_record, tasks, dependencies, routes)?;
        let engine = self.engine.clone();
        self.engine.transaction(move |transaction| {
            let engine = engine.clone();
            let task_rows = prepared.task_rows.clone();
            let dependency_rows = prepared.dependency_rows.clone();
            let route_rows = prepared.route_rows.clone();
            let owner = owner_id.to_string(); let plan = plan_json.to_string(); let goal_id = goal_record.clone();
            Box::pin(async move {
                let mut existing = transaction.query("SELECT count() AS total FROM task WHERE goal_id = $goal GROUP ALL;").bind(("goal", value(goal_id.clone()))).await
                    .map_err(|error| SurrealError::Query(format!("cannot check existing goal tasks: {error}")))?
                    .check().map_err(|error| SurrealError::Query(format!("cannot check existing goal tasks: {error}")))?;
                let counts: Vec<Count> = existing.take(0).map_err(|error| SurrealError::Query(format!("cannot decode existing goal task count: {error}")))?;
                if counts.first().is_some_and(|count| count.total > 0) { return Err(SurrealError::Record("task plans can only be applied before tasks already exist".into())); }
                let mut prepared_tasks: Vec<TaskRecord> = Vec::new();
                for mut task in tasks {
                    task.id = Self::id("task", &task.record_id);
                    if dependencies.iter().any(|(dependent, parents)| dependent == &task.record_id && !parents.is_empty()) { task.state = "waiting_dependency".into(); }
                    prepared_tasks.push(task);
                }
                if !prepared_tasks.is_empty() {
                    transaction.query("FOR $task IN $tasks { CREATE $task.id CONTENT $task; };")
                        .bind(("tasks", value(prepared_tasks)))
                        .await
                        .map_err(|error| SurrealError::Query(format!("cannot create plan tasks: {error}")))?
                        .check().map_err(|error| SurrealError::Query(format!("cannot create plan tasks: {error}")))?;
                }
                let mut edges: Vec<Vec<RecordId>> = Vec::new();
                for (target, parents) in dependencies {
                    for source in parents {
                        // RELATE target->task_dep->source keeps the original
                        // in/out direction.
                        edges.push(vec![Self::id("task", &target), Self::id("task", &source)]);
                    }
                }
                if !edges.is_empty() {
                    transaction.query("FOR $edge IN $edges { RELATE $edge[0]->task_dep->$edge[1] SET kind = 'depends_on', weight = 1, created_at = time::now(); };")
                        .bind(("edges", value(edges)))
                        .await
                        .map_err(|error| SurrealError::Query(format!("cannot create task dependencies: {error}")))?
                        .check().map_err(|error| SurrealError::Query(format!("cannot create task dependencies: {error}")))?;
                }
                let mut planned_routes: Vec<surrealdb::types::Object> = Vec::new();
                for (source, target, condition_json) in routes {
                    let record_id = format!("route_{}_{}", uuid::Uuid::now_v7(), uuid::Uuid::now_v7());
                    let id = Self::id("task_route", &record_id);
                    let mut body = surrealdb::types::Object::new();
                    body.insert("id", value(id));
                    body.insert("record_id", value(record_id)); body.insert("owner_id", value(owner.clone()));
                    body.insert("goal_id", value(goal_id.clone())); body.insert("source_task_id", value(Self::id("task", &source)));
                    body.insert("target_task_id", value(Self::id("task", &target))); body.insert("condition_json", value(condition_json));
                    body.insert("resolved", value(false)); body.insert("taken", surrealdb::types::Value::None); body.insert("evaluated_at", surrealdb::types::Value::None);
                    planned_routes.push(body);
                }
                if !planned_routes.is_empty() {
                    transaction.query("FOR $route IN $routes { CREATE $route.id CONTENT $route; };")
                        .bind(("routes", value(planned_routes)))
                        .await
                        .map_err(|error| SurrealError::Query(format!("cannot create task routes: {error}")))?
                        .check().map_err(|error| SurrealError::Query(format!("cannot create task routes: {error}")))?;
                }
                transaction.query("UPDATE $id SET plan = $plan, updated_at = time::now() WHERE owner_id = $owner;")
                    .bind(("id", value(goal_id))).bind(("plan", value(plan))).bind(("owner", value(owner))).await
                    .map_err(|error| SurrealError::Query(format!("cannot persist goal plan: {error}")))?
                    .check().map_err(|error| SurrealError::Query(format!("cannot persist goal plan: {error}")))?;
                Ok(())
            })
        }).await
    }

    pub async fn apply_goal_task_plan_and_approve_swarm_revision(
        &self,
        plan: GoalTaskPlanApproval<'_>,
    ) -> SurrealResult<()> {
        let GoalTaskPlanApproval {
            owner_id,
            goal_id,
            swarm_id,
            revision_id,
            reviewer,
            note,
            plan_json,
            tasks,
            dependencies,
            routes,
        } = plan;
        if owner_id.trim().is_empty()
            || reviewer.trim().is_empty()
            || note.is_some_and(|value| value.len() > 8 * 1024)
        {
            return Err(SurrealError::Record(
                "invalid owner, reviewer, or review note".into(),
            ));
        }
        if tasks.is_empty() || tasks.len() > 64 || plan_json.len() > 64 * 1024 || routes.len() > 512
        {
            return Err(SurrealError::Record(
                "task plan exceeds its size or node limits".into(),
            ));
        }
        let goal = Self::id("goal", goal_id);
        let prepared =
            Self::prepare_task_plan_writes(owner_id, &goal, tasks, dependencies, routes)?;
        let task_ids = prepared.task_ids.clone();
        let owner = owner_id.to_owned();
        let swarm = Self::id("swarm", swarm_id);
        let revision = Self::id("swarm_plan_revision", revision_id);
        let plan = plan_json.to_owned();
        let reviewer = reviewer.to_owned();
        let note = note.map(str::to_owned);
        let event_id = uuid::Uuid::now_v7().to_string();
        let goal_key = goal_id.to_owned();
        let swarm_key = swarm_id.to_owned();
        let revision_key = revision_id.to_owned();
        let engine = self.engine.clone();
        self.engine.transaction(move |transaction| {
            let engine = engine.clone();
            let owner = owner.clone(); let goal = goal.clone(); let swarm = swarm.clone(); let revision = revision.clone(); let plan = plan.clone(); let reviewer = reviewer.clone(); let note = note.clone(); let task_ids = task_ids.clone(); let task_rows = prepared.task_rows.clone(); let dependency_rows = prepared.dependency_rows.clone(); let route_rows = prepared.route_rows.clone(); let event_id = event_id.clone(); let goal_key = goal_key.clone(); let swarm_key = swarm_key.clone(); let revision_key = revision_key.clone();
            Box::pin(async move {
                let mut revision_response = transaction.query("SELECT * FROM $revision WHERE owner_id = $owner AND swarm_id = $swarm AND state = 'pending' LIMIT 1;").bind(("revision", value(revision.clone()))).bind(("owner", value(owner.clone()))).bind(("swarm", value(swarm.clone()))).await.map_err(|e| SurrealError::Query(e.to_string()))?.check().map_err(|e| SurrealError::Query(e.to_string()))?;
                let revisions: Vec<SwarmPlanRevisionRecord> = revision_response.take(0).map_err(|e| SurrealError::Query(e.to_string()))?;
                let Some(revision_row) = revisions.first() else { return Err(SurrealError::Record("plan revision is missing or no longer pending".into())); };
                let version = revision_row.version; let base_version = revision_row.base_version;
                let mut goal_response = transaction.query("SELECT * FROM $goal WHERE owner_id = $owner AND state IN ['draft','planning'] LIMIT 1;").bind(("goal", value(goal.clone()))).bind(("owner", value(owner.clone()))).await.map_err(|e| SurrealError::Query(e.to_string()))?.check().map_err(|e| SurrealError::Query(e.to_string()))?;
                let goals: Vec<GoalRecord> = goal_response.take(0).map_err(|e| SurrealError::Query(e.to_string()))?;
                if goals.is_empty() { return Err(SurrealError::Record("goal is missing, foreign-owned, or not planning".into())); }
                let mut swarm_response = transaction.query("SELECT * FROM $swarm WHERE owner_id = $owner AND state = 'planning' AND goal_id = $goal LIMIT 1;").bind(("swarm", value(swarm.clone()))).bind(("owner", value(owner.clone()))).bind(("goal", value(goal.clone()))).await.map_err(|e| SurrealError::Query(e.to_string()))?.check().map_err(|e| SurrealError::Query(e.to_string()))?;
                let swarms: Vec<SwarmRecord> = swarm_response.take(0).map_err(|e| SurrealError::Query(e.to_string()))?;
                if swarms.is_empty() { return Err(SurrealError::Record("swarm is missing or no longer planning for this goal".into())); }
                let mut approved_response = transaction.query("SELECT version FROM swarm_plan_revision WHERE swarm_id = $swarm AND owner_id = $owner AND state = 'approved' ORDER BY version DESC LIMIT 1;").bind(("swarm", value(swarm.clone()))).bind(("owner", value(owner.clone()))).await.map_err(|e| SurrealError::Query(e.to_string()))?.check().map_err(|e| SurrealError::Query(e.to_string()))?;
                let approved: Vec<PlanVersionRecord> = approved_response.take(0).map_err(|e| SurrealError::Query(e.to_string()))?;
                if base_version != approved.first().map(|row| row.version).unwrap_or(0) { return Err(SurrealError::Record("plan revision is stale".into())); }
                let mut existing = transaction.query("SELECT * FROM task WHERE owner_id = $owner AND goal_id = $goal;").bind(("owner", value(owner.clone()))).bind(("goal", value(goal.clone()))).await.map_err(|e| SurrealError::Query(e.to_string()))?.check().map_err(|e| SurrealError::Query(e.to_string()))?;
                let existing_tasks: Vec<TaskRecord> = existing.take(0).map_err(|e| SurrealError::Query(e.to_string()))?;
                if !existing_tasks.is_empty() {
                    if base_version == 0 { return Err(SurrealError::Record("initial plan approval found pre-existing tasks; refusing to replace them".into())); }
                    let old_plan = goals[0].plan.as_deref().and_then(|json| serde_json::from_str::<serde_json::Value>(json).ok());
                    let old_ids = old_plan.as_ref().and_then(|plan| plan.get("task_ids")).and_then(serde_json::Value::as_object).ok_or_else(|| SurrealError::Record("existing tasks lack stable plan identities; safe reconciliation is unavailable".into()))?;
                    let mut identity_set = std::collections::HashSet::new();
                    for value in old_ids.values() { let id = value.as_str().ok_or_else(|| SurrealError::Record("persisted plan identities are invalid".into()))?; if !identity_set.insert(id.to_owned()) { return Err(SurrealError::Record("persisted plan identities are duplicated".into())); } }
                    let actual = existing_tasks.iter().map(|task| task.record_id.clone()).collect::<std::collections::HashSet<_>>();
                    if identity_set != actual { return Err(SurrealError::Record("persisted plan identities do not match existing tasks".into())); }
                    if existing_tasks.iter().any(|task| !matches!(task.state.as_str(), "pending" | "waiting_dependency") || task.attempt != 0 || task.assigned_bot.is_some() || task.cancel_requested || task.started_at.is_some() || task.ended_at.is_some() || task.result.is_some() || task.error.is_some() || task.tokens_in != 0 || task.tokens_out != 0 || task.cost_micros != 0 || task.lease_owner.is_some() || task.lease_expires.is_some() || task.owner_agent.is_some()) {
                        return Err(SurrealError::Record("plan reconciliation is allowed only before tasks have been assigned, started, or recorded".into()));
                    }
                    let existing_ids = existing_tasks.iter().map(|task| Self::id("task", &task.record_id)).collect::<Vec<_>>();
                    let mut used = transaction.query("SELECT count() AS total FROM task_event WHERE task_id IN $ids GROUP ALL; SELECT count() AS total FROM task_run WHERE in IN $ids GROUP ALL; SELECT count() AS total FROM task_swarm WHERE out IN $ids GROUP ALL; SELECT count() AS total FROM task_route WHERE goal_id = $goal GROUP ALL;")
                        .bind(("ids", value(existing_ids.clone()))).bind(("goal", value(goal.clone()))).await.map_err(|e| SurrealError::Query(e.to_string()))?.check().map_err(|e| SurrealError::Query(e.to_string()))?;
                    let events: Vec<Count> = used.take(0).map_err(|e| SurrealError::Query(e.to_string()))?;
                    let runs: Vec<Count> = used.take(1).map_err(|e| SurrealError::Query(e.to_string()))?;
                    let assignments: Vec<Count> = used.take(2).map_err(|e| SurrealError::Query(e.to_string()))?;
                    let routes_count: Vec<Count> = used.take(3).map_err(|e| SurrealError::Query(e.to_string()))?;
                    if [events.first(), runs.first(), assignments.first(), routes_count.first()].into_iter().flatten().any(|count| count.total > 0) {
                        return Err(SurrealError::Record("plan reconciliation is blocked by task events, runs, swarm assignments, or routes".into()));
                    }
                    let mut edges = transaction.query("SELECT in AS source, out AS target FROM task_dep WHERE in IN $ids OR out IN $ids;").bind(("ids", value(existing_ids.clone()))).await.map_err(|e| SurrealError::Query(e.to_string()))?.check().map_err(|e| SurrealError::Query(e.to_string()))?;
                    let edge_rows: Vec<TaskDependencyIdentity> = edges.take(0).map_err(|e| SurrealError::Query(e.to_string()))?;
                    if edge_rows.iter().any(|edge| !existing_ids.contains(&edge.source) || !existing_ids.contains(&edge.target)) { return Err(SurrealError::Record("existing task graph contains links outside the goal".into())); }
                    transaction.query("DELETE task_dep WHERE in IN $ids OR out IN $ids RETURN NONE;").bind(("ids", value(existing_ids.clone()))).await.map_err(|e| SurrealError::Query(e.to_string()))?.check().map_err(|e| SurrealError::Query(e.to_string()))?;
                    transaction
                        .query("DELETE task WHERE id IN $ids AND owner_id = $owner RETURN NONE;")
                        .bind(("ids", value(existing_ids)))
                        .bind(("owner", value(owner.clone())))
                        .await
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot remove prior plan tasks: {error}"))
                        })?
                        .check()
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot remove prior plan tasks: {error}"))
                        })?;
                }
                let declared_ids = serde_json::from_str::<serde_json::Value>(&plan).ok().and_then(|value| value.get("task_ids").cloned()).and_then(|value| serde_json::from_value::<std::collections::HashMap<String, String>>(value).ok()).ok_or_else(|| SurrealError::Record("task plan is missing its stable task identity map".into()))?;
                if declared_ids.values().cloned().collect::<std::collections::HashSet<_>>() != task_ids || declared_ids.len() != task_ids.len() { return Err(SurrealError::Record("task plan identity map does not match its task rows".into())); }
                engine
                    .transaction_execute_with(
                        transaction,
                        "FOR $task IN $tasks { CREATE $task.id CONTENT $task RETURN NONE; };",
                        vec![("tasks", value(task_rows))],
                    )
                    .await
                    .map_err(|error| {
                        SurrealError::Query(format!("cannot create approved plan tasks: {error}"))
                    })?;

                if !dependency_rows.is_empty() {
                    engine
                        .transaction_execute_with(
                            transaction,
                            "FOR $edge IN $edges { LET $target = $edge.target; LET $source = $edge.source; RELATE $target->task_dep->$source SET kind = 'depends_on', weight = 1, created_at = time::now() RETURN NONE; };",
                            vec![("edges", value(dependency_rows))],
                        )
                        .await
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot create approved task dependencies: {error}"))
                        })?;
                }

                if !route_rows.is_empty() {
                    engine
                        .transaction_execute_with(
                            transaction,
                            "FOR $route IN $routes { CREATE $route.id CONTENT { record_id: $route.record_id, owner_id: $route.owner_id, goal_id: $route.goal_id, source_task_id: $route.source_task_id, target_task_id: $route.target_task_id, condition_json: $route.condition_json, resolved: false, taken: NONE, evaluated_at: NONE } RETURN NONE; };",
                            vec![("routes", value(route_rows))],
                        )
                        .await
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot create approved task routes: {error}"))
                        })?;
                }
                transaction.query("UPDATE $goal SET plan = $plan, updated_at = time::now() WHERE owner_id = $owner RETURN NONE;").bind(("goal", value(goal.clone()))).bind(("plan", value(plan))).bind(("owner", value(owner.clone()))).await.map_err(|e| SurrealError::Query(e.to_string()))?.check().map_err(|e| SurrealError::Query(e.to_string()))?;
                transaction.query("UPDATE $revision SET state = 'approved', reviewer = $reviewer, review_note = $note, reviewed_at = time::now() WHERE owner_id = $owner AND state = 'pending' RETURN NONE;").bind(("revision", value(revision))).bind(("reviewer", value(reviewer.clone()))).bind(("note", crate::engine::optional(note.clone()))).bind(("owner", value(owner.clone()))).await.map_err(|e| SurrealError::Query(e.to_string()))?.check().map_err(|e| SurrealError::Query(e.to_string()))?;
                let mut updated = transaction.query("UPDATE $swarm SET event_seq = event_seq + 1, updated_at = time::now() WHERE owner_id = $owner AND state = 'planning' RETURN AFTER;").bind(("swarm", value(swarm.clone()))).bind(("owner", value(owner.clone()))).await.map_err(|e| SurrealError::Query(e.to_string()))?.check().map_err(|e| SurrealError::Query(e.to_string()))?;
                let updated_swarms: Vec<SwarmRecord> = updated.take(0).map_err(|e| SurrealError::Query(e.to_string()))?; let seq = updated_swarms.first().map(|row| row.event_seq).ok_or_else(|| SurrealError::Record("swarm state changed during approval".into()))?;
                let mut event = surrealdb::types::Object::new(); event.insert("record_id", value(event_id.clone())); event.insert("owner_id", value(owner)); event.insert("entity_kind", value("swarm")); event.insert("entity_id", value(swarm_key)); event.insert("seq", value(seq)); event.insert("kind", value("swarm.plan_approved")); event.insert("from_state", surrealdb::types::Value::None); event.insert("to_state", surrealdb::types::Value::None); event.insert("actor", value(reviewer)); event.insert("message", crate::engine::optional(note)); event.insert("payload", value(serde_json::json!({"revision_id": revision_key, "version": version, "goal_id": goal_key}).to_string())); event.insert("created_at", value(Datetime::now()));
                transaction.query("CREATE type::record('workforce_event', $event) CONTENT $event_body RETURN NONE;").bind(("event", value(Self::id("workforce_event", &event_id)))).bind(("event_body", surrealdb::types::Value::from(event))).await.map_err(|e| SurrealError::Query(e.to_string()))?.check().map_err(|e| SurrealError::Query(e.to_string()))?;
                Ok(())
            })
        }).await
    }

    pub async fn get_task(&self, record_id: &str) -> SurrealResult<Option<TaskRecord>> {
        self.fetch(
            "SELECT * FROM $id",
            vec![("id", value(Self::id("task", record_id)))],
        )
        .await
    }

    pub async fn get_task_for_owner(
        &self,
        record_id: &str,
        owner_id: &str,
    ) -> SurrealResult<Option<TaskRecord>> {
        let rows: Vec<TaskRecord> = self
            .engine
            .query_with(
                "SELECT * FROM task WHERE record_id = $id AND owner_id = $owner LIMIT 1;",
                vec![("id", value(record_id)), ("owner", value(owner_id))],
            )
            .await?;
        Ok(rows.into_iter().next())
    }

    pub async fn task_for_run_for_owner(
        &self,
        run_id: &str,
        owner_id: &str,
    ) -> SurrealResult<Option<TaskRecord>> {
        let rows: Vec<TaskRecord> = self
            .engine
            .query_with(
                "SELECT * FROM task WHERE id IN (SELECT VALUE in FROM task_run WHERE out = $run AND owner_id = $owner) AND owner_id = $owner LIMIT 1;",
                vec![
                    ("run", value(Self::id("run", run_id))),
                    ("owner", value(owner_id)),
                ],
            )
            .await?;
        Ok(rows.into_iter().next())
    }

    pub async fn update_task_state_for_owner(
        &self,
        task_record_id: &str,
        owner_id: &str,
        next_state: &str,
    ) -> SurrealResult<()> {
        let next = phoenix_core::TaskState::parse(next_state)
            .ok_or_else(|| SurrealError::Record("invalid target task state".into()))?;
        if matches!(
            next,
            phoenix_core::TaskState::Running
                | phoenix_core::TaskState::Retrying
                | phoenix_core::TaskState::Verifying
                | phoenix_core::TaskState::Completed
                | phoenix_core::TaskState::Failed
                | phoenix_core::TaskState::Cancelled
                | phoenix_core::TaskState::Skipped
        ) {
            return Err(SurrealError::Record(
                "worker-owned task states require a live scheduler lease and the corresponding worker operation".into(),
            ));
        }
        let task_key = Self::id("task", task_record_id);
        let owner_id = owner_id.to_string();
        let next_state = next.as_str().to_string();
        self.engine
            .transaction(move |transaction| {
                Box::pin(async move {
                    let mut response = transaction
                        .query("SELECT * FROM $id WHERE owner_id = $owner;")
                        .bind(("id", value(task_key.clone())))
                        .bind(("owner", value(owner_id.clone())))
                        .await
                        .map_err(|error| {
                            SurrealError::Query(format!(
                                "cannot read task before state update: {error}"
                            ))
                        })?
                        .check()
                        .map_err(|error| {
                            SurrealError::Query(format!(
                                "cannot read task before state update: {error}"
                            ))
                        })?;
                    let tasks: Vec<TaskRecord> = response.take(0).map_err(|error| {
                        SurrealError::Query(format!(
                            "cannot decode task before state update: {error}"
                        ))
                    })?;
                    let Some(task) = tasks.into_iter().next() else {
                        return Err(SurrealError::Record(
                            "task does not exist for owner".into(),
                        ));
                    };
                    let current = phoenix_core::TaskState::parse(&task.state).ok_or_else(|| {
                        SurrealError::Record("invalid persisted task state".into())
                    })?;
                    let next = phoenix_core::TaskState::parse(&next_state).ok_or_else(|| {
                        SurrealError::Record("invalid target task state".into())
                    })?;
                    current
                        .transition_to(next)
                        .map_err(|error| SurrealError::Record(error.to_string()))?;
                    if next == phoenix_core::TaskState::Ready {
                        let mut dependency_response = transaction
                            .query(
                                "SELECT * FROM $task->task_dep->task \
                                 WHERE owner_id = $owner AND state NOT IN ['completed','skipped'] LIMIT 1;",
                            )
                            .bind(("task", value(task_key.clone())))
                            .bind(("owner", value(owner_id.clone())))
                            .await
                            .map_err(|error| {
                                SurrealError::Query(format!(
                                    "cannot verify task dependencies: {error}"
                                ))
                            })?
                            .check()
                            .map_err(|error| {
                                SurrealError::Query(format!(
                                    "cannot verify task dependencies: {error}"
                                ))
                            })?;
                        let unfinished: Vec<TaskRecord> = dependency_response.take(0).map_err(
                            |error| {
                                SurrealError::Query(format!(
                                    "cannot decode task dependencies: {error}"
                                ))
                            },
                        )?;
                        if !unfinished.is_empty() {
                            return Err(SurrealError::Record(
                                "task dependencies must complete successfully before the task becomes ready"
                                    .into(),
                            ));
                        }
                    }
                    transaction
                        .query(
                            "UPDATE $id SET state = $state, updated_at = time::now() \
                             WHERE owner_id = $owner;",
                        )
                        .bind(("id", value(task_key.clone())))
                        .bind(("state", value(next_state.clone())))
                        .bind(("owner", value(owner_id.clone())))
                        .await
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot update task state: {error}"))
                        })?
                        .check()
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot update task state: {error}"))
                        })?;

                    let mut cursor_response = transaction
                        .query(
                            "SELECT seq FROM task_event WHERE task_id = $task ORDER BY seq DESC LIMIT 1;",
                        )
                        .bind(("task", value(task_key.clone())))
                        .await
                        .map_err(|error| {
                            SurrealError::Query(format!(
                                "cannot read task event cursor: {error}"
                            ))
                        })?
                        .check()
                        .map_err(|error| {
                            SurrealError::Query(format!(
                                "cannot read task event cursor: {error}"
                            ))
                        })?;
                    let prior: Vec<RunEventCursor> = cursor_response.take(0).map_err(|error| {
                        SurrealError::Query(format!(
                            "cannot decode task event cursor: {error}"
                        ))
                    })?;
                    let event_id = format!("task_event_{}", uuid::Uuid::now_v7());
                    let event = TaskEventRecord {
                        id: Self::id("task_event", &event_id),
                        record_id: event_id,
                        owner_id,
                        task_id: task_key,
                        seq: prior.first().map_or(0, |event| event.seq + 1),
                        kind: "task.state_changed".into(),
                        from_state: Some(current.as_str().into()),
                        to_state: Some(next.as_str().into()),
                        worker_id: None,
                        detail: serde_json::json!({}).to_string(),
                        created_at: Datetime::now(),
                    };
                    transaction
                        .query("CREATE $id CONTENT $event;")
                        .bind(("id", value(event.id.clone())))
                        .bind(("event", value(event)))
                        .await
                        .map_err(|error| {
                            SurrealError::Query(format!(
                                "cannot journal task state change: {error}"
                            ))
                        })?
                        .check()
                        .map_err(|error| {
                            SurrealError::Query(format!(
                                "cannot journal task state change: {error}"
                            ))
                        })?;
                    Ok(())
                })
            })
            .await
    }

    pub async fn ready_tasks(
        &self,
        owner_id: &str,
        limit: usize,
    ) -> SurrealResult<Vec<TaskRecord>> {
        self.engine
            .query_with(
                "SELECT * FROM task WHERE owner_id = $owner AND state = 'ready' \
                 ORDER BY created_at ASC LIMIT $limit;",
                vec![("owner", value(owner_id)), ("limit", value(limit as i64))],
            )
            .await
    }

    pub async fn claim_task(
        &self,
        record_id: &str,
        owner: &str,
        lease_expires: &str,
    ) -> SurrealResult<bool> {
        let lease_expires = parse_datetime(lease_expires)?;
        let claimed: Vec<Claimed> = self
            .engine
            .query_with(
                "UPDATE task SET state = 'running', lease_owner = $owner, \
                 lease_expires = $until, attempt = attempt + 1, updated_at = time::now() \
                 WHERE record_id = $id AND state = 'ready' RETURN record_id;",
                vec![
                    ("id", value(record_id)),
                    ("owner", value(owner)),
                    ("until", value(lease_expires)),
                ],
            )
            .await?;
        Ok(!claimed.is_empty())
    }

    pub async fn renew_lease(
        &self,
        record_id: &str,
        owner: &str,
        lease_expires: &str,
    ) -> SurrealResult<bool> {
        let lease_expires = parse_datetime(lease_expires)?;
        let renewed: Vec<Claimed> = self
            .engine
            .query_with(
                "UPDATE task SET lease_expires = $until, updated_at = time::now() \
                 WHERE record_id = $id AND lease_owner = $owner AND state = 'running' \
                 RETURN record_id;",
                vec![
                    ("id", value(record_id)),
                    ("owner", value(owner)),
                    ("until", value(lease_expires)),
                ],
            )
            .await?;
        Ok(!renewed.is_empty())
    }

    pub async fn complete_task(
        &self,
        record_id: &str,
        owner: &str,
        state: &str,
        result: Option<&str>,
    ) -> SurrealResult<bool> {
        let completed: Vec<Claimed> = self
            .engine
            .query_with(
                "UPDATE task SET state = $state, result = $result, lease_owner = NONE, \
                 updated_at = time::now() \
                 WHERE record_id = $id AND lease_owner = $owner RETURN record_id;",
                vec![
                    ("id", value(record_id)),
                    ("owner", value(owner)),
                    ("state", value(state)),
                    (
                        "result",
                        match result {
                            Some(result) => value(result),
                            None => surrealdb::types::Value::None,
                        },
                    ),
                ],
            )
            .await?;
        Ok(!completed.is_empty())
    }

    pub async fn add_task_dependency(&self, task_id: &str, depends_on: &str) -> SurrealResult<()> {
        self.engine
            .execute_with(
                "RELATE $task->task_dep->$depends \
                 SET kind = 'depends_on', weight = 1, created_at = time::now();",
                vec![
                    ("task", value(Self::id("task", task_id))),
                    ("depends", value(Self::id("task", depends_on))),
                ],
            )
            .await
    }

    pub async fn task_dependencies(&self, task_id: &str) -> SurrealResult<Vec<TaskRecord>> {
        self.engine
            .query_with(
                "SELECT * FROM $task->task_dep->task;",
                vec![("task", value(Self::id("task", task_id)))],
            )
            .await
    }

    /// One bounded keyset page of a task's dependencies ordered by `record_id`.
    async fn task_dependencies_for_owner_page(
        &self,
        task_record_id: &str,
        owner_id: &str,
        cursor: Option<&str>,
        limit: usize,
    ) -> SurrealResult<(Vec<TaskRecord>, Option<String>)> {
        let limit = limit.clamp(1, 500);
        // One row past the page tells us whether a next page exists.
        let fetch = limit.saturating_add(1);
        let mut statement = String::from(
            "SELECT * FROM task WHERE owner_id = $owner \
             AND id IN (SELECT VALUE out FROM task_dep WHERE in = $task)",
        );
        let mut bindings = vec![
            ("task", value(Self::id("task", task_record_id))),
            ("owner", value(owner_id)),
            ("limit", value(fetch as i64)),
        ];
        if let Some(cursor) = cursor {
            statement.push_str(" AND record_id > $cursor");
            bindings.push(("cursor", value(cursor.to_owned())));
        }
        statement.push_str(" ORDER BY record_id ASC LIMIT $limit;");
        let mut rows: Vec<TaskRecord> = self.engine.query_with(&statement, bindings).await?;
        let next = if rows.len() > limit {
            rows.truncate(limit);
            rows.last().map(|row| row.record_id.clone())
        } else {
            None
        };
        Ok((rows, next))
    }

    pub async fn task_dependencies_for_owner(
        &self,
        task_record_id: &str,
        owner_id: &str,
    ) -> SurrealResult<Vec<TaskRecord>> {
        let mut rows = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let (mut page, next) = self
                .task_dependencies_for_owner_page(
                    task_record_id,
                    owner_id,
                    cursor.as_deref(),
                    Self::CORE_LIST_PAGE_SIZE,
                )
                .await?;
            rows.append(&mut page);
            match next {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        Ok(rows)
    }

    pub async fn completed_task_dependency_results_for_owner(
        &self,
        task_record_id: &str,
        owner_id: &str,
    ) -> SurrealResult<Vec<TaskRecord>> {
        self.engine
            .query_with(
                "SELECT * FROM $task->task_dep->task WHERE owner_id = $owner AND state = 'completed' AND result != NONE LIMIT 50;",
                vec![
                    ("task", value(Self::id("task", task_record_id))),
                    ("owner", value(owner_id)),
                ],
            )
            .await
    }

    pub async fn list_goal_task_dependency_edges_for_owner(
        &self,
        goal_record_id: &str,
        owner_id: &str,
    ) -> SurrealResult<Vec<TaskDependencyEdgeRecord>> {
        let mut rows = Vec::new();
        let mut cursor: Option<(String, String)> = None;
        loop {
            let mut statement = String::from(
                "SELECT in AS task, out AS dependency FROM task_dep \
                 WHERE in.goal_id = $goal AND out.goal_id = $goal AND in.owner_id = $owner",
            );
            let mut bindings = vec![
                ("goal", value(Self::id("goal", goal_record_id))),
                ("owner", value(owner_id)),
                ("limit", value((Self::CORE_LIST_PAGE_SIZE + 1) as i64)),
            ];
            if let Some((task, dependency)) = &cursor {
                statement.push_str(" AND (in > $c_in OR (in = $c_in AND out > $c_out))");
                bindings.push(("c_in", value(RecordId::new("task", task.clone()))));
                bindings.push(("c_out", value(RecordId::new("task", dependency.clone()))));
            }
            statement.push_str(" ORDER BY in ASC, out ASC LIMIT $limit;");
            let mut page: Vec<TaskDependencyEdgeRecord> =
                self.engine.query_with(&statement, bindings).await?;
            let next = if page.len() > Self::CORE_LIST_PAGE_SIZE {
                page.truncate(Self::CORE_LIST_PAGE_SIZE);
                page.last().map(|row| {
                    (
                        crate::repositories::common::record_key_from_id(&row.task),
                        crate::repositories::common::record_key_from_id(&row.dependency),
                    )
                })
            } else {
                None
            };
            rows.extend(page);
            match next {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        Ok(rows)
    }

    pub async fn list_goal_task_routes_for_owner(
        &self,
        goal_record_id: &str,
        owner_id: &str,
    ) -> SurrealResult<Vec<TaskRouteRecord>> {
        let mut rows = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let mut statement = String::from(
                "SELECT * FROM task_route WHERE owner_id = $owner AND goal_id = $goal",
            );
            let mut bindings = vec![
                ("goal", value(Self::id("goal", goal_record_id))),
                ("owner", value(owner_id)),
                ("limit", value((Self::CORE_LIST_PAGE_SIZE + 1) as i64)),
            ];
            if let Some(cursor) = &cursor {
                statement.push_str(" AND record_id > $cursor");
                bindings.push(("cursor", value(cursor.clone())));
            }
            statement.push_str(" ORDER BY record_id ASC LIMIT $limit;");
            let mut page: Vec<TaskRouteRecord> =
                self.engine.query_with(&statement, bindings).await?;
            let next = if page.len() > Self::CORE_LIST_PAGE_SIZE {
                page.truncate(Self::CORE_LIST_PAGE_SIZE);
                page.last().map(|row| row.record_id.clone())
            } else {
                None
            };
            rows.extend(page);
            match next {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        Ok(rows)
    }

    pub async fn task_dependents(&self, task_id: &str) -> SurrealResult<Vec<TaskRecord>> {
        self.engine
            .query_with(
                "SELECT * FROM $task<-task_dep<-task;",
                vec![("task", value(Self::id("task", task_id)))],
            )
            .await
    }

    pub async fn upsert_bot(&self, bot: &BotRecord) -> SurrealResult<()> {
        let id = Self::id("bot", &bot.record_id);
        let mut body = bot.clone();
        body.id = id.clone();
        self.upsert(id, body).await
    }

    pub async fn get_bot(&self, record_id: &str) -> SurrealResult<Option<BotRecord>> {
        self.fetch(
            "SELECT * FROM $id",
            vec![("id", value(Self::id("bot", record_id)))],
        )
        .await
    }

    pub async fn upsert_swarm(&self, swarm: &SwarmRecord) -> SurrealResult<()> {
        let id = Self::id("swarm", &swarm.record_id);
        let mut body = swarm.clone();
        body.id = id.clone();
        self.upsert(id, body).await
    }

    pub async fn get_swarm(&self, record_id: &str) -> SurrealResult<Option<SwarmRecord>> {
        self.fetch(
            "SELECT * FROM $id",
            vec![("id", value(Self::id("swarm", record_id)))],
        )
        .await
    }

    pub async fn add_swarm_member(&self, swarm_id: &str, bot_id: &str) -> SurrealResult<()> {
        self.engine
            .execute_with(
                "RELATE $swarm->swarm_member->$bot \
                 SET kind = 'member', weight = 1, created_at = time::now(), \
                     joined_at = time::now(), state = 'active';",
                vec![
                    ("swarm", value(Self::id("swarm", swarm_id))),
                    ("bot", value(Self::id("bot", bot_id))),
                ],
            )
            .await
    }

    pub async fn swarm_members(&self, swarm_id: &str) -> SurrealResult<Vec<BotRecord>> {
        self.engine
            .query_with(
                "SELECT * FROM $swarm->swarm_member->bot;",
                vec![("swarm", value(Self::id("swarm", swarm_id)))],
            )
            .await
    }

    pub async fn begin_tool_invocation_for_owner(
        &self,
        run_record_id: &str,
        owner_id: &str,
        call_id: &str,
        tool: &str,
        args_digest: &str,
        retry_safe: bool,
    ) -> SurrealResult<String> {
        if call_id.is_empty() || call_id.len() > 256 || tool.is_empty() || tool.len() > 128 {
            return Err(SurrealError::Record(
                "tool invocation identity is invalid".into(),
            ));
        }
        let record_id = format!("ti_{run_record_id}_{call_id}");
        let id = Self::id("tool_invocation", &record_id);
        let run_id = Self::id("run", run_record_id);
        let owner_id = owner_id.to_string();
        let call_id = call_id.to_string();
        let tool = tool.to_string();
        let args_digest = args_digest.to_string();
        self.engine
            .transaction(move |transaction| {
                Box::pin(async move {
                    let mut run_response = transaction
                        .query("SELECT owner_id FROM $run;")
                        .bind(("run", value(run_id.clone())))
                        .await
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot verify run owner: {error}"))
                        })?
                        .check()
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot verify run owner: {error}"))
                        })?;
                    let runs: Vec<RunOwner> = run_response.take(0).map_err(|error| {
                        SurrealError::Query(format!("cannot decode run owner: {error}"))
                    })?;
                    if !runs.first().is_some_and(|run| run.owner_id == owner_id) {
                        return Err(SurrealError::Record(
                            "tool invocation run does not belong to this owner".into(),
                        ));
                    }

                    let mut existing_response = transaction
                        .query("SELECT record_id, tool_name, args_digest, retry_safe FROM $id WHERE owner_id = $owner AND run_id = $run AND call_id = $call;")
                        .bind(("id", value(id.clone())))
                        .bind(("owner", value(owner_id.clone())))
                        .bind(("run", value(run_id.clone())))
                        .bind(("call", value(call_id.clone())))
                        .await
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot read tool invocation: {error}"))
                        })?
                        .check()
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot read tool invocation: {error}"))
                        })?;
                    let existing: Vec<ToolInvocationIdentity> =
                        existing_response.take(0).map_err(|error| {
                            SurrealError::Query(format!("cannot decode tool invocation: {error}"))
                        })?;
                    if let Some(existing) = existing.first() {
                        if existing.tool_name != tool
                            || existing.args_digest != args_digest
                            || existing.retry_safe != retry_safe
                        {
                            return Err(SurrealError::Record(
                                "tool call id was reused with a different effect identity".into(),
                            ));
                        }
                        return Ok(existing.record_id.clone());
                    }

                    transaction
                        .query(
                            "CREATE $id SET record_id = $record, owner_id = $owner, \
                             run_id = $run, call_id = $call, tool_name = $tool, \
                             args_digest = $digest, retry_safe = $retry, status = 'pending', \
                             started_at = time::now(), finished_at = NONE;",
                        )
                        .bind(("id", value(id.clone())))
                        .bind(("record", value(record_id.clone())))
                        .bind(("owner", value(owner_id.clone())))
                        .bind(("run", value(run_id.clone())))
                        .bind(("call", value(call_id.clone())))
                        .bind(("tool", value(tool.clone())))
                        .bind(("digest", value(args_digest.clone())))
                        .bind(("retry", value(retry_safe)))
                        .await
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot create tool invocation: {error}"))
                        })?
                        .check()
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot create tool invocation: {error}"))
                        })?;
                    Ok(record_id)
                })
            })
            .await
    }

    pub async fn finish_tool_invocation_for_owner(
        &self,
        run_record_id: &str,
        owner_id: &str,
        call_id: &str,
        status: &str,
    ) -> SurrealResult<()> {
        if !matches!(
            status,
            "completed" | "failed" | "denied" | "aborted" | "indeterminate"
        ) {
            return Err(SurrealError::Record(
                "tool invocation terminal status is invalid".into(),
            ));
        }
        let id = Self::id("tool_invocation", &format!("ti_{run_record_id}_{call_id}"));
        self.engine
            .execute_with(
                "UPDATE $id SET status = $status, finished_at = time::now() \
                 WHERE owner_id = $owner AND run_id = $run AND call_id = $call \
                 AND status = 'pending' RETURN NONE;",
                vec![
                    ("id", value(id)),
                    ("owner", value(owner_id.to_string())),
                    ("run", value(Self::id("run", run_record_id))),
                    ("call", value(call_id.to_string())),
                    ("status", value(status.to_string())),
                ],
            )
            .await
    }

    pub async fn latest_tool_invocation_for_owner(
        &self,
        run_record_id: &str,
        owner_id: &str,
        tool: &str,
        args_digest: &str,
    ) -> SurrealResult<Option<ToolInvocationRecord>> {
        self.tool_invocation_for_owner(run_record_id, owner_id, tool, args_digest, false)
            .await
    }

    pub async fn indeterminate_tool_invocation_for_owner(
        &self,
        run_record_id: &str,
        owner_id: &str,
        tool: &str,
        args_digest: &str,
    ) -> SurrealResult<Option<ToolInvocationRecord>> {
        self.tool_invocation_for_owner(run_record_id, owner_id, tool, args_digest, true)
            .await
    }

    async fn tool_invocation_for_owner(
        &self,
        run_record_id: &str,
        owner_id: &str,
        tool: &str,
        args_digest: &str,
        indeterminate_only: bool,
    ) -> SurrealResult<Option<ToolInvocationRecord>> {
        let filter = if indeterminate_only {
            "AND status = 'indeterminate' AND retry_safe = false "
        } else {
            ""
        };
        let query = format!(
            "SELECT * FROM tool_invocation WHERE owner_id = $owner AND run_id = $run \
             AND tool_name = $tool AND args_digest = $digest {filter}\
             ORDER BY started_at DESC LIMIT 1;"
        );
        let rows: Vec<ToolInvocationRecord> = self
            .engine
            .query_with(
                &query,
                vec![
                    ("owner", value(owner_id.to_string())),
                    ("run", value(Self::id("run", run_record_id))),
                    ("tool", value(tool.to_string())),
                    ("digest", value(args_digest.to_string())),
                ],
            )
            .await?;
        Ok(rows.into_iter().next())
    }

    pub async fn mark_pending_tool_invocations_indeterminate_for_owner(
        &self,
        owner_id: &str,
    ) -> SurrealResult<usize> {
        self.mark_pending_invocations(owner_id, None).await
    }

    pub async fn mark_pending_tool_invocations_indeterminate_for_run(
        &self,
        run_record_id: &str,
        owner_id: &str,
    ) -> SurrealResult<usize> {
        self.mark_pending_invocations(owner_id, Some(run_record_id))
            .await
    }

    async fn mark_pending_invocations(
        &self,
        owner_id: &str,
        run_record_id: Option<&str>,
    ) -> SurrealResult<usize> {
        let owner_id = owner_id.to_string();
        let run_id = run_record_id.map(|id| Self::id("run", id));
        self.engine
            .transaction(move |transaction| {
                Box::pin(async move {
                    let (count_query, update_query) = match run_id.as_ref() {
                        Some(_) => (
                            "SELECT count() AS total FROM tool_invocation \
                             WHERE owner_id = $owner AND run_id = $run AND status = 'pending' \
                             GROUP ALL;",
                            "UPDATE tool_invocation SET status = 'indeterminate', \
                             finished_at = time::now() WHERE owner_id = $owner AND run_id = $run \
                             AND status = 'pending' RETURN NONE;",
                        ),
                        None => (
                            "SELECT count() AS total FROM tool_invocation \
                             WHERE owner_id = $owner AND status = 'pending' GROUP ALL;",
                            "UPDATE tool_invocation SET status = 'indeterminate', \
                             finished_at = time::now() WHERE owner_id = $owner \
                             AND status = 'pending' RETURN NONE;",
                        ),
                    };
                    let mut count_response = transaction
                        .query(count_query)
                        .bind(("owner", value(owner_id.clone())))
                        .bind(("run", value(run_id.clone())))
                        .await
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot count pending tools: {error}"))
                        })?
                        .check()
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot count pending tools: {error}"))
                        })?;
                    let counts: Vec<Count> = count_response.take(0).map_err(|error| {
                        SurrealError::Query(format!("cannot decode pending tools: {error}"))
                    })?;
                    let total = counts.first().map(|count| count.total).unwrap_or(0).max(0);
                    transaction
                        .query(update_query)
                        .bind(("owner", value(owner_id.clone())))
                        .bind(("run", value(run_id.clone())))
                        .await
                        .map_err(|error| {
                            SurrealError::Query(format!(
                                "cannot mark pending tools indeterminate: {error}"
                            ))
                        })?
                        .check()
                        .map_err(|error| {
                            SurrealError::Query(format!(
                                "cannot mark pending tools indeterminate: {error}"
                            ))
                        })?;
                    Ok(total as usize)
                })
            })
            .await
    }

    pub async fn list_tool_invocations_for_owner(
        &self,
        run_record_id: &str,
        owner_id: &str,
    ) -> SurrealResult<Vec<ToolInvocationRecord>> {
        self.engine
            .query_with(
                "SELECT * FROM tool_invocation WHERE owner_id = $owner AND run_id = $run \
                 ORDER BY started_at ASC, call_id ASC;",
                vec![
                    ("owner", value(owner_id.to_string())),
                    ("run", value(Self::id("run", run_record_id))),
                ],
            )
            .await
    }

    pub async fn reconcile_indeterminate_tool_invocation_for_owner(
        &self,
        run_record_id: &str,
        owner_id: &str,
        call_id: &str,
        disposition: &str,
        reviewer: &str,
        reason: &str,
        evidence: &serde_json::Value,
    ) -> SurrealResult<ToolEffectReconciliationRecord> {
        if !matches!(disposition, "applied" | "not_applied" | "still_uncertain")
            || owner_id.trim().is_empty()
            || reviewer.trim().is_empty()
            || reviewer.len() > 256
            || call_id.trim().is_empty()
            || call_id.len() > 256
            || reason.trim().is_empty()
            || reason.len() > 2_000
            || serde_json::to_vec(evidence).map_or(true, |bytes| bytes.len() > 8_000)
        {
            return Err(SurrealError::Record(
                "invalid tool-effect reconciliation decision".into(),
            ));
        }
        let owner = owner_id.to_owned();
        let run_key = run_record_id.to_owned();
        let run = Self::id("run", run_record_id);
        let call = call_id.to_owned();
        let reviewer = reviewer.to_owned();
        let reason = reason.to_owned();
        let disposition = disposition.to_owned();
        let evidence_json = serde_json::to_string(evidence)
            .map_err(|error| SurrealError::Record(error.to_string()))?;
        self.engine.transaction(move |transaction| {
            Box::pin(async move {
                let invocation_id = Self::id("tool_invocation", &format!("ti_{run_key}_{call}"));
                let mut invocation = transaction
                    .query("SELECT record_id FROM $id WHERE owner_id = $owner AND run_id = $run AND call_id = $call AND status = 'indeterminate' LIMIT 1 FOR UPDATE;")
                    .bind(("id", value(invocation_id)))
                    .bind(("owner", value(owner.clone())))
                    .bind(("run", value(run.clone())))
                    .bind(("call", value(call.clone())))
                    .await
                    .map_err(|error| SurrealError::Query(error.to_string()))?
                    .check()
                    .map_err(|error| SurrealError::Query(error.to_string()))?;
                if invocation.take::<Vec<RecordIdentity>>(0)
                    .map_err(|error| SurrealError::Record(error.to_string()))?.is_empty()
                {
                    return Err(SurrealError::Record(
                        "only an owner-scoped indeterminate tool invocation can be reconciled".into(),
                    ));
                }
                let record_id = format!("ter_{}", uuid::Uuid::now_v7());
                let record = ToolEffectReconciliationRecord {
                    id: Self::id("tool_effect_reconciliation", &record_id),
                    record_id,
                    owner_id: owner,
                    run_id: run,
                    call_id: call,
                    disposition,
                    reviewer,
                    reason,
                    evidence_json,
                    created_at: Datetime::now(),
                };
                transaction.query("CREATE $id CONTENT $record RETURN AFTER;")
                    .bind(("id", value(record.id.clone())))
                    .bind(("record", value(record.clone())))
                    .await
                    .map_err(|error| SurrealError::Query(error.to_string()))?
                    .check()
                    .map_err(|error| SurrealError::Query(error.to_string()))?;
                Ok(record)
            })
        }).await
    }

    pub async fn list_tool_effect_reconciliations_for_owner(
        &self,
        run_record_id: &str,
        owner_id: &str,
        call_id: &str,
    ) -> SurrealResult<Vec<ToolEffectReconciliationRecord>> {
        self.engine.query_with(
            "SELECT * FROM tool_effect_reconciliation WHERE owner_id = $owner AND run_id = $run AND call_id = $call ORDER BY created_at ASC, record_id ASC;",
            vec![
                ("owner", value(owner_id.to_owned())),
                ("run", value(Self::id("run", run_record_id))),
                ("call", value(call_id.to_owned())),
            ],
        ).await
    }

    pub async fn create_approval(&self, approval: &ApprovalRecord) -> SurrealResult<()> {
        let id = Self::id("approval", &approval.record_id);
        let mut body = approval.clone();
        body.id = id.clone();
        self.upsert(id, body).await
    }

    pub async fn get_approval(&self, record_id: &str) -> SurrealResult<Option<ApprovalRecord>> {
        self.fetch(
            "SELECT * FROM $id",
            vec![("id", value(Self::id("approval", record_id)))],
        )
        .await
    }

    pub async fn pending_approvals(
        &self,
        owner_id: &str,
        limit: usize,
    ) -> SurrealResult<Vec<ApprovalRecord>> {
        self.engine
            .query_with(
                "SELECT * FROM approval WHERE owner_id = $owner AND state = 'pending' \
                 ORDER BY created_at ASC LIMIT $limit;",
                vec![("owner", value(owner_id)), ("limit", value(limit as i64))],
            )
            .await
    }

    pub async fn decide_approval(
        &self,
        record_id: &str,
        state: &str,
        decided_by: &str,
        reason: Option<&str>,
    ) -> SurrealResult<bool> {
        let decided: Vec<Claimed> = self
            .engine
            .query_with(
                "UPDATE approval SET state = $state, decided_by = $by, decided_at = time::now(), \
                 reason = $reason WHERE record_id = $id AND state = 'pending' RETURN record_id;",
                vec![
                    ("id", value(record_id)),
                    ("state", value(state)),
                    ("by", value(decided_by)),
                    (
                        "reason",
                        match reason {
                            Some(reason) => value(reason),
                            None => surrealdb::types::Value::None,
                        },
                    ),
                ],
            )
            .await?;
        Ok(!decided.is_empty())
    }

    pub async fn create_approval_for_owner(&self, approval: &ApprovalRecord) -> SurrealResult<()> {
        let id = Self::id("approval", &approval.record_id);
        let mut body = approval.clone();
        body.id = id.clone();
        self.upsert(id, body).await
    }

    pub async fn get_approval_for_owner(
        &self,
        owner_id: &str,
        record_id: &str,
    ) -> SurrealResult<Option<ApprovalRecord>> {
        self.fetch(
            "SELECT * FROM $id WHERE owner_id = $owner",
            vec![
                ("id", value(Self::id("approval", record_id))),
                ("owner", value(owner_id)),
            ],
        )
        .await
    }

    pub async fn get_approval_for_call_for_owner(
        &self,
        owner_id: &str,
        run_id: &str,
        call_id: &str,
    ) -> SurrealResult<Option<ApprovalRecord>> {
        let run_rid = Self::id("run", run_id);
        self.fetch(
            "SELECT * FROM approval WHERE owner_id = $owner AND run_id = $run AND call_id = $call \
             ORDER BY created_at DESC LIMIT 1;",
            vec![
                ("owner", value(owner_id)),
                ("run", value(run_rid)),
                ("call", value(call_id)),
            ],
        )
        .await
    }

    pub async fn list_pending_approvals_for_owner(
        &self,
        owner_id: &str,
        limit: usize,
    ) -> SurrealResult<Vec<ApprovalRecord>> {
        self.engine
            .query_with(
                "SELECT * FROM approval WHERE owner_id = $owner AND state = 'pending' \
                 ORDER BY created_at ASC LIMIT $limit;",
                vec![("owner", value(owner_id)), ("limit", value(limit as i64))],
            )
            .await
    }

    pub async fn list_resumable_approvals_for_owner(
        &self,
        owner_id: &str,
        limit: usize,
    ) -> SurrealResult<Vec<ApprovalRecord>> {
        self.engine
            .query_with(
                "SELECT * FROM approval WHERE owner_id = $owner \
                 AND state IN ['pending', 'approved', 'denied'] AND consumed_at IS NONE \
                 AND call_id != '' AND thread_id IS NOT NONE AND run_id IS NOT NONE \
                 AND run_id.owner_id = $owner AND run_id.cancel_requested = false \
                 AND run_id.state IN ['awaiting_approval', 'ready'] \
                 ORDER BY created_at ASC, record_id ASC LIMIT $limit;",
                vec![
                    ("owner", value(owner_id)),
                    ("limit", value(limit.min(200) as i64)),
                ],
            )
            .await
    }

    pub async fn consume_tool_approval_for_owner(
        &self,
        owner_id: &str,
        approval_id: &str,
    ) -> SurrealResult<bool> {
        let consumed: Vec<Claimed> = self
            .engine
            .query_with(
                "UPDATE approval SET state = 'consumed', consumed_at = time::now(), arguments = NONE \
                 WHERE owner_id = $owner AND record_id = $id AND state IN ['approved', 'denied'] \
                 AND consumed_at IS NONE RETURN record_id;",
                vec![
                    ("owner", value(owner_id)),
                    ("id", value(approval_id)),
                ],
            )
            .await?;
        Ok(!consumed.is_empty())
    }

    pub async fn expire_tool_approval_for_owner(
        &self,
        owner_id: &str,
        approval_id: &str,
    ) -> SurrealResult<bool> {
        let owner_id = owner_id.to_string();
        let rid = Self::id("approval", approval_id);
        self.engine.transaction(move |transaction| {
            Box::pin(async move {
                let mut response = transaction.query("SELECT * FROM $id WHERE owner_id = $owner AND state IN ['pending','approved'];")
                    .bind(("id", value(rid.clone()))).bind(("owner", value(owner_id.clone())))
                    .await.map_err(|error| SurrealError::Query(format!("cannot inspect approval expiry: {error}")))?
                    .check().map_err(|error| SurrealError::Query(format!("cannot inspect approval expiry: {error}")))?;
                let approvals: Vec<ApprovalRecord> = response.take(0).map_err(|error| SurrealError::Query(format!("cannot decode approval expiry: {error}")))?;
                let Some(approval) = approvals.into_iter().next() else { return Ok(false); };
                let expiry = approval.expires_at.unwrap_or_else(Datetime::now);
                let mut expiry_response = transaction.query("RETURN $expires <= time::now();")
                    .bind(("expires", value(expiry))).await
                    .map_err(|error| SurrealError::Query(format!("cannot check approval expiry: {error}")))?
                    .check().map_err(|error| SurrealError::Query(format!("cannot check approval expiry: {error}")))?;
                let expired: Vec<bool> = expiry_response.take(0).map_err(|error| SurrealError::Query(format!("cannot decode approval expiry: {error}")))?;
                if !expired.first().copied().unwrap_or(false) { return Ok(false); }
                transaction.query("UPDATE $id SET state = 'expired', arguments = NONE WHERE owner_id = $owner AND state IN ['pending','approved'];")
                    .bind(("id", value(rid))).bind(("owner", value(owner_id.clone())))
                    .await.map_err(|error| SurrealError::Query(format!("cannot expire approval: {error}")))?
                    .check().map_err(|error| SurrealError::Query(format!("cannot expire approval: {error}")))?;
                if let Some(run_id) = approval.run_id {
                    let mut run_response = transaction.query("SELECT state, cancel_requested, thread_id FROM $run WHERE owner_id = $owner;")
                        .bind(("run", value(run_id.clone()))).bind(("owner", value(owner_id.clone())))
                        .await.map_err(|error| SurrealError::Query(format!("cannot inspect expired approval run: {error}")))?
                        .check().map_err(|error| SurrealError::Query(format!("cannot inspect expired approval run: {error}")))?;
                    let runs: Vec<ApprovalRunContext> = run_response.take(0).map_err(|error| SurrealError::Query(format!("cannot decode expired approval run: {error}")))?;
                    if let Some(run) = runs.into_iter().next().filter(|run| matches!(run.state.as_str(), "awaiting_approval" | "ready")) {
                        let target = if run.cancel_requested { "cancelled" } else { "failed" };
                        transaction.query("UPDATE $run SET state = $target, ended_at = time::now(), updated_at = time::now(), error = IF error = NONE THEN 'approval request expired' ELSE error END, checkpoint = NONE WHERE owner_id = $owner AND state IN ['awaiting_approval','ready'];")
                            .bind(("run", value(run_id.clone()))).bind(("owner", value(owner_id.clone())))
                            .bind(("target", value(target))).await
                            .map_err(|error| SurrealError::Query(format!("cannot finish expired approval run: {error}")))?
                            .check().map_err(|error| SurrealError::Query(format!("cannot finish expired approval run: {error}")))?;
                        append_run_event_tx(transaction, &run_id, &owner_id, "run.state_changed", serde_json::json!({"from":run.state,"to":target,"reason":"approval_expired"}), Datetime::now()).await?;
                    }
                }
                Ok(true)
            })
        }).await
    }
    pub async fn create_tool_approval_for_owner(
        &self,
        approval: &ApprovalRecord,
    ) -> SurrealResult<()> {
        self.create_approval_for_owner(approval).await
    }

    pub async fn create_tool_approval_for_owner_with_checkpoint(
        &self,
        approval: &ApprovalRecord,
        checkpoint_json: &str,
    ) -> SurrealResult<ApprovalRecord> {
        if approval.call_id.is_empty()
            || approval.call_id.len() > 256
            || approval.tool_name.is_empty()
            || approval.tool_name.len() > 128
            || approval
                .arguments
                .as_ref()
                .is_none_or(|args| args.len() > 2 * 1024 * 1024)
            || checkpoint_json.len() > 16 * 1024
            || approval
                .reason
                .as_ref()
                .is_some_and(|reason| reason.len() > 4096)
        {
            return Err(SurrealError::Record(
                "approval request exceeds its identity or size limits".into(),
            ));
        }
        let run_id = approval
            .run_id
            .clone()
            .ok_or_else(|| SurrealError::Record("approval requires a run".into()))?;
        let thread_id = approval
            .thread_id
            .clone()
            .ok_or_else(|| SurrealError::Record("approval requires a thread".into()))?;
        let approval = approval.clone();
        let owner_id = approval.owner_id.clone();
        let checkpoint_json = checkpoint_json.to_string();
        self.engine.transaction(move |transaction| {
            Box::pin(async move {
                let mut response = transaction.query("SELECT state, cancel_requested, thread_id FROM $id WHERE owner_id = $owner;")
                    .bind(("id", value(run_id.clone()))).bind(("owner", value(owner_id.clone())))
                    .await.map_err(|error| SurrealError::Query(format!("cannot verify approval run: {error}")))?
                    .check().map_err(|error| SurrealError::Query(format!("cannot verify approval run: {error}")))?;
                let runs: Vec<ApprovalRunContext> = response.take(0).map_err(|error| SurrealError::Query(format!("cannot decode approval run: {error}")))?;
                let Some(run) = runs.into_iter().next() else { return Err(SurrealError::Record("approval run does not exist for owner".into())); };
                if run.state != "running" || run.cancel_requested || run.thread_id.as_ref() != Some(&thread_id) {
                    return Err(SurrealError::Record("approval requires an active, uncancelled run in the same thread".into()));
                }
                let mut prior_response = transaction.query("SELECT * FROM approval WHERE owner_id = $owner AND run_id = $run AND call_id = $call AND state IN ['pending','approved'] LIMIT 1;")
                    .bind(("owner", value(owner_id.clone()))).bind(("run", value(run_id.clone())))
                    .bind(("call", value(approval.call_id.clone())))
                    .await.map_err(|error| SurrealError::Query(format!("cannot check prior approval: {error}")))?
                    .check().map_err(|error| SurrealError::Query(format!("cannot check prior approval: {error}")))?;
                let prior: Vec<ApprovalRecord> = prior_response.take(0).map_err(|error| SurrealError::Query(format!("cannot decode prior approval: {error}")))?;
                if let Some(prior) = prior.into_iter().next() {
                    if prior.argument_digest != approval.argument_digest {
                        return Err(SurrealError::Record("tool call id is already bound to different arguments".into()));
                    }
                    return Ok(prior);
                }
                let now = Datetime::now();
                let mut body = approval.clone();
                body.id = Self::id("approval", &body.record_id);
                body.state = "pending".into();
                body.decided_by = None; body.decided_at = None; body.consumed_at = None;
                body.decision_scope = None; body.note = None; body.created_at = now;
                transaction.query("CREATE $id CONTENT $body;")
                    .bind(("id", value(body.id.clone()))).bind(("body", value(body.clone())))
                    .await.map_err(|error| SurrealError::Query(format!("cannot create approval: {error}")))?
                    .check().map_err(|error| SurrealError::Query(format!("cannot create approval: {error}")))?;
                transaction.query("UPDATE $run SET state = 'awaiting_approval', checkpoint = $checkpoint, updated_at = time::now() WHERE owner_id = $owner AND state = 'running' AND cancel_requested = false;")
                    .bind(("run", value(run_id.clone()))).bind(("owner", value(owner_id.clone())))
                    .bind(("checkpoint", value(checkpoint_json)))
                    .await.map_err(|error| SurrealError::Query(format!("cannot park approval run: {error}")))?
                    .check().map_err(|error| SurrealError::Query(format!("cannot park approval run: {error}")))?;
                append_run_event_tx(transaction, &run_id, &owner_id, "approval.requested", serde_json::json!({
                    "approval_id": body.record_id, "tool": body.tool_name, "call_id": body.call_id,
                    "risk": body.risk, "reason": body.reason, "argument_digest": body.argument_digest,
                    "expires_at": body.expires_at,
                }), now).await?;
                append_run_event_tx(transaction, &run_id, &owner_id, "run.state_changed", serde_json::json!({"from":"running","to":"awaiting_approval"}), now).await?;
                Ok(body)
            })
        }).await
    }

    pub async fn decide_tool_approval_for_owner(
        &self,
        approval_id: &str,
        owner_id: &str,
        allow: bool,
        actor: &str,
        note: Option<&str>,
        scope: Option<&str>,
    ) -> SurrealResult<ApprovalRecord> {
        let actor = actor.trim();
        if actor.is_empty()
            || actor.len() > 128
            || note.is_some_and(|s| s.len() > 1024)
            || scope.is_some_and(|s| s != "session")
        {
            return Err(SurrealError::Record(
                "approval actor, note, or scope is invalid".into(),
            ));
        }
        let approval_id = approval_id.to_string();
        let owner_id = owner_id.to_string();
        let actor = actor.to_string();
        let note = note.map(str::to_string);
        let scope = scope.map(str::to_string);
        let rid = Self::id("approval", &approval_id);
        self.engine.transaction(move |transaction| {
            Box::pin(async move {
                let mut response = transaction.query("SELECT * FROM $id WHERE owner_id = $owner;")
                    .bind(("id", value(rid.clone()))).bind(("owner", value(owner_id.clone())))
                    .await.map_err(|error| SurrealError::Query(format!("cannot read approval for decision: {error}")))?
                    .check().map_err(|error| SurrealError::Query(format!("cannot read approval for decision: {error}")))?;
                let rows: Vec<ApprovalRecord> = response.take(0).map_err(|error| SurrealError::Query(format!("cannot decode approval: {error}")))?;
                let Some(mut approval) = rows.into_iter().next() else { return Err(SurrealError::Record("approval does not exist for owner".into())); };
                if approval.state != "pending" { return Err(SurrealError::Record("approval has already been decided or is no longer usable".into())); }
                let run_id = approval.run_id.clone().ok_or_else(|| SurrealError::Record("approval has no run".into()))?;
                let mut run_response = transaction.query("SELECT state, cancel_requested, thread_id FROM $id WHERE owner_id = $owner;")
                    .bind(("id", value(run_id.clone()))).bind(("owner", value(owner_id.clone())))
                    .await.map_err(|error| SurrealError::Query(format!("cannot verify approval run: {error}")))?
                    .check().map_err(|error| SurrealError::Query(format!("cannot verify approval run: {error}")))?;
                let runs: Vec<ApprovalRunContext> = run_response.take(0).map_err(|error| SurrealError::Query(format!("cannot decode approval run: {error}")))?;
                let Some(run) = runs.into_iter().next() else { return Err(SurrealError::Record("approval run does not exist for owner".into())); };
                let expiry = approval.expires_at.unwrap_or_else(Datetime::now);
                let mut expiry_response = transaction.query("RETURN $expires <= time::now();")
                    .bind(("expires", value(expiry))).await
                    .map_err(|error| SurrealError::Query(format!("cannot check approval expiry: {error}")))?
                    .check().map_err(|error| SurrealError::Query(format!("cannot check approval expiry: {error}")))?;
                let expired: Vec<bool> = expiry_response.take(0).map_err(|error| SurrealError::Query(format!("cannot decode approval expiry: {error}")))?;
                let expired = expired.first().copied().unwrap_or(true);
                if run.state != "awaiting_approval" || run.cancel_requested || expired {
                    transaction.query("UPDATE $id SET state = 'expired', arguments = NONE WHERE owner_id = $owner AND state = 'pending';")
                        .bind(("id", value(rid.clone()))).bind(("owner", value(owner_id.clone())))
                        .await.map_err(|error| SurrealError::Query(format!("cannot expire stale approval: {error}")))?
                        .check().map_err(|error| SurrealError::Query(format!("cannot expire stale approval: {error}")))?;
                    if run.state == "awaiting_approval" {
                        let target = if run.cancel_requested { "cancelled" } else { "failed" };
                        transaction.query("UPDATE $run SET state = $target, ended_at = time::now(), updated_at = time::now(), error = $error, checkpoint = NONE WHERE owner_id = $owner AND state = 'awaiting_approval';")
                            .bind(("run", value(run_id.clone()))).bind(("owner", value(owner_id.clone())))
                            .bind(("target", value(target))).bind(("error", value(if run.cancel_requested {"run cancelled while awaiting approval"} else {"approval request expired"})))
                            .await.map_err(|error| SurrealError::Query(format!("cannot finish stale approval run: {error}")))?
                            .check().map_err(|error| SurrealError::Query(format!("cannot finish stale approval run: {error}")))?;
                        append_run_event_tx(transaction, &run_id, &owner_id, "run.state_changed", serde_json::json!({"from":"awaiting_approval","to":target,"reason":if run.cancel_requested {"cancelled"} else {"approval_expired"}}), Datetime::now()).await?;
                    }
                    return Ok(None);
                }
                let decision = if allow { "approved" } else { "denied" };
                let decided_at = Datetime::now();
                let decision_sql = if allow {
                    "UPDATE $id SET state = $decision, decided_by = $actor, decided_at = $at, note = $note, decision_scope = $scope WHERE owner_id = $owner AND state = 'pending';"
                } else {
                    "UPDATE $id SET state = $decision, decided_by = $actor, decided_at = $at, note = $note, decision_scope = NONE, arguments = NONE WHERE owner_id = $owner AND state = 'pending';"
                };
                transaction.query(decision_sql)
                    .bind(("id", value(rid.clone()))).bind(("owner", value(owner_id.clone())))
                    .bind(("decision", value(decision))).bind(("actor", value(actor.clone())))
                    .bind(("at", value(decided_at))).bind(("note", optional(note.clone())))
                    .bind(("scope", optional(if allow { scope.clone() } else { None })))
                    .await.map_err(|error| SurrealError::Query(format!("cannot record approval decision: {error}")))?
                    .check().map_err(|error| SurrealError::Query(format!("cannot record approval decision: {error}")))?;
                append_run_event_tx(transaction, &run_id, &owner_id, "approval.decided", serde_json::json!({
                    "approval_id": approval_id, "decision": decision, "actor": actor,
                    "note": note, "scope": if allow { scope.clone() } else { None },
                    "argument_digest": approval.argument_digest,
                }), decided_at).await?;
                if approval.thread_id.is_some() {
                    transaction.query("UPDATE $run SET state = 'ready', updated_at = time::now() WHERE owner_id = $owner AND state = 'awaiting_approval';")
                        .bind(("run", value(run_id.clone()))).bind(("owner", value(owner_id.clone())))
                        .await.map_err(|error| SurrealError::Query(format!("cannot ready decided run: {error}")))?
                        .check().map_err(|error| SurrealError::Query(format!("cannot ready decided run: {error}")))?;
                    append_run_event_tx(transaction, &run_id, &owner_id, "run.state_changed", serde_json::json!({"from":"awaiting_approval","to":"ready"}), decided_at).await?;
                }
                approval.state = decision.into(); approval.decided_by = Some(actor);
                approval.decided_at = Some(decided_at); approval.note = note;
                approval.decision_scope = if allow { scope } else { None };
                if !allow { approval.arguments = None; }
                Ok(Some(approval))
            })
        }).await?.ok_or_else(|| SurrealError::Record("approval is expired or its run is no longer awaiting approval".into()))
    }

    pub async fn consume_tool_approval_for_owner_record(
        &self,
        owner_id: &str,
        approval_id: &str,
    ) -> SurrealResult<ApprovalRecord> {
        let owner_id = owner_id.to_string();
        let approval_id = approval_id.to_string();
        let rid = Self::id("approval", &approval_id);
        self.engine.transaction(move |transaction| {
            Box::pin(async move {
                let mut response = transaction.query("SELECT * FROM $id WHERE owner_id = $owner;")
                    .bind(("id", value(rid.clone()))).bind(("owner", value(owner_id.clone())))
                    .await.map_err(|error| SurrealError::Query(format!("cannot read approval to consume: {error}")))?
                    .check().map_err(|error| SurrealError::Query(format!("cannot read approval to consume: {error}")))?;
                let rows: Vec<ApprovalRecord> = response.take(0).map_err(|error| SurrealError::Query(format!("cannot decode approval to consume: {error}")))?;
                let Some(mut approval) = rows.into_iter().next() else { return Err(SurrealError::Record("approval does not exist for owner".into())); };
                if !matches!(approval.state.as_str(), "approved" | "denied") || approval.consumed_at.is_some()
                    || (approval.state == "approved" && approval.arguments.is_none()) {
                    return Err(SurrealError::Record("approval is unresolved, expired, or has already been consumed".into()));
                }
                let run_id = approval.run_id.clone().ok_or_else(|| SurrealError::Record("approval has no run".into()))?;
                let mut run_response = transaction.query("SELECT state, cancel_requested, thread_id FROM $id WHERE owner_id = $owner;")
                    .bind(("id", value(run_id.clone()))).bind(("owner", value(owner_id.clone())))
                    .await.map_err(|error| SurrealError::Query(format!("cannot verify run before consume: {error}")))?
                    .check().map_err(|error| SurrealError::Query(format!("cannot verify run before consume: {error}")))?;
                let runs: Vec<ApprovalRunContext> = run_response.take(0).map_err(|error| SurrealError::Query(format!("cannot decode run before consume: {error}")))?;
                let Some(run) = runs.into_iter().next() else { return Err(SurrealError::Record("approval run does not exist for owner".into())); };
                let expiry = approval.expires_at.unwrap_or_else(Datetime::now);
                let mut expiry_response = transaction.query("RETURN $expires <= time::now();").bind(("expires", value(expiry))).await
                    .map_err(|error| SurrealError::Query(format!("cannot check approval expiry: {error}")))?
                    .check().map_err(|error| SurrealError::Query(format!("cannot check approval expiry: {error}")))?;
                let expired: Vec<bool> = expiry_response.take(0).map_err(|error| SurrealError::Query(format!("cannot decode approval expiry: {error}")))?;
                if expired.first().copied().unwrap_or(true) || run.state != "ready" || run.cancel_requested {
                    return Err(SurrealError::Record("approval expired or run is no longer ready to resume".into()));
                }
                transaction.query("UPDATE $id SET state = 'consumed', consumed_at = time::now(), arguments = NONE WHERE owner_id = $owner AND state IN ['approved','denied'] AND consumed_at = NONE;")
                    .bind(("id", value(rid.clone()))).bind(("owner", value(owner_id.clone())))
                    .await.map_err(|error| SurrealError::Query(format!("cannot consume approval: {error}")))?
                    .check().map_err(|error| SurrealError::Query(format!("cannot consume approval: {error}")))?;
                transaction.query("UPDATE $run SET state = 'running', updated_at = time::now() WHERE owner_id = $owner AND state = 'ready' AND cancel_requested = false;")
                    .bind(("run", value(run_id.clone()))).bind(("owner", value(owner_id.clone())))
                    .await.map_err(|error| SurrealError::Query(format!("cannot resume approved run: {error}")))?
                    .check().map_err(|error| SurrealError::Query(format!("cannot resume approved run: {error}")))?;
                append_run_event_tx(transaction, &run_id, &owner_id, "run.resumed", serde_json::json!({}), Datetime::now()).await?;
                approval.state = "consumed".into(); approval.consumed_at = Some(Datetime::now());
                Ok(approval)
            })
        }).await
    }

    pub async fn revoke_tool_approval_for_owner(
        &self,
        owner_id: &str,
        approval_id: &str,
        reason: &str,
    ) -> SurrealResult<()> {
        if reason.is_empty() || reason.len() > 1024 {
            return Err(SurrealError::Record(
                "approval revocation reason is invalid".into(),
            ));
        }
        let owner_id = owner_id.to_string();
        let approval_id = approval_id.to_string();
        let reason = reason.to_string();
        let rid = Self::id("approval", &approval_id);
        self.engine.transaction(move |transaction| {
            Box::pin(async move {
                let mut response = transaction.query("SELECT * FROM $id WHERE owner_id = $owner AND state = 'approved';")
                    .bind(("id", value(rid.clone()))).bind(("owner", value(owner_id.clone())))
                    .await.map_err(|error| SurrealError::Query(format!("cannot read approval to revoke: {error}")))?
                    .check().map_err(|error| SurrealError::Query(format!("cannot read approval to revoke: {error}")))?;
                let approvals: Vec<ApprovalRecord> = response.take(0).map_err(|error| SurrealError::Query(format!("cannot decode approval to revoke: {error}")))?;
                let Some(approval) = approvals.into_iter().next() else { return Err(SurrealError::Record("approval is no longer revocable".into())); };
                let run_id = approval.run_id.clone().ok_or_else(|| SurrealError::Record("approval has no run".into()))?;
                transaction.query("UPDATE $id SET state = 'revoked', arguments = NONE WHERE owner_id = $owner AND state = 'approved';")
                    .bind(("id", value(rid))).bind(("owner", value(owner_id.clone())))
                    .await.map_err(|error| SurrealError::Query(format!("cannot revoke approval: {error}")))?
                    .check().map_err(|error| SurrealError::Query(format!("cannot revoke approval: {error}")))?;
                let mut run_response = transaction.query("SELECT state FROM $run WHERE owner_id = $owner;")
                    .bind(("run", value(run_id.clone()))).bind(("owner", value(owner_id.clone())))
                    .await.map_err(|error| SurrealError::Query(format!("cannot inspect revoked approval run: {error}")))?
                    .check().map_err(|error| SurrealError::Query(format!("cannot inspect revoked approval run: {error}")))?;
                let runs: Vec<RunStateOnly> = run_response.take(0).map_err(|error| SurrealError::Query(format!("cannot decode revoked approval run: {error}")))?;
                if runs.first().is_some_and(|run| run.state == "ready") {
                    transaction.query("UPDATE $run SET state = 'failed', ended_at = time::now(), updated_at = time::now(), error = $reason WHERE owner_id = $owner AND state = 'ready';")
                        .bind(("run", value(run_id.clone()))).bind(("owner", value(owner_id.clone())))
                        .bind(("reason", value(reason.clone())))
                        .await.map_err(|error| SurrealError::Query(format!("cannot fail revoked approval run: {error}")))?
                        .check().map_err(|error| SurrealError::Query(format!("cannot fail revoked approval run: {error}")))?;
                    append_run_event_tx(transaction, &run_id, &owner_id, "approval.revoked", serde_json::json!({"approval_id":approval_id,"reason":reason}), Datetime::now()).await?;
                    append_run_event_tx(transaction, &run_id, &owner_id, "run.state_changed", serde_json::json!({"from":"ready","to":"failed"}), Datetime::now()).await?;
                }
                Ok(())
            })
        }).await
    }

    pub async fn append_audit(
        &self,
        record_id: &str,
        owner_id: &str,
        outcome: &str,
        subject: &str,
        detail: Option<surrealdb::types::Value>,
    ) -> SurrealResult<()> {
        let record_id = record_id.to_string();
        let owner_id = owner_id.to_string();
        let outcome = outcome.to_string();
        let subject = subject.to_string();
        let detail = detail.unwrap_or(surrealdb::types::Value::None);
        let event_id = Self::id("audit_event", &record_id);
        let cursor_id = Self::id("audit_cursor", "global");
        self.engine
            .transaction(move |transaction| {
                Box::pin(async move {
                    let mut prior = transaction
                        .query("SELECT seq FROM audit_event WHERE source_id = $source AND source_sequence = 1 LIMIT 1;")
                        .bind(("source", value(record_id.clone())))
                        .await
                        .map_err(|error| SurrealError::Query(format!("cannot check audit replay: {error}")))?
                        .check()
                        .map_err(|error| SurrealError::Query(format!("cannot check audit replay: {error}")))?;
                    let existing: Vec<AuditCursor> = prior
                        .take(0)
                        .map_err(|error| SurrealError::Query(format!("cannot decode audit replay: {error}")))?;
                    if !existing.is_empty() {
                        return Ok(());
                    }

                    let mut cursor_response = transaction
                        .query("UPSERT $cursor SET key = 'global', seq = IF seq = NONE THEN 1 ELSE seq + 1 END RETURN AFTER;")
                        .bind(("cursor", value(cursor_id)))
                        .await
                        .map_err(|error| SurrealError::Query(format!("cannot allocate audit cursor: {error}")))?
                        .check()
                        .map_err(|error| SurrealError::Query(format!("cannot allocate audit cursor: {error}")))?;
                    let cursors: Vec<AuditCursor> = cursor_response
                        .take(0)
                        .map_err(|error| SurrealError::Query(format!("cannot decode audit cursor: {error}")))?;
                    let seq = cursors
                        .first()
                        .map(|cursor| cursor.seq)
                        .ok_or_else(|| SurrealError::Record("audit cursor allocation returned no record".into()))?;

                    transaction
                        .query("UPSERT $id SET record_id = $record, owner_id = $owner, outcome = $outcome, subject = $subject, detail = $detail, created_at = time::now(), seq = $seq, kind = 'agent_run', action = $subject, actor = 'system', actor_id = $owner, agent_id = NONE, session_id = NONE, run_id = NONE, tool_name = NONE, tool_call_id = NONE, summary = $subject, source_id = $record, source_sequence = 1 RETURN NONE;")
                        .bind(("id", value(event_id)))
                        .bind(("record", value(record_id.clone())))
                        .bind(("owner", value(owner_id)))
                        .bind(("outcome", value(outcome)))
                        .bind(("subject", value(subject)))
                        .bind(("detail", detail))
                        .bind(("seq", value(seq)))
                        .await
                        .map_err(|error| SurrealError::Query(format!("cannot write audit record: {error}")))?
                        .check()
                        .map_err(|error| SurrealError::Query(format!("cannot write audit record: {error}")))?;
                    Ok(())
                })
            })
            .await
    }

    pub async fn get_kv(&self, key: &str) -> SurrealResult<Option<String>> {
        let row: Option<KeyValue> = self
            .engine
            .db()
            .select(Self::id("kv", key))
            .await
            .map_err(|error| SurrealError::Query(format!("cannot read key: {error}")))?;
        Ok(row.map(|row| row.value))
    }

    pub async fn set_kv(&self, key: &str, value_to_store: &str) -> SurrealResult<()> {
        self.engine
            .execute_with(
                "UPSERT $id SET key = $key, value = $value, \
                 updated_at = time::now() RETURN NONE;",
                vec![
                    ("id", value(Self::id("kv", key))),
                    ("key", value(key)),
                    ("value", value(value_to_store)),
                ],
            )
            .await
    }

    pub async fn thread_at(
        &self,
        record_id: &str,
        as_of: &str,
    ) -> SurrealResult<Option<ThreadRecord>> {
        let rows: Vec<ThreadRecord> = self
            .engine
            .query_with(
                "SELECT * FROM $id LIMIT 1 VERSION type::datetime($at);",
                vec![
                    ("id", value(Self::id("thread", record_id))),
                    ("at", value(as_of)),
                ],
            )
            .await?;
        Ok(rows.into_iter().next())
    }

    pub async fn record_routing_decision(
        &self,
        decision: &crate::RoutingDecision,
        owner_id: &str,
    ) -> SurrealResult<String> {
        let record_id = format!("rd_{}", phoenix_core::EventId::new());
        let record = RoutingDecisionRecord {
            id: Self::id("routing_decision", &record_id),
            record_id: record_id.clone(),
            owner_id: owner_id.to_string(),
            run_id: decision
                .run_id
                .as_ref()
                .map(|r| Self::id("run", &r.to_string())),
            parent_run_id: decision
                .parent_run_id
                .as_ref()
                .map(|r| Self::id("run", &r.to_string())),
            task_digest: decision.task_digest.clone(),
            required_capabilities: serde_json::to_string(&decision.required_capabilities)
                .unwrap_or_else(|_| "[]".into()),
            candidates_json: serde_json::to_string(&decision.candidates)
                .unwrap_or_else(|_| "[]".into()),
            selected_bot_id: decision.selected_bot_id.clone(),
            selected_bot_name: decision.selected_bot_name.clone(),
            method: decision.method.as_str().to_string(),
            reason: decision.reason.clone(),
            created_at: Datetime::now(),
        };
        self.upsert(record.id.clone(), record).await?;
        Ok(record_id)
    }

    pub async fn list_routing_decisions(
        &self,
        owner_id: &str,
        limit: usize,
    ) -> SurrealResult<Vec<RoutingDecisionRecord>> {
        let limit = limit.clamp(1, 500) as i64;
        self.engine
            .query_with(
                "SELECT * FROM routing_decision WHERE owner_id = $owner ORDER BY created_at DESC, id DESC LIMIT $limit;",
                vec![
                    ("owner", value(owner_id)),
                    ("limit", value(limit)),
                ],
            )
            .await
    }

    pub async fn create_goal_loop_for_owner(
        &self,
        thread_record_id: &str,
        objective: &str,
        acceptance: &[String],
        max_turns: u32,
        owner_id: &str,
    ) -> SurrealResult<String> {
        let thread_id = Self::id("thread", thread_record_id);
        let record_id = format!("goal-{}", phoenix_core::TaskId::new().simple());
        let now = Datetime::now();
        let acceptance_json = serde_json::to_string(acceptance)
            .map_err(|error| SurrealError::Record(error.to_string()))?;
        let record = GoalLoopRecord {
            id: Self::id("goal_loop", &record_id),
            record_id: record_id.clone(),
            owner_id: owner_id.to_string(),
            thread_id,
            objective: objective.to_string(),
            acceptance: acceptance_json,
            state: "active".to_string(),
            max_turns: max_turns.clamp(1, 100) as i64,
            turns_used: 0,
            last_verdict: None,
            last_reason: None,
            created_at: now,
            updated_at: now,
        };
        self.upsert(record.id.clone(), record).await?;
        Ok(record_id)
    }

    pub async fn active_goal_loop_for_owner(
        &self,
        thread_record_id: &str,
        owner_id: &str,
    ) -> SurrealResult<Option<GoalLoopRecord>> {
        let thread_id = Self::id("thread", thread_record_id);
        self.fetch(
            "SELECT * FROM goal_loop WHERE thread_id = $thread AND owner_id = $owner AND state = 'active' ORDER BY created_at DESC LIMIT 1;",
            vec![
                ("thread", value(thread_id)),
                ("owner", value(owner_id)),
            ],
        )
        .await
    }

    pub async fn get_goal_loop_for_owner(
        &self,
        record_id: &str,
        owner_id: &str,
    ) -> SurrealResult<Option<GoalLoopRecord>> {
        self.fetch(
            "SELECT * FROM goal_loop WHERE record_id = $id AND owner_id = $owner LIMIT 1;",
            vec![("id", value(record_id)), ("owner", value(owner_id))],
        )
        .await
    }

    pub async fn list_goal_loops_for_owner(
        &self,
        thread_record_id: &str,
        owner_id: &str,
    ) -> SurrealResult<Vec<GoalLoopRecord>> {
        let thread_id = Self::id("thread", thread_record_id);
        let mut rows = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let mut statement = String::from(
                "SELECT * FROM goal_loop WHERE thread_id = $thread AND owner_id = $owner",
            );
            let mut bindings = vec![
                ("thread", value(thread_id.clone())),
                ("owner", value(owner_id)),
                ("limit", value((Self::CORE_LIST_PAGE_SIZE + 1) as i64)),
            ];
            if let Some(cursor) = &cursor {
                statement.push_str(" AND record_id > $cursor");
                bindings.push(("cursor", value(cursor.clone())));
            }
            statement.push_str(" ORDER BY record_id ASC LIMIT $limit;");
            let mut page: Vec<GoalLoopRecord> =
                self.engine.query_with(&statement, bindings).await?;
            let next = if page.len() > Self::CORE_LIST_PAGE_SIZE {
                page.truncate(Self::CORE_LIST_PAGE_SIZE);
                page.last().map(|row| row.record_id.clone())
            } else {
                None
            };
            rows.extend(page);
            match next {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        rows.sort_by(|a, b| {
            b.created_at
                .cmp(&a.created_at)
                .then_with(|| b.record_id.cmp(&a.record_id))
        });
        Ok(rows)
    }

    pub async fn record_goal_turn_for_owner(
        &self,
        goal_record_id: &str,
        owner_id: &str,
        turn: u32,
        run_id: Option<&str>,
        judgement: &crate::Judgement,
        acceptance_met: bool,
    ) -> SurrealResult<crate::GoalState> {
        let goal_id = Self::id("goal_loop", goal_record_id);
        let owner_id = owner_id.to_string();
        let turn = turn.clamp(1, 1_000) as i64;
        let run_key = run_id.map(|r| Self::id("run", r));
        let now = Datetime::now();

        let turn_record_id = format!("{}:{}", goal_record_id, turn);
        let turn_record = GoalLoopTurnRecord {
            id: Self::id("goal_loop_turn", &turn_record_id),
            record_id: turn_record_id,
            owner_id: owner_id.clone(),
            goal_loop_id: goal_id.clone(),
            turn,
            run_id: run_key,
            verdict: judgement.verdict.as_str().to_string(),
            reason: Some(judgement.reason.clone()),
            raw_verdict: Some(judgement.raw.clone()),
            created_at: now,
        };
        self.upsert(turn_record.id.clone(), turn_record).await?;

        let goal_response = self
            .engine
            .query_with::<GoalLoopRecord>(
                "SELECT * FROM $id WHERE owner_id = $owner;",
                vec![
                    ("id", value(goal_id.clone())),
                    ("owner", value(owner_id.clone())),
                ],
            )
            .await?;
        let Some(mut goal) = goal_response.into_iter().next() else {
            return Err(SurrealError::Record(
                "goal loop does not exist for owner".into(),
            ));
        };

        let current_state = crate::GoalState::parse(&goal.state);
        let next_state = if judgement.verdict == crate::Verdict::Done && acceptance_met {
            crate::GoalState::Satisfied
        } else if judgement.verdict == crate::Verdict::Failed {
            crate::GoalState::Failed
        } else if goal.turns_used + 1 >= goal.max_turns {
            crate::GoalState::Exhausted
        } else {
            crate::GoalState::Active
        };
        let next_state = match current_state {
            crate::GoalState::Paused | crate::GoalState::Cancelled => current_state,
            _ => next_state,
        };

        goal.turns_used += 1;
        goal.last_verdict = Some(judgement.verdict.as_str().to_string());
        goal.last_reason = Some(judgement.reason.clone());
        goal.state = next_state.as_str().to_string();
        goal.updated_at = now;

        self.upsert(goal.id.clone(), goal).await?;
        Ok(next_state)
    }

    pub async fn set_goal_state_for_owner(
        &self,
        goal_record_id: &str,
        owner_id: &str,
        state: crate::GoalState,
    ) -> SurrealResult<crate::GoalState> {
        let goal_id = Self::id("goal_loop", goal_record_id);
        let response = self
            .engine
            .query_with::<GoalLoopRecord>(
                "SELECT * FROM $id WHERE owner_id = $owner;",
                vec![("id", value(goal_id)), ("owner", value(owner_id))],
            )
            .await?;
        let Some(mut goal) = response.into_iter().next() else {
            return Err(SurrealError::Record(
                "goal loop does not exist for owner".into(),
            ));
        };
        goal.state = state.as_str().to_string();
        goal.updated_at = Datetime::now();
        self.upsert(goal.id.clone(), goal).await?;
        Ok(state)
    }

    pub async fn list_goal_turns_for_owner(
        &self,
        goal_record_id: &str,
        owner_id: &str,
    ) -> SurrealResult<Vec<GoalLoopTurnRecord>> {
        let goal_id = Self::id("goal_loop", goal_record_id);
        let mut rows = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let mut statement = String::from(
                "SELECT * FROM goal_loop_turn WHERE goal_loop_id = $goal AND owner_id = $owner",
            );
            let mut bindings = vec![
                ("goal", value(goal_id.clone())),
                ("owner", value(owner_id)),
                ("limit", value((Self::CORE_LIST_PAGE_SIZE + 1) as i64)),
            ];
            if let Some(cursor) = &cursor {
                statement.push_str(" AND record_id > $cursor");
                bindings.push(("cursor", value(cursor.clone())));
            }
            statement.push_str(" ORDER BY record_id ASC LIMIT $limit;");
            let mut page: Vec<GoalLoopTurnRecord> =
                self.engine.query_with(&statement, bindings).await?;
            let next = if page.len() > Self::CORE_LIST_PAGE_SIZE {
                page.truncate(Self::CORE_LIST_PAGE_SIZE);
                page.last().map(|row| row.record_id.clone())
            } else {
                None
            };
            rows.extend(page);
            match next {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        rows.sort_by(|a, b| {
            a.turn
                .cmp(&b.turn)
                .then_with(|| a.record_id.cmp(&b.record_id))
        });
        Ok(rows)
    }

    async fn upsert<T>(&self, id: RecordId, body: T) -> SurrealResult<()>
    where
        T: SurrealValue,
    {
        self.engine
            .db()
            .upsert::<Option<T>>(id)
            .content(body)
            .await
            .map_err(|error| SurrealError::Record(format!("cannot write a record: {error}")))?;
        Ok(())
    }

    async fn fetch<T>(
        &self,
        statement: &str,
        params: Vec<crate::engine::Param>,
    ) -> SurrealResult<Option<T>>
    where
        T: SurrealValue,
    {
        let records: Vec<T> = self.engine.query_with(statement, params).await?;
        Ok(records.into_iter().next())
    }
}

#[cfg(test)]
mod paged_list_tests {
    use super::*;

    fn thread(id: &str, owner: &str, second: usize) -> ThreadRecord {
        ThreadRecord {
            id: RecordId::new("thread", id),
            record_id: id.into(),
            owner_id: owner.into(),
            title: None,
            workspace: None,
            mode: String::new(),
            session_name: None,
            forked_from: None,
            forked_at_message_id: None,
            created_at: format!("2026-01-01T00:00:{second:02}Z")
                .parse()
                .expect("valid datetime"),
            updated_at: Datetime::now(),
            history_seq: 0,
        }
    }

    /// Task 10: the offset page used `START`, which still scans the prefix.
    /// The keyset page must walk 120 threads once each in exactly three pages,
    /// and the offset API keeps its historical slice semantics.
    #[tokio::test]
    async fn thread_list_is_paged_and_walks_every_row_once() {
        let engine = SurrealEngine::open_isolated().await.expect("engine opens");
        let store = SurrealCoreStore::new(engine);
        for n in 0..120 {
            store
                .create_thread(&thread(&format!("thread-{n:03}"), "owner-a", n % 60))
                .await
                .expect("thread persists");
        }

        let mut seen = Vec::new();
        let mut cursor: Option<String> = None;
        let mut pages = 0;
        loop {
            let page = store
                .list_threads_keyset("owner-a", cursor.as_deref(), 50)
                .await
                .expect("page loads");
            assert!(page.len() <= 50, "page {pages} exceeded the 50-row limit");
            assert!(pages < 10, "the cursor must advance");
            pages += 1;
            let short = page.len() < 50;
            if let Some(last) = page.last() {
                cursor = Some(SurrealCoreStore::page_cursor(
                    &last.created_at,
                    &last.record_id,
                ));
            }
            seen.extend(page.into_iter().map(|row| row.record_id));
            if short {
                break;
            }
        }
        assert_eq!(
            pages, 3,
            "120 threads at 50 per page is exactly three pages"
        );
        assert_eq!(seen.len(), 120);
        let unique: std::collections::HashSet<&String> = seen.iter().collect();
        assert_eq!(unique.len(), 120, "no thread is returned by two pages");

        // The offset callers keep their slice: rows 60..110 of the same order.
        let slice = store
            .list_threads_page("owner-a", 60, 50)
            .await
            .expect("offset page loads");
        assert_eq!(slice.len(), 50);
        assert_eq!(
            slice
                .iter()
                .map(|row| row.record_id.clone())
                .collect::<Vec<_>>(),
            seen[60..110].to_vec()
        );
    }

    fn goal(id: &str) -> GoalRecord {
        GoalRecord {
            id: RecordId::new("goal", id),
            record_id: id.into(),
            owner_id: "owner-a".into(),
            title: format!("goal {id}"),
            description: None,
            state: "active".into(),
            plan: None,
            completed_at: None,
            budget: None,
            result: None,
            created_at: Datetime::now(),
            updated_at: Datetime::now(),
        }
    }

    fn run(id: &str) -> RunRecord {
        RunRecord {
            id: RecordId::new("run", id),
            record_id: id.into(),
            owner_id: "owner-a".into(),
            thread_id: None,
            goal_id: None,
            parent_run_id: None,
            agent_id: None,
            state: "running".into(),
            input: None,
            output: None,
            error: None,
            failure_class: None,
            model: None,
            created_at: Datetime::now(),
            updated_at: None,
            started_at: Datetime::now(),
            ended_at: None,
            finished_at: None,
            steps: 0,
            tokens_in: 0,
            tokens_out: 0,
            cost_micros: 0,
            cancel_requested: false,
            checkpoint: None,
        }
    }

    fn task(id: &str, goal: &str, priority: i64, second: usize) -> TaskRecord {
        TaskRecord {
            id: RecordId::new("task", id),
            record_id: id.into(),
            owner_id: "owner-a".into(),
            goal_id: Some(RecordId::new("goal", goal)),
            parent_id: None,
            title: format!("task {id}"),
            description: None,
            state: "pending".into(),
            role: None,
            priority,
            acceptance: None,
            lease_owner: None,
            lease_expires: None,
            attempt: 0,
            max_attempts: 3,
            model: None,
            result: None,
            error: None,
            started_at: None,
            ended_at: None,
            tokens_in: 0,
            tokens_out: 0,
            cost_micros: 0,
            assigned_bot: None,
            cancel_requested: false,
            owner_agent: None,
            board_id: "board-1".into(),
            column_id: "column-1".into(),
            project_id: None,
            project_name: None,
            company_id: None,
            blocked_reason: None,
            evidence: None,
            deadline: None,
            progress: None,
            payload: None,
            created_at: format!("2026-01-01T00:00:{second:02}Z")
                .parse()
                .expect("valid datetime"),
            updated_at: Datetime::now(),
        }
    }

    /// Task 10: the goal-task, run-link and dependency lists used to select
    /// their whole family in one statement. Six tasks at a two-row page size
    /// must take three pages, every row once.
    #[tokio::test]
    async fn task_repository_lists_are_paged_and_walk_every_row_once() {
        let engine = SurrealEngine::open_isolated().await.expect("engine opens");
        let store = SurrealCoreStore::new(engine);
        let goal_id = "goal-page";
        store
            .create_goal(&goal(goal_id))
            .await
            .expect("goal persists");
        for n in 0..6 {
            store
                .create_task(&task(&format!("task-{n:03}"), goal_id, n as i64, n))
                .await
                .expect("task persists");
        }

        let mut seen = Vec::new();
        let mut cursor: Option<String> = None;
        let mut pages = 0;
        loop {
            let (page, next) = store
                .list_tasks_for_goal_owner_page(goal_id, "owner-a", cursor.as_deref(), 2)
                .await
                .expect("task page loads");
            assert!(page.len() <= 2, "task page {pages} exceeded the limit");
            pages += 1;
            seen.extend(page.into_iter().map(|row| row.record_id));
            match next {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        assert_eq!(pages, 3, "6 tasks at 2 per page is three pages");
        assert_eq!(seen.len(), 6);
        let unique: std::collections::HashSet<&String> = seen.iter().collect();
        assert_eq!(unique.len(), 6, "no task is returned by two pages");
        let ordered = store
            .list_tasks_for_goal_owner(goal_id, "owner-a")
            .await
            .expect("task list drains");
        assert_eq!(ordered.len(), 6);
        assert!(
            ordered
                .windows(2)
                .all(|pair| pair[0].priority >= pair[1].priority),
            "the public priority order is preserved"
        );

        for n in 1..6 {
            store
                .add_task_dependency("task-000", &format!("task-{n:03}"))
                .await
                .expect("dependency persists");
        }
        let mut seen = Vec::new();
        let mut cursor: Option<String> = None;
        let mut pages = 0;
        loop {
            let (page, next) = store
                .task_dependencies_for_owner_page("task-000", "owner-a", cursor.as_deref(), 2)
                .await
                .expect("dependency page loads");
            assert!(
                page.len() <= 2,
                "dependency page {pages} exceeded the limit"
            );
            pages += 1;
            seen.extend(page.into_iter().map(|row| row.record_id));
            match next {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        assert_eq!(pages, 3, "5 dependencies at 2 per page is three pages");
        assert_eq!(seen.len(), 5);
        let unique: std::collections::HashSet<&String> = seen.iter().collect();
        assert_eq!(unique.len(), 5, "no dependency is returned by two pages");

        for n in 0..5 {
            store
                .start_run(&run(&format!("run-{n:03}")))
                .await
                .expect("run persists");
            store
                .engine()
                .execute_with(
                    "RELATE $task->task_run->$run SET owner_id = 'owner-a', \
                     attempt = $attempt, created_at = time::now();",
                    vec![
                        ("task", value(SurrealCoreStore::id("task", "task-000"))),
                        (
                            "run",
                            value(SurrealCoreStore::id("run", &format!("run-{n:03}"))),
                        ),
                        ("attempt", value(n as i64)),
                    ],
                )
                .await
                .expect("run link persists");
        }
        let mut seen = Vec::new();
        let mut cursor: Option<String> = None;
        let mut pages = 0;
        loop {
            let (page, next) = store
                .list_task_run_links_page("task-000", "owner-a", cursor.as_deref(), 2)
                .await
                .expect("run link page loads");
            assert!(page.len() <= 2, "run link page {pages} exceeded the limit");
            pages += 1;
            seen.extend(page.into_iter().map(|row| row.run_id));
            match next {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        assert_eq!(pages, 3, "5 run links at 2 per page is three pages");
        assert_eq!(seen.len(), 5);
        let unique: std::collections::HashSet<&String> = seen.iter().collect();
        assert_eq!(unique.len(), 5, "no run link is returned by two pages");
        assert_eq!(
            store
                .list_task_run_ids_for_owner("task-000", "owner-a")
                .await
                .expect("run ids drain")
                .len(),
            5
        );
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct Claimed {
    record_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct KeyValue {
    value: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWNER: &str = "claim-loop-owner";
    const WORKER: &str = "claim-loop-worker";

    async fn seed_goal(engine: &SurrealEngine, key: &str, budget: Option<&str>) -> RecordId {
        let id = SurrealCoreStore::id("goal", key);
        engine
            .execute_with(
                "CREATE $id SET record_id = $key, owner_id = $owner, title = $key, \
                 state = 'active', budget = $budget, created_at = time::now(), \
                 updated_at = time::now();",
                vec![
                    ("id", value(id.clone())),
                    ("key", value(key.to_string())),
                    ("owner", value(OWNER.to_string())),
                    ("budget", optional(budget.map(str::to_string))),
                ],
            )
            .await
            .expect("seed goal");
        id
    }

    async fn seed_bot(engine: &SurrealEngine, key: &str, max_concurrency: i64) -> RecordId {
        let id = SurrealCoreStore::id("bot", key);
        engine
            .execute_with(
                "CREATE $id SET record_id = $key, owner_id = $owner, name = $key, \
                 state = 'active', max_concurrency = $max, created_at = time::now(), \
                 updated_at = time::now();",
                vec![
                    ("id", value(id.clone())),
                    ("key", value(key.to_string())),
                    ("owner", value(OWNER.to_string())),
                    ("max", value(max_concurrency)),
                ],
            )
            .await
            .expect("seed bot");
        id
    }

    async fn seed_swarm(
        engine: &SurrealEngine,
        key: &str,
        goal: &RecordId,
        max_concurrency: i64,
    ) -> RecordId {
        let id = SurrealCoreStore::id("swarm", key);
        engine
            .execute_with(
                "CREATE $id SET record_id = $key, owner_id = $owner, goal_id = $goal, \
                 name = $key, state = 'running', strategy = 'goal_dag', \
                 max_concurrency = $max, started_at = time::now(), \
                 created_at = time::now(), updated_at = time::now();",
                vec![
                    ("id", value(id.clone())),
                    ("key", value(key.to_string())),
                    ("owner", value(OWNER.to_string())),
                    ("goal", value(goal.clone())),
                    ("max", value(max_concurrency)),
                ],
            )
            .await
            .expect("seed swarm");
        id
    }

    async fn seed_member(engine: &SurrealEngine, swarm: &RecordId, bot: &RecordId) {
        engine
            .execute_with(
                "RELATE $swarm->swarm_member->$bot SET owner_id = $owner, \
                 created_at = time::now(), joined_at = time::now();",
                vec![
                    ("swarm", value(swarm.clone())),
                    ("bot", value(bot.clone())),
                    ("owner", value(OWNER.to_string())),
                ],
            )
            .await
            .expect("seed swarm member");
    }

    async fn seed_task(
        engine: &SurrealEngine,
        key: &str,
        goal: &RecordId,
        bot: &RecordId,
        swarm: &RecordId,
        priority: i64,
    ) -> RecordId {
        let id = SurrealCoreStore::id("task", key);
        engine
            .execute_with(
                "CREATE $id SET record_id = $key, owner_id = $owner, goal_id = $goal, \
                 assigned_bot = $bot, title = $key, state = 'ready', priority = $priority, \
                 created_at = time::now(), updated_at = time::now();",
                vec![
                    ("id", value(id.clone())),
                    ("key", value(key.to_string())),
                    ("owner", value(OWNER.to_string())),
                    ("goal", value(goal.clone())),
                    ("bot", value(bot.clone())),
                    ("priority", value(priority)),
                ],
            )
            .await
            .expect("seed task");
        engine
            .execute_with(
                "RELATE $swarm->task_swarm->$task SET owner_id = $owner, \
                 assigned_at = time::now();",
                vec![
                    ("swarm", value(swarm.clone())),
                    ("task", value(id.clone())),
                    ("owner", value(OWNER.to_string())),
                ],
            )
            .await
            .expect("assign task to swarm");
        id
    }

    /// A claim call must cost the same statements whether many candidates are
    /// ready or few: the admission reads are batched before the candidate
    /// loop instead of running once per candidate. Eight high-priority
    /// candidates stay blocked by an unfinished dependency, so every call
    /// walks them before claiming one low-priority task.
    #[tokio::test]
    async fn claiming_n_tasks_does_not_issue_per_candidate_reads() {
        const CANDIDATES: usize = 8;
        // Pinned from the batched cost (see the E4 report): eight claims,
        // each one transaction with a constant prefetch, one shared
        // goal/swarm budget walk and one guarded claim update.
        const PINNED: u64 = 320;

        let engine = SurrealEngine::open_isolated().await.expect("open isolated");
        let store = SurrealCoreStore::new(engine.clone());
        let goal = seed_goal(&engine, "goal-claim", None).await;
        let bot = seed_bot(&engine, "bot-claim", 64).await;
        let swarm = seed_swarm(&engine, "swarm-claim", &goal, 64).await;
        seed_member(&engine, &swarm, &bot).await;
        // The gate stays running (never a candidate) and keeps the eight
        // high-priority tasks blocked on an unfinished dependency.
        let gate = SurrealCoreStore::id("task", "task-gate");
        engine
            .execute_with(
                "CREATE $id SET record_id = 'task-gate', owner_id = $owner, \
                 goal_id = $goal, title = 'gate', state = 'running', attempt = 1, \
                 max_attempts = 1, lease_expires = time::now() + 1h, \
                 created_at = time::now(), updated_at = time::now();",
                vec![
                    ("id", value(gate.clone())),
                    ("owner", value(OWNER.to_string())),
                    ("goal", value(goal.clone())),
                ],
            )
            .await
            .expect("seed gate task");
        for index in 0..CANDIDATES {
            let blocked = seed_task(
                &engine,
                &format!("task-blocked-{index}"),
                &goal,
                &bot,
                &swarm,
                10,
            )
            .await;
            engine
                .execute_with(
                    "RELATE $task->task_dep->$gate SET created_at = time::now();",
                    vec![("task", value(blocked)), ("gate", value(gate.clone()))],
                )
                .await
                .expect("block task on the gate");
            seed_task(
                &engine,
                &format!("task-claim-{index}"),
                &goal,
                &bot,
                &swarm,
                0,
            )
            .await;
        }

        let mut per_claim = Vec::with_capacity(CANDIDATES);
        for _ in 0..CANDIDATES {
            let before = engine.statements_executed();
            let claimed = store
                .claim_next_unassigned_task(OWNER, WORKER, 64, 30)
                .await
                .expect("claim a ready task");
            per_claim.push(engine.statements_executed() - before);
            assert!(claimed.is_some(), "a ready task must be claimable");
        }
        let total: u64 = per_claim.iter().sum();
        println!("claim statements per call: {per_claim:?} (total {total})");
        assert!(
            total <= PINNED,
            "claiming {CANDIDATES} tasks with blocked candidates issued {total} statements: {per_claim:?}"
        );
    }

    /// The admission limits still gate the claim: one running task fills a
    /// one-slot bot (and a one-slot swarm), and raising the slot lets the next
    /// claim through.
    #[tokio::test]
    async fn claim_respects_bot_and_swarm_limits() {
        let engine = SurrealEngine::open_isolated().await.expect("open isolated");
        let store = SurrealCoreStore::new(engine.clone());
        let goal = seed_goal(&engine, "goal-limits", None).await;

        let bot = seed_bot(&engine, "bot-limits", 1).await;
        let swarm = seed_swarm(&engine, "swarm-limits", &goal, 10).await;
        seed_member(&engine, &swarm, &bot).await;
        seed_task(&engine, "task-bot-0", &goal, &bot, &swarm, 0).await;
        seed_task(&engine, "task-bot-1", &goal, &bot, &swarm, 0).await;

        assert!(
            store
                .claim_next_unassigned_task(OWNER, WORKER, 64, 30)
                .await
                .expect("first claim")
                .is_some(),
            "the first task fits the one-slot bot"
        );
        assert!(
            store
                .claim_next_unassigned_task(OWNER, WORKER, 64, 30)
                .await
                .expect("capped claim")
                .is_none(),
            "a one-slot bot must reject the second running task"
        );
        engine
            .execute_with(
                "UPDATE $id SET max_concurrency = 2;",
                vec![("id", value(bot.clone()))],
            )
            .await
            .expect("raise the bot limit");
        assert!(
            store
                .claim_next_unassigned_task(OWNER, WORKER, 64, 30)
                .await
                .expect("claim after raising the bot limit")
                .is_some(),
            "the second task fits once the bot has two slots"
        );

        // Swarm cap: a fresh goal/bot/swarm whose swarm holds one slot.
        let goal = seed_goal(&engine, "goal-swarm-limits", None).await;
        let bot = seed_bot(&engine, "bot-swarm-limits", 10).await;
        let swarm = seed_swarm(&engine, "swarm-one-slot", &goal, 1).await;
        seed_member(&engine, &swarm, &bot).await;
        seed_task(&engine, "task-swarm-0", &goal, &bot, &swarm, 0).await;
        seed_task(&engine, "task-swarm-1", &goal, &bot, &swarm, 0).await;

        assert!(
            store
                .claim_next_unassigned_task(OWNER, WORKER, 64, 30)
                .await
                .expect("first swarm claim")
                .is_some(),
            "the first task fits the one-slot swarm"
        );
        assert!(
            store
                .claim_next_unassigned_task(OWNER, WORKER, 64, 30)
                .await
                .expect("swarm-capped claim")
                .is_none(),
            "a one-slot swarm must reject the second running task"
        );
        engine
            .execute_with(
                "UPDATE $id SET max_concurrency = 2;",
                vec![("id", value(swarm.clone()))],
            )
            .await
            .expect("raise the swarm limit");
        assert!(
            store
                .claim_next_unassigned_task(OWNER, WORKER, 64, 30)
                .await
                .expect("claim after raising the swarm limit")
                .is_some(),
            "the second task fits once the swarm has two slots"
        );
    }

    /// Task E5: the interrupted-run recovery list projects exactly the fields
    /// it decodes, and recovery still runs from that projection.
    #[tokio::test]
    async fn interrupted_run_recovery_works_from_the_projected_list() {
        let engine = SurrealEngine::open_isolated().await.expect("open isolated");
        let store = SurrealCoreStore::new(engine);
        let now = Datetime::now();
        store
            .start_run(&RunRecord {
                id: SurrealCoreStore::id("run", "run-recover"),
                record_id: "run-recover".to_string(),
                owner_id: OWNER.to_string(),
                thread_id: None,
                goal_id: None,
                parent_run_id: None,
                agent_id: None,
                state: "running".to_string(),
                input: Some("prompt".to_string()),
                output: None,
                error: None,
                failure_class: None,
                model: None,
                created_at: now,
                updated_at: None,
                started_at: now,
                ended_at: None,
                finished_at: None,
                steps: 0,
                tokens_in: 0,
                tokens_out: 0,
                cost_micros: 0,
                cancel_requested: false,
                checkpoint: None,
            })
            .await
            .expect("seed interrupted run");

        let summary = store
            .recover_in_flight_runs_for_owner(OWNER)
            .await
            .expect("recover interrupted runs");
        assert_eq!(summary.failed, 1, "the interrupted run is recovered");
        let recovered = store
            .get_run("run-recover")
            .await
            .expect("read recovered run")
            .expect("the run still exists");
        assert_eq!(recovered.state, "failed");
    }

    #[derive(Debug, Deserialize, SurrealValue)]
    struct RunLeaseRow {
        lease_owner: Option<String>,
        lease_expires: Option<Datetime>,
    }

    async fn seed_run_in_state(store: &SurrealCoreStore, key: &str, state: &str) {
        let now = Datetime::now();
        store
            .start_run(&RunRecord {
                id: SurrealCoreStore::id("run", key),
                record_id: key.to_string(),
                owner_id: OWNER.to_string(),
                thread_id: None,
                goal_id: None,
                parent_run_id: None,
                agent_id: None,
                state: state.to_string(),
                input: Some("prompt".to_string()),
                output: None,
                error: None,
                failure_class: None,
                model: None,
                created_at: now,
                updated_at: None,
                started_at: now,
                ended_at: None,
                finished_at: None,
                steps: 0,
                tokens_in: 0,
                tokens_out: 0,
                cost_micros: 0,
                cancel_requested: false,
                checkpoint: None,
            })
            .await
            .expect("seed run");
    }

    async fn read_run_lease(engine: &SurrealEngine, key: &str) -> RunLeaseRow {
        let rows: Vec<RunLeaseRow> = engine
            .query_with(
                "SELECT lease_owner, lease_expires FROM $id;",
                vec![("id", value(SurrealCoreStore::id("run", key)))],
            )
            .await
            .expect("read run lease");
        rows.into_iter().next().expect("the run row exists")
    }

    /// The executor lease marks the process that drives an in-flight run. A
    /// resumed run may take it over (the state machine already guarantees one
    /// executor per running run), and a settled run can never be claimed.
    #[tokio::test]
    async fn run_lease_claiming_marks_the_executor_and_takes_over_on_resume() {
        let engine = SurrealEngine::open_isolated().await.expect("open isolated");
        let store = SurrealCoreStore::new(engine.clone());
        seed_run_in_state(&store, "run-lease-claim", "running").await;

        assert!(
            store
                .claim_run_lease_for_owner(
                    "run-lease-claim",
                    OWNER,
                    WORKER,
                    std::time::Duration::from_secs(300),
                )
                .await
                .expect("claim"),
            "a running run is claimable"
        );
        let claimed = read_run_lease(&engine, "run-lease-claim").await;
        assert_eq!(claimed.lease_owner.as_deref(), Some(WORKER));
        assert!(claimed.lease_expires.is_some());

        assert!(
            store
                .claim_run_lease_for_owner(
                    "run-lease-claim",
                    OWNER,
                    "claim-loop-worker-2",
                    std::time::Duration::from_secs(300),
                )
                .await
                .expect("takeover"),
            "a resumed run takes the lease over"
        );
        assert_eq!(
            read_run_lease(&engine, "run-lease-claim")
                .await
                .lease_owner
                .as_deref(),
            Some("claim-loop-worker-2")
        );

        store
            .transition_run_state_for_owner("run-lease-claim", OWNER, "completed", None)
            .await
            .expect("complete the run");
        assert!(
            !store
                .claim_run_lease_for_owner(
                    "run-lease-claim",
                    OWNER,
                    WORKER,
                    std::time::Duration::from_secs(300),
                )
                .await
                .expect("claim after completion"),
            "a settled run is never claimable"
        );
    }

    #[tokio::test]
    async fn run_lease_renewing_requires_the_owner() {
        let engine = SurrealEngine::open_isolated().await.expect("open isolated");
        let store = SurrealCoreStore::new(engine.clone());
        seed_run_in_state(&store, "run-lease-renew", "running").await;
        store
            .claim_run_lease_for_owner(
                "run-lease-renew",
                OWNER,
                WORKER,
                std::time::Duration::from_secs(300),
            )
            .await
            .expect("claim");
        let first = read_run_lease(&engine, "run-lease-renew")
            .await
            .lease_expires
            .expect("the lease has an expiry")
            .into_inner();

        assert!(
            !store
                .renew_run_lease_for_owner(
                    "run-lease-renew",
                    OWNER,
                    "someone-else",
                    std::time::Duration::from_secs(300),
                )
                .await
                .expect("foreign renew"),
            "only the lease owner may renew"
        );
        assert!(
            store
                .renew_run_lease_for_owner(
                    "run-lease-renew",
                    OWNER,
                    WORKER,
                    std::time::Duration::from_secs(600),
                )
                .await
                .expect("renew"),
            "the owner renews its lease"
        );
        let second = read_run_lease(&engine, "run-lease-renew")
            .await
            .lease_expires
            .expect("the lease has an expiry")
            .into_inner();
        assert!(second > first, "renewing pushes the expiry forward");
    }

    #[tokio::test]
    async fn run_lease_releasing_clears_only_the_owner() {
        let engine = SurrealEngine::open_isolated().await.expect("open isolated");
        let store = SurrealCoreStore::new(engine.clone());
        seed_run_in_state(&store, "run-lease-release", "running").await;
        store
            .claim_run_lease_for_owner(
                "run-lease-release",
                OWNER,
                WORKER,
                std::time::Duration::from_secs(300),
            )
            .await
            .expect("claim");

        store
            .release_run_lease_for_owner("run-lease-release", OWNER, "someone-else")
            .await
            .expect("foreign release");
        assert_eq!(
            read_run_lease(&engine, "run-lease-release")
                .await
                .lease_owner
                .as_deref(),
            Some(WORKER),
            "a foreign release leaves the lease alone"
        );

        store
            .release_run_lease_for_owner("run-lease-release", OWNER, WORKER)
            .await
            .expect("release");
        let released = read_run_lease(&engine, "run-lease-release").await;
        assert!(released.lease_owner.is_none());
        assert!(released.lease_expires.is_none());
    }

    #[tokio::test]
    async fn run_lease_a_resumed_run_takes_a_stale_lease_over() {
        let engine = SurrealEngine::open_isolated().await.expect("open isolated");
        let store = SurrealCoreStore::new(engine.clone());
        seed_run_in_state(&store, "run-lease-resume", "running").await;
        store
            .claim_run_lease_for_owner(
                "run-lease-resume",
                OWNER,
                WORKER,
                std::time::Duration::from_secs(300),
            )
            .await
            .expect("claim");
        // The previous executor paused the run; its lease is still unexpired.
        store
            .transition_run_state_for_owner("run-lease-resume", OWNER, "paused", None)
            .await
            .expect("pause");
        store
            .transition_run_state_for_owner("run-lease-resume", OWNER, "running", None)
            .await
            .expect("resume");
        assert!(
            store
                .claim_run_lease_for_owner(
                    "run-lease-resume",
                    OWNER,
                    "claim-loop-worker-2",
                    std::time::Duration::from_secs(300),
                )
                .await
                .expect("takeover on resume"),
            "the resuming executor must take over the stale lease"
        );
        assert_eq!(
            read_run_lease(&engine, "run-lease-resume")
                .await
                .lease_owner
                .as_deref(),
            Some("claim-loop-worker-2")
        );
    }

    /// The incident regression: a recovery pass that runs while a live
    /// executor holds the lease must leave the run alone.
    #[tokio::test]
    async fn a_run_with_a_live_lease_is_not_recovered() {
        let engine = SurrealEngine::open_isolated().await.expect("open isolated");
        let store = SurrealCoreStore::new(engine.clone());
        seed_run_in_state(&store, "run-live-lease", "running").await;
        store
            .claim_run_lease_for_owner(
                "run-live-lease",
                OWNER,
                WORKER,
                std::time::Duration::from_secs(300),
            )
            .await
            .expect("claim");

        let summary = store
            .recover_in_flight_runs_for_owner(OWNER)
            .await
            .expect("recover");
        assert_eq!(
            (summary.failed, summary.cancelled, summary.resumable),
            (0, 0, 0),
            "a run whose executor is alive is never settled"
        );
        let run = store
            .get_run("run-live-lease")
            .await
            .expect("read run")
            .expect("the run still exists");
        assert_eq!(run.state, "running");
    }

    #[tokio::test]
    async fn a_run_is_recovered_after_its_lease_expires() {
        let engine = SurrealEngine::open_isolated().await.expect("open isolated");
        let store = SurrealCoreStore::new(engine.clone());
        seed_run_in_state(&store, "run-expired-lease", "running").await;
        store
            .claim_run_lease_for_owner(
                "run-expired-lease",
                OWNER,
                WORKER,
                std::time::Duration::from_secs(300),
            )
            .await
            .expect("claim");
        engine
            .execute_with(
                "UPDATE $id SET lease_expires = time::now() - 1s;",
                vec![("id", value(SurrealCoreStore::id("run", "run-expired-lease")))],
            )
            .await
            .expect("force the lease to expire");

        let summary = store
            .recover_in_flight_runs_for_owner(OWNER)
            .await
            .expect("recover");
        assert_eq!(summary.failed, 1, "an expired lease means the executor is gone");
        let run = store
            .get_run("run-expired-lease")
            .await
            .expect("read run")
            .expect("the run still exists");
        assert_eq!(run.state, "failed");
        let lease = read_run_lease(&engine, "run-expired-lease").await;
        assert!(
            lease.lease_owner.is_none() && lease.lease_expires.is_none(),
            "settling a run clears its lease"
        );
    }

    /// The bounded claim retry used to end in `unreachable!`: if every attempt
    /// conflicted, the process panicked instead of reporting the exhausted
    /// budget. An always-conflicting write drives all four attempts; the call
    /// must return the typed exhaustion error.
    #[tokio::test]
    async fn an_exhausted_retry_returns_an_error_instead_of_panicking() {
        let engine = SurrealEngine::open_isolated().await.expect("open isolated");
        let store = SurrealCoreStore::new(engine.clone());
        let goal = seed_goal(&engine, "goal-retry", None).await;
        let bot = seed_bot(&engine, "bot-retry", 8).await;
        let swarm = seed_swarm(&engine, "swarm-retry", &goal, 8).await;
        seed_member(&engine, &swarm, &bot).await;
        seed_task(&engine, "task-retry", &goal, &bot, &swarm, 0).await;
        engine
            .execute(
                "DEFINE EVENT IF NOT EXISTS injected_claim_conflict \
                 ON TABLE task WHEN $event = 'UPDATE' \
                 THEN { THROW 'injected transaction conflict: can be retried'; };",
            )
            .await
            .expect("define the injecting event");
        let error = store
            .claim_next_unassigned_task(OWNER, WORKER, 64, 30)
            .await
            .expect_err("an exhausted retry returns an error");
        assert!(
            error
                .to_string()
                .contains("retry budget exhausted for task claim"),
            "the terminal is a typed error, not a panic: {error}"
        );
    }
}
