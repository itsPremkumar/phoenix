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
//! `message.thread_id` is declared `REFERENCE ON TABLE thread ON DELETE CASCADE`, so
//! deleting a thread removes its messages without a trigger and without a hand-written
//! sweep.

use serde::{Deserialize, Serialize};
use surrealdb::types::{RecordId, SurrealValue};

use crate::engine::{value, SurrealEngine};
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
    pub created_at: String,
    /// When it was last changed.
    pub updated_at: String,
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
    pub thread_id: String,
    /// The run that produced it, when it came from one.
    pub run_id: Option<String>,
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
    pub created_at: String,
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
    pub thread_id: Option<String>,
    /// `running`, `completed`, `failed` or `cancelled`.
    pub state: String,
    /// Why it failed.
    pub error: Option<String>,
    /// When it started.
    pub started_at: String,
    /// When it finished.
    pub finished_at: Option<String>,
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
    pub run_id: String,
    /// The event's position in the run's journal.
    pub seq: i64,
    /// The event's kind.
    pub kind: String,
    /// The event's payload.
    pub payload: Option<String>,
    /// When it happened.
    pub created_at: String,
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
    /// `draft`, `planning`, `active`, `completed` or `cancelled`.
    pub state: String,
    /// When it was created.
    pub created_at: String,
    /// When it was last changed.
    pub updated_at: String,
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
    pub goal_id: Option<String>,
    /// The task's title.
    pub title: String,
    /// `pending`, `waiting_dependency`, `ready`, `running`, `verifying`, `completed`,
    /// `failed` or `cancelled`.
    pub state: String,
    /// The specialist role, when the task names one.
    pub role: Option<String>,
    /// Who holds the lease.
    pub lease_owner: Option<String>,
    /// When the lease expires.
    pub lease_expires: Option<String>,
    /// How many times the task has been attempted.
    pub attempt: i64,
    /// The task's result.
    pub result: Option<String>,
    /// When it was created.
    pub created_at: String,
    /// When it was last changed.
    pub updated_at: String,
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
    /// The specialist role.
    pub role: Option<String>,
    /// `active`, `sleeping`, `suspended` or `archived`.
    pub state: String,
    /// When it last reported in.
    pub heartbeat_at: Option<String>,
    /// When it was created.
    pub created_at: String,
    /// When it was last changed.
    pub updated_at: String,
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
    pub goal_id: Option<String>,
    /// `planning`, `running`, `paused`, `completed` or `cancelled`.
    pub state: String,
    /// How many bots may work at once.
    pub max_concurrency: i64,
    /// When it was created.
    pub created_at: String,
    /// When it was last changed.
    pub updated_at: String,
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
    pub run_id: Option<String>,
    /// The tool call's identifier.
    pub call_id: String,
    /// The tool's name.
    pub tool_name: String,
    /// The arguments the tool was called with.
    pub arguments: Option<String>,
    /// `pending`, `approved` or `denied`.
    pub state: String,
    /// Who decided.
    pub decided_by: Option<String>,
    /// When they decided.
    pub decided_at: Option<String>,
    /// Why.
    pub reason: Option<String>,
    /// When the call was parked.
    pub created_at: String,
}

/// The transactional core.
#[derive(Clone)]
pub struct SurrealCoreStore {
    engine: SurrealEngine,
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
                vec![
                    ("owner", value(owner_id)),
                    ("limit", value(limit as i64)),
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

    // ----------------------------------------------------------------- messages

    /// Append a message to a thread.
    pub async fn append_message(&self, message: &MessageRecord) -> SurrealResult<()> {
        let id = Self::id("message", &message.record_id);
        let mut body = message.clone();
        body.id = id.clone();
        self.upsert(id, body).await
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
                    ("thread", value(thread_id)),
                    ("limit", value(limit as i64)),
                ],
            )
            .await
    }

    // --------------------------------------------------------------------- runs

    /// Start a run.
    pub async fn start_run(&self, run: &RunRecord) -> SurrealResult<()> {
        let id = Self::id("run", &run.record_id);
        let mut body = run.clone();
        body.id = id.clone();
        self.upsert(id, body).await
    }

    /// Append an entry to a run's event journal.
    pub async fn append_run_event(&self, event: &RunEventRecord) -> SurrealResult<()> {
        let id = Self::id("run_event", &event.record_id);
        let mut body = event.clone();
        body.id = id.clone();
        self.upsert(id, body).await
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
                    ("run", value(run_id)),
                    ("after", value(after_seq)),
                    ("limit", value(limit as i64)),
                ],
            )
            .await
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
        self.engine
            .query_with(
                "SHOW CHANGES FOR TABLE run_event SINCE $since LIMIT $limit;",
                vec![
                    ("since", value(since)),
                    ("limit", value(limit as i64)),
                ],
            )
            .await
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
                vec![
                    ("owner", value(owner_id)),
                    ("limit", value(limit as i64)),
                ],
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

    /// Add a bot to a swarm.
    pub async fn add_swarm_member(&self, swarm_id: &str, bot_id: &str) -> SurrealResult<()> {
        self.engine
            .execute_with(
                "RELATE $swarm->swarm_member->$bot \
                 SET kind = 'member', weight = 1, created_at = time::now();",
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
                vec![
                    ("owner", value(owner_id)),
                    ("limit", value(limit as i64)),
                ],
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
        let rows: Vec<KeyValue> = self
            .engine
            .query_with("SELECT value FROM kv WHERE key = $key;", vec![("key", value(key))])
            .await?;
        Ok(rows.into_iter().next().map(|row| row.value))
    }

    /// Write a key.
    pub async fn set_kv(&self, key: &str, value_to_store: &str) -> SurrealResult<()> {
        self.engine
            .execute_with(
                "UPSERT $id SET record_id = $key, key = $key, value = $value, \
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
