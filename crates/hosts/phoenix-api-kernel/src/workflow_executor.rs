//! The workflow run executor - turns `/api/workflows` run rows into real work.
//!
//! Before this module the runs API was a durable ledger: runs were created,
//! results could be posted per node by a caller, and nothing ever moved a run
//! forward on its own. This executor walks the stored graph
//! (`{nodes: {id → {type, prompt, requires_approval}}, edges}`), executes each
//! node against the REAL tool registry or a real agent turn, records each
//! result as a run event, and drives runs to `completed` / `failed` /
//! `awaiting_approval` / `cancelled`.
//!
//! Honesty rules (the same ones as everywhere else in Phoenix):
//! - a node that cannot run fails the run with a reason - no fabricated
//!   results, no fake "completed";
//! - unknown node types fail the node, naming the type;
//! - an approval node parks the run in `awaiting_approval` until the owner
//!   decides via `POST /runs/{id}/approvals/{node_id}`; the decision is its own
//!   durable event, never an entry in the execution results;
//! - a run update only applies if the run still has the revision the writer
//!   read (compare-and-set), so a stale worker's late write is rejected;
//! - a node whose attempt started but never recorded an outcome is parked in
//!   `awaiting_reconciliation` instead of being blindly re-executed.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use phoenix_agent::AgentRunner;
use phoenix_core::ThreadId;
use phoenix_storage_surrealdb::{
    WorkflowQuarantineRow, WorkflowRepository, WorkflowRunEventRow, WorkflowRunRow,
    WorkflowRunUpdate,
};
use phoenix_tools::ToolRegistry;
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

/// Event kind recorded when a run parks on an approval node. Its sequence
/// number is the waiting-step revision an approval decision binds to.
pub const AWAITING_APPROVAL_EVENT: &str = "run.awaiting_approval";
/// Event kind recording an approved decision for one waiting-step revision.
pub const APPROVED_EVENT: &str = "node.approved";
/// Event kind recording a rejected decision for one waiting-step revision.
pub const REJECTED_EVENT: &str = "node.rejected";
/// The run state while an approval node waits for its owner's decision.
pub const AWAITING_APPROVAL_STATE: &str = "awaiting_approval";
/// Run state for a node whose external effect may have happened but whose
/// outcome was never recorded: it must be reconciled, never blindly repeated.
pub const RECONCILIATION_STATE: &str = "awaiting_reconciliation";
/// How many run events the executor reads when rebuilding its view.
pub const RUN_EVENT_READ_LIMIT: usize = 10_000;

/// Events that end or reset a run: any waiting step recorded before one of
/// these is no longer current.
const WAITING_INVALIDATION_EVENTS: &[&str] = &[
    "run.cancelled",
    "run.suspended",
    "run.failed",
    "run.completed",
];
const NODE_STARTED_EVENT: &str = "node.started";
const NODE_COMPLETED_EVENT: &str = "node.completed";
const NODE_FAILED_EVENT: &str = "node.failed";
const NODE_SUPERSEDED_EVENT: &str = "node.superseded";
const NODE_RECONCILIATION_EVENT: &str = "node.reconciliation_required";

/// Whether the free-form run state is terminal. Workflow run states use the
/// [`phoenix_core::RunState`] vocabulary plus executor-specific values, so an
/// unknown state is treated as non-terminal.
#[must_use]
pub fn is_terminal_run_state(state: &str) -> bool {
    phoenix_core::RunState::parse(state).is_some_and(|state| state.is_terminal())
}

/// Whether a run is re-dispatched after a restart. Only work that was admitted
/// or in flight resumes: deliberate holds (a parked approval, a suspension, a
/// reconciliation) are left for their owner.
#[must_use]
pub fn is_resumable_run_state(state: &str) -> bool {
    matches!(state, "created" | "ready" | "running")
}

fn run_event(
    run_id: &str,
    kind: &str,
    node: Option<&str>,
    payload: Value,
) -> WorkflowRunEventRow {
    WorkflowRunEventRow {
        id: format!("wre_{}", uuid::Uuid::now_v7().simple()),
        run_id: run_id.to_string(),
        seq: 0,
        kind: kind.to_string(),
        node: node.map(str::to_string),
        message: None,
        payload: payload.to_string(),
        created_at: chrono::Utc::now().to_rfc3339(),
    }
}

/// Parse the stored graph into nodes + ordered edges. Accepts the shapes the
/// UI and API produce: nodes as a map, edges as `[{from,to}|{source,target}|[from,to]]`.
fn parse_graph(graph_json: &str) -> (BTreeMap<String, Value>, Vec<(String, String)>) {
    let parsed: Value = serde_json::from_str(graph_json).unwrap_or(Value::Null);
    let mut nodes = BTreeMap::new();
    if let Some(map) = parsed.get("nodes").and_then(Value::as_object) {
        for (key, value) in map {
            nodes.insert(key.clone(), value.clone());
        }
    }
    let mut edges = Vec::new();
    if let Some(list) = parsed.get("edges").and_then(Value::as_array) {
        for edge in list {
            let pair = if let Some(object) = edge.as_object() {
                let from = object
                    .get("from")
                    .or_else(|| object.get("source"))
                    .and_then(Value::as_str);
                let to = object
                    .get("to")
                    .or_else(|| object.get("target"))
                    .and_then(Value::as_str);
                match (from, to) {
                    (Some(from), Some(to)) => Some((from.to_string(), to.to_string())),
                    _ => None,
                }
            } else if let Some(array) = edge.as_array() {
                match (
                    array.first().and_then(Value::as_str),
                    array.get(1).and_then(Value::as_str),
                ) {
                    (Some(from), Some(to)) => Some((from.to_string(), to.to_string())),
                    _ => None,
                }
            } else {
                None
            };
            if let Some(pair) = pair {
                edges.push(pair);
            }
        }
    }
    (nodes, edges)
}

fn node_field(node: &Value, key: &str) -> Option<String> {
    node.get(key).and_then(Value::as_str).map(str::to_string)
}

fn node_requires_approval(node: &Value) -> bool {
    node.get("requires_approval")
        .and_then(Value::as_bool)
        .unwrap_or(false)
        || node.get("type").and_then(Value::as_str) == Some("approval")
}

fn payload_field(event: &WorkflowRunEventRow, key: &str) -> Option<String> {
    serde_json::from_str::<Value>(&event.payload)
        .ok()
        .and_then(|payload| payload.get(key).and_then(Value::as_str).map(str::to_owned))
}

/// One durable approval decision, bound to the waiting-step revision
/// (`awaiting_seq`) it decided.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalDecisionRecord {
    pub node: String,
    pub awaiting_seq: i64,
    pub approved: bool,
    pub reason: Option<String>,
}

/// The approval view of a run's durable event log.
///
/// A waiting step is identified by the sequence number of its
/// `run.awaiting_approval` event, so one decision can never unblock a later
/// waiting step, and a cancel/suspend/fail/completion invalidates every
/// waiting step recorded before it.
#[derive(Debug, Clone, Default)]
pub struct RunApprovalLedger {
    awaiting: HashMap<String, i64>,
    decisions: HashMap<i64, ApprovalDecisionRecord>,
    invalidated_before: i64,
}

impl RunApprovalLedger {
    #[must_use]
    pub fn from_events(events: &[WorkflowRunEventRow]) -> Self {
        let mut ledger = Self::default();
        for event in events {
            match event.kind.as_str() {
                AWAITING_APPROVAL_EVENT => {
                    if let Some(node) = event.node.clone().or_else(|| payload_field(event, "node"))
                    {
                        ledger.awaiting.insert(node, event.seq);
                    }
                }
                APPROVED_EVENT | REJECTED_EVENT => {
                    let Some(record) = decision_record(event) else {
                        continue;
                    };
                    ledger
                        .decisions
                        .entry(record.awaiting_seq)
                        .or_insert(record);
                }
                kind if WAITING_INVALIDATION_EVENTS.contains(&kind) => {
                    ledger.invalidated_before = ledger.invalidated_before.max(event.seq);
                }
                _ => {}
            }
        }
        ledger
    }

    /// The revision of the node's current waiting step, if a later
    /// cancel/suspend/terminal event has not invalidated it.
    #[must_use]
    pub fn current_awaiting(&self, node: &str) -> Option<i64> {
        self.awaiting
            .get(node)
            .copied()
            .filter(|seq| *seq > self.invalidated_before)
    }

    /// The decision recorded for one waiting-step revision.
    #[must_use]
    pub fn decision(&self, awaiting_seq: i64) -> Option<&ApprovalDecisionRecord> {
        self.decisions.get(&awaiting_seq)
    }

    /// The decision for the node's current waiting step, if any.
    #[must_use]
    pub fn current_decision(&self, node: &str) -> Option<&ApprovalDecisionRecord> {
        self.decision(self.current_awaiting(node)?)
            .filter(|record| record.node == node)
    }
}

fn decision_record(event: &WorkflowRunEventRow) -> Option<ApprovalDecisionRecord> {
    let payload: Value = serde_json::from_str(&event.payload).ok()?;
    let node = payload
        .get("node")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .or_else(|| event.node.clone())?;
    let awaiting_seq = payload.get("awaiting_seq").and_then(Value::as_i64)?;
    Some(ApprovalDecisionRecord {
        node,
        awaiting_seq,
        approved: event.kind == APPROVED_EVENT,
        reason: payload
            .get("reason")
            .and_then(Value::as_str)
            .map(str::to_owned),
    })
}

/// The attempt id of a node execution that started but never recorded an
/// outcome. A later advance must reconcile instead of repeating the effect.
#[must_use]
pub fn unfinished_attempt(events: &[WorkflowRunEventRow], node_id: &str) -> Option<String> {
    let mut open: Option<String> = None;
    for event in events {
        if event.node.as_deref() != Some(node_id) {
            continue;
        }
        let attempt = payload_field(event, "attempt");
        match event.kind.as_str() {
            NODE_STARTED_EVENT => {
                if let Some(previous) = open.take() {
                    return Some(previous);
                }
                open = attempt;
            }
            NODE_COMPLETED_EVENT | NODE_FAILED_EVENT | NODE_SUPERSEDED_EVENT => {
                if attempt.is_some() && attempt == open {
                    open = None;
                }
            }
            _ => {}
        }
    }
    open
}

/// What the executor should do next with a run.
#[derive(Debug, Clone, PartialEq, Eq)]
enum RunAction {
    Execute {
        node_id: String,
        requires_approval: bool,
    },
    Park {
        node_id: String,
    },
    AllDone,
    Unresolvable {
        blocked: Vec<String>,
    },
}

fn node_done(
    node_id: &str,
    node: Option<&Value>,
    ledger: &RunApprovalLedger,
    results: &Value,
) -> bool {
    if node.is_some_and(node_requires_approval) {
        ledger
            .current_decision(node_id)
            .is_some_and(|decision| decision.approved)
    } else {
        results.get(node_id).is_some()
    }
}

fn run_action(
    nodes: &BTreeMap<String, Value>,
    edges: &[(String, String)],
    node_ids: &[String],
    ledger: &RunApprovalLedger,
    results: &Value,
) -> RunAction {
    let done = |node_id: &str| node_done(node_id, nodes.get(node_id), ledger, results);
    if let Some(node_id) = node_ids.iter().find(|node_id| {
        !done(node_id)
            && edges
                .iter()
                .filter(|(_, to)| to.as_str() == node_id.as_str())
                .all(|(from, _)| done(from))
    }) {
        return RunAction::Execute {
            node_id: node_id.clone(),
            requires_approval: nodes.get(node_id).is_some_and(node_requires_approval),
        };
    }
    if node_ids.iter().all(|node_id| done(node_id)) {
        return RunAction::AllDone;
    }
    let blocked: Vec<String> = node_ids
        .iter()
        .filter(|node_id| !done(node_id))
        .cloned()
        .collect();
    if let Some(node_id) = blocked
        .iter()
        .find(|node_id| nodes.get(*node_id).is_some_and(node_requires_approval))
    {
        return RunAction::Park {
            node_id: node_id.clone(),
        };
    }
    RunAction::Unresolvable { blocked }
}

fn rejected_decision(
    node_ids: &[String],
    nodes: &BTreeMap<String, Value>,
    ledger: &RunApprovalLedger,
) -> Option<ApprovalDecisionRecord> {
    node_ids.iter().find_map(|node_id| {
        if !nodes.get(node_id).is_some_and(node_requires_approval) {
            return None;
        }
        ledger
            .current_decision(node_id)
            .filter(|decision| !decision.approved)
            .cloned()
    })
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub struct WorkflowExecutor {
    workflows: Arc<dyn WorkflowRepository>,
    store: phoenix_storage_surrealdb::Store,
    agent: Arc<AgentRunner>,
    tools: ToolRegistry,
    tokens: Mutex<HashMap<String, Arc<CancellationToken>>>,
    /// One in-process claim per run: only the holder advances the run, so
    /// concurrent spawns for the same run serialize instead of racing.
    advancing: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
}

impl WorkflowExecutor {
    pub fn new(
        workflows: Arc<dyn WorkflowRepository>,
        store: phoenix_storage_surrealdb::Store,
        agent: Arc<AgentRunner>,
        tools: ToolRegistry,
    ) -> Self {
        Self {
            workflows,
            store,
            agent,
            tools,
            tokens: Mutex::new(HashMap::new()),
            advancing: Mutex::new(HashMap::new()),
        }
    }

    /// Register (or replace) the cancellation token for a run's in-flight work.
    fn token_for(&self, run_id: &str) -> Arc<CancellationToken> {
        let mut tokens = lock(&self.tokens);
        tokens
            .entry(run_id.to_string())
            .or_insert_with(|| Arc::new(CancellationToken::new()))
            .clone()
    }

    pub fn cancel(&self, run_id: &str) {
        let mut tokens = lock(&self.tokens);
        if let Some(token) = tokens.remove(run_id) {
            token.cancel();
        }
    }

    /// Take the run's in-process claim for the duration of one advance.
    async fn claim_advance(&self, run_id: &str) -> tokio::sync::OwnedMutexGuard<()> {
        let claim = {
            let mut advancing = lock(&self.advancing);
            advancing
                .entry(run_id.to_string())
                .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
                .clone()
        };
        claim.lock_owned().await
    }

    async fn append_event(
        &self,
        run_id: &str,
        kind: &str,
        node: Option<&str>,
        payload: Value,
    ) -> phoenix_core::Result<i64> {
        let event = run_event(run_id, kind, node, payload);
        self.workflows.append_workflow_run_event(&event).await
    }

    async fn record_event(&self, run_id: &str, kind: &str, node: Option<&str>, payload: Value) {
        if let Err(error) = self.append_event(run_id, kind, node, payload).await {
            tracing::warn!(%error, run = %run_id, kind = %kind, "could not append a workflow run event");
        }
    }

    /// Append the waiting-step event; its sequence number becomes the
    /// revision an approval decision binds to. Returns false (after logging)
    /// when the durable record cannot be written.
    async fn record_waiting_step(&self, run_id: &str, node_id: &str) -> bool {
        let appended = self
            .append_event(
                run_id,
                AWAITING_APPROVAL_EVENT,
                Some(node_id),
                json!({
                    "node": node_id,
                    "note": "the owner must approve this node before the run continues",
                }),
            )
            .await;
        if let Err(error) = appended {
            tracing::warn!(%error, run = %run_id, node = %node_id, "could not record the awaiting-approval step; the run was left unchanged");
            return false;
        }
        true
    }

    /// Apply one run update only if the run still has `fence` as its revision.
    async fn commit(&self, fence: &str, mut update: WorkflowRunUpdate<'_>) -> bool {
        update.expected_updated_at = Some(fence);
        let run_id = update.id.to_string();
        match self.workflows.update_workflow_run(update).await {
            Ok(applied) => applied,
            Err(error) => {
                tracing::warn!(%error, run = %run_id, "could not persist a workflow run update");
                false
            }
        }
    }

    async fn current_state(&self, run_id: &str) -> String {
        self.workflows
            .get_workflow_run(run_id)
            .await
            .ok()
            .flatten()
            .map_or_else(|| "not_found".to_string(), |run| run.state)
    }

    async fn cancel_in_flight(&self, run_id: &str, fence: &str) -> String {
        let now = chrono::Utc::now().to_rfc3339();
        let applied = self
            .commit(
                fence,
                WorkflowRunUpdate {
                    id: run_id,
                    state: Some("cancelled"),
                    ended_at: Some(Some(&now)),
                    ..Default::default()
                },
            )
            .await;
        if applied {
            self.record_event(
                run_id,
                "run.cancelled",
                None,
                json!({"reason": "executor cancelled"}),
            )
            .await;
        }
        self.current_state(run_id).await
    }

    async fn finish_completed(&self, run_id: &str, fence: &str, node_count: usize) -> String {
        let now = chrono::Utc::now().to_rfc3339();
        let applied = self
            .commit(
                fence,
                WorkflowRunUpdate {
                    id: run_id,
                    state: Some("completed"),
                    ended_at: Some(Some(&now)),
                    ..Default::default()
                },
            )
            .await;
        if applied {
            self.record_event(run_id, "run.completed", None, json!({"nodes": node_count}))
                .await;
        }
        self.current_state(run_id).await
    }

    /// Fail the run only if it still has `fence`; a newer state (a cancel, a
    /// fresh approval) wins over this worker's stale verdict.
    async fn fail_run_fenced(
        &self,
        run_id: &str,
        fence: &str,
        node: Option<&str>,
        reason: &str,
    ) -> String {
        let now = chrono::Utc::now().to_rfc3339();
        let applied = self
            .commit(
                fence,
                WorkflowRunUpdate {
                    id: run_id,
                    state: Some("failed"),
                    current_node: node,
                    error: Some(Some(reason)),
                    ended_at: Some(Some(&now)),
                    ..Default::default()
                },
            )
            .await;
        if applied {
            self.record_event(run_id, "run.failed", node, json!({"error": reason}))
                .await;
        }
        self.current_state(run_id).await
    }

    /// Fail the run at its current revision, unless it already reached a
    /// terminal state.
    async fn fail_run(&self, run_id: &str, reason: &str) -> String {
        let Some(current) = self
            .workflows
            .get_workflow_run(run_id)
            .await
            .ok()
            .flatten()
        else {
            return "not_found".to_string();
        };
        if is_terminal_run_state(&current.state) {
            return current.state;
        }
        self.fail_run_fenced(run_id, current.revision(), current.current_node.as_deref(), reason)
            .await
    }

    /// Persist the waiting step, then move the run to `awaiting_approval`.
    /// The waiting event comes first so its sequence number exists before the
    /// run is parked; a failed write leaves the run unchanged.
    async fn park_for_approval(
        &self,
        run_id: &str,
        current: &WorkflowRunRow,
        fence: &str,
        node_id: &str,
        ledger: &RunApprovalLedger,
    ) -> String {
        if current.state == AWAITING_APPROVAL_STATE
            && current.current_node.as_deref() == Some(node_id)
            && ledger.current_awaiting(node_id).is_some()
        {
            return AWAITING_APPROVAL_STATE.to_string();
        }
        // Reuse an existing current waiting step (a previous park whose run
        // write lost a race); only a new step needs a new durable revision.
        if ledger.current_awaiting(node_id).is_none()
            && !self.record_waiting_step(run_id, node_id).await
        {
            return self.current_state(run_id).await;
        }
        let applied = self
            .commit(
                fence,
                WorkflowRunUpdate {
                    id: run_id,
                    state: Some(AWAITING_APPROVAL_STATE),
                    current_node: Some(node_id),
                    ..Default::default()
                },
            )
            .await;
        if applied {
            AWAITING_APPROVAL_STATE.to_string()
        } else {
            self.current_state(run_id).await
        }
    }

    /// A node attempt started but its outcome is unknown: park the run in an
    /// explicit reconciliation state and leave durable evidence instead of
    /// repeating an external effect that may already have happened.
    async fn reconcile_unknown_attempt(
        &self,
        run_id: &str,
        current: &WorkflowRunRow,
        fence: &str,
        node_id: &str,
        attempt: &str,
        events: &[WorkflowRunEventRow],
    ) -> String {
        let already_recorded = events.iter().any(|event| {
            event.kind == NODE_RECONCILIATION_EVENT
                && event.node.as_deref() == Some(node_id)
                && payload_field(event, "attempt").as_deref() == Some(attempt)
        });
        if already_recorded {
            return current.state.clone();
        }
        let record = WorkflowQuarantineRow {
            id: format!("wqu_{}", uuid::Uuid::now_v7().simple()),
            workflow_id: Some(current.workflow_id.clone()),
            run_id: Some(run_id.to_string()),
            kind: "workflow.node.unknown_result".into(),
            reason: format!(
                "node `{node_id}` attempt `{attempt}` started but recorded no outcome; the external effect may have happened and must be reconciled before it runs again"
            ),
            payload: json!({"node": node_id, "attempt": attempt}).to_string(),
            state: "open".into(),
            created_at: chrono::Utc::now().to_rfc3339(),
            resolved_at: None,
        };
        if let Err(error) = self.workflows.insert_workflow_quarantine(&record).await {
            tracing::warn!(%error, run = %run_id, node = %node_id, "could not record a quarantine entry for an unknown node result");
            return current.state.clone();
        }
        let applied = self
            .commit(
                fence,
                WorkflowRunUpdate {
                    id: run_id,
                    state: Some(RECONCILIATION_STATE),
                    current_node: Some(node_id),
                    ..Default::default()
                },
            )
            .await;
        if applied {
            self.record_event(
                run_id,
                NODE_RECONCILIATION_EVENT,
                Some(node_id),
                json!({
                    "attempt": attempt,
                    "quarantine": record.id,
                    "note": "the node's external effect may have happened; reconcile the result before resuming",
                }),
            )
            .await;
        }
        self.current_state(run_id).await
    }

    /// Execute one node. Returns the node result value, or Err with the reason
    /// the node (and therefore the run) failed.
    async fn execute_node(&self, node_id: &str, node: &Value) -> Result<Value, String> {
        let node_type = node_field(node, "type").unwrap_or_else(|| "unknown".into());
        let prompt = node_field(node, "prompt").unwrap_or_default();
        match node_type.as_str() {
            "tool" => {
                // The prompt carries {tool, input} — anything else is an
                // authoring error and fails honestly.
                let spec: Value = serde_json::from_str(prompt.trim())
                    .map_err(|error| format!("tool node `{node_id}`: prompt is not JSON: {error}"))?;
                let tool = spec
                    .get("tool")
                    .and_then(Value::as_str)
                    .filter(|name| !name.trim().is_empty())
                    .ok_or_else(|| format!("tool node `{node_id}`: prompt must be {{\"tool\": name, \"input\": …}}"))?;
                let input = spec.get("input").cloned().unwrap_or(Value::Null);
                let output = self.tools.execute(tool, &input).await;
                if output.is_error || output.tool_failed {
                    Err(format!(
                        "tool node `{node_id}`: tool `{tool}` failed: {}",
                        output.content
                    ))
                } else {
                    Ok(json!({
                        "tool": tool,
                        "ok": true,
                        "output": output.structured.unwrap_or(Value::String(output.content)),
                    }))
                }
            }
            "task" | "agent" => {
                if prompt.trim().is_empty() {
                    return Err(format!(
                        "agent node `{node_id}`: no prompt — the node cannot run"
                    ));
                }
                let thread_id = ThreadId::new();
                self.store
                    .create_thread(
                        thread_id,
                        Some(&format!("Workflow node {node_id}")),
                        None,
                    )
                    .await
                    .map_err(|error| format!("agent node `{node_id}`: could not create a thread: {error}"))?;
                let message = self
                    .agent
                    .execute_turn(thread_id, &prompt)
                    .await
                    .map_err(|error| format!("agent node `{node_id}`: the turn failed: {error}"))?;
                Ok(json!({"ok": true, "thread_id": thread_id.to_string(), "answer": phoenix_storage_surrealdb::assistants::parts_text(&message.parts)}))
            }
            // Pure structural nodes: nothing to run, they exist so authors can
            // chain edges through them.
            "start" | "end" | "noop" | "pass" => Ok(json!({"ok": true, "type": node_type})),
            other => Err(format!(
                "node `{node_id}`: unknown node type `{other}` — the graph cannot be executed"
            )),
        }
    }

    /// Walk the run's graph from its current position, executing every ready
    /// node until the run reaches a terminal state, parks on an approval, or
    /// is cancelled. Returns the final state.
    ///
    /// Every step re-reads the run and fences its write on that revision, so a
    /// stale worker can never resurrect a cancelled run or overwrite a newer
    /// state.
    pub async fn advance_run(&self, run_id: &str) -> String {
        let _claim = self.claim_advance(run_id).await;
        let token = self.token_for(run_id);
        let Some(initial) = self
            .workflows
            .get_workflow_run(run_id)
            .await
            .ok()
            .flatten()
        else {
            return "not_found".to_string();
        };
        if is_terminal_run_state(&initial.state) {
            return initial.state;
        }
        // The run executes the immutable plan it was admitted with, never the
        // workflow's current graph: a plan edit after admission cannot change
        // what an admitted run executes.
        let plan = match self
            .workflows
            .get_workflow_plan(&initial.workflow_id, initial.plan_version)
            .await
        {
            Ok(Some(plan)) => plan,
            Ok(None) => {
                return self
                    .fail_run(
                        run_id,
                        &format!(
                            "the run pins plan version {} of workflow `{}`, which no longer exists",
                            initial.plan_version, initial.workflow_id
                        ),
                    )
                    .await;
            }
            Err(error) => {
                tracing::warn!(%error, run = %run_id, "could not read the pinned workflow plan; leaving the run unchanged");
                return initial.state;
            }
        };
        let (nodes, edges) = parse_graph(&plan.graph);
        if nodes.is_empty() {
            return self.fail_run(run_id, "the pinned workflow plan has no nodes").await;
        }
        let node_ids: Vec<String> = nodes.keys().cloned().collect();
        let iteration_cap = node_ids.len() * 2 + 4;

        for _ in 0..iteration_cap {
            let Some(current) = self
                .workflows
                .get_workflow_run(run_id)
                .await
                .ok()
                .flatten()
            else {
                return "not_found".to_string();
            };
            if is_terminal_run_state(&current.state) {
                return current.state;
            }
            let fence = current.revision().to_string();
            if token.is_cancelled() {
                return self.cancel_in_flight(run_id, &fence).await;
            }
            let events = match self
                .workflows
                .list_workflow_run_events(run_id, RUN_EVENT_READ_LIMIT)
                .await
            {
                Ok(events) => events,
                Err(error) => {
                    tracing::warn!(%error, run = %run_id, "could not read the workflow run events; leaving the run unchanged");
                    return current.state;
                }
            };
            let ledger = RunApprovalLedger::from_events(&events);
            if let Some(rejected) = rejected_decision(&node_ids, &nodes, &ledger) {
                let reason = rejected.reason.clone().unwrap_or_else(|| {
                    format!("node `{}` was rejected by the owner", rejected.node)
                });
                return self
                    .fail_run_fenced(run_id, &fence, Some(&rejected.node), &reason)
                    .await;
            }
            let results: Value =
                serde_json::from_str(&current.results).unwrap_or_else(|_| json!({}));
            match run_action(&nodes, &edges, &node_ids, &ledger, &results) {
                RunAction::AllDone => {
                    return self.finish_completed(run_id, &fence, nodes.len()).await;
                }
                RunAction::Unresolvable { blocked } => {
                    let detail = blocked.join(", ");
                    return self
                        .fail_run_fenced(
                            run_id,
                            &fence,
                            None,
                            &format!("no runnable node and these are unmet: {detail}"),
                        )
                        .await;
                }
                RunAction::Park { node_id } => {
                    return self
                        .park_for_approval(run_id, &current, &fence, &node_id, &ledger)
                        .await;
                }
                RunAction::Execute {
                    node_id,
                    requires_approval,
                } => {
                    if requires_approval {
                        return self
                            .park_for_approval(run_id, &current, &fence, &node_id, &ledger)
                            .await;
                    }
                    let node = nodes.get(&node_id).cloned().unwrap_or(Value::Null);
                    let view = AdvanceView {
                        run_id,
                        run: &current,
                        fence: &fence,
                        events: &events,
                    };
                    match self.execute_ready_node(&view, &node_id, &node, &results).await {
                        StepOutcome::Continue => {}
                        StepOutcome::Stop(state) => return state,
                    }
                }
            }
        }
        // The cap exists to make authoring mistakes (a self-referential edge
        // that keeps producing "ready" nodes) terminate honestly.
        self.fail_run(run_id, "the graph did not settle within its node budget (a cycle?)")
            .await
    }

    /// Re-dispatch every resumable run: a crash between the run insert and its
    /// spawn would otherwise orphan the run forever. Returns the ids it
    /// re-dispatched, bounded by `limit`.
    pub async fn sweep_resumable_runs(self: &Arc<Self>, limit: usize) -> Vec<String> {
        let runs = match self.workflows.list_workflow_runs(None, limit).await {
            Ok(runs) => runs,
            Err(error) => {
                tracing::warn!(%error, "could not list workflow runs for the recovery sweep");
                return Vec::new();
            }
        };
        let mut dispatched = Vec::new();
        for run in runs
            .into_iter()
            .filter(|run| is_resumable_run_state(&run.state))
        {
            spawn_advance(self, &run.id);
            dispatched.push(run.id);
        }
        dispatched
    }
}

/// One run view for a loop iteration: everything a fenced write needs.
struct AdvanceView<'a> {
    run_id: &'a str,
    run: &'a WorkflowRunRow,
    fence: &'a str,
    events: &'a [WorkflowRunEventRow],
}

enum StepOutcome {
    /// The step was persisted; the caller must re-read the run and continue.
    Continue,
    /// Stop advancing and report this run state.
    Stop(String),
}

impl WorkflowExecutor {
    /// Run one ready, non-approval node and commit its result under the
    /// iteration's fence.
    async fn execute_ready_node(
        &self,
        view: &AdvanceView<'_>,
        node_id: &str,
        node: &Value,
        results: &Value,
    ) -> StepOutcome {
        if let Some(attempt) = unfinished_attempt(view.events, node_id) {
            return StepOutcome::Stop(
                self.reconcile_unknown_attempt(
                    view.run_id,
                    view.run,
                    view.fence,
                    node_id,
                    &attempt,
                    view.events,
                )
                .await,
            );
        }
        let attempt = format!("wfa_{}", uuid::Uuid::now_v7().simple());
        if let Err(error) = self
            .append_event(
                view.run_id,
                NODE_STARTED_EVENT,
                Some(node_id),
                json!({"attempt": attempt}),
            )
            .await
        {
            tracing::warn!(%error, run = %view.run_id, node = %node_id, "could not record the node attempt; it was not executed");
            return StepOutcome::Stop(self.current_state(view.run_id).await);
        }
        match self.execute_node(node_id, node).await {
            Ok(result) => {
                let mut results = results.clone();
                if let Some(map) = results.as_object_mut() {
                    map.insert(node_id.to_string(), result.clone());
                }
                let applied = self
                    .commit(
                        view.fence,
                        WorkflowRunUpdate {
                            id: view.run_id,
                            state: Some("running"),
                            current_node: Some(node_id),
                            results: Some(&results.to_string()),
                            ..Default::default()
                        },
                    )
                    .await;
                if applied {
                    self.record_event(
                        view.run_id,
                        NODE_COMPLETED_EVENT,
                        Some(node_id),
                        json!({"attempt": attempt, "result": result}),
                    )
                    .await;
                    StepOutcome::Continue
                } else {
                    self.record_event(
                        view.run_id,
                        NODE_SUPERSEDED_EVENT,
                        Some(node_id),
                        json!({
                            "attempt": attempt,
                            "result": result,
                            "reason": "the run changed while the node executed; the result was not applied",
                        }),
                    )
                    .await;
                    StepOutcome::Stop(self.current_state(view.run_id).await)
                }
            }
            Err(reason) => {
                self.record_event(
                    view.run_id,
                    NODE_FAILED_EVENT,
                    Some(node_id),
                    json!({"attempt": attempt, "error": reason}),
                )
                .await;
                StepOutcome::Stop(
                    self.fail_run_fenced(view.run_id, view.fence, Some(node_id), &reason)
                        .await,
                )
            }
        }
    }
}

/// Fire-and-forget advance: every mutating endpoint that can unblock a run
/// kicks the executor. A panic mid-advance leaves the run mid-state (results
/// are persisted per node), and `resume` re-enters cleanly.
pub fn spawn_advance(executor: &Arc<WorkflowExecutor>, run_id: &str) {
    let executor = executor.clone();
    let run_id = run_id.to_string();
    tokio::spawn(async move {
        let state = executor.advance_run(&run_id).await;
        tracing::info!(run = %run_id, state = %state, "workflow executor advance finished");
    });
}

/// Fire-and-forget recovery sweep for the server's startup path.
pub fn spawn_recovery_sweep(executor: &Arc<WorkflowExecutor>, limit: usize) {
    let executor = executor.clone();
    tokio::spawn(async move {
        let recovered = executor.sweep_resumable_runs(limit).await;
        tracing::info!(
            runs = recovered.len(),
            "workflow recovery sweep re-dispatched admitted runs"
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(seq: i64, kind: &str, node: Option<&str>, payload: Value) -> WorkflowRunEventRow {
        WorkflowRunEventRow {
            id: format!("evt-{seq}"),
            run_id: "run-1".into(),
            seq,
            kind: kind.into(),
            node: node.map(str::to_owned),
            message: None,
            payload: payload.to_string(),
            created_at: "2026-01-01T00:00:00Z".into(),
        }
    }

    #[test]
    fn a_decision_is_bound_to_its_waiting_revision() {
        let events = vec![
            event(1, AWAITING_APPROVAL_EVENT, Some("node-a"), json!({})),
            event(
                2,
                APPROVED_EVENT,
                Some("node-a"),
                json!({"node": "node-a", "awaiting_seq": 1}),
            ),
        ];
        let ledger = RunApprovalLedger::from_events(&events);
        assert_eq!(ledger.current_awaiting("node-a"), Some(1));
        assert!(ledger
            .current_decision("node-a")
            .is_some_and(|decision| decision.approved));
    }

    #[test]
    fn a_cancel_invalidates_an_earlier_waiting_step_and_its_decision() {
        let events = vec![
            event(1, AWAITING_APPROVAL_EVENT, Some("node-a"), json!({})),
            event(
                2,
                APPROVED_EVENT,
                Some("node-a"),
                json!({"node": "node-a", "awaiting_seq": 1}),
            ),
            event(3, "run.cancelled", None, json!({})),
        ];
        let ledger = RunApprovalLedger::from_events(&events);
        assert_eq!(ledger.current_awaiting("node-a"), None);
        assert_eq!(ledger.current_decision("node-a"), None);
    }

    #[test]
    fn a_decision_for_an_older_revision_does_not_unblock_a_reparked_node() {
        let events = vec![
            event(1, AWAITING_APPROVAL_EVENT, Some("node-a"), json!({})),
            event(
                2,
                APPROVED_EVENT,
                Some("node-a"),
                json!({"node": "node-a", "awaiting_seq": 1}),
            ),
            event(3, "run.cancelled", None, json!({})),
            event(4, AWAITING_APPROVAL_EVENT, Some("node-a"), json!({})),
        ];
        let ledger = RunApprovalLedger::from_events(&events);
        assert_eq!(ledger.current_awaiting("node-a"), Some(4));
        assert_eq!(ledger.current_decision("node-a"), None);
    }

    #[test]
    fn an_approval_node_is_not_done_because_of_a_results_entry() {
        let nodes: BTreeMap<String, Value> =
            [("node-a".to_string(), json!({"type": "approval"}))].into();
        let node_ids = ["node-a".to_string()];
        let results = json!({"node-a": {"approved": true}});
        assert_eq!(
            run_action(&nodes, &[], &node_ids, &RunApprovalLedger::default(), &results),
            RunAction::Execute {
                node_id: "node-a".into(),
                requires_approval: true
            }
        );

        let events = vec![
            event(1, AWAITING_APPROVAL_EVENT, Some("node-a"), json!({})),
            event(
                2,
                APPROVED_EVENT,
                Some("node-a"),
                json!({"node": "node-a", "awaiting_seq": 1}),
            ),
        ];
        let ledger = RunApprovalLedger::from_events(&events);
        assert_eq!(
            run_action(&nodes, &[], &node_ids, &ledger, &results),
            RunAction::AllDone
        );
    }

    #[test]
    fn a_rejection_is_reported_and_never_counts_as_done() {
        let nodes: BTreeMap<String, Value> =
            [("node-a".to_string(), json!({"type": "approval"}))].into();
        let node_ids = ["node-a".to_string()];
        let events = vec![
            event(1, AWAITING_APPROVAL_EVENT, Some("node-a"), json!({})),
            event(
                2,
                REJECTED_EVENT,
                Some("node-a"),
                json!({"node": "node-a", "awaiting_seq": 1, "reason": "no"}),
            ),
        ];
        let ledger = RunApprovalLedger::from_events(&events);
        assert_eq!(
            rejected_decision(&node_ids, &nodes, &ledger).map(|decision| decision.node),
            Some("node-a".to_string())
        );
        assert_eq!(
            run_action(&nodes, &[], &node_ids, &ledger, &json!({})),
            RunAction::Execute {
                node_id: "node-a".into(),
                requires_approval: true
            },
            "a rejection must not satisfy the gate"
        );
    }

    #[test]
    fn an_attempt_without_an_outcome_stays_open() {
        let events = vec![event(
            1,
            NODE_STARTED_EVENT,
            Some("node-a"),
            json!({"attempt": "wfa_1"}),
        )];
        assert_eq!(unfinished_attempt(&events, "node-a"), Some("wfa_1".into()));

        let events = vec![
            event(1, NODE_STARTED_EVENT, Some("node-a"), json!({"attempt": "wfa_1"})),
            event(
                2,
                NODE_COMPLETED_EVENT,
                Some("node-a"),
                json!({"attempt": "wfa_1"}),
            ),
        ];
        assert_eq!(unfinished_attempt(&events, "node-a"), None);
    }

    #[test]
    fn reconciliation_is_an_explicit_non_terminal_state() {
        assert!(is_terminal_run_state("completed"));
        assert!(is_terminal_run_state("failed"));
        assert!(is_terminal_run_state("cancelled"));
        assert!(!is_terminal_run_state(RECONCILIATION_STATE));
        assert!(!is_terminal_run_state(AWAITING_APPROVAL_STATE));
    }

    #[test]
    fn the_recovery_sweep_resumes_admitted_work_but_not_holds() {
        assert!(is_resumable_run_state("created"));
        assert!(is_resumable_run_state("ready"));
        assert!(is_resumable_run_state("running"));
        assert!(!is_resumable_run_state(AWAITING_APPROVAL_STATE));
        assert!(!is_resumable_run_state(RECONCILIATION_STATE));
        assert!(!is_resumable_run_state("suspended"));
        assert!(!is_resumable_run_state("completed"));
    }
}
