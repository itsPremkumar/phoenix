//! The transactional core, on SurrealDB.
//!
//! This is the part of Phoenix that must not lose a write and must not let two
//! workers claim the same thing. Ownership and related journal writes are fenced
//! in the same SurrealDB transaction as the state change.
//!
//! # The claim is fenced by the database, not by a lock
//!
//! Phoenix's task scheduler lets several workers claim tasks at once. A conditional
//! update fences the persisted state, while transaction conflict detection prevents
//! concurrent writers from committing incompatible claims:
//!
//! ```surql
//! UPDATE task SET state = 'running', lease_owner = $owner, ...
//! WHERE record_id = $id AND state = 'ready' RETURN record_id;
//! ```
//!
//! An empty result or an aborted write conflict is not a successful claim. Workers
//! can act only after the enclosing transaction commits.
//!
//! # The graph is a graph
//!
//! The task dependency graph and the swarm membership are record links, so a
//! dependency walk is a traversal rather than a join, and deleting a task removes
//! its edges with it.
//!
//! # The cascade is the engine's
//!
//! `message.thread_id` is declared `REFERENCE ON DELETE CASCADE`, so
//! deleting a thread removes its messages without a trigger and without a hand-written
//! sweep.

use serde::{Deserialize, Serialize};
use surrealdb::types::{Datetime, RecordId, RecordIdKey, SurrealValue};

use crate::engine::{optional, value, SurrealEngine};
use crate::error::{SurrealError, SurrealResult};
use crate::repositories::swarm_repository::{PlanVersionRecord, SwarmPlanRevisionRecord};
use crate::{
    BotPatch, BotProfileRevisionRow, BotRow, BotUsageTotals, KillSwitchRow, SwarmBudget,
    SwarmMemberRow, SwarmRow, SwarmStrategy, SwarmTaskRow, WorkforceEventRow,
};
use phoenix_core::{Budget, BudgetSnapshot};

/// A conversation thread.
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct ThreadRecord {
    /// The record id.
    pub id: RecordId,
    /// Phoenix's identifier.
    pub record_id: String,
    /// The owner.
    pub owner_id: String,
    /// The thread's title.
    pub title: Option<String>,
    /// The workspace the thread belongs to.
    pub workspace: Option<String>,
    /// The session's permission posture.
    #[serde(default)]
    pub mode: String,
    /// A unique local name other sessions may use to address this thread.
    #[serde(default)]
    pub session_name: Option<String>,
    /// Source thread for a fork, when this thread was forked.
    #[serde(default)]
    pub forked_from: Option<String>,
    /// Optional message id at which the fork transcript ends.
    #[serde(default)]
    pub forked_at_message_id: Option<String>,
    /// When it was created.
    pub created_at: Datetime,
    /// When it was last changed.
    pub updated_at: Datetime,
    /// Monotonic sequence assigned to appended thread history entries.
    pub history_seq: i64,
}

/// One message in a thread.
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct MessageRecord {
    /// The record id.
    pub id: RecordId,
    /// Phoenix's identifier.
    pub record_id: String,
    /// The owner.
    pub owner_id: String,
    /// The thread the message belongs to.
    pub thread_id: RecordId,
    /// The run that produced it, when it came from one.
    pub run_id: Option<RecordId>,
    /// `user`, `assistant`, `system` or `tool`.
    pub role: String,
    /// The message's text.
    pub parts: String,
    /// The tool's name, when the message is a tool result.
    pub name: Option<String>,
    /// The tool call's identifier.
    pub tool_call_id: Option<String>,
    /// The tool calls the message asked for.
    pub tool_calls: Option<String>,
    /// When it was written.
    pub created_at: Datetime,
}

/// One agent run.
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct RunRecord {
    /// The record id.
    pub id: RecordId,
    /// Phoenix's identifier.
    pub record_id: String,
    /// The owner.
    pub owner_id: String,
    /// The thread the run belongs to.
    pub thread_id: Option<RecordId>,
    /// The goal this run advances, when it belongs to a goal loop.
    pub goal_id: Option<RecordId>,
    /// The parent run when this is a delegated child.
    pub parent_run_id: Option<RecordId>,
    /// The agent profile that owns the run.
    pub agent_id: Option<String>,
    /// `running`, `completed`, `failed` or `cancelled`.
    pub state: String,
    /// The run's input prompt or payload.
    pub input: Option<String>,
    /// The final output, when one has been produced.
    pub output: Option<String>,
    /// Why it failed.
    pub error: Option<String>,
    /// Phoenix classification for a failed run, when one is available.
    pub failure_class: Option<String>,
    /// The model selected for this run.
    pub model: Option<String>,
    /// When Phoenix created the run.
    pub created_at: Datetime,
    /// When Phoenix last changed the run projection.
    pub updated_at: Option<Datetime>,
    /// When it started.
    pub started_at: Datetime,
    /// The authoritative run end timestamp.
    pub ended_at: Option<Datetime>,
    /// When it finished.
    pub finished_at: Option<Datetime>,
    /// Number of agent/tool steps completed.
    pub steps: i64,
    /// Input tokens used.
    pub tokens_in: i64,
    /// Output tokens used.
    pub tokens_out: i64,
    /// Provider cost in micros.
    pub cost_micros: i64,
    /// Whether cancellation has been requested.
    pub cancel_requested: bool,
    /// Serialized checkpoint data, if one exists.
    pub checkpoint: Option<String>,
}

/// One entry in a run's event journal.
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct RunEventRecord {
    /// The record id.
    pub id: RecordId,
    /// Phoenix's identifier.
    pub record_id: String,
    /// The owner.
    pub owner_id: String,
    /// The run the event belongs to.
    pub run_id: RecordId,
    /// The event's position in the run's journal.
    pub seq: i64,
    /// The event's kind.
    pub kind: String,
    /// The event's payload.
    pub payload: Option<String>,
    /// When it happened.
    pub created_at: Datetime,
}

/// One provider-usage observation.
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
    pub cost_micros: i64,
    pub latency_ms: i64,
    pub ok: bool,
    pub error_kind: Option<String>,
    pub created_at: Datetime,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct RunParentRecord {
    parent_run_id: Option<RecordId>,
}

/// Aggregated usage for one owner or run.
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

/// One immutable event in a task's state history.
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

/// One persisted conditional edge between two tasks in a goal plan.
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

/// One native task dependency relation selected as `(task, prerequisite)`.
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct TaskDependencyEdgeRecord {
    pub task: RecordId,
    pub dependency: RecordId,
}

/// A goal an agent is pursuing.
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct GoalRecord {
    /// The record id.
    pub id: RecordId,
    /// Phoenix's identifier.
    pub record_id: String,
    /// The owner.
    pub owner_id: String,
    /// The goal's title.
    pub title: String,
    /// Optional explanatory text supplied with the goal.
    pub description: Option<String>,
    /// `draft`, `planning`, `active`, `completed` or `cancelled`.
    pub state: String,
    /// The saved execution plan, when the goal has been planned.
    pub plan: Option<String>,
    /// When the goal reached a terminal completed state.
    pub completed_at: Option<Datetime>,
    /// The execution budget encoded by Phoenix.
    pub budget: Option<String>,
    /// The final result, when one has been recorded.
    pub result: Option<String>,
    /// When it was created.
    pub created_at: Datetime,
    /// When it was last changed.
    pub updated_at: Datetime,
}

/// A task an agent is executing.
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct TaskRecord {
    /// The record id.
    pub id: RecordId,
    /// Phoenix's identifier.
    pub record_id: String,
    /// The owner.
    pub owner_id: String,
    /// The goal the task belongs to.
    pub goal_id: Option<RecordId>,
    /// The parent task when this task is a child in the execution graph.
    pub parent_id: Option<RecordId>,
    /// The task's title.
    pub title: String,
    /// The task's full description.
    pub description: Option<String>,
    /// `pending`, `waiting_dependency`, `ready`, `running`, `verifying`, `completed`,
    /// `failed` or `cancelled`.
    pub state: String,
    /// The specialist role, when the task names one.
    pub role: Option<String>,
    /// The priority within its goal.
    pub priority: i64,
    /// The acceptance conditions for the result.
    pub acceptance: Option<String>,
    /// Who holds the lease.
    pub lease_owner: Option<String>,
    /// When the lease expires.
    pub lease_expires: Option<Datetime>,
    /// How many times the task has been attempted.
    pub attempt: i64,
    /// Maximum retries before the task becomes terminal.
    pub max_attempts: i64,
    /// The selected model, when one is pinned.
    pub model: Option<String>,
    /// The task's result.
    pub result: Option<String>,
    /// Why the task failed.
    pub error: Option<String>,
    /// When execution began.
    pub started_at: Option<Datetime>,
    /// When execution ended.
    pub ended_at: Option<Datetime>,
    /// Input token usage.
    pub tokens_in: i64,
    /// Output token usage.
    pub tokens_out: i64,
    /// Provider cost in micros.
    pub cost_micros: i64,
    /// The bot assigned to execute this task.
    pub assigned_bot: Option<RecordId>,
    /// Whether cancellation has been requested.
    pub cancel_requested: bool,
    /// The agent identity recorded as the result owner.
    pub owner_agent: Option<String>,
    /// The board the card is pinned to.
    ///
    /// A board is a scope, not a row: `default`, `project:{id}` or
    /// `company:{id}`.
    pub board_id: String,
    /// The column the card is shown in.
    pub column_id: String,
    /// The project the card belongs to, when it belongs to one.
    pub project_id: Option<String>,
    /// The project's name, carried for the card's presentation.
    pub project_name: Option<String>,
    /// The company the card belongs to, when it belongs to one.
    pub company_id: Option<String>,
    /// Why the card is blocked.
    pub blocked_reason: Option<String>,
    /// The evidence the card produced.
    pub evidence: Option<String>,
    /// When the card is due.
    pub deadline: Option<String>,
    /// How far the card has got, 0..=1.
    pub progress: Option<f64>,
    /// The card's rich data (dependencies, history, attachments, work
    /// sessions) as one JSON document.
    pub payload: Option<String>,
    /// When it was created.
    pub created_at: Datetime,
    /// When it was last changed.
    pub updated_at: Datetime,
}

#[derive(Debug, Clone, SurrealValue)]
struct TaskSwarmDispatchRecord {
    swarm_id: String,
    state: String,
    max_concurrency: i64,
    budget: Option<String>,
    started_at: Option<Datetime>,
}

#[derive(Debug, Clone, SurrealValue)]
struct KillSwitchFlag {
    active: bool,
}

#[derive(Debug, Clone, SurrealValue)]
struct TaskRouteDispatchRecord {
    resolved: bool,
    taken: Option<bool>,
}

#[derive(Debug, Clone, Default, SurrealValue)]
struct SwarmBudgetUsage {
    tokens_in: i64,
    tokens_out: i64,
    cost_micros: i64,
    steps: i64,
}

/// A routing decision recorded for operator review.
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct RoutingDecisionRecord {
    /// The record id.
    pub id: RecordId,
    /// Phoenix's identifier.
    pub record_id: String,
    /// The owner.
    pub owner_id: String,
    /// The run that made the decision.
    pub run_id: Option<RecordId>,
    /// The parent run, when the decision was made in a delegated context.
    pub parent_run_id: Option<RecordId>,
    /// A digest of the task being routed.
    pub task_digest: String,
    /// Required capabilities for the route.
    pub required_capabilities: String,
    /// Candidates considered, as JSON.
    pub candidates_json: String,
    /// The selected bot's id.
    pub selected_bot_id: Option<String>,
    /// The selected bot's name.
    pub selected_bot_name: Option<String>,
    /// How the decision was reached.
    pub method: String,
    /// The reason for the decision.
    pub reason: Option<String>,
    /// When it was created.
    pub created_at: Datetime,
}

/// A goal loop (persistent objective with acceptance criteria).
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct GoalLoopRecord {
    /// The record id.
    pub id: RecordId,
    /// Phoenix's identifier.
    pub record_id: String,
    /// The owner.
    pub owner_id: String,
    /// The thread this goal loop belongs to.
    pub thread_id: RecordId,
    /// The objective.
    pub objective: String,
    /// Acceptance criteria as JSON array.
    pub acceptance: String,
    /// Current state.
    pub state: String,
    /// Maximum turns allowed.
    pub max_turns: i64,
    /// Turns used so far.
    pub turns_used: i64,
    /// Last verdict.
    pub last_verdict: Option<String>,
    /// Last reason.
    pub last_reason: Option<String>,
    /// When it was created.
    pub created_at: Datetime,
    /// When it was last changed.
    pub updated_at: Datetime,
}

/// One turn of a goal loop.
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct GoalLoopTurnRecord {
    /// The record id.
    pub id: RecordId,
    /// Phoenix's identifier.
    pub record_id: String,
    /// The owner.
    pub owner_id: String,
    /// The goal loop this turn belongs to.
    pub goal_loop_id: RecordId,
    /// Turn number.
    pub turn: i64,
    /// The run that produced this turn.
    pub run_id: Option<RecordId>,
    /// The verdict.
    pub verdict: String,
    /// The reason.
    pub reason: Option<String>,
    /// The raw verdict from the judge.
    pub raw_verdict: Option<String>,
    /// When it was created.
    pub created_at: Datetime,
}

/// A worker profile.
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct BotRecord {
    /// The record id.
    pub id: RecordId,
    /// Phoenix's identifier.
    pub record_id: String,
    /// The owner.
    pub owner_id: String,
    /// The bot's name.
    pub name: String,
    /// A human-readable label distinct from the unique stable name.
    pub display_name: Option<String>,
    /// The specialist role.
    pub role: Option<String>,
    /// The model pinned for this bot.
    pub model: Option<String>,
    /// The bot's identity and operating instructions.
    pub soul: Option<String>,
    /// The organizational department.
    pub department: String,
    /// Declared capabilities (metadata, not permission grants).
    pub capabilities: Vec<String>,
    /// Declared toolsets (metadata, not permission grants).
    pub toolsets: Vec<String>,
    /// Declared skills (metadata, not permission grants).
    pub skills: Vec<String>,
    /// The configured execution budget.
    pub budget: Option<String>,
    /// Maximum parallel tasks for this bot.
    pub max_concurrency: i64,
    /// Why dispatch is paused.
    pub paused_reason: Option<String>,
    /// When dispatch was paused.
    pub paused_at: Option<Datetime>,
    /// `active`, `sleeping`, `suspended` or `archived`.
    pub state: String,
    /// When it last reported in.
    pub heartbeat_at: Option<Datetime>,
    /// The task associated with its last heartbeat.
    pub heartbeat_task_id: Option<RecordId>,
    /// Additional heartbeat diagnostics.
    pub heartbeat_details: Option<String>,
    /// The profile version.
    pub version: i64,
    /// Monotonic sequence for the bot's workforce event stream.
    pub event_seq: Option<i64>,
    /// Free-form structured profile metadata.
    pub metadata: Option<surrealdb::types::Value>,
    /// When it was created.
    pub created_at: Datetime,
    /// When it was last changed.
    pub updated_at: Datetime,
    /// When the profile was archived.
    pub archived_at: Option<Datetime>,
}

/// A group of bots working a goal.
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct SwarmRecord {
    /// The record id.
    pub id: RecordId,
    /// Phoenix's identifier.
    pub record_id: String,
    /// The owner.
    pub owner_id: String,
    /// The goal the swarm works.
    pub goal_id: Option<RecordId>,
    /// Optional operator-facing name.
    pub name: Option<String>,
    /// `planning`, `running`, `paused`, `completed` or `cancelled`.
    pub state: String,
    /// The strategy used to build the task graph.
    pub strategy: String,
    /// How many bots may work at once.
    pub max_concurrency: i64,
    /// The configured swarm budget.
    pub budget: Option<String>,
    /// A summary of the plan.
    pub plan_summary: Option<String>,
    /// The final result.
    pub result: Option<String>,
    /// Why the swarm failed.
    pub error: Option<String>,
    /// The terminal transition reason.
    pub terminal_reason: Option<String>,
    /// Monotonic sequence for the swarm's workforce event stream.
    #[serde(default)]
    pub event_seq: i64,
    /// When it was created.
    pub created_at: Datetime,
    /// When it was last changed.
    pub updated_at: Datetime,
    /// When the swarm started executing.
    pub started_at: Option<Datetime>,
    /// When the swarm ended.
    pub ended_at: Option<Datetime>,
}

/// A tool call waiting for an operator's decision.
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct ApprovalRecord {
    /// The record id.
    pub id: RecordId,
    /// Phoenix's identifier.
    pub record_id: String,
    /// The owner.
    pub owner_id: String,
    /// The run that asked.
    pub run_id: Option<RecordId>,
    /// The conversation thread in which it was raised.
    pub thread_id: Option<RecordId>,
    /// The tool call's identifier.
    pub call_id: String,
    /// The tool's name.
    pub tool_name: String,
    /// The arguments the tool was called with.
    pub arguments: Option<String>,
    /// Redacted arguments safe for audit display.
    pub args_redacted: Option<String>,
    /// Digest of the exact argument payload being approved.
    pub argument_digest: Option<String>,
    /// Risk classification recorded by Phoenix.
    pub risk: Option<String>,
    /// `pending`, `approved` or `denied`.
    pub state: String,
    /// Who decided.
    pub decided_by: Option<String>,
    /// When they decided.
    pub decided_at: Option<Datetime>,
    /// When an undecided approval expires.
    pub expires_at: Option<Datetime>,
    /// When the approved invocation was consumed.
    pub consumed_at: Option<Datetime>,
    /// Scope to which an approval decision applies.
    pub decision_scope: Option<String>,
    /// Operator note attached to the decision.
    pub note: Option<String>,
    /// Why.
    pub reason: Option<String>,
    /// When the call was parked.
    pub created_at: Datetime,
}

/// A durable write-ahead record for one tool invocation.
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct ToolInvocationRecord {
    /// The record id.
    pub id: RecordId,
    /// Phoenix's identifier.
    pub record_id: String,
    /// The owner of the run.
    pub owner_id: String,
    /// The run that invoked the tool.
    pub run_id: RecordId,
    /// The tool call's identifier.
    pub call_id: String,
    /// The tool's name.
    pub tool_name: String,
    /// Digest of the exact arguments.
    pub args_digest: String,
    /// Whether the tool declares that replay is safe.
    pub retry_safe: bool,
    /// `pending`, `completed`, `failed`, `denied`, `aborted`, or `indeterminate`.
    pub status: String,
    /// When the intent was committed.
    pub started_at: Datetime,
    /// When the terminal status was written.
    pub finished_at: Option<Datetime>,
}

/// Append-only reviewer decision for an invocation whose external side effect is uncertain.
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

/// A project record.
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct ProjectRecord {
    /// The record id.
    pub id: RecordId,
    /// Phoenix's identifier.
    pub record_id: String,
    /// The owner.
    pub owner_id: String,
    /// The project's name.
    pub name: String,
    /// Optional description.
    pub description: Option<String>,
    /// The project's constitution.
    pub constitution: String,
    /// The project's phase.
    pub phase: String,
    /// The project's state.
    pub state: String,
    /// When it was created.
    pub created_at: Datetime,
    /// When it was last updated.
    pub updated_at: Option<Datetime>,
    /// When it was archived.
    pub archived_at: Option<Datetime>,
}

/// A recorded decision within a project.
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct ProjectDecisionRecord {
    /// The record id.
    pub id: RecordId,
    /// Phoenix's identifier.
    pub record_id: String,
    /// The owner.
    pub owner_id: String,
    /// The project this decision belongs to.
    pub project_id: RecordId,
    /// The decision's title.
    pub title: String,
    /// Optional detail.
    pub detail: Option<String>,
    /// The options considered.
    pub options: String,
    /// The decision state.
    pub state: String,
    /// The author.
    pub author: Option<String>,
    /// When it was created.
    pub created_at: Datetime,
    /// When it was decided.
    pub decided_at: Option<Datetime>,
}

/// A held resource lock within a project.
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct ProjectLockRecord {
    /// The record id.
    pub id: RecordId,
    /// Phoenix's identifier.
    pub record_id: String,
    /// The owner.
    pub owner_id: String,
    /// The project this lock belongs to.
    pub project_id: RecordId,
    /// The resource being locked.
    pub resource: String,
    /// The lock holder.
    pub holder: String,
    /// The lock state.
    pub state: String,
    /// Optional detail.
    pub detail: Option<String>,
    /// When it was created.
    pub created_at: Datetime,
    /// When it was released.
    pub released_at: Option<Datetime>,
}

/// A request for a resource lock within a project.
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct ProjectLockRequestRecord {
    /// The record id.
    pub id: RecordId,
    /// Phoenix's identifier.
    pub record_id: String,
    /// The owner.
    pub owner_id: String,
    /// The project this request belongs to.
    pub project_id: RecordId,
    /// The resource being requested.
    pub resource: String,
    /// The requester.
    pub requester: String,
    /// The request state.
    pub state: String,
    /// Optional reason.
    pub reason: Option<String>,
    /// When it was created.
    pub created_at: Datetime,
    /// When it was resolved.
    pub resolved_at: Option<Datetime>,
}

/// A handoff between agents within a project.
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct ProjectHandoffRecord {
    /// The record id.
    pub id: RecordId,
    /// Phoenix's identifier.
    pub record_id: String,
    /// The owner.
    pub owner_id: String,
    /// The project this handoff belongs to.
    pub project_id: RecordId,
    /// The agent handing off.
    pub from_agent: String,
    /// The agent receiving the handoff.
    pub to_agent: String,
    /// The handoff summary.
    pub summary: String,
    /// The handoff context.
    pub context: String,
    /// The handoff state.
    pub state: String,
    /// When it was created.
    pub created_at: Datetime,
    /// When it was accepted.
    pub accepted_at: Option<Datetime>,
}

/// A conflict between agents or artefacts within a project.
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct ProjectConflictRecord {
    /// The record id.
    pub id: RecordId,
    /// Phoenix's identifier.
    pub record_id: String,
    /// The owner.
    pub owner_id: String,
    /// The project this conflict belongs to.
    pub project_id: RecordId,
    /// The conflict kind.
    pub kind: String,
    /// The conflict subject.
    pub subject: String,
    /// The conflict detail.
    pub detail: String,
    /// The conflict state.
    pub state: String,
    /// Optional resolution.
    pub resolution: Option<String>,
    /// When it was created.
    pub created_at: Datetime,
    /// When it was resolved.
    pub resolved_at: Option<Datetime>,
}

/// A restorable checkpoint within a project.
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct ProjectCheckpointRecord {
    /// The record id.
    pub id: RecordId,
    /// Phoenix's identifier.
    pub record_id: String,
    /// The owner.
    pub owner_id: String,
    /// The project this checkpoint belongs to.
    pub project_id: RecordId,
    /// Optional label.
    pub label: Option<String>,
    /// The checkpoint state.
    pub state: String,
    /// The diff.
    pub diff: String,
    /// When it was created.
    pub created_at: Datetime,
}

/// A crew member within a project.
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct ProjectCrewRecord {
    /// The record id.
    pub id: RecordId,
    /// Phoenix's identifier.
    pub record_id: String,
    /// The owner.
    pub owner_id: String,
    /// The project this crew member belongs to.
    pub project_id: RecordId,
    /// The agent.
    pub agent: String,
    /// Optional role.
    pub role: Option<String>,
    /// The crew member state.
    pub state: String,
    /// When they joined.
    pub joined_at: Datetime,
}

/// A presence record within a project.
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct ProjectPresenceRecord {
    /// The record id.
    pub id: RecordId,
    /// Phoenix's identifier.
    pub record_id: String,
    /// The owner.
    pub owner_id: String,
    /// The project this presence belongs to.
    pub project_id: RecordId,
    /// The agent.
    pub agent: String,
    /// The status.
    pub status: String,
    /// Last seen at.
    pub last_seen_at: Datetime,
}

/// A journal entry within a project.
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct ProjectJournalRecord {
    /// The record id.
    pub id: RecordId,
    /// Phoenix's identifier.
    pub record_id: String,
    /// The owner.
    pub owner_id: String,
    /// The project this journal entry belongs to.
    pub project_id: RecordId,
    /// The sequence number.
    pub seq: i64,
    /// The entry kind.
    pub kind: String,
    /// Optional actor.
    pub actor: Option<String>,
    /// Optional message.
    pub message: Option<String>,
    /// The payload.
    pub payload: String,
    /// When it was created.
    pub created_at: Datetime,
}

/// A trajectory step within a project.
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct ProjectTrajectoryRecord {
    /// The record id.
    pub id: RecordId,
    /// Phoenix's identifier.
    pub record_id: String,
    /// The owner.
    pub owner_id: String,
    /// The project this trajectory belongs to.
    pub project_id: RecordId,
    /// The goal this trajectory belongs to.
    pub goal_id: RecordId,
    /// The step number.
    pub step: i64,
    /// The step state.
    pub state: String,
    /// When it was created.
    pub created_at: Datetime,
}

/// The transactional core.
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
struct TaskDependencyIdentity {
    source: RecordId,
    target: RecordId,
}

#[derive(Deserialize, SurrealValue)]
struct BotDispatchLimit {
    max_concurrency: i64,
}

#[derive(Deserialize, SurrealValue)]
struct TaskSwarmLimit {
    swarm_id: String,
    max_concurrency: i64,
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
}

fn parse_datetime(value: &str) -> SurrealResult<Datetime> {
    value
        .parse::<Datetime>()
        .map_err(|error| SurrealError::Record(format!("invalid RFC3339 datetime: {error}")))
}

impl SurrealCoreStore {
    /// Open the store over an already-open engine.
    pub fn new(engine: SurrealEngine) -> Self {
        Self { engine }
    }

    /// The engine underneath.
    pub fn engine(&self) -> &SurrealEngine {
        &self.engine
    }

    pub(crate) fn id(table: &str, identifier: &str) -> RecordId {
        RecordId::new(table, identifier)
    }

    /// Build the native record links needed by the run repository adapter.
    pub fn run_record_id(&self, identifier: &str) -> RecordId {
        Self::id("run", identifier)
    }

    /// Build the native record id used for an immutable run event.
    pub fn event_record_id(&self, identifier: &str) -> RecordId {
        Self::id("run_event", identifier)
    }

    /// Append a task event and allocate its per-task sequence in the same
    /// transaction. The task must belong to the supplied owner.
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

    /// Link a run to the live task attempt that produced it. The task lease,
    /// run ownership, relation and `task.run_linked` event are one transaction.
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

    /// The runs linked to a task's attempts, newest attempt first for its owner.
    pub async fn list_task_run_ids_for_owner(
        &self,
        task_record_id: &str,
        owner_id: &str,
    ) -> SurrealResult<Vec<String>> {
        let mut links: Vec<TaskRunId> = self
            .engine
            .query_with(
                "SELECT out.record_id AS run_id FROM task_run \
                 WHERE owner_id = $owner AND in = $task \
                 ORDER BY attempt DESC, created_at ASC;",
                vec![
                    ("task", value(Self::id("task", task_record_id))),
                    ("owner", value(owner_id)),
                ],
            )
            .await?;
        Ok(links.drain(..).map(|link| link.run_id).collect())
    }

    /// Read one task's immutable event journal in sequence order for its owner.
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

    /// Atomically claim the highest-priority eligible task for one owner. Native
    /// dependency edges are traversed and every prerequisite must be completed or
    /// skipped. An assigned task is claimed by the worker pool, then dispatched by
    /// the orchestrator to its persisted bot identity.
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
        for attempt in 0..4 {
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
                    "SELECT * FROM task WHERE owner_id = $owner AND goal_id.state = 'active' AND state IN ['pending','ready','waiting_dependency','retrying'] AND cancel_requested = false AND attempt < max_attempts ORDER BY priority DESC, created_at ASC LIMIT 64;"
                ).bind(("owner", value(owner_id.clone()))).await
                    .map_err(|error| SurrealError::Query(format!("cannot find ready tasks: {error}")))?
                    .check().map_err(|error| SurrealError::Query(format!("cannot find ready tasks: {error}")))?;
                let candidates: Vec<TaskRecord> = candidates_response.take(0).map_err(|error| SurrealError::Query(format!("cannot decode ready tasks: {error}")))?;
                for candidate in candidates {
                    let dispatch = super::task_dispatch::check(transaction, &candidate, &owner_id).await?;
                    if !dispatch.blockers.is_empty() { continue; }
                    let mut goal_budget_guard = None;
                    if let Some(goal_id) = candidate.goal_id.clone() {
                        let mut goal_response = transaction.query(
                            "SELECT * FROM $goal WHERE owner_id = $owner AND state = 'active' LIMIT 1;"
                        ).bind(("goal", value(goal_id.clone()))).bind(("owner", value(owner_id.clone()))).await
                            .map_err(|error| SurrealError::Query(format!("cannot read task goal budget: {error}")))?
                            .check().map_err(|error| SurrealError::Query(format!("cannot read task goal budget: {error}")))?;
                        let goals: Vec<GoalRecord> = goal_response.take(0)
                            .map_err(|error| SurrealError::Query(format!("cannot decode task goal budget: {error}")))?;
                        if let Some(goal) = goals.first() {
                            if let Some(budget_json) = goal.budget.as_deref() {
                                let budget: phoenix_core::Budget = serde_json::from_str(budget_json)
                                    .map_err(|error| SurrealError::Record(format!("invalid persisted goal budget: {error}")))?;
                                if !budget.is_unlimited() {
                                    let mut active_goal_task = transaction.query(
                                        "SELECT record_id FROM task WHERE owner_id = $owner AND goal_id = $goal AND id != $task AND state = 'running' AND lease_expires > time::now() LIMIT 1;"
                                    ).bind(("owner", value(owner_id.clone()))).bind(("goal", value(goal_id.clone()))).bind(("task", value(candidate.id.clone()))).await
                                        .map_err(|error| SurrealError::Query(format!("cannot check goal execution concurrency: {error}")))?
                                        .check().map_err(|error| SurrealError::Query(format!("cannot check goal execution concurrency: {error}")))?;
                                    if !active_goal_task.take::<Vec<Claimed>>(0)
                                        .map_err(|error| SurrealError::Query(format!("cannot decode goal execution concurrency: {error}")))?.is_empty() {
                                        continue;
                                    }
                                    goal_budget_guard = Some(goal_id);
                                }
                            }
                        }
                    }
                    if let Some(bot_id) = candidate.assigned_bot.as_ref() {
                        let mut bot_response = transaction.query(
                            "SELECT max_concurrency FROM bot WHERE id = $bot AND owner_id = $owner AND state IN ['active','sleeping'] AND paused_at = NONE LIMIT 1;"
                        ).bind(("bot", value(bot_id.clone()))).bind(("owner", value(owner_id.clone()))).await
                            .map_err(|error| SurrealError::Query(format!("cannot validate assigned bot: {error}")))?
                            .check().map_err(|error| SurrealError::Query(format!("cannot validate assigned bot: {error}")))?;
                        let bot: Vec<BotDispatchLimit> = bot_response.take(0).map_err(|error| SurrealError::Query(format!("cannot decode assigned bot: {error}")))?;
                        let Some(bot) = bot.first() else { continue; };
                        let mut bot_active_response = transaction.query(
                            "SELECT count() AS total FROM task WHERE owner_id = $owner AND assigned_bot = $bot AND state = 'running' AND lease_expires > time::now() GROUP ALL;"
                        ).bind(("owner", value(owner_id.clone()))).bind(("bot", value(bot_id.clone()))).await
                            .map_err(|error| SurrealError::Query(format!("cannot count assigned bot tasks: {error}")))?
                            .check().map_err(|error| SurrealError::Query(format!("cannot count assigned bot tasks: {error}")))?;
                        let bot_active: Vec<Count> = bot_active_response.take(0).map_err(|error| SurrealError::Query(format!("cannot decode assigned bot task count: {error}")))?;
                        if bot_active.first().is_some_and(|count| count.total >= bot.max_concurrency.max(1)) { continue; }
                    }

                    let mut swarm_response = transaction.query(
                        "SELECT in.record_id AS swarm_id, in.max_concurrency AS max_concurrency FROM task_swarm WHERE out = $task AND in.owner_id = $owner ORDER BY assigned_at DESC LIMIT 1;"
                    ).bind(("task", value(candidate.id.clone()))).bind(("owner", value(owner_id.clone()))).await
                        .map_err(|error| SurrealError::Query(format!("cannot resolve task swarm: {error}")))?
                        .check().map_err(|error| SurrealError::Query(format!("cannot resolve task swarm: {error}")))?;
                    let swarm: Vec<TaskSwarmLimit> = swarm_response.take(0).map_err(|error| SurrealError::Query(format!("cannot decode task swarm: {error}")))?;
                    if let Some(swarm) = swarm.first() {
                        let mut swarm_active_response = transaction.query(
                            "SELECT count() AS total FROM task_swarm WHERE in = type::record('swarm', $swarm) AND in.owner_id = $owner AND out.state = 'running' AND out.lease_expires > time::now() GROUP ALL;"
                        ).bind(("swarm", value(swarm.swarm_id.clone()))).bind(("owner", value(owner_id.clone()))).await
                            .map_err(|error| SurrealError::Query(format!("cannot count active swarm tasks: {error}")))?
                            .check().map_err(|error| SurrealError::Query(format!("cannot count active swarm tasks: {error}")))?;
                        let swarm_active: Vec<Count> = swarm_active_response.take(0).map_err(|error| SurrealError::Query(format!("cannot decode active swarm task count: {error}")))?;
                        if swarm_active.first().is_some_and(|count| count.total >= swarm.max_concurrency.max(1)) { continue; }
                    }

                    let mut dependency_response = transaction.query(
                        "SELECT * FROM $task->task_dep->task;"
                    ).bind(("task", value(candidate.id.clone()))).await
                        .map_err(|error| SurrealError::Query(format!("cannot read task dependencies: {error}")))?
                        .check().map_err(|error| SurrealError::Query(format!("cannot read task dependencies: {error}")))?;
                    let dependencies: Vec<TaskRecord> = dependency_response.take(0).map_err(|error| SurrealError::Query(format!("cannot decode task dependencies: {error}")))?;
                    if dependencies.iter().any(|dependency| !matches!(dependency.state.as_str(), "completed" | "skipped")) { continue; }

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
                        .bind(("until", value(lease_until.clone())))
                        .bind(("owner", value(owner_id.clone())))
                        .bind(("from", value(from.clone())))
                        .await.map_err(|error| SurrealError::Query(format!("cannot claim task: {error}")))?
                        .check().map_err(|error| SurrealError::Query(format!("cannot claim task: {error}")))?;
                    let updated: Vec<TaskRecord> = updated_response.take(0).map_err(|error| SurrealError::Query(format!("cannot decode claimed task: {error}")))?;
                    let Some(task) = updated.into_iter().next() else { continue; };

                    // Fence admission against profile/member/state changes read above.
                    for id in dispatch.fences {
                        let changed: Vec<Claimed> = super::task_dispatch::query(transaction,
                            "UPDATE $id SET updated_at = time::now() WHERE owner_id = $owner RETURN record_id;",
                            vec![("id", value(id)), ("owner", value(owner_id.clone()))],
                        ).await?;
                        if changed.is_empty() { return Err(SurrealError::Record("dispatch profile changed during admission".into())); }
                    }

                    // Every finite-budget goal claim writes the same goal record. Under
                    // SurrealDB snapshot isolation, concurrent claims for independent tasks
                    // in one goal then conflict at commit instead of bypassing the single-run
                    // budget observer in another worker process.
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
                Err(error)
                    if attempt < 3 && error.to_string().to_lowercase().contains("conflict") =>
                {
                    tokio::time::sleep(std::time::Duration::from_millis(10_u64 << attempt)).await;
                }
                result => return result,
            }
        }
        unreachable!("bounded SurrealDB task-claim retry always returns")
    }

    /// Extend a task lease only while the worker still owns a live, uncancelled
    /// claim. A stale worker receives `None` and cannot revive its lease.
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
        self.engine.transaction(move |transaction| {
            Box::pin(async move {
                let until = Datetime::from(chrono::Utc::now() + chrono::Duration::seconds(lease_seconds as i64));
                let mut response = transaction.query(
                    "UPDATE $id SET lease_expires = $until, updated_at = time::now() WHERE owner_id = $owner AND lease_owner = $worker AND state = 'running' AND cancel_requested = false AND lease_expires > time::now() RETURN AFTER;"
                ).bind(("id", value(task_id))).bind(("until", value(until.clone())))
                    .bind(("owner", value(owner_id))).bind(("worker", value(worker_id)))
                    .await.map_err(|error| SurrealError::Query(format!("cannot renew task lease: {error}")))?
                    .check().map_err(|error| SurrealError::Query(format!("cannot renew task lease: {error}")))?;
                let updated: Vec<TaskRecord> = response.take(0).map_err(|error| SurrealError::Query(format!("cannot decode renewed task lease: {error}")))?;
                Ok((!updated.is_empty()).then_some(until))
            })
        }).await
    }

    /// Recover every expired running task for one owner. A cancellation request
    /// wins; otherwise the attempt budget chooses retrying versus failed. Each
    /// projection update and recovery event is part of one database transaction.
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
                    let previous_bot = task.assigned_bot.as_ref().map(|id| match &id.key {
                        RecordIdKey::String(value) => value.clone(),
                        RecordIdKey::Uuid(value) => value.to_string(),
                        RecordIdKey::Number(value) => value.to_string(),
                        other => serde_json::to_string(other).unwrap_or_default(),
                    });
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

    /// Fail a live task claim. The attempt budget decides whether it returns to
    /// `retrying` or becomes terminal `failed`; state and event commit together.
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
        self.engine.transaction(move |transaction| {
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
        }).await
    }

    /// Park a live task result for independent verification. The result and
    /// report are retained, the lease is released, and the journal event commits
    /// with the state change.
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
        self.engine.transaction(move |transaction| {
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
        }).await
    }

    /// Complete a live worker claim with non-empty verification evidence. The
    /// verifying and completed projections plus both journal records are atomic.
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
        self.engine.transaction(move |transaction| {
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
        }).await
    }

    /// Resolve a task that is waiting for operator review. This transition is
    /// separate from a live worker completion because parking releases the lease.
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

    /// Request cancellation using the Phoenix task lifecycle: running work keeps
    /// its lease until the executor stops, while queued work is cancelled now.
    pub async fn request_task_cancellation_for_owner(
        &self,
        task_record_id: &str,
        owner_id: &str,
    ) -> SurrealResult<String> {
        let task_id = Self::id("task", task_record_id);
        let owner_id = owner_id.to_string();
        self.engine.transaction(move |transaction| {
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

    // ------------------------------------------------------------------ threads

    /// Create a thread.
    pub async fn create_thread(&self, thread: &ThreadRecord) -> SurrealResult<()> {
        let id = Self::id("thread", &thread.record_id);
        let mut body = thread.clone();
        body.id = id.clone();
        self.upsert(id, body).await
    }

    /// Read a thread.
    pub async fn get_thread(&self, record_id: &str) -> SurrealResult<Option<ThreadRecord>> {
        self.fetch(
            "SELECT * FROM $id",
            vec![("id", value(Self::id("thread", record_id)))],
        )
        .await
    }

    /// Read a thread only when it belongs to the caller.
    ///
    /// Runtime/API repositories must use this owner-bound form. `get_thread` is
    /// retained for trusted migration and local operator workflows.
    pub async fn get_thread_for_owner(
        &self,
        record_id: &str,
        owner_id: &str,
    ) -> SurrealResult<Option<ThreadRecord>> {
        self.fetch(
            "SELECT * FROM thread WHERE record_id = $id AND owner_id = $owner LIMIT 1;",
            vec![("id", value(record_id)), ("owner", value(owner_id))],
        )
        .await
    }

    /// List an owner's threads, newest first.
    pub async fn list_threads(
        &self,
        owner_id: &str,
        limit: usize,
    ) -> SurrealResult<Vec<ThreadRecord>> {
        self.engine
            .query_with(
                "SELECT * FROM thread WHERE owner_id = $owner \
                 ORDER BY created_at DESC, id DESC LIMIT $limit;",
                vec![("owner", value(owner_id)), ("limit", value(limit as i64))],
            )
            .await
    }

    /// List one stable, owner-scoped page of threads.
    pub async fn list_threads_page(
        &self,
        owner_id: &str,
        offset: usize,
        limit: usize,
    ) -> SurrealResult<Vec<ThreadRecord>> {
        self.engine
            .query_with(
                "SELECT * FROM thread WHERE owner_id = $owner ORDER BY created_at DESC, id DESC LIMIT $limit START $offset;",
                vec![
                    ("owner", value(owner_id)),
                    ("limit", value(limit.clamp(1, 500) as i64)),
                    ("offset", value(offset.min(i64::MAX as usize) as i64)),
                ],
            )
            .await
    }

    /// Delete a thread and everything under it.
    ///
    /// The messages are removed by the engine's own cascade, because `thread_id` is
    /// declared `ON DELETE CASCADE`. Phoenix does not sweep them.
    pub async fn delete_thread(&self, record_id: &str) -> SurrealResult<()> {
        self.engine
            .execute_with(
                "DELETE $id;",
                vec![("id", value(Self::id("thread", record_id)))],
            )
            .await
    }

    /// Delete a caller-owned thread. SurrealDB's declared cascade removes its
    /// messages in the same database operation.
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

    // ----------------------------------------------------------------- messages

    /// Append a message to a thread.
    pub async fn append_message(&self, message: &MessageRecord) -> SurrealResult<()> {
        let id = Self::id("message", &message.record_id);
        let mut body = message.clone();
        body.id = id.clone();
        self.upsert(id, body).await
    }

    /// Append a message only to a thread owned by the caller. The thread's owner
    /// is immutable after creation; the native reference constraint also rejects
    /// an append if the thread is concurrently deleted.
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

    /// The messages of a thread, oldest first.
    pub async fn list_messages(
        &self,
        thread_id: &str,
        limit: usize,
    ) -> SurrealResult<Vec<MessageRecord>> {
        self.engine
            .query_with(
                "SELECT * FROM message WHERE thread_id = $thread \
                 ORDER BY created_at ASC LIMIT $limit;",
                vec![
                    ("thread", value(Self::id("thread", thread_id))),
                    ("limit", value(limit as i64)),
                ],
            )
            .await
    }

    /// List messages only when their parent thread belongs to the caller.
    pub async fn list_messages_for_owner(
        &self,
        thread_id: &str,
        owner_id: &str,
        limit: usize,
    ) -> SurrealResult<Vec<MessageRecord>> {
        self.engine
            .query_with(
                "SELECT * FROM message WHERE thread_id = $thread AND owner_id = $owner \
                 AND thread_id IN (SELECT VALUE id FROM thread WHERE record_id = $thread_id \
                                   AND owner_id = $owner) \
                 ORDER BY created_at ASC LIMIT $limit;",
                vec![
                    ("thread", value(Self::id("thread", thread_id))),
                    ("thread_id", value(thread_id)),
                    ("owner", value(owner_id)),
                    ("limit", value(limit as i64)),
                ],
            )
            .await
    }

    /// Return the newest bounded window of an owner's messages, chronological within
    /// that window, preserving the established transcript ordering contract.
    pub async fn list_recent_messages_for_owner(
        &self,
        thread_id: &str,
        owner_id: &str,
        limit: usize,
    ) -> SurrealResult<Vec<MessageRecord>> {
        self.engine.query_with(
            "SELECT * FROM (SELECT * FROM message WHERE thread_id = $thread AND owner_id = $owner AND thread_id IN (SELECT VALUE id FROM thread WHERE record_id = $thread_id AND owner_id = $owner) ORDER BY created_at DESC, record_id DESC LIMIT $limit) ORDER BY created_at ASC, record_id ASC;",
            vec![
                ("thread", value(Self::id("thread", thread_id))),
                ("thread_id", value(thread_id)),
                ("owner", value(owner_id)),
                ("limit", value(limit.clamp(1, 5000) as i64)),
            ],
        ).await
    }

    /// List messages attributed to a run, restricted to the owner's records.
    pub async fn list_run_messages_for_owner(
        &self,
        run_id: &str,
        owner_id: &str,
        limit: usize,
    ) -> SurrealResult<Vec<MessageRecord>> {
        self.engine
            .query_with(
                "SELECT * FROM message WHERE run_id = $run AND owner_id = $owner \
                 AND thread_id IN (SELECT VALUE thread_id FROM run \
                                  WHERE record_id = $run_id AND owner_id = $owner) \
                 ORDER BY created_at ASC LIMIT $limit;",
                vec![
                    ("run", value(Self::id("run", run_id))),
                    ("run_id", value(run_id)),
                    ("owner", value(owner_id)),
                    ("limit", value(limit.clamp(1, 5000) as i64)),
                ],
            )
            .await
    }

    // --------------------------------------------------------------------- runs

    /// Create a run owned by the caller, linked to an owned thread and optional
    /// parent run, with its initial journal event in the same transaction.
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
                        created_at: now.clone(),
                        updated_at: None,
                        started_at: now.clone(),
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

    /// Start a run.
    pub async fn start_run(&self, run: &RunRecord) -> SurrealResult<()> {
        let id = Self::id("run", &run.record_id);
        let mut body = run.clone();
        body.id = id.clone();
        self.upsert(id, body).await
    }

    /// Read a run.
    ///
    /// The run row is a projection of its event journal: a terminal event closes it
    /// through `DEFINE EVENT run_event_closes_run`, so reading it back is how the
    /// projection is observed.
    pub async fn get_run(&self, record_id: &str) -> SurrealResult<Option<RunRecord>> {
        self.fetch(
            "SELECT * FROM $id",
            vec![("id", value(Self::id("run", record_id)))],
        )
        .await
    }

    /// Read a run only when it belongs to the caller.
    pub async fn get_run_for_owner(
        &self,
        record_id: &str,
        owner_id: &str,
    ) -> SurrealResult<Option<RunRecord>> {
        self.fetch(
            "SELECT * FROM run WHERE record_id = $id AND owner_id = $owner LIMIT 1;",
            vec![("id", value(record_id)), ("owner", value(owner_id))],
        )
        .await
    }

    /// Recover interrupted runs for every owner in the installation.
    ///
    /// Each owner's reconciliation is one transaction, so an error cannot leave a
    /// partially reconciled owner. Owners already reconciled remain durable and a
    /// subsequent startup safely continues with the remaining owners.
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

    /// Reconcile interrupted owner runs and uncertain tool intents in one transaction.
    ///
    /// A run is resumable only when it is a root, unclaimed interactive chat with a
    /// persisted user message and no active approval. Every other interrupted run is
    /// failed closed (or cancelled if cancellation was already requested).
    pub async fn recover_in_flight_runs_for_owner(
        &self,
        owner_id: &str,
    ) -> SurrealResult<crate::RunRecoverySummary> {
        #[derive(Deserialize, SurrealValue)]
        struct InterruptedRun {
            id: RecordId,
            record_id: String,
            state: String,
            cancel_requested: bool,
            parent_run_id: Option<RecordId>,
            goal_id: Option<RecordId>,
            agent_id: Option<String>,
            thread_id: Option<RecordId>,
        }
        #[derive(Deserialize, SurrealValue)]
        struct Count {
            total: i64,
        }

        let owner = owner_id.to_string();
        self.engine
            .transaction(move |transaction| {
                Box::pin(async move {
                    let mut response = transaction
                        .query("SELECT * FROM run WHERE owner_id = $owner AND state NOT IN ['completed','failed','cancelled','paused'] ORDER BY created_at ASC;")
                        .bind(("owner", value(owner.clone())))
                        .await
                        .map_err(|error| SurrealError::Query(format!("cannot list interrupted runs: {error}")))?
                        .check()
                        .map_err(|error| SurrealError::Query(format!("cannot list interrupted runs: {error}")))?;
                    let runs: Vec<InterruptedRun> = response.take(0).map_err(|error| SurrealError::Query(format!("cannot decode interrupted runs: {error}")))?;
                    let mut summary = crate::RunRecoverySummary::default();
                    for run in runs {
                        let state = phoenix_core::RunState::parse(&run.state)
                            .ok_or_else(|| SurrealError::Record(format!("invalid persisted run state: {}", run.state)))?;
                        let run_id = run.id.clone();

                        // A pending or accepted approval is an explicit parked checkpoint;
                        // leave it for the approval lifecycle to expire or resume.
                        let mut approval_response = transaction
                            .query("SELECT count() AS total FROM approval WHERE owner_id = $owner AND run_id = $run AND state IN ['pending','approved'] GROUP ALL;")
                            .bind(("owner", value(owner.clone())))
                            .bind(("run", value(run_id.clone())))
                            .await
                            .map_err(|error| SurrealError::Query(format!("cannot inspect interrupted run approvals: {error}")))?
                            .check()
                            .map_err(|error| SurrealError::Query(format!("cannot inspect interrupted run approvals: {error}")))?;
                        let approvals: Vec<Count> = approval_response.take(0).map_err(|error| SurrealError::Query(format!("cannot decode interrupted run approvals: {error}")))?;
                        if approvals.first().is_some_and(|count| count.total > 0) {
                            continue;
                        }

                        let resumable = if state == phoenix_core::RunState::Running
                            && !run.cancel_requested
                            && run.parent_run_id.is_none()
                            && run.goal_id.is_none()
                            && run.agent_id.is_none()
                        {
                            if let Some(thread) = run.thread_id.as_ref() {
                                let mut message_response = transaction
                                    .query("SELECT count() AS total FROM message WHERE owner_id = $owner AND thread_id = $thread AND run_id = $run AND role = 'user' GROUP ALL;")
                                    .bind(("owner", value(owner.clone())))
                                    .bind(("thread", value(thread.clone())))
                                    .bind(("run", value(run_id.clone())))
                                    .await
                                    .map_err(|error| SurrealError::Query(format!("cannot inspect interrupted run transcript: {error}")))?
                                    .check()
                                    .map_err(|error| SurrealError::Query(format!("cannot inspect interrupted run transcript: {error}")))?;
                                let messages: Vec<Count> = message_response.take(0).map_err(|error| SurrealError::Query(format!("cannot decode interrupted run transcript: {error}")))?;

                                let mut task_response = transaction
                                    .query("SELECT count() AS total FROM task_run WHERE owner_id = $owner AND out = $run GROUP ALL;")
                                    .bind(("owner", value(owner.clone())))
                                    .bind(("run", value(run_id.clone())))
                                    .await
                                    .map_err(|error| SurrealError::Query(format!("cannot inspect interrupted run task links: {error}")))?
                                    .check()
                                    .map_err(|error| SurrealError::Query(format!("cannot inspect interrupted run task links: {error}")))?;
                                let task_links: Vec<Count> = task_response.take(0).map_err(|error| SurrealError::Query(format!("cannot decode interrupted run task links: {error}")))?;
                                messages.first().is_some_and(|count| count.total > 0)
                                    && task_links.first().is_none_or(|count| count.total == 0)
                            } else { false }
                        } else { false };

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
                        transaction
                            .query("UPDATE $run SET state = $target, updated_at = time::now(), ended_at = IF $target = 'paused' THEN NONE ELSE time::now() END, finished_at = IF $target = 'paused' THEN NONE ELSE time::now() END, error = IF $target = 'paused' OR error != NONE THEN error ELSE $reason END, checkpoint = IF $target = 'paused' THEN checkpoint ELSE NONE END WHERE owner_id = $owner;")
                            .bind(("run", value(run_id.clone())))
                            .bind(("owner", value(owner.clone())))
                            .bind(("target", value(target.as_str().to_string())))
                            .bind(("reason", value(reason.to_string())))
                            .await
                            .map_err(|error| SurrealError::Query(format!("cannot recover interrupted run: {error}")))?
                            .check()
                            .map_err(|error| SurrealError::Query(format!("cannot recover interrupted run: {error}")))?;
                        if target != phoenix_core::RunState::Paused {
                            transaction
                                .query("UPDATE approval SET state = 'expired', arguments = NONE WHERE owner_id = $owner AND run_id = $run AND state IN ['pending','approved'] RETURN NONE;")
                                .bind(("owner", value(owner.clone())))
                                .bind(("run", value(run_id.clone())))
                                .await
                                .map_err(|error| SurrealError::Query(format!("cannot expire interrupted run approvals: {error}")))?
                                .check()
                                .map_err(|error| SurrealError::Query(format!("cannot expire interrupted run approvals: {error}")))?;
                        }
                        transaction
                            .query("UPDATE tool_invocation SET status = 'indeterminate', finished_at = time::now() WHERE owner_id = $owner AND run_id = $run AND status = 'pending' RETURN NONE;")
                            .bind(("owner", value(owner.clone())))
                            .bind(("run", value(run_id.clone())))
                            .await
                            .map_err(|error| SurrealError::Query(format!("cannot reconcile interrupted tool intents: {error}")))?
                            .check()
                            .map_err(|error| SurrealError::Query(format!("cannot reconcile interrupted tool intents: {error}")))?;
                        append_run_event_tx(
                            transaction,
                            &run_id,
                            &owner,
                            "run.recovered",
                            serde_json::json!({"from": state.as_str(), "to": target.as_str(), "reason": reason, "resumable": resumable, "run_id": run.record_id}),
                            Datetime::now(),
                        ).await?;
                        if target == phoenix_core::RunState::Paused { summary.resumable += 1; }
                        else if target == phoenix_core::RunState::Cancelled { summary.cancelled += 1; }
                        else { summary.failed += 1; }
                    }
                    Ok(summary)
                })
            })
            .await
    }

    /// Validate and persist an owner-bound state transition together with its
    /// journal event in one SurrealDB transaction.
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

    /// Attribute a run to the bot profile that owns it.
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

    /// Record Phoenix's coarse failure classification on a terminal run.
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

    /// Persist one provider-usage observation and fold it into the owning run and its
    /// ancestors in one transaction.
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
                        .bind(("cost_micros", value(record.cost_micros.max(0))))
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
                                 cost_micros = cost_micros + $cost_micros, \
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
                            .bind(("cost_micros", value(record.cost_micros.max(0))))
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

    /// List an owner's provider-usage observations, newest first.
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

    /// Aggregate an owner's (or one run's) provider usage.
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

    /// Complete a run and persist its bounded final response atomically.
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

    /// Persist an idempotent cancellation request. Parked runs transition to
    /// `cancelled` immediately; a running run only records the request and is
    /// finalized by its worker.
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

    /// Append an entry to a run's event journal.
    pub async fn append_run_event(&self, event: &RunEventRecord) -> SurrealResult<()> {
        let id = Self::id("run_event", &event.record_id);
        let mut body = event.clone();
        body.id = id.clone();
        self.upsert(id, body).await
    }

    /// Append a new immutable journal record and allocate its sequence inside a
    /// SurrealDB transaction. Concurrent writers are protected by the unique
    /// `(run_id, seq)` index declared in the schema.
    pub async fn append_run_event_next(&self, event: &RunEventRecord) -> SurrealResult<i64> {
        let event = event.clone();
        let event_id = Self::id("run_event", &event.record_id);
        self.engine
            .transaction(move |transaction| {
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
            })
            .await
    }

    /// The journal of a run, after a sequence number.
    ///
    /// This is the replay a client performs after a dropped connection, and it is
    /// what `Last-Event-ID` asks for.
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

    /// Replay events only if the parent run is owned by the caller.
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

    /// Read the current journal cursor only when the run belongs to the caller.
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

    /// Read the newest event of a kind for an owner-visible run.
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

    /// The changes made to the run journal, from a versionstamp.
    ///
    /// This is SurrealDB's changefeed: the journal can be replayed exactly, from a
    /// precise position, without re-reading the table. The `run_event` table declares
    /// `CHANGEFEED 30d`, so a client that has been away for less than thirty days
    /// can catch up exactly.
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

    // -------------------------------------------------------------------- goals

    /// Create a goal.
    pub async fn create_goal(&self, goal: &GoalRecord) -> SurrealResult<()> {
        let id = Self::id("goal", &goal.record_id);
        let mut body = goal.clone();
        body.id = id.clone();
        self.upsert(id, body).await
    }

    /// Read a goal.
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

    /// Transition a goal within the owner's scope.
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

    pub async fn list_tasks_for_goal_owner(
        &self,
        goal_id: &str,
        owner_id: &str,
    ) -> SurrealResult<Vec<TaskRecord>> {
        self.engine.query_with(
            "SELECT * FROM task WHERE goal_id = $goal AND owner_id = $owner ORDER BY priority DESC, created_at ASC;",
            vec![("goal", value(Self::id("goal", goal_id))), ("owner", value(owner_id))],
        ).await
    }

    /// List tasks in one lifecycle state for an owner-scoped operator queue.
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

    // -------------------------------------------------------------------- tasks

    /// Delete a task.
    ///
    /// A card that is removed from a board is removed from the work too: its
    /// events and its dependencies go with it.
    pub async fn delete_task(
        &self,
        owner_id: &str,
        task_record_id: &str,
    ) -> SurrealResult<bool> {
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

    /// The owner's task events, newest first.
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

    /// List the cards on a board.
    ///
    /// A board is a scope, not a row: `default`, `project:{id}` or
    /// `company:{id}`. The cards are owner-scoped, so two operators on one
    /// machine never see each other's boards.
    pub async fn list_tasks_for_owner_board(
        &self,
        owner_id: &str,
        board_id: &str,
        limit: usize,
    ) -> SurrealResult<Vec<TaskRecord>> {
        self.engine.query_with(
            "SELECT * FROM task WHERE owner_id = $owner AND board_id = $board \
             ORDER BY priority DESC, created_at ASC LIMIT $limit;",
            vec![
                ("owner", value(owner_id)),
                ("board", value(board_id)),
                ("limit", value(limit.clamp(1, 500) as i64)),
            ],
        ).await
    }

    /// Create a task.
    pub async fn create_task(&self, task: &TaskRecord) -> SurrealResult<()> {
        let id = Self::id("task", &task.record_id);
        let mut body = task.clone();
        body.id = id.clone();
        self.upsert(id, body).await
    }

    /// Atomically apply a bounded owner-scoped task plan and its native graph.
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
        let mut response = self.engine.query_with(
            "SELECT * FROM $id WHERE owner_id = $owner AND state IN ['draft','planning'] LIMIT 1;",
            vec![("id", value(goal_record.clone())), ("owner", value(owner_id))],
        ).await?;
        let goals: Vec<GoalRecord> = response;
        if goals.is_empty() {
            return Err(SurrealError::Record(
                "goal is missing, foreign-owned, or not planning".into(),
            ));
        }
        let task_ids = tasks
            .iter()
            .map(|task| task.record_id.clone())
            .collect::<std::collections::HashSet<_>>();
        if task_ids.len() != tasks.len()
            || tasks.iter().any(|task| {
                task.owner_id != owner_id || task.goal_id.as_ref() != Some(&goal_record)
            })
        {
            return Err(SurrealError::Record(
                "task plan contains duplicate IDs or a task outside its owner/goal".into(),
            ));
        }
        let mut graph = std::collections::HashMap::<String, Vec<String>>::new();
        let mut edge_set = std::collections::HashSet::new();
        for (task, parents) in dependencies {
            if !task_ids.contains(task) || parents.len() > 50 {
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
        self.engine.transaction(move |transaction| {
            let tasks = tasks.to_vec(); let dependencies = dependencies.to_vec(); let routes = routes.to_vec();
            let owner = owner_id.to_string(); let plan = plan_json.to_string(); let goal_id = goal_record.clone();
            Box::pin(async move {
                let mut existing = transaction.query("SELECT count() AS total FROM task WHERE goal_id = $goal GROUP ALL;").bind(("goal", value(goal_id.clone()))).await
                    .map_err(|error| SurrealError::Query(format!("cannot check existing goal tasks: {error}")))?
                    .check().map_err(|error| SurrealError::Query(format!("cannot check existing goal tasks: {error}")))?;
                let counts: Vec<Count> = existing.take(0).map_err(|error| SurrealError::Query(format!("cannot decode existing goal task count: {error}")))?;
                if counts.first().is_some_and(|count| count.total > 0) { return Err(SurrealError::Record("task plans can only be applied before tasks already exist".into())); }
                for mut task in tasks {
                    task.id = Self::id("task", &task.record_id);
                    if dependencies.iter().any(|(dependent, parents)| dependent == &task.record_id && !parents.is_empty()) { task.state = "waiting_dependency".into(); }
                    transaction.query("CREATE $id CONTENT $task;").bind(("id", value(task.id.clone()))).bind(("task", value(task))).await
                        .map_err(|error| SurrealError::Query(format!("cannot create plan task: {error}")))?
                        .check().map_err(|error| SurrealError::Query(format!("cannot create plan task: {error}")))?;
                }
                for (target, parents) in dependencies {
                    for source in parents {
                        transaction.query("RELATE $target->task_dep->$source SET kind = 'depends_on', weight = 1, created_at = time::now();")
                            .bind(("source", value(Self::id("task", &source)))).bind(("target", value(Self::id("task", &target)))).await
                            .map_err(|error| SurrealError::Query(format!("cannot create task dependency: {error}")))?
                            .check().map_err(|error| SurrealError::Query(format!("cannot create task dependency: {error}")))?;
                    }
                }
                for (source, target, condition_json) in routes {
                    let record_id = format!("route_{}_{}", uuid::Uuid::now_v7(), uuid::Uuid::now_v7());
                    let id = Self::id("task_route", &record_id);
                    let mut body = surrealdb::types::Object::new();
                    body.insert("record_id", value(record_id)); body.insert("owner_id", value(owner.clone()));
                    body.insert("goal_id", value(goal_id.clone())); body.insert("source_task_id", value(Self::id("task", &source)));
                    body.insert("target_task_id", value(Self::id("task", &target))); body.insert("condition_json", value(condition_json));
                    body.insert("resolved", value(false)); body.insert("taken", surrealdb::types::Value::None); body.insert("evaluated_at", surrealdb::types::Value::None);
                    transaction.query("CREATE $id CONTENT $body;").bind(("id", value(id))).bind(("body", surrealdb::types::Value::from(body))).await
                        .map_err(|error| SurrealError::Query(format!("cannot create task route: {error}")))?
                        .check().map_err(|error| SurrealError::Query(format!("cannot create task route: {error}")))?;
                }
                transaction.query("UPDATE $id SET plan = $plan, updated_at = time::now() WHERE owner_id = $owner;")
                    .bind(("id", value(goal_id))).bind(("plan", value(plan))).bind(("owner", value(owner))).await
                    .map_err(|error| SurrealError::Query(format!("cannot persist goal plan: {error}")))?
                    .check().map_err(|error| SurrealError::Query(format!("cannot persist goal plan: {error}")))?;
                Ok(())
            })
        }).await
    }

    /// Install a goal task DAG and approve its swarm-plan revision in one transaction.
    pub async fn apply_goal_task_plan_and_approve_swarm_revision(
        &self,
        owner_id: &str,
        goal_id: &str,
        swarm_id: &str,
        revision_id: &str,
        reviewer: &str,
        note: Option<&str>,
        plan_json: &str,
        tasks: &[TaskRecord],
        dependencies: &[(String, Vec<String>)],
        routes: &[(String, String, String)],
    ) -> SurrealResult<()> {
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
        let task_ids = tasks
            .iter()
            .map(|task| task.record_id.clone())
            .collect::<std::collections::HashSet<_>>();
        if task_ids.len() != tasks.len()
            || tasks.iter().any(|task| {
                task.owner_id != owner_id
                    || task.goal_id.as_ref() != Some(&Self::id("goal", goal_id))
            })
        {
            return Err(SurrealError::Record(
                "task plan contains duplicate IDs or a task outside its owner/goal".into(),
            ));
        }
        let mut graph = std::collections::HashMap::<String, Vec<String>>::new();
        let mut edge_set = std::collections::HashSet::new();
        for (task, parents) in dependencies {
            if !task_ids.contains(task)
                || parents.len() > 50
                || parents
                    .iter()
                    .any(|parent| !task_ids.contains(parent) || parent == task)
                || parents
                    .iter()
                    .collect::<std::collections::HashSet<_>>()
                    .len()
                    != parents.len()
            {
                return Err(SurrealError::Record(
                    "task plan contains invalid dependencies".into(),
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
                    "conditional routes must describe every task dependency exactly once".into(),
                ));
            }
        }
        let owner = owner_id.to_owned();
        let goal = Self::id("goal", goal_id);
        let swarm = Self::id("swarm", swarm_id);
        let revision = Self::id("swarm_plan_revision", revision_id);
        let plan = plan_json.to_owned();
        let reviewer = reviewer.to_owned();
        let note = note.map(str::to_owned);
        let tasks = tasks.to_vec();
        let dependencies = dependencies.to_vec();
        let routes = routes.to_vec();
        let event_id = uuid::Uuid::now_v7().to_string();
        let goal_key = goal_id.to_owned();
        let swarm_key = swarm_id.to_owned();
        let revision_key = revision_id.to_owned();
        self.engine.transaction(move |transaction| {
            let owner = owner.clone(); let goal = goal.clone(); let swarm = swarm.clone(); let revision = revision.clone(); let plan = plan.clone(); let reviewer = reviewer.clone(); let note = note.clone(); let tasks = tasks.clone(); let dependencies = dependencies.clone(); let routes = routes.clone(); let event_id = event_id.clone(); let goal_key = goal_key.clone(); let swarm_key = swarm_key.clone(); let revision_key = revision_key.clone();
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
                    transaction.query("DELETE task_dep WHERE in IN $ids OR out IN $ids;").bind(("ids", value(existing_ids.clone()))).await.map_err(|e| SurrealError::Query(e.to_string()))?.check().map_err(|e| SurrealError::Query(e.to_string()))?;
                    for id in existing_ids { transaction.query("DELETE $id;").bind(("id", value(id))).await.map_err(|e| SurrealError::Query(e.to_string()))?.check().map_err(|e| SurrealError::Query(e.to_string()))?; }
                }
                let declared_ids = serde_json::from_str::<serde_json::Value>(&plan).ok().and_then(|value| value.get("task_ids").cloned()).and_then(|value| serde_json::from_value::<std::collections::HashMap<String, String>>(value).ok()).ok_or_else(|| SurrealError::Record("task plan is missing its stable task identity map".into()))?;
                if declared_ids.values().cloned().collect::<std::collections::HashSet<_>>() != task_ids || declared_ids.len() != tasks.len() { return Err(SurrealError::Record("task plan identity map does not match its task rows".into())); }
                for mut task in tasks { task.id = Self::id("task", &task.record_id); if dependencies.iter().any(|(dependent, parents)| dependent == &task.record_id && !parents.is_empty()) { task.state = "waiting_dependency".into(); } transaction.query("CREATE $id CONTENT $task;").bind(("id", value(task.id.clone()))).bind(("task", value(task))).await.map_err(|e| SurrealError::Query(e.to_string()))?.check().map_err(|e| SurrealError::Query(e.to_string()))?; }
                for (target, parents) in dependencies { for source in parents { transaction.query("RELATE $target->task_dep->$source SET kind = 'depends_on', weight = 1, created_at = time::now();").bind(("source", value(Self::id("task", &source)))).bind(("target", value(Self::id("task", &target)))).await.map_err(|e| SurrealError::Query(e.to_string()))?.check().map_err(|e| SurrealError::Query(e.to_string()))?; } }
                for (source, target, condition_json) in routes { let record_id = format!("route_{}_{}", uuid::Uuid::now_v7(), uuid::Uuid::now_v7()); let id = Self::id("task_route", &record_id); let mut body = surrealdb::types::Object::new(); body.insert("record_id", value(record_id)); body.insert("owner_id", value(owner.clone())); body.insert("goal_id", value(goal.clone())); body.insert("source_task_id", value(Self::id("task", &source))); body.insert("target_task_id", value(Self::id("task", &target))); body.insert("condition_json", value(condition_json)); body.insert("resolved", value(false)); body.insert("taken", surrealdb::types::Value::None); body.insert("evaluated_at", surrealdb::types::Value::None); transaction.query("CREATE $id CONTENT $body;").bind(("id", value(id))).bind(("body", surrealdb::types::Value::from(body))).await.map_err(|e| SurrealError::Query(e.to_string()))?.check().map_err(|e| SurrealError::Query(e.to_string()))?; }
                transaction.query("UPDATE $goal SET plan = $plan, updated_at = time::now() WHERE owner_id = $owner;").bind(("goal", value(goal.clone()))).bind(("plan", value(plan))).bind(("owner", value(owner.clone()))).await.map_err(|e| SurrealError::Query(e.to_string()))?.check().map_err(|e| SurrealError::Query(e.to_string()))?;
                transaction.query("UPDATE $revision SET state = 'approved', reviewer = $reviewer, review_note = $note, reviewed_at = time::now() WHERE owner_id = $owner AND state = 'pending';").bind(("revision", value(revision))).bind(("reviewer", value(reviewer.clone()))).bind(("note", crate::engine::optional(note.clone()))).bind(("owner", value(owner.clone()))).await.map_err(|e| SurrealError::Query(e.to_string()))?.check().map_err(|e| SurrealError::Query(e.to_string()))?;
                let mut updated = transaction.query("UPDATE $swarm SET event_seq = event_seq + 1, updated_at = time::now() WHERE owner_id = $owner AND state = 'planning' RETURN AFTER;").bind(("swarm", value(swarm.clone()))).bind(("owner", value(owner.clone()))).await.map_err(|e| SurrealError::Query(e.to_string()))?.check().map_err(|e| SurrealError::Query(e.to_string()))?;
                let updated_swarms: Vec<SwarmRecord> = updated.take(0).map_err(|e| SurrealError::Query(e.to_string()))?; let seq = updated_swarms.first().map(|row| row.event_seq).ok_or_else(|| SurrealError::Record("swarm state changed during approval".into()))?;
                let mut event = surrealdb::types::Object::new(); event.insert("record_id", value(event_id.clone())); event.insert("owner_id", value(owner)); event.insert("entity_kind", value("swarm")); event.insert("entity_id", value(swarm_key)); event.insert("seq", value(seq)); event.insert("kind", value("swarm.plan_approved")); event.insert("from_state", surrealdb::types::Value::None); event.insert("to_state", surrealdb::types::Value::None); event.insert("actor", value(reviewer)); event.insert("message", crate::engine::optional(note)); event.insert("payload", value(serde_json::json!({"revision_id": revision_key, "version": version, "goal_id": goal_key}).to_string())); event.insert("created_at", value(Datetime::now()));
                transaction.query("CREATE type::record('workforce_event', $event) CONTENT $event_body;").bind(("event", value(Self::id("workforce_event", &event_id)))).bind(("event_body", surrealdb::types::Value::from(event))).await.map_err(|e| SurrealError::Query(e.to_string()))?.check().map_err(|e| SurrealError::Query(e.to_string()))?;
                Ok(())
            })
        }).await
    }

    /// Read a task.
    pub async fn get_task(&self, record_id: &str) -> SurrealResult<Option<TaskRecord>> {
        self.fetch(
            "SELECT * FROM $id",
            vec![("id", value(Self::id("task", record_id)))],
        )
        .await
    }

    /// Read a task only within its owner scope.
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

    /// Find the owner-scoped task associated with a run.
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

    /// Apply a bounded operator transition to one owned task.
    ///
    /// Worker-owned states are rejected here: those require the corresponding
    /// lease-fenced operation so an operator cannot bypass claim fencing. A move to
    /// `ready` is refused while any dependency is still unfinished.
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

    /// The tasks that are ready to be claimed.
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

    /// Claim a task, and take its lease.
    ///
    /// The claim is **fenced by the database**. The statement matches only a task
    /// that is still `ready`, so two workers racing for the same task produce
    /// exactly one winner: the loser gets no row back.
    ///
    /// This is the one operation in Phoenix where a lost update would corrupt the
    /// workflow; callers must also handle an aborted transaction conflict.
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

    /// Renew a lease.
    ///
    /// The lease is only renewed by the worker that holds it, so a worker that has
    /// lost its task cannot extend it.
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

    /// Complete a task.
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

    /// Make one task depend on another.
    ///
    /// The dependency is a record link, so the task graph is a graph.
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

    /// The tasks a task depends on.
    pub async fn task_dependencies(&self, task_id: &str) -> SurrealResult<Vec<TaskRecord>> {
        self.engine
            .query_with(
                "SELECT * FROM $task->task_dep->task;",
                vec![("task", value(Self::id("task", task_id)))],
            )
            .await
    }

    /// The tasks a task depends on, restricted to one owner.
    pub async fn task_dependencies_for_owner(
        &self,
        task_record_id: &str,
        owner_id: &str,
    ) -> SurrealResult<Vec<TaskRecord>> {
        self.engine
            .query_with(
                "SELECT * FROM $task->task_dep->task WHERE owner_id = $owner;",
                vec![
                    ("task", value(Self::id("task", task_record_id))),
                    ("owner", value(owner_id)),
                ],
            )
            .await
    }

    /// Completed direct prerequisites with a stored result, for bounded workflow context.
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

    /// The native dependency relations of one goal as `(task, prerequisite)` pairs.
    pub async fn list_goal_task_dependency_edges_for_owner(
        &self,
        goal_record_id: &str,
        owner_id: &str,
    ) -> SurrealResult<Vec<TaskDependencyEdgeRecord>> {
        self.engine
            .query_with(
                "SELECT in AS task, out AS dependency FROM task_dep WHERE in.goal_id = $goal AND out.goal_id = $goal AND in.owner_id = $owner;",
                vec![
                    ("goal", value(Self::id("goal", goal_record_id))),
                    ("owner", value(owner_id)),
                ],
            )
            .await
    }

    /// The persisted conditional route edges of one owned goal.
    pub async fn list_goal_task_routes_for_owner(
        &self,
        goal_record_id: &str,
        owner_id: &str,
    ) -> SurrealResult<Vec<TaskRouteRecord>> {
        self.engine
            .query_with(
                "SELECT * FROM task_route WHERE owner_id = $owner AND goal_id = $goal;",
                vec![
                    ("goal", value(Self::id("goal", goal_record_id))),
                    ("owner", value(owner_id)),
                ],
            )
            .await
    }

    /// The tasks that depend on a task.
    pub async fn task_dependents(&self, task_id: &str) -> SurrealResult<Vec<TaskRecord>> {
        self.engine
            .query_with(
                "SELECT * FROM $task<-task_dep<-task;",
                vec![("task", value(Self::id("task", task_id)))],
            )
            .await
    }

    // -------------------------------------------------------------- bots, swarms

    /// Write a bot profile.
    pub async fn upsert_bot(&self, bot: &BotRecord) -> SurrealResult<()> {
        let id = Self::id("bot", &bot.record_id);
        let mut body = bot.clone();
        body.id = id.clone();
        self.upsert(id, body).await
    }

    /// Read a bot profile.
    pub async fn get_bot(&self, record_id: &str) -> SurrealResult<Option<BotRecord>> {
        self.fetch(
            "SELECT * FROM $id",
            vec![("id", value(Self::id("bot", record_id)))],
        )
        .await
    }

    /// Write a swarm.
    pub async fn upsert_swarm(&self, swarm: &SwarmRecord) -> SurrealResult<()> {
        let id = Self::id("swarm", &swarm.record_id);
        let mut body = swarm.clone();
        body.id = id.clone();
        self.upsert(id, body).await
    }

    /// Read a swarm together with its stored execution state.
    pub async fn get_swarm(&self, record_id: &str) -> SurrealResult<Option<SwarmRecord>> {
        self.fetch(
            "SELECT * FROM $id",
            vec![("id", value(Self::id("swarm", record_id)))],
        )
        .await
    }

    /// Add a bot to a swarm.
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

    /// The bots in a swarm.
    pub async fn swarm_members(&self, swarm_id: &str) -> SurrealResult<Vec<BotRecord>> {
        self.engine
            .query_with(
                "SELECT * FROM $swarm->swarm_member->bot;",
                vec![("swarm", value(Self::id("swarm", swarm_id)))],
            )
            .await
    }

    // ------------------------------------------------------------ tool ledger

    /// Commit the intent to run a tool before its body executes.
    ///
    /// The record id is deterministic for `(run, call)`, so a retried dispatch reuses
    /// the existing row instead of creating a second ledger entry.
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

    /// Write the terminal status of one journaled invocation.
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

    /// The most recent invocation of one exact call, whatever its status.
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

    /// The most recent invocation of one exact non-retry-safe call whose side
    /// effect is unknown.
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

    /// Mark every still-pending invocation of this owner as indeterminate.
    pub async fn mark_pending_tool_invocations_indeterminate_for_owner(
        &self,
        owner_id: &str,
    ) -> SurrealResult<usize> {
        self.mark_pending_invocations(owner_id, None).await
    }

    /// Mark every still-pending invocation of one run as indeterminate.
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

    /// List one run's ledger entries, oldest first.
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

    /// Append a reviewer decision for a tool call whose external effect is uncertain.
    /// The invocation remains indeterminate, so this audit record never enables replay.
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

    /// Read append-only reconciliation decisions for one owner-scoped tool call.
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

    // ----------------------------------------------------------------- approvals

    /// Park a tool call for an operator's decision.
    pub async fn create_approval(&self, approval: &ApprovalRecord) -> SurrealResult<()> {
        let id = Self::id("approval", &approval.record_id);
        let mut body = approval.clone();
        body.id = id.clone();
        self.upsert(id, body).await
    }

    /// Read an approval record by its Phoenix identifier.
    pub async fn get_approval(&self, record_id: &str) -> SurrealResult<Option<ApprovalRecord>> {
        self.fetch(
            "SELECT * FROM $id",
            vec![("id", value(Self::id("approval", record_id)))],
        )
        .await
    }

    /// The approvals waiting for a decision.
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

    /// Decide a parked call.
    ///
    /// The decision is conditional on the call still being pending, so a decision that
    /// arrives twice does not overwrite the first one.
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

    /// Create an approval for a specific owner.
    pub async fn create_approval_for_owner(&self, approval: &ApprovalRecord) -> SurrealResult<()> {
        let id = Self::id("approval", &approval.record_id);
        let mut body = approval.clone();
        body.id = id.clone();
        self.upsert(id, body).await
    }

    /// Read an approval record by its Phoenix identifier for a specific owner.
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

    /// Read an approval record by run and call ID for a specific owner.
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

    /// List pending approvals for a specific owner.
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

    /// Keep decided exact calls discoverable until their continuation is consumed.
    /// Both sides of the run/approval link must belong to the selected owner.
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

    /// Atomically consume an approved or denied approval for a specific owner.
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

    /// Expire an approval and terminate its parked run in the same transaction.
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
    /// Create a tool approval (alias for create_approval_for_owner with additional validation).
    pub async fn create_tool_approval_for_owner(
        &self,
        approval: &ApprovalRecord,
    ) -> SurrealResult<()> {
        self.create_approval_for_owner(approval).await
    }

    /// Park a running tool call and its continuation checkpoint atomically.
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

    /// Apply an owner-scoped operator decision and resume the parked run.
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

    /// Consume an approval once and return the exact authorized arguments to the caller.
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

    /// Revoke an approval when resume-time policy validation no longer matches it.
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

    // ------------------------------------------------------------- audit and kv

    /// Write an audit record.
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

    /// Read a key.
    pub async fn get_kv(&self, key: &str) -> SurrealResult<Option<String>> {
        let row: Option<KeyValue> = self
            .engine
            .db()
            .select(Self::id("kv", key))
            .await
            .map_err(|error| SurrealError::Query(format!("cannot read key: {error}")))?;
        Ok(row.map(|row| row.value))
    }

    /// Write a key.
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

    // ----------------------------------------------------------------- time travel

    /// A thread as it was at a point in time.
    ///
    /// SurrealDB keeps the history of every record, so a query can ask for the state
    /// of a record as it was. The `as_of` argument is a moment; the answer is the
    /// record as it stood then.
    pub async fn thread_at(
        &self,
        record_id: &str,
        as_of: &str,
    ) -> SurrealResult<Option<ThreadRecord>> {
        let rows: Vec<ThreadRecord> = self
            .engine
            .query_with(
                "SELECT * FROM $id VERSIONS TIMESTAMP $at LIMIT 1;",
                vec![
                    ("id", value(Self::id("thread", record_id))),
                    ("at", value(as_of)),
                ],
            )
            .await?;
        Ok(rows.into_iter().next())
    }

    // ----------------------------------------------------------------- routing decisions

    /// Record a routing decision for operator review.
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

    /// List recent routing decisions, newest first.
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

    // ------------------------------------------------------------ goal loops

    /// Create a goal loop.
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
            created_at: now.clone(),
            updated_at: now,
        };
        self.upsert(record.id.clone(), record).await?;
        Ok(record_id)
    }

    /// Get the active goal loop for a thread.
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

    /// Get a goal loop by id.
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

    /// List all goal loops for a thread.
    pub async fn list_goal_loops_for_owner(
        &self,
        thread_record_id: &str,
        owner_id: &str,
    ) -> SurrealResult<Vec<GoalLoopRecord>> {
        let thread_id = Self::id("thread", thread_record_id);
        self.engine
            .query_with(
                "SELECT * FROM goal_loop WHERE thread_id = $thread AND owner_id = $owner ORDER BY created_at DESC;",
                vec![
                    ("thread", value(thread_id)),
                    ("owner", value(owner_id)),
                ],
            )
            .await
    }

    /// Record a judged turn and advance the goal loop.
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

        // Insert the turn record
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
            created_at: now.clone(),
        };
        self.upsert(turn_record.id.clone(), turn_record).await?;

        // Update the goal loop state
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
        // An operator pause/cancel outranks the turn's own continuation: the
        // judged turn is still recorded, but it must not resurrect a loop the
        // operator stopped.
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

    /// Set a goal loop's state directly (`Paused`, `Cancelled`, back to `Active`).
    ///
    /// The operator control behind `/goal pause|resume|cancel` and
    /// `/loop pause|resume`; transition validity is the caller's policy.
    /// Fails when no loop with this record id exists for the owner, so a
    /// stale id cannot silently no-op.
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
                vec![
                    ("id", value(goal_id)),
                    ("owner", value(owner_id)),
                ],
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

    /// List the turns of a goal loop.
    pub async fn list_goal_turns_for_owner(
        &self,
        goal_record_id: &str,
        owner_id: &str,
    ) -> SurrealResult<Vec<GoalLoopTurnRecord>> {
        let goal_id = Self::id("goal_loop", goal_record_id);
        self.engine
            .query_with(
                "SELECT * FROM goal_loop_turn WHERE goal_loop_id = $goal AND owner_id = $owner ORDER BY turn ASC;",
                vec![
                    ("goal", value(goal_id)),
                    ("owner", value(owner_id)),
                ],
            )
            .await
    }

    // ------------------------------------------------------------------- helpers

    /// Write a record, replacing any record with the same id.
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

    /// Read one record by id.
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

/// The shape of a conditional update's answer: the record that was changed.
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct Claimed {
    record_id: String,
}

/// A key and its value.
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct KeyValue {
    value: String,
}
