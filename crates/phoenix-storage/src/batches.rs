//! Subagent batches: durable group submission, progress and cancellation.
//!
//! A batch is a list of subagent tasks that run as one unit. The tasks are durable — a
//! restart does not lose them — and the progress is observable, so the operator can see
//! how far a batch has gone without inspecting the individual runs.

use phoenix_core::{GoalId, PhoenixError, Result};
use rusqlite::{Row, params};

/// One durable batch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubagentBatch {
    /// The batch's identifier.
    pub id: String,
    /// The goal the batch belongs to.
    pub goal_id: Option<String>,
    /// The worker that claimed the batch.
    pub worker_id: Option<String>,
    /// The state of the batch: `planning`, `running`, `completed`, `failed` or
    /// `cancelled`.
    pub state: String,
    /// How many tasks the batch holds.
    pub task_count: i64,
    /// How many tasks finished.
    pub completed: i64,
    /// How many tasks failed.
    pub failed: i64,
    /// The budget, as JSON.
    pub budget_json: Option<String>,
    /// When the batch was created.
    pub created_at: String,
    /// When the batch started.
    pub started_at: Option<String>,
    /// When the batch ended.
    pub ended_at: Option<String>,
}

/// One task in a batch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubagentBatchTask {
    /// The task's identifier.
    pub id: String,
    /// The batch the task belongs to.
    pub batch_id: String,
    /// The prompt the task runs.
    pub prompt: String,
    /// The state of the task: `pending`, `running`, `completed`, `failed` or
    /// `cancelled`.
    pub state: String,
    /// The task's result.
    pub result: Option<String>,
    /// Why the task failed.
    pub error: Option<String>,
    /// When the task was created.
    pub created_at: String,
    /// When the task started.
    pub started_at: Option<String>,
    /// When the task ended.
    pub ended_at: Option<String>,
}

const BATCH_COLUMNS: &str = "id, goal_id, worker_id, state, task_count, completed, failed, budget_json, created_at, started_at, ended_at";
const TASK_COLUMNS: &str =
    "id, batch_id, prompt, state, result, error, created_at, started_at, ended_at";

fn batch_row(row: &Row<'_>) -> rusqlite::Result<SubagentBatch> {
    Ok(SubagentBatch {
        id: row.get(0)?,
        goal_id: row.get(1)?,
        worker_id: row.get(2)?,
        state: row.get(3)?,
        task_count: row.get(4)?,
        completed: row.get(5)?,
        failed: row.get(6)?,
        budget_json: row.get(7)?,
        created_at: row.get(8)?,
        started_at: row.get(9)?,
        ended_at: row.get(10)?,
    })
}

fn task_row(row: &Row<'_>) -> rusqlite::Result<SubagentBatchTask> {
    Ok(SubagentBatchTask {
        id: row.get(0)?,
        batch_id: row.get(1)?,
        prompt: row.get(2)?,
        state: row.get(3)?,
        result: row.get(4)?,
        error: row.get(5)?,
        created_at: row.get(6)?,
        started_at: row.get(7)?,
        ended_at: row.get(8)?,
    })
}

impl crate::Store {
    /// Create a batch of prompts.
    ///
    /// The batch is created with the tasks it will run, so the count is right from the
    /// first moment.
    pub async fn create_subagent_batch(
        &self,
        goal_id: Option<GoalId>,
        prompts: &[String],
        budget_json: Option<&str>,
    ) -> Result<SubagentBatch> {
        if prompts.is_empty() {
            return Err(PhoenixError::Invalid(
                "a batch needs at least one prompt".into(),
            ));
        }
        if prompts.len() > 100 {
            return Err(PhoenixError::Invalid(
                "a batch may hold at most 100 prompts".into(),
            ));
        }
        for prompt in prompts {
            if prompt.trim().is_empty() {
                return Err(PhoenixError::Invalid(
                    "a batch prompt must not be empty".into(),
                ));
            }
            if prompt.len() > 32 * 1024 {
                return Err(PhoenixError::Invalid(
                    "a batch prompt must be at most 32 KiB".into(),
                ));
            }
        }
        let id = phoenix_core::EventId::new().to_string();
        let created_at = chrono::Utc::now().to_rfc3339();
        let goal = goal_id.map(|id| id.to_string());
        let budget_json = budget_json.map(|value| value.to_string());
        let pool = self.pool.clone();
        let stored_id = id.clone();
        let stored_created_at = created_at.clone();
        let tasks = prompts.to_vec();
        let task_count = tasks.len() as i64;
        let stored_goal = goal.clone();
        let stored_budget = budget_json.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let tx = connection
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                tx.execute(
                    "INSERT INTO subagent_batches (id, goal_id, state, task_count, budget_json, created_at) VALUES (?1, ?2, 'planning', ?3, ?4, ?5)",
                    params![stored_id, stored_goal, tasks.len() as i64, stored_budget, stored_created_at],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                for prompt in &tasks {
                    tx.execute(
                        "INSERT INTO subagent_batch_tasks (id, batch_id, prompt, created_at) VALUES (?1, ?2, ?3, ?4)",
                        params![
                            phoenix_core::EventId::new().to_string(),
                            stored_id,
                            prompt,
                            stored_created_at,
                        ],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                }
                tx.commit().map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))??;
        Ok(SubagentBatch {
            id,
            goal_id: goal_id.map(|id| id.to_string()),
            worker_id: None,
            state: "planning".into(),
            task_count,
            completed: 0,
            failed: 0,
            budget_json,
            created_at,
            started_at: None,
            ended_at: None,
        })
    }

    /// Move a batch to a new state.
    pub async fn set_subagent_batch_state(
        &self,
        id: &str,
        state: &str,
        worker_id: Option<&str>,
    ) -> Result<bool> {
        let state = state.trim();
        if !["planning", "running", "completed", "failed", "cancelled"].contains(&state) {
            return Err(PhoenixError::Invalid(format!(
                "unknown batch state `{state}`"
            )));
        }
        let pool = self.pool.clone();
        let id = id.to_string();
        let state = state.to_string();
        let worker_id = worker_id.map(|value| value.to_string());
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let changed = connection
                    .execute(
                        "UPDATE subagent_batches SET state = ?2, worker_id = COALESCE(?3, worker_id), started_at = CASE WHEN ?2 = 'running' AND started_at IS NULL THEN datetime('now') ELSE started_at END, ended_at = CASE WHEN ?2 IN ('completed','failed','cancelled') THEN datetime('now') ELSE ended_at END WHERE id = ?1",
                        params![id, state, worker_id],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The tasks of a batch.
    pub async fn list_subagent_batch_tasks(
        &self,
        batch_id: &str,
        limit: usize,
    ) -> Result<Vec<SubagentBatchTask>> {
        let pool = self.pool.clone();
        let batch_id = batch_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(&format!(
                        "SELECT {TASK_COLUMNS} FROM subagent_batch_tasks WHERE batch_id = ?1 ORDER BY created_at ASC, rowid ASC LIMIT ?2"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![batch_id, limit.clamp(1, 500) as i64], task_row)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Mark one task of a batch as running.
    pub async fn set_subagent_batch_task_running(&self, id: &str, batch_id: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        let batch_id = batch_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let tx = connection
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let changed = tx
                    .execute(
                        "UPDATE subagent_batch_tasks SET state = 'running', started_at = datetime('now') WHERE id = ?1 AND batch_id = ?2 AND state = 'pending'",
                        params![id, batch_id],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                tx.execute(
                    "UPDATE subagent_batches SET state = 'running' WHERE id = ?1 AND state = 'planning'",
                    params![batch_id],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                tx.commit().map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Finish one task of a batch.
    pub async fn complete_subagent_batch_task(
        &self,
        id: &str,
        batch_id: &str,
        result: &str,
        failed: bool,
        error: Option<&str>,
    ) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        let batch_id = batch_id.to_string();
        let result = result.to_string();
        let error = error.map(|value| value.to_string());
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let tx = connection
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let next = if failed { "failed" } else { "completed" };
                let changed = tx
                    .execute(
                        "UPDATE subagent_batch_tasks SET state = ?3, result = ?4, error = ?5, ended_at = datetime('now') WHERE id = ?1 AND batch_id = ?2 AND state IN ('running','pending')",
                        params![id, batch_id, next, result, error],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                if changed > 0 {
                    let field = if failed { "failed" } else { "completed" };
                    tx.execute(
                        &format!("UPDATE subagent_batches SET {field} = {field} + 1 WHERE id = ?1"),
                        params![batch_id],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                    // A batch is complete when every task has finished.
                    let remaining: i64 = tx
                        .query_row(
                            "SELECT COUNT(*) FROM subagent_batch_tasks WHERE batch_id = ?1 AND state IN ('pending','running')",
                            params![batch_id],
                            |row| row.get(0),
                        )
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                    if remaining == 0 {
                        tx.execute(
                            "UPDATE subagent_batches SET state = 'completed', ended_at = datetime('now') WHERE id = ?1",
                            params![batch_id],
                        )
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                    }
                }
                tx.commit().map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The batches, newest first.
    pub async fn list_subagent_batches(
        &self,
        state_filter: Option<&str>,
        limit: usize,
    ) -> Result<Vec<SubagentBatch>> {
        let pool = self.pool.clone();
        let state_filter = state_filter.map(|value| value.to_string());
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(&format!(
                        "SELECT {BATCH_COLUMNS} FROM subagent_batches WHERE (?1 IS NULL OR state = ?1) ORDER BY created_at DESC, rowid DESC LIMIT ?2"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(
                        params![state_filter, limit.clamp(1, 500) as i64],
                        batch_row,
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Read one batch.
    pub async fn get_subagent_batch(&self, id: &str) -> Result<Option<SubagentBatch>> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(&format!(
                        "SELECT {BATCH_COLUMNS} FROM subagent_batches WHERE id = ?1"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let mut rows = statement
                    .query(params![id])
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                match rows
                    .next()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?
                {
                    Some(row) => {
                        Ok(Some(batch_row(row).map_err(|error| {
                            PhoenixError::Storage(error.to_string())
                        })?))
                    }
                    None => Ok(None),
                }
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[tokio::test]
    async fn a_batch_is_created_and_runs_to_completion() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("batches.db")).unwrap();
        let batch = store
            .create_subagent_batch(
                None,
                &["read the sources".to_string(), "write the fix".to_string()],
                None,
            )
            .await
            .unwrap();
        assert_eq!(batch.task_count, 2);
        assert_eq!(batch.state, "planning");

        let tasks = store
            .list_subagent_batch_tasks(&batch.id, 10)
            .await
            .unwrap();
        assert_eq!(tasks.len(), 2);

        assert!(
            store
                .set_subagent_batch_task_running(&tasks[0].id, &batch.id)
                .await
                .unwrap()
        );
        assert!(
            store
                .complete_subagent_batch_task(&tasks[0].id, &batch.id, "done", false, None)
                .await
                .unwrap()
        );

        // The batch is still running until every task finishes.
        let mid = store.get_subagent_batch(&batch.id).await.unwrap().unwrap();
        assert_eq!(mid.completed, 1);
        assert_eq!(mid.state, "running");

        assert!(
            store
                .complete_subagent_batch_task(&tasks[1].id, &batch.id, "done", false, None)
                .await
                .unwrap()
        );
        let end = store.get_subagent_batch(&batch.id).await.unwrap().unwrap();
        assert_eq!(end.completed, 2);
        assert_eq!(end.state, "completed");
    }

    #[tokio::test]
    async fn a_failed_task_counts_towards_the_failed_column() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("batches.db")).unwrap();
        let batch = store
            .create_subagent_batch(None, &["one".to_string()], None)
            .await
            .unwrap();
        let tasks = store
            .list_subagent_batch_tasks(&batch.id, 10)
            .await
            .unwrap();
        assert!(
            store
                .complete_subagent_batch_task(&tasks[0].id, &batch.id, "", true, Some("boom"))
                .await
                .unwrap()
        );
        let end = store.get_subagent_batch(&batch.id).await.unwrap().unwrap();
        assert_eq!(end.failed, 1);
        assert_eq!(end.state, "completed");
    }

    #[tokio::test]
    async fn an_empty_batch_is_refused() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("batches.db")).unwrap();
        assert!(store.create_subagent_batch(None, &[], None).await.is_err());
    }
}
