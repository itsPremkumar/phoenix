//! The transactional core, on SurrealDB.
//!
//! This is the part of Phoenix that must not lose a write and must not let two
//! workers claim the same thing. SurrealDB is a good fit for it, and for three
//! reasons that SQLite could not offer.
//!
//! # The claim is fenced by the database, not by a lock
//!
//! Phoenix's task scheduler lets several workers claim tasks at once. Under SQLite
//! that is a `BEGIN IMMEDIATE` around a conditional `UPDATE`, so the fencing depends
//! on the write lock being held for the whole transaction. Under SurrealDB a single
//! statement is already atomic, so the claim is one statement and the fence is the
//! `WHERE` clause:
//!
//! ```surql
//! UPDATE task SET state = 'running', lease_owner = $owner, ...
//! WHERE record_id = $id AND state = 'ready' RETURN record_id;
//! ```
//!
//! If the statement returns no row, another worker won the race. There is no window
//! between the check and the write, because there is no separate check.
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
use surrealdb::types::{Datetime, RecordId, SurrealValue};

use crate::engine::{optional, value, SurrealEngine};
use crate::error::{SurrealError, SurrealResult};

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
    /// When it was created.
    pub created_at: Datetime,
    /// When it was last changed.
    pub updated_at: Datetime,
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
    /// The original SQLite-compatible end timestamp.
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
    /// When it was created.
    pub created_at: Datetime,
    /// When it was last changed.
    pub updated_at: Datetime,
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
struct RunOwner {
    owner_id: String,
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

    fn id(table: &str, identifier: &str) -> RecordId {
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
                 ORDER BY created_at DESC LIMIT $limit;",
                vec![("owner", value(owner_id)), ("limit", value(limit as i64))],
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

    // -------------------------------------------------------------------- tasks

    /// Create a task.
    pub async fn create_task(&self, task: &TaskRecord) -> SurrealResult<()> {
        let id = Self::id("task", &task.record_id);
        let mut body = task.clone();
        body.id = id.clone();
        self.upsert(id, body).await
    }

    /// Read a task.
    pub async fn get_task(&self, record_id: &str) -> SurrealResult<Option<TaskRecord>> {
        self.fetch(
            "SELECT * FROM $id",
            vec![("id", value(Self::id("task", record_id)))],
        )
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
    /// workflow, and it is the operation SurrealDB does better than SQLite.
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
        self.engine
            .execute_with(
                "UPSERT $id SET record_id = $record, owner_id = $owner, outcome = $outcome, \
                 subject = $subject, detail = $detail, created_at = time::now() RETURN NONE;",
                vec![
                    ("id", value(Self::id("audit_event", record_id))),
                    ("record", value(record_id)),
                    ("owner", value(owner_id)),
                    ("outcome", value(outcome)),
                    ("subject", value(subject)),
                    (
                        "detail",
                        match detail {
                            Some(detail) => detail,
                            None => surrealdb::types::Value::None,
                        },
                    ),
                ],
            )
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
