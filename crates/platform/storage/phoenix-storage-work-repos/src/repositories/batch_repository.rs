use std::sync::Arc;

use crate::batches::{BatchRepository, SubagentBatch, SubagentBatchTask};
use async_trait::async_trait;
use phoenix_core::{GoalId, PhoenixError, Result};
use surrealdb::types::{RecordId, SurrealValue};

use crate::engine::{optional, value};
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

fn query_error(error: impl std::fmt::Display) -> SurrealError {
    SurrealError::Query(error.to_string())
}

#[derive(Clone)]
pub struct SurrealBatchRepository {
    engine: SurrealEngine,
    owner_id: String,
}

impl SurrealBatchRepository {
    phoenix_storage_contracts::storage_repo_new!(engine, SurrealEngine);

    async fn finish_once(
        &self,
        id: &str,
        batch_id: &str,
        result: &str,
        failed: bool,
        error: Option<&str>,
    ) -> std::result::Result<bool, SurrealError> {
        let owner = self.owner_id.clone();
        let batch_key = batch_id.to_owned();
        let task = RecordId::new("subagent_batch_task", id);
        let batch = RecordId::new("subagent_batch", batch_id);
        let result = result.to_owned();
        let error = error.map(str::to_owned);
        self.engine.transaction(move |tx| Box::pin(async move {
            let mut response = tx.query("SELECT * FROM $batch WHERE owner_id = $owner AND state IN ['planning','running'];")
                .bind(("batch", value(batch.clone()))).bind(("owner", value(owner.clone()))).await
                .map_err(query_error)?.check().map_err(query_error)?;
            if response.take::<Vec<Batch>>(0).map_err(query_error)?.is_empty() { return Ok(false); }
            let mut response = tx.query("UPDATE $task SET state = $state, result = $result, error = $error, ended_at = $now WHERE owner_id = $owner AND batch_id = $batch_key AND state IN ['pending','running'] RETURN AFTER;")
                .bind(("task", value(task))).bind(("state", value(if failed { "failed" } else { "completed" })))
                .bind(("result", value(result))).bind(("error", optional(error)))
                .bind(("now", value(chrono::Utc::now().to_rfc3339())))
                .bind(("owner", value(owner.clone()))).bind(("batch_key", value(batch_key.clone()))).await
                .map_err(query_error)?.check().map_err(query_error)?;
            if response.take::<Vec<BatchTask>>(0).map_err(query_error)?.is_empty() { return Ok(false); }
            let mut response = tx.query("SELECT count() AS total FROM subagent_batch_task WHERE owner_id = $owner AND batch_id = $batch_key AND state IN ['pending','running'] GROUP ALL;")
                .bind(("owner", value(owner.clone()))).bind(("batch_key", value(batch_key))).await
                .map_err(query_error)?.check().map_err(query_error)?;
            let remaining = response.take::<Vec<Count>>(0).map_err(query_error)?.first().map_or(0, |row| row.total);
            let mut response = tx.query("UPDATE $batch SET completed += $completed, failed += $failed, state = IF $remaining = 0 { 'completed' } ELSE { state }, ended_at = IF $remaining = 0 { $now } ELSE { ended_at } WHERE owner_id = $owner AND state IN ['planning','running'] RETURN AFTER;")
                .bind(("batch", value(batch))).bind(("owner", value(owner)))
                .bind(("completed", value(i64::from(!failed)))).bind(("failed", value(i64::from(failed))))
                .bind(("remaining", value(remaining))).bind(("now", value(chrono::Utc::now().to_rfc3339()))).await
                .map_err(query_error)?.check().map_err(query_error)?;
            if response.take::<Vec<Batch>>(0).map_err(query_error)?.is_empty() {
                return Err(SurrealError::Record("batch aggregate update was rejected".into()));
            }
            Ok(true)
        })).await
    }
}

#[async_trait]
impl BatchRepository for SurrealBatchRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn BatchRepository> {
        Arc::new(Self::new(self.engine.clone(), owner_id))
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
        let id = id.to_owned();
        let state = state.to_owned();
        let worker_id = worker_id.map(str::to_owned);
        let owner = self.owner_id.clone();
        Ok(self.engine.transaction(move |tx| Box::pin(async move {
            let mut response = tx.query("UPDATE $batch SET state = $state, worker_id = $worker ?? worker_id, started_at = IF $state = 'running' { started_at ?? $now } ELSE { started_at }, ended_at = IF $state IN ['completed','failed','cancelled'] { ended_at ?? $now } ELSE { ended_at } WHERE owner_id = $owner AND (state IN ['planning','running'] OR state = $state) RETURN AFTER;")
                .bind(("batch", value(RecordId::new("subagent_batch", id.as_str())))).bind(("state", value(state.clone())))
                .bind(("worker", optional(worker_id))).bind(("now", value(chrono::Utc::now().to_rfc3339())))
                .bind(("owner", value(owner.clone()))).await.map_err(query_error)?.check().map_err(query_error)?;
            if response.take::<Vec<Batch>>(0).map_err(query_error)?.is_empty() { return Ok(false); }
            if matches!(state.as_str(), "cancelled" | "failed") {
                tx.query("UPDATE subagent_batch_task SET state = 'cancelled', ended_at = $now WHERE owner_id = $owner AND batch_id = $batch AND state IN ['pending','running'];")
                    .bind(("owner", value(owner))).bind(("batch", value(id)))
                    .bind(("now", value(chrono::Utc::now().to_rfc3339()))).await.map_err(query_error)?.check().map_err(query_error)?;
            }
            Ok(true)
        })).await?)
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
        let mut attempt = 0;
        loop {
            match self.finish_once(id, batch_id, result, failed, error).await {
                Ok(outcome) => return Ok(outcome),
                Err(error) if attempt < 3 && error.is_conflict() => {
                    tokio::time::sleep(std::time::Duration::from_millis(10 << attempt)).await;
                    attempt += 1;
                }
                Err(error) if error.is_conflict() => {
                    return Err(SurrealError::Transaction(
                        "retry budget exhausted for subagent batch task finish".into(),
                    )
                    .into());
                }
                Err(error) => return Err(error.into()),
            }
        }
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

    /// The bounded finish retry used to end in `unreachable!`: if every
    /// attempt conflicted, the process panicked instead of reporting the
    /// exhausted budget. An always-conflicting write drives all four attempts;
    /// the call must return the typed exhaustion error.
    #[tokio::test]
    async fn an_exhausted_retry_returns_an_error_instead_of_panicking() {
        let engine = SurrealEngine::open_isolated().await.expect("open isolated");
        let repository = SurrealBatchRepository::new(engine.clone(), "retry-owner");
        let batch = repository
            .create(None, &["do the thing".to_owned()], None)
            .await
            .expect("create batch");
        let task = repository
            .tasks(&batch.id, 10)
            .await
            .expect("list batch tasks")
            .into_iter()
            .next()
            .expect("the batch has one task");
        engine
            .execute(
                "DEFINE EVENT IF NOT EXISTS injected_batch_conflict \
                 ON TABLE subagent_batch_task WHEN $event = 'UPDATE' \
                 THEN { THROW 'injected transaction conflict: can be retried'; };",
            )
            .await
            .expect("define the injecting event");
        let error = repository
            .finish_task(&task.id, &batch.id, "done", false, None)
            .await
            .expect_err("an exhausted retry returns an error");
        assert!(
            error
                .to_string()
                .contains("retry budget exhausted for subagent batch task finish"),
            "the terminal is a typed error, not a panic: {error}"
        );
    }
}
