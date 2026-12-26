use std::sync::Arc;

use crate::batches::{BatchRepository, BatchStateCounts, SubagentBatch, SubagentBatchTask};
use async_trait::async_trait;
use phoenix_core::{GoalId, PhoenixError, Result};
use surrealdb::types::{RecordId, SurrealValue};

use crate::engine::{optional, value};
use crate::repositories::common::{conflict_retry_decision, storage_error, RetryDecision};
use crate::{SurrealEngine, SurrealError};

#[derive(Clone, SurrealValue)]
struct Batch {
    record_id: String,
    owner_id: String,
    goal_id: Option<String>,
    worker_id: Option<String>,
    state: String,
    task_count: i64,
    completed: i64,
    failed: i64,
    cancelled: i64,
    budget_json: Option<String>,
    created_at: String,
    started_at: Option<String>,
    ended_at: Option<String>,
}

impl Batch {
    fn row(self) -> SubagentBatch {
        SubagentBatch {
            id: self.record_id,
            goal_id: self.goal_id,
            worker_id: self.worker_id,
            state: self.state,
            task_count: self.task_count,
            completed: self.completed,
            failed: self.failed,
            cancelled: self.cancelled,
            budget_json: self.budget_json,
            created_at: self.created_at,
            started_at: self.started_at,
            ended_at: self.ended_at,
        }
    }
}

#[derive(Clone, SurrealValue)]
struct BatchTask {
    record_id: String,
    owner_id: String,
    batch_id: String,
    position: i64,
    prompt: String,
    state: String,
    result: Option<String>,
    error: Option<String>,
    created_at: String,
    started_at: Option<String>,
    ended_at: Option<String>,
}

impl BatchTask {
    fn row(self) -> SubagentBatchTask {
        SubagentBatchTask {
            id: self.record_id,
            batch_id: self.batch_id,
            prompt: self.prompt,
            state: self.state,
            result: self.result,
            error: self.error,
            created_at: self.created_at,
            started_at: self.started_at,
            ended_at: self.ended_at,
        }
    }
}

#[derive(SurrealValue)]
struct GoalReference {
    record_id: String,
}
#[derive(SurrealValue)]
struct Count {
    total: i64,
}

#[derive(SurrealValue)]
struct StateCount {
    state: String,
    total: i64,
}

fn query_error(error: impl std::fmt::Display) -> SurrealError {
    SurrealError::Query(error.to_string())
}

/// Attempts before a repeatedly conflicting write is reported instead of
/// retried. Bounded so a persistent conflict can never loop forever.
const RETRY_ATTEMPTS: u32 = 4;

/// Whether a batch may move from `current` to `next`.
///
/// Active batches keep the transitions the store always accepted. A completed
/// batch may be reopened to `running`, so tasks stranded by an earlier terminal
/// write can still start and finish. Cancelled and failed batches stay
/// terminal: their tasks were cancelled with them.
fn transition_allowed(current: &str, next: &str) -> bool {
    if current == next {
        return true;
    }
    match current {
        "planning" | "running" => matches!(
            next,
            "planning" | "running" | "completed" | "failed" | "cancelled"
        ),
        "completed" => next == "running",
        _ => false,
    }
}

/// The result of one owner-scoped state write. Kept separate from the
/// transaction's error type so a refused completion can surface as a typed
/// conflict instead of a storage failure or a bare `false`.
enum SetStateOutcome {
    Updated,
    Missing,
    RefusedOpenTasks(i64),
}

/// How one open batch task settles. A cancelled task is neither a completion
/// nor a failure, so it never moves the batch's aggregate counters.
#[derive(Clone, Copy)]
enum TaskOutcome<'a> {
    Completed,
    Failed { error: Option<&'a str> },
    Cancelled,
}

#[derive(Clone)]
pub struct SurrealBatchRepository {
    engine: SurrealEngine,
    owner_id: String,
}

impl SurrealBatchRepository {
    phoenix_storage_contracts::storage_repo_new!(engine, SurrealEngine);

    async fn settle_once(
        &self,
        id: &str,
        batch_id: &str,
        result: &str,
        outcome: TaskOutcome<'_>,
    ) -> std::result::Result<bool, SurrealError> {
        let owner = self.owner_id.clone();
        let batch_key = batch_id.to_owned();
        let task = RecordId::new("subagent_batch_task", id);
        let batch = RecordId::new("subagent_batch", batch_id);
        let result = result.to_owned();
        let (state, error, completed, failed, cancelled) = match outcome {
            TaskOutcome::Completed => ("completed", None, 1_i64, 0_i64, 0_i64),
            TaskOutcome::Failed { error } => ("failed", error.map(str::to_owned), 0, 1, 0),
            TaskOutcome::Cancelled => (
                "cancelled",
                Some("Cancelled by request".to_owned()),
                0,
                0,
                1,
            ),
        };
        // A cancelled task is neither a completion nor a failure, but it still
        // closes the batch. When it is the last open task the batch ends as
        // `cancelled`, not `completed` - the state must say what happened.
        let terminal = match outcome {
            TaskOutcome::Cancelled => "cancelled",
            TaskOutcome::Completed | TaskOutcome::Failed { .. } => "completed",
        };
        self.engine.transaction(move |tx| Box::pin(async move {
            let mut response = tx.query("SELECT * FROM $batch WHERE owner_id = $owner AND state IN ['planning','running'];")
                .bind(("batch", value(batch.clone()))).bind(("owner", value(owner.clone()))).await
                .map_err(query_error)?.check().map_err(query_error)?;
            if response.take::<Vec<Batch>>(0).map_err(query_error)?.is_empty() { return Ok(false); }
            let mut response = tx.query("UPDATE $task SET state = $state, result = $result, error = $error, ended_at = $now WHERE owner_id = $owner AND batch_id = $batch_key AND state IN ['pending','running'] RETURN AFTER;")
                .bind(("task", value(task))).bind(("state", value(state)))
                .bind(("result", value(result))).bind(("error", optional(error)))
                .bind(("now", value(chrono::Utc::now().to_rfc3339())))
                .bind(("owner", value(owner.clone()))).bind(("batch_key", value(batch_key.clone()))).await
                .map_err(query_error)?.check().map_err(query_error)?;
            if response.take::<Vec<BatchTask>>(0).map_err(query_error)?.is_empty() { return Ok(false); }
            let mut response = tx.query("SELECT count() AS total FROM subagent_batch_task WHERE owner_id = $owner AND batch_id = $batch_key AND state IN ['pending','running'] GROUP ALL;")
                .bind(("owner", value(owner.clone()))).bind(("batch_key", value(batch_key))).await
                .map_err(query_error)?.check().map_err(query_error)?;
            let remaining = response.take::<Vec<Count>>(0).map_err(query_error)?.first().map_or(0, |row| row.total);
            let mut response = tx.query("UPDATE $batch SET completed += $completed, failed += $failed, cancelled += $cancelled, state = IF $remaining = 0 { $terminal } ELSE { state }, ended_at = IF $remaining = 0 { $now } ELSE { ended_at } WHERE owner_id = $owner AND state IN ['planning','running'] RETURN AFTER;")
                .bind(("batch", value(batch))).bind(("owner", value(owner)))
                .bind(("completed", value(completed))).bind(("failed", value(failed)))
                .bind(("cancelled", value(cancelled)))
                .bind(("remaining", value(remaining))).bind(("now", value(chrono::Utc::now().to_rfc3339())))
                .bind(("terminal", value(terminal.to_owned()))).await
                .map_err(query_error)?.check().map_err(query_error)?;
            if response.take::<Vec<Batch>>(0).map_err(query_error)?.is_empty() {
                return Err(SurrealError::Record("batch aggregate update was rejected".into()));
            }
            Ok(true)
        })).await
    }

    /// Runs one settle write with the same bounded conflict retries the
    /// completion path uses, so a cancellation is not lost to a write conflict.
    async fn settle_with_retries(
        &self,
        id: &str,
        batch_id: &str,
        result: &str,
        outcome: TaskOutcome<'_>,
    ) -> Result<bool> {
        let mut attempt = 0;
        loop {
            match self.settle_once(id, batch_id, result, outcome).await {
                Ok(finished) => return Ok(finished),
                Err(error) => match conflict_retry_decision(
                    "settling a batch task",
                    attempt,
                    RETRY_ATTEMPTS,
                    error,
                ) {
                    RetryDecision::RetryAfter(delay) => {
                        tokio::time::sleep(delay).await;
                        attempt += 1;
                    }
                    RetryDecision::Return(error) => return Err(storage_error(error)),
                },
            }
        }
    }
}

#[async_trait]
impl BatchRepository for SurrealBatchRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn BatchRepository> {
        Arc::new(Self::new(self.engine.clone(), owner_id))
    }

    async fn state_counts(&self) -> Result<BatchStateCounts> {
        let rows: Vec<StateCount> = self
            .engine
            .query_with(
                "SELECT state, count() AS total FROM subagent_batch WHERE owner_id = $owner GROUP BY state;",
                vec![("owner", value(self.owner_id.clone()))],
            )
            .await?;
        let mut counts = BatchStateCounts::default();
        for row in rows {
            counts.add_state(&row.state, row.total).map_err(|error| {
                PhoenixError::Storage(format!("cannot summarize durable batches: {error}"))
            })?;
        }
        Ok(counts)
    }

    async fn create(
        &self,
        goal_id: Option<GoalId>,
        prompts: &[String],
        budget_json: Option<&str>,
    ) -> Result<SubagentBatch> {
        if prompts.is_empty()
            || prompts.len() > 100
            || prompts
                .iter()
                .any(|prompt| prompt.trim().is_empty() || prompt.len() > 32 * 1024)
        {
            return Err(PhoenixError::Invalid(
                "a batch requires 1..100 nonempty prompts of at most 32 KiB each".into(),
            ));
        }
        if budget_json.is_some_and(|json| json.len() > 32 * 1024) {
            return Err(PhoenixError::Invalid("batch budget exceeds 32 KiB".into()));
        }
        if let Some(json) = budget_json {
            serde_json::from_str::<serde_json::Value>(json).map_err(|error| {
                PhoenixError::Invalid(format!("invalid batch budget JSON: {error}"))
            })?;
        }
        let id = phoenix_core::EventId::new().to_string();
        let now = chrono::Utc::now().to_rfc3339();
        let batch = Batch {
            record_id: id.clone(),
            owner_id: self.owner_id.clone(),
            goal_id: goal_id.map(|id| id.to_string()),
            worker_id: None,
            state: "planning".into(),
            task_count: prompts.len() as i64,
            completed: 0,
            failed: 0,
            cancelled: 0,
            budget_json: budget_json.map(str::to_owned),
            created_at: now.clone(),
            started_at: None,
            ended_at: None,
        };
        let tasks = prompts
            .iter()
            .enumerate()
            .map(|(position, prompt)| BatchTask {
                record_id: phoenix_core::EventId::new().to_string(),
                owner_id: self.owner_id.clone(),
                batch_id: id.clone(),
                position: position as i64,
                prompt: prompt.clone(),
                state: "pending".into(),
                result: None,
                error: None,
                created_at: now.clone(),
                started_at: None,
                ended_at: None,
            })
            .collect::<Vec<_>>();
        let saved = batch.clone();
        self.engine
            .transaction(move |tx| {
                Box::pin(async move {
                    if let Some(goal) = &saved.goal_id {
                        let mut response = tx
                            .query("SELECT record_id FROM $goal WHERE owner_id = $owner;")
                            .bind(("goal", value(RecordId::new("goal", goal.as_str()))))
                            .bind(("owner", value(saved.owner_id.clone())))
                            .await
                            .map_err(query_error)?
                            .check()
                            .map_err(query_error)?;
                        if response
                            .take::<Vec<GoalReference>>(0)
                            .map_err(query_error)?
                            .is_empty()
                        {
                            return Err(SurrealError::Record(
                                "batch goal does not exist for owner".into(),
                            ));
                        }
                    }
                    tx.query("CREATE $id CONTENT $batch;")
                        .bind((
                            "id",
                            value(RecordId::new("subagent_batch", saved.record_id.as_str())),
                        ))
                        .bind(("batch", value(saved)))
                        .await
                        .map_err(query_error)?
                        .check()
                        .map_err(query_error)?;
                    for task in tasks {
                        tx.query("CREATE $id CONTENT $task;")
                            .bind((
                                "id",
                                value(RecordId::new(
                                    "subagent_batch_task",
                                    task.record_id.as_str(),
                                )),
                            ))
                            .bind(("task", value(task)))
                            .await
                            .map_err(query_error)?
                            .check()
                            .map_err(query_error)?;
                    }
                    Ok(())
                })
            })
            .await?;
        Ok(batch.row())
    }

    async fn set_state(&self, id: &str, state: &str, worker_id: Option<&str>) -> Result<bool> {
        if !matches!(
            state,
            "planning" | "running" | "completed" | "failed" | "cancelled"
        ) {
            return Err(PhoenixError::Invalid("unknown batch state".into()));
        }
        if worker_id.is_some_and(|id| id.trim().is_empty() || id.len() > 128) {
            return Err(PhoenixError::Invalid("invalid batch worker id".into()));
        }
        let batch_label = id.to_owned();
        let id = id.to_owned();
        let state = state.to_owned();
        let worker_id = worker_id.map(str::to_owned);
        let owner = self.owner_id.clone();
        let outcome = self.engine.transaction(move |tx| Box::pin(async move {
            // Read the current row first: the transition rules and the
            // open-task check both depend on it, and the UPDATE below still
            // guards on the state this read saw.
            let mut response = tx.query("SELECT * FROM $batch WHERE owner_id = $owner LIMIT 1;")
                .bind(("batch", value(RecordId::new("subagent_batch", id.as_str()))))
                .bind(("owner", value(owner.clone()))).await.map_err(query_error)?.check().map_err(query_error)?;
            let Some(current) = response.take::<Vec<Batch>>(0).map_err(query_error)?.into_iter().next() else {
                return Ok(SetStateOutcome::Missing);
            };
            if !transition_allowed(&current.state, &state) {
                return Ok(SetStateOutcome::Missing);
            }
            // One open-task count serves both terminal writes: `completed`
            // refuses while tasks are open, and `cancelled`/`failed` close them
            // below, so their rows must land in the cancelled counter.
            let open = if matches!(state.as_str(), "completed" | "cancelled" | "failed") {
                let mut response = tx.query("SELECT count() AS total FROM subagent_batch_task WHERE owner_id = $owner AND batch_id = $batch_key AND state IN ['pending','running'] GROUP ALL;")
                    .bind(("owner", value(owner.clone()))).bind(("batch_key", value(id.clone()))).await
                    .map_err(query_error)?.check().map_err(query_error)?;
                response.take::<Vec<Count>>(0).map_err(query_error)?.first().map_or(0, |row| row.total)
            } else {
                0
            };
            if state == "completed" && open > 0 {
                return Ok(SetStateOutcome::RefusedOpenTasks(open));
            }
            let newly_cancelled = if matches!(state.as_str(), "cancelled" | "failed") { open } else { 0 };
            let mut response = tx.query("UPDATE $batch SET state = $state, worker_id = $worker ?? worker_id, cancelled += $newly_cancelled, started_at = IF $state = 'running' { started_at ?? $now } ELSE { started_at }, ended_at = IF $state IN ['completed','failed','cancelled'] { ended_at ?? $now } ELSE IF $state IN ['planning','running'] { NONE } ELSE { ended_at } WHERE owner_id = $owner AND state = $current RETURN AFTER;")
                .bind(("batch", value(RecordId::new("subagent_batch", id.as_str())))).bind(("current", value(current.state)))
                .bind(("state", value(state.clone())))
                .bind(("worker", optional(worker_id))).bind(("newly_cancelled", value(newly_cancelled)))
                .bind(("now", value(chrono::Utc::now().to_rfc3339())))
                .bind(("owner", value(owner.clone()))).await.map_err(query_error)?.check().map_err(query_error)?;
            if response.take::<Vec<Batch>>(0).map_err(query_error)?.is_empty() { return Ok(SetStateOutcome::Missing); }
            if matches!(state.as_str(), "cancelled" | "failed") {
                tx.query("UPDATE subagent_batch_task SET state = 'cancelled', ended_at = $now WHERE owner_id = $owner AND batch_id = $batch AND state IN ['pending','running'];")
                    .bind(("owner", value(owner))).bind(("batch", value(id)))
                    .bind(("now", value(chrono::Utc::now().to_rfc3339()))).await.map_err(query_error)?.check().map_err(query_error)?;
            }
            Ok(SetStateOutcome::Updated)
        })).await?;
        match outcome {
            SetStateOutcome::Updated => Ok(true),
            SetStateOutcome::Missing => Ok(false),
            SetStateOutcome::RefusedOpenTasks(open) => Err(PhoenixError::Conflict(format!(
                "batch {batch_label} still has {open} open tasks; finish or cancel them before completing it"
            ))),
        }
    }

    async fn tasks(&self, batch_id: &str, limit: usize) -> Result<Vec<SubagentBatchTask>> {
        let rows: Vec<BatchTask> = self.engine.query_with(
            "SELECT * FROM subagent_batch_task WHERE owner_id = $owner AND batch_id = $batch ORDER BY position ASC, record_id ASC LIMIT $limit;",
            vec![("owner", value(self.owner_id.clone())), ("batch", value(batch_id)), ("limit", value(limit.clamp(1, 500) as i64))]).await?;
        Ok(rows.into_iter().map(BatchTask::row).collect())
    }

    async fn start_task(&self, id: &str, batch_id: &str) -> Result<bool> {
        let task = RecordId::new("subagent_batch_task", id);
        let batch = RecordId::new("subagent_batch", batch_id);
        let batch_key = batch_id.to_owned();
        let owner = self.owner_id.clone();
        Ok(self.engine.transaction(move |tx| Box::pin(async move {
            let mut response = tx.query("SELECT * FROM $batch WHERE owner_id = $owner AND state IN ['planning','running'];")
                .bind(("batch", value(batch.clone()))).bind(("owner", value(owner.clone()))).await.map_err(query_error)?.check().map_err(query_error)?;
            if response.take::<Vec<Batch>>(0).map_err(query_error)?.is_empty() { return Ok(false); }
            let mut response = tx.query("UPDATE $task SET state = 'running', started_at = $now WHERE owner_id = $owner AND batch_id = $batch_key AND state = 'pending' RETURN AFTER;")
                .bind(("task", value(task))).bind(("owner", value(owner.clone()))).bind(("batch_key", value(batch_key)))
                .bind(("now", value(chrono::Utc::now().to_rfc3339()))).await.map_err(query_error)?.check().map_err(query_error)?;
            if response.take::<Vec<BatchTask>>(0).map_err(query_error)?.is_empty() { return Ok(false); }
            tx.query("UPDATE $batch SET state = 'running', started_at = started_at ?? $now WHERE owner_id = $owner AND state IN ['planning','running'];")
                .bind(("batch", value(batch))).bind(("owner", value(owner)))
                .bind(("now", value(chrono::Utc::now().to_rfc3339()))).await.map_err(query_error)?.check().map_err(query_error)?;
            Ok(true)
        })).await?)
    }

    async fn finish_task(
        &self,
        id: &str,
        batch_id: &str,
        result: &str,
        failed: bool,
        error: Option<&str>,
    ) -> Result<bool> {
        if result.len() > 64 * 1024 || error.is_some_and(|value| value.len() > 4096) {
            return Err(PhoenixError::Invalid(
                "batch result or error exceeds its size limit".into(),
            ));
        }
        let outcome = if failed {
            TaskOutcome::Failed { error }
        } else {
            TaskOutcome::Completed
        };
        self.settle_with_retries(id, batch_id, result, outcome)
            .await
    }

    async fn cancel_task(&self, id: &str, batch_id: &str) -> Result<bool> {
        self.settle_with_retries(id, batch_id, "", TaskOutcome::Cancelled)
            .await
    }

    async fn list(&self, state: Option<&str>, limit: usize) -> Result<Vec<SubagentBatch>> {
        let rows: Vec<Batch> = self.engine.query_with(
            "SELECT * FROM subagent_batch WHERE owner_id = $owner AND ($state = NONE OR state = $state) ORDER BY created_at DESC, record_id DESC LIMIT $limit;",
            vec![("owner", value(self.owner_id.clone())), ("state", optional(state.map(str::to_owned))), ("limit", value(limit.clamp(1, 500) as i64))]).await?;
        Ok(rows.into_iter().map(Batch::row).collect())
    }

    async fn get(&self, id: &str) -> Result<Option<SubagentBatch>> {
        let rows: Vec<Batch> = self
            .engine
            .query_with(
                "SELECT * FROM subagent_batch WHERE owner_id = $owner AND record_id = $id LIMIT 1;",
                vec![("owner", value(self.owner_id.clone())), ("id", value(id))],
            )
            .await?;
        Ok(rows.into_iter().next().map(Batch::row))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_completed_batch_can_reopen() {
        assert!(transition_allowed("running", "completed"));
        assert!(
            transition_allowed("completed", "running"),
            "a completed batch reopens so stranded tasks can finish"
        );
        assert!(
            transition_allowed("completed", "completed"),
            "a repeated terminal write stays idempotent"
        );
        assert!(transition_allowed("planning", "cancelled"));
        assert!(
            !transition_allowed("cancelled", "running"),
            "a cancelled batch is not resurrected by a late worker"
        );
        assert!(!transition_allowed("failed", "running"));
    }

    #[test]
    fn an_exhausted_retry_returns_an_error_instead_of_panicking() {
        let decision = conflict_retry_decision(
            "finishing a batch task",
            RETRY_ATTEMPTS - 1,
            RETRY_ATTEMPTS,
            SurrealError::Query("Write conflict: can be retried".into()),
        );
        match decision {
            RetryDecision::Return(SurrealError::Transaction(message)) => assert!(
                message.contains("retry budget exhausted for finishing a batch task"),
                "{message}"
            ),
            other => panic!("expected an exhausted-retry error, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn a_cancelled_task_is_not_counted_as_a_failure_or_completion() {
        let engine = SurrealEngine::open_isolated()
            .await
            .expect("an isolated external SurrealDB test store");
        let repository = SurrealBatchRepository::new(engine, "batch-cancel-owner");
        let batch = repository
            .create(None, &["first".into(), "second".into()], None)
            .await
            .expect("the batch is created");
        let tasks = repository
            .tasks(&batch.id, 10)
            .await
            .expect("tasks are listed");
        assert_eq!(tasks.len(), 2);

        assert!(repository
            .start_task(&tasks[0].id, &batch.id)
            .await
            .expect("the task starts"));
        assert!(repository
            .cancel_task(&tasks[0].id, &batch.id)
            .await
            .expect("the task is cancelled"));

        let listed = repository
            .tasks(&batch.id, 10)
            .await
            .expect("tasks are listed");
        assert_eq!(listed[0].state, "cancelled");
        let after_cancel = repository
            .get(&batch.id)
            .await
            .expect("the batch is read")
            .expect("the batch exists");
        assert_eq!(after_cancel.failed, 0, "a cancellation is not a failure");
        assert_eq!(
            after_cancel.completed, 0,
            "a cancellation is not a completion"
        );
        assert_eq!(after_cancel.state, "running", "one task is still open");

        assert!(repository
            .start_task(&tasks[1].id, &batch.id)
            .await
            .expect("the second task starts"));
        assert!(repository
            .finish_task(&tasks[1].id, &batch.id, "done", false, None)
            .await
            .expect("the second task finishes"));
        let finished = repository
            .get(&batch.id)
            .await
            .expect("the batch is read")
            .expect("the batch exists");
        assert_eq!(finished.state, "completed");
        assert_eq!(finished.completed, 1);
        assert_eq!(finished.failed, 0);
        assert!(
            !repository
                .cancel_task(&tasks[1].id, &batch.id)
                .await
                .expect("a settled task is not cancelled"),
            "a settled task cannot be cancelled again"
        );
    }

    #[tokio::test]
    async fn a_cancelled_last_task_ends_the_batch_as_cancelled() {
        let engine = SurrealEngine::open_isolated()
            .await
            .expect("an isolated external SurrealDB test store");
        let repository = SurrealBatchRepository::new(engine, "batch-cancel-last-owner");
        let batch = repository
            .create(None, &["only".into()], None)
            .await
            .expect("the batch is created");
        let tasks = repository
            .tasks(&batch.id, 10)
            .await
            .expect("tasks are listed");
        assert_eq!(tasks.len(), 1);

        assert!(repository
            .start_task(&tasks[0].id, &batch.id)
            .await
            .expect("the task starts"));
        assert!(repository
            .cancel_task(&tasks[0].id, &batch.id)
            .await
            .expect("the task is cancelled"));

        let after_cancel = repository
            .get(&batch.id)
            .await
            .expect("the batch is read")
            .expect("the batch exists");
        assert_eq!(
            after_cancel.state, "cancelled",
            "the last open task was cancelled, so the batch did not complete"
        );
        assert_eq!(
            after_cancel.completed, 0,
            "a cancellation is not a completion"
        );
        assert_eq!(after_cancel.failed, 0, "a cancellation is not a failure");
        assert_eq!(after_cancel.cancelled, 1, "the cancelled row is counted");
    }

    #[tokio::test]
    async fn a_cancelled_task_is_counted_and_the_counters_sum_to_task_count() {
        let engine = SurrealEngine::open_isolated()
            .await
            .expect("an isolated external SurrealDB test store");
        let repository = SurrealBatchRepository::new(engine, "batch-cancelled-counter-owner");
        let batch = repository
            .create(None, &["first".into(), "second".into()], None)
            .await
            .expect("the batch is created");
        let tasks = repository
            .tasks(&batch.id, 10)
            .await
            .expect("tasks are listed");
        assert_eq!(tasks.len(), 2);

        assert!(repository
            .start_task(&tasks[0].id, &batch.id)
            .await
            .expect("the first task starts"));
        assert!(repository
            .cancel_task(&tasks[0].id, &batch.id)
            .await
            .expect("the first task is cancelled"));

        let midway = repository
            .get(&batch.id)
            .await
            .expect("the batch is read")
            .expect("the batch exists");
        assert_eq!(midway.cancelled, 1, "the cancelled row is counted");
        assert_eq!(midway.completed, 0);
        assert_eq!(midway.failed, 0);
        assert_eq!(
            midway.completed + midway.failed + midway.cancelled,
            1,
            "one task row is settled"
        );
        assert_eq!(midway.state, "running", "one task is still open");

        assert!(repository
            .finish_task(&tasks[1].id, &batch.id, "done", false, None)
            .await
            .expect("the second task finishes"));
        let finished = repository
            .get(&batch.id)
            .await
            .expect("the batch is read")
            .expect("the batch exists");
        assert_eq!(finished.state, "completed");
        assert_eq!(finished.cancelled, 1);
        assert_eq!(finished.completed, 1);
        assert_eq!(finished.failed, 0);
        assert_eq!(
            finished.completed + finished.failed + finished.cancelled,
            finished.task_count,
            "every task row is accounted for by one counter"
        );
    }

    #[tokio::test]
    async fn cancelling_a_batch_counts_the_tasks_it_closes() {
        let engine = SurrealEngine::open_isolated()
            .await
            .expect("an isolated external SurrealDB test store");
        let repository = SurrealBatchRepository::new(engine, "batch-cancel-all-owner");
        let batch = repository
            .create(None, &["first".into(), "second".into()], None)
            .await
            .expect("the batch is created");

        assert!(repository
            .set_state(&batch.id, "cancelled", None)
            .await
            .expect("the batch is cancelled"));

        let cancelled = repository
            .get(&batch.id)
            .await
            .expect("the batch is read")
            .expect("the batch exists");
        assert_eq!(cancelled.state, "cancelled");
        assert_eq!(
            cancelled.cancelled, cancelled.task_count,
            "every task closed by the cancellation is counted"
        );
        assert_eq!(
            cancelled.completed + cancelled.failed + cancelled.cancelled,
            cancelled.task_count
        );
    }

    #[tokio::test]
    async fn a_batch_with_open_tasks_is_not_completed_and_stays_reopenable() {
        let engine = SurrealEngine::open_isolated()
            .await
            .expect("an isolated external SurrealDB test store");
        let repository = SurrealBatchRepository::new(engine, "batch-completion-owner");
        let batch = repository
            .create(None, &["first".into(), "second".into()], None)
            .await
            .expect("the batch is created");
        let tasks = repository
            .tasks(&batch.id, 10)
            .await
            .expect("tasks are listed");
        assert_eq!(tasks.len(), 2);
        assert!(repository
            .start_task(&tasks[0].id, &batch.id)
            .await
            .expect("the first task starts"));

        // A batch with a pending task cannot be completed: the pending task
        // would be stranded behind a terminal state.
        match repository.set_state(&batch.id, "completed", None).await {
            Err(PhoenixError::Conflict(message)) => {
                assert!(message.contains("open tasks"), "{message}");
            }
            other => panic!("completing a batch with open tasks must be refused, got {other:?}"),
        }
        let unchanged = repository
            .get(&batch.id)
            .await
            .expect("the batch is read")
            .expect("the batch exists");
        assert_eq!(unchanged.state, "running");
        assert_eq!(
            unchanged.ended_at, None,
            "a refused completion writes nothing"
        );

        // The refusal is not a dead end: the batch still admits running and
        // every task can settle into a truthful aggregate.
        assert!(repository
            .set_state(&batch.id, "running", None)
            .await
            .expect("running is accepted"));
        assert!(repository
            .finish_task(&tasks[0].id, &batch.id, "done", false, None)
            .await
            .expect("the first task finishes"));
        assert!(repository
            .finish_task(&tasks[1].id, &batch.id, "done", false, None)
            .await
            .expect("the second task finishes"));
        let finished = repository
            .get(&batch.id)
            .await
            .expect("the batch is read")
            .expect("the batch exists");
        assert_eq!(finished.state, "completed");
        assert_eq!(
            finished.completed, finished.task_count,
            "the aggregate counts every settled row"
        );
        assert_eq!(finished.failed, 0);
        assert!(finished.ended_at.is_some());
    }

    #[tokio::test]
    async fn a_completed_batch_reopens_so_its_stranded_task_settles() {
        let engine = SurrealEngine::open_isolated()
            .await
            .expect("an isolated external SurrealDB test store");
        let repository = SurrealBatchRepository::new(engine.clone(), "batch-reopen-owner");
        let batch = repository
            .create(None, &["first".into(), "second".into()], None)
            .await
            .expect("the batch is created");
        let tasks = repository
            .tasks(&batch.id, 10)
            .await
            .expect("tasks are listed");
        assert!(repository
            .finish_task(&tasks[0].id, &batch.id, "done", false, None)
            .await
            .expect("the first task finishes"));

        // Recreate the legacy stranded shape directly: an earlier revision
        // accepted completion while a task was still pending, and only the
        // repository's own reopen path can repair such a row.
        engine
            .execute_with(
                "UPDATE subagent_batch SET state = 'completed', ended_at = $now WHERE record_id = $id;",
                vec![
                    ("id", value(batch.id.clone())),
                    ("now", value(chrono::Utc::now().to_rfc3339())),
                ],
            )
            .await
            .expect("the legacy stranded row is seeded");

        assert!(
            !repository
                .finish_task(&tasks[1].id, &batch.id, "done", false, None)
                .await
                .expect("a settle behind a terminal batch is refused, not an error"),
            "a pending task cannot settle while the batch is completed"
        );
        assert!(
            repository
                .set_state(&batch.id, "running", None)
                .await
                .expect("a completed batch reopens"),
            "the completed batch reopens"
        );
        assert!(repository
            .finish_task(&tasks[1].id, &batch.id, "done", false, None)
            .await
            .expect("the stranded task settles after the reopen"));
        let settled = repository
            .get(&batch.id)
            .await
            .expect("the batch is read")
            .expect("the batch exists");
        assert_eq!(settled.state, "completed");
        assert_eq!(
            settled.completed, settled.task_count,
            "the aggregate counts every settled row"
        );
    }
}
