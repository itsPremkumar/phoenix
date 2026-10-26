//! Goal contracts, job tracking and delivery receipts.
//!
//! Three small surfaces that make a run's promises auditable:
//!
//! * A **goal contract** names the criteria a goal must meet and how each one is
//!   verified. The integrity check reads the contract and the task results and says which
//!   criteria are backed by evidence.
//! * A **job** is the long-running work a run hands off. It is tracked independently of
//!   the run, so a run that ends does not take the job's state with it.
//! * A **delivery receipt** records what a run handed over. Recording the same delivery
//!   twice is idempotent: the receipt is written once and the second write says so.

use phoenix_core::{GoalId, PhoenixError, Result, RunId, ThreadId};
use rusqlite::{params, Row};
use serde::{Deserialize, Serialize};

/// A durable, measurable goal assessment. Definitions are immutable after creation;
/// observations are appended as ordered iterations.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GoalAssessment {
    pub id: String,
    pub goal_id: String,
    pub name: String,
    pub metric: String,
    /// `maximize`, `minimize`, or `target`.
    pub direction: String,
    pub baseline: f64,
    pub target: f64,
    pub tolerance: f64,
    pub min_improvement: f64,
    pub max_iterations: u32,
    pub patience: u32,
    pub iteration_count: u32,
    pub stale_iterations: u32,
    pub best_value: f64,
    /// `active`, `succeeded`, `exhausted`, or `stalled`.
    pub state: String,
    pub stop_reason: Option<String>,
    pub created_at: String,
    pub updated_at: Option<String>,
}

/// One evidence-backed assessment observation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GoalAssessmentIteration {
    pub id: String,
    pub assessment_id: String,
    pub sequence: u32,
    pub value: f64,
    pub improved: bool,
    pub best_value: f64,
    pub state: String,
    pub stop_reason: Option<String>,
    pub evidence: serde_json::Value,
    pub created_at: String,
}

/// One goal contract.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoalContract {
    /// The contract's identifier.
    pub id: String,
    /// The goal the contract belongs to.
    pub goal_id: String,
    /// The criterion the goal must meet.
    pub criteria: String,
    /// How the criterion is verified.
    pub verification: Option<String>,
    /// The state of the contract: `open`, `met` or `unmet`.
    pub state: String,
    /// When the contract was written.
    pub created_at: String,
    /// When the contract was last changed.
    pub updated_at: Option<String>,
}

const CONTRACT_COLUMNS: &str = "id, goal_id, criteria, verification, state, created_at, updated_at";

fn contract_row(row: &Row<'_>) -> rusqlite::Result<GoalContract> {
    Ok(GoalContract {
        id: row.get(0)?,
        goal_id: row.get(1)?,
        criteria: row.get(2)?,
        verification: row.get(3)?,
        state: row.get(4)?,
        created_at: row.get(5)?,
        updated_at: row.get(6)?,
    })
}

/// One tracked job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    /// The job's identifier.
    pub id: String,
    /// What kind of work the job is.
    pub kind: String,
    /// The state of the job: `pending`, `running`, `completed`, `failed` or `cancelled`.
    pub state: String,
    /// The run that started the job.
    pub run_id: Option<String>,
    /// The thread the job belongs to.
    pub thread_id: Option<String>,
    /// A short description of the job.
    pub detail: Option<String>,
    /// Why the job failed.
    pub error: Option<String>,
    /// When the job was created.
    pub created_at: String,
    /// When the job started.
    pub started_at: Option<String>,
    /// When the job ended.
    pub ended_at: Option<String>,
}

const JOB_COLUMNS: &str =
    "id, kind, state, run_id, thread_id, detail, error, created_at, started_at, ended_at";

fn job_row(row: &Row<'_>) -> rusqlite::Result<Job> {
    Ok(Job {
        id: row.get(0)?,
        kind: row.get(1)?,
        state: row.get(2)?,
        run_id: row.get(3)?,
        thread_id: row.get(4)?,
        detail: row.get(5)?,
        error: row.get(6)?,
        created_at: row.get(7)?,
        started_at: row.get(8)?,
        ended_at: row.get(9)?,
    })
}

/// One delivery receipt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Delivery {
    /// The receipt's identifier.
    pub id: String,
    /// The run that made the delivery.
    pub run_id: String,
    /// The kind of delivery.
    pub kind: String,
    /// Where the delivery went.
    pub target: Option<String>,
    /// What was delivered.
    pub detail: Option<String>,
    /// When the delivery was recorded.
    pub created_at: String,
}

const DELIVERY_COLUMNS: &str = "id, run_id, kind, target, detail, created_at";

fn delivery_row(row: &Row<'_>) -> rusqlite::Result<Delivery> {
    Ok(Delivery {
        id: row.get(0)?,
        run_id: row.get(1)?,
        kind: row.get(2)?,
        target: row.get(3)?,
        detail: row.get(4)?,
        created_at: row.get(5)?,
    })
}

/// The verdict of a goal's integrity check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoalIntegrity {
    /// The goal the check is about.
    pub goal_id: String,
    /// The criteria that are backed by a task result.
    pub met: Vec<String>,
    /// The criteria that no task result backs.
    pub unmet: Vec<String>,
    /// The tasks that carry no result at all.
    pub tasks_without_result: Vec<String>,
    /// Whether the goal may be completed.
    pub complete: bool,
}

impl crate::Store {
    /// Write a contract for a goal.
    pub async fn set_goal_contract(
        &self,
        goal_id: GoalId,
        criteria: &str,
        verification: Option<&str>,
    ) -> Result<GoalContract> {
        let criteria = criteria.trim();
        if criteria.is_empty() {
            return Err(PhoenixError::Invalid(
                "a goal contract needs criteria".into(),
            ));
        }
        if criteria.len() > 4_096 {
            return Err(PhoenixError::Invalid(
                "a goal contract criterion must be at most 4096 bytes".into(),
            ));
        }
        let id = phoenix_core::EventId::new().to_string();
        let created_at = chrono::Utc::now().to_rfc3339();
        let goal = goal_id.to_string();
        let criteria = criteria.to_string();
        let verification = verification.map(|value| value.to_string());
        let pool = self.pool.clone();
        let stored_id = id.clone();
        let stored_created_at = created_at.clone();
        let stored_criteria = criteria.clone();
        let stored_verification = verification.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "INSERT INTO goal_contracts (id, goal_id, criteria, verification, state, created_at) VALUES (?1, ?2, ?3, ?4, 'open', ?5)",
                        params![
                            stored_id,
                            goal,
                            stored_criteria,
                            stored_verification,
                            stored_created_at,
                        ],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))??;
        Ok(GoalContract {
            id,
            goal_id: goal_id.to_string(),
            criteria: criteria.to_string(),
            verification,
            state: "open".into(),
            created_at,
            updated_at: None,
        })
    }

    /// The contracts of a goal.
    pub async fn list_goal_contracts(&self, goal_id: GoalId) -> Result<Vec<GoalContract>> {
        let pool = self.pool.clone();
        let goal = goal_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(&format!(
                        "SELECT {CONTRACT_COLUMNS} FROM goal_contracts WHERE goal_id = ?1 ORDER BY created_at ASC, rowid ASC"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![goal], contract_row)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Check whether a goal's contract is backed by evidence.
    ///
    /// A criterion is met when a task of the goal carries a result that mentions it. The
    /// check is textual and deterministic: it never claims a criterion is met because a
    /// model said so.
    pub async fn check_goal_integrity(&self, goal_id: GoalId) -> Result<GoalIntegrity> {
        let contracts = self.list_goal_contracts(goal_id).await?;
        let tasks = self.list_tasks_by_goal(goal_id).await?;
        let results = tasks
            .iter()
            .filter_map(|task| task.result.clone())
            .collect::<Vec<_>>();
        let mut met = Vec::new();
        let mut unmet = Vec::new();
        for contract in &contracts {
            let needle = contract.criteria.trim().to_lowercase();
            let satisfied = !needle.is_empty()
                && results.iter().any(|result| {
                    result.to_lowercase().contains(&needle)
                        || contract
                            .verification
                            .as_deref()
                            .map(|verification| {
                                result
                                    .to_lowercase()
                                    .contains(&verification.trim().to_lowercase())
                            })
                            .unwrap_or(false)
                });
            if satisfied {
                met.push(contract.criteria.clone());
            } else {
                unmet.push(contract.criteria.clone());
            }
        }
        let tasks_without_result: Vec<String> = tasks
            .iter()
            .filter(|task| {
                task.result
                    .as_deref()
                    .map(|result| result.trim().is_empty())
                    .unwrap_or(true)
            })
            .map(|task| task.title.clone())
            .collect();
        let complete = unmet.is_empty() && tasks_without_result.is_empty();
        Ok(GoalIntegrity {
            goal_id: goal_id.to_string(),
            met,
            unmet,
            tasks_without_result,
            complete,
        })
    }

    /// Record a job.
    pub async fn create_job(
        &self,
        kind: &str,
        run_id: Option<RunId>,
        thread_id: Option<ThreadId>,
        detail: Option<&str>,
    ) -> Result<Job> {
        if kind.trim().is_empty() || kind.len() > 64 {
            return Err(PhoenixError::Invalid(
                "a job kind must be 1-64 bytes".into(),
            ));
        }
        let id = phoenix_core::EventId::new().to_string();
        let created_at = chrono::Utc::now().to_rfc3339();
        let kind = kind.trim().to_string();
        let run = run_id.map(|id| id.to_string());
        let thread = thread_id.map(|id| id.to_string());
        let detail = detail.map(|value| value.to_string());
        let pool = self.pool.clone();
        let stored_id = id.clone();
        let stored_created_at = created_at.clone();
        let stored_kind = kind.clone();
        let stored_run = run.clone();
        let stored_thread = thread.clone();
        let stored_detail = detail.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "INSERT INTO jobs (id, kind, state, run_id, thread_id, detail, created_at) VALUES (?1, ?2, 'pending', ?3, ?4, ?5, ?6)",
                        params![
                            stored_id,
                            stored_kind,
                            stored_run,
                            stored_thread,
                            stored_detail,
                            stored_created_at,
                        ],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))??;
        Ok(Job {
            id,
            kind,
            state: "pending".into(),
            run_id: run.map(|id| id.to_string()),
            thread_id: thread.map(|id| id.to_string()),
            detail,
            error: None,
            created_at,
            started_at: None,
            ended_at: None,
        })
    }

    /// Move a job to a new state.
    pub async fn update_job_state(
        &self,
        id: &str,
        state: &str,
        error: Option<&str>,
    ) -> Result<bool> {
        let state = state.trim();
        if !["pending", "running", "completed", "failed", "cancelled"].contains(&state) {
            return Err(PhoenixError::Invalid(format!(
                "unknown job state `{state}`"
            )));
        }
        let pool = self.pool.clone();
        let id = id.to_string();
        let state = state.to_string();
        let error = error.map(|value| value.to_string());
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let changed = connection
                    .execute(
                        "UPDATE jobs SET state = ?2, error = ?3, started_at = CASE WHEN ?2 = 'running' AND started_at IS NULL THEN datetime('now') ELSE started_at END, ended_at = CASE WHEN ?2 IN ('completed','failed','cancelled') THEN datetime('now') ELSE ended_at END WHERE id = ?1",
                        params![id, state, error],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The jobs, newest first.
    pub async fn list_jobs(&self, state_filter: Option<&str>, limit: usize) -> Result<Vec<Job>> {
        let pool = self.pool.clone();
        let state_filter = state_filter.map(|value| value.to_string());
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(&format!(
                        "SELECT {JOB_COLUMNS} FROM jobs WHERE (?1 IS NULL OR state = ?1) ORDER BY created_at DESC, rowid DESC LIMIT ?2"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(
                        params![state_filter, limit.clamp(1, 500) as i64],
                        job_row,
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Record a delivery receipt.
    ///
    /// The write is idempotent: the same run and kind are recorded once. The second call
    /// returns the receipt that is already there.
    pub async fn record_delivery(
        &self,
        run_id: RunId,
        kind: &str,
        target: Option<&str>,
        detail: Option<&str>,
    ) -> Result<(Delivery, bool)> {
        if kind.trim().is_empty() || kind.len() > 64 {
            return Err(PhoenixError::Invalid(
                "a delivery kind must be 1-64 bytes".into(),
            ));
        }
        let id = phoenix_core::EventId::new().to_string();
        let created_at = chrono::Utc::now().to_rfc3339();
        let run = run_id.to_string();
        let kind = kind.trim().to_string();
        let target = target.map(|value| value.to_string());
        let detail = detail.map(|value| value.to_string());
        let pool = self.pool.clone();
        let stored_id = id.clone();
        let stored_created_at = created_at.clone();
        let stored_run = run.clone();
        let stored_kind = kind.clone();
        let stored_target = target.clone();
        let stored_detail = detail.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let changed = connection
                    .execute(
                        "INSERT OR IGNORE INTO deliveries (id, run_id, kind, target, detail, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                        params![
                            stored_id,
                            stored_run,
                            stored_kind,
                            stored_target,
                            stored_detail,
                            stored_created_at,
                        ],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let mut statement = connection
                    .prepare(&format!(
                        "SELECT {DELIVERY_COLUMNS} FROM deliveries WHERE run_id = ?1 AND kind = ?2"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let mut rows = statement
                    .query(params![run, kind])
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                match rows
                    .next()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?
                {
                    Some(row) => Ok((
                        delivery_row(row).map_err(|error| PhoenixError::Storage(error.to_string()))?,
                        changed == 0,
                    )),
                    None => Err(PhoenixError::Storage(
                        "the delivery receipt could not be read back".into(),
                    )),
                }
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The delivery receipts of a run.
    pub async fn list_deliveries(&self, run_id: RunId) -> Result<Vec<Delivery>> {
        let pool = self.pool.clone();
        let run = run_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(&format!(
                        "SELECT {DELIVERY_COLUMNS} FROM deliveries WHERE run_id = ?1 ORDER BY created_at ASC, rowid ASC"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![run], delivery_row)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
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
    async fn a_contract_is_checked_against_the_task_results() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("contracts.db")).unwrap();
        let goal = GoalId::new();
        store
            .insert_goal(&crate::GoalRow {
                id: goal.to_string(),
                title: "the goal".into(),
                description: None,
                state: "draft".into(),
                plan: None,
                created_at: chrono::Utc::now().to_rfc3339(),
                updated_at: None,
                completed_at: None,
                budget: None,
                result: None,
            })
            .await
            .unwrap();
        store
            .set_goal_contract(goal, "the parser is fixed", Some("the parser"))
            .await
            .unwrap();

        // Without a result the criterion is unmet.
        let integrity = store.check_goal_integrity(goal).await.unwrap();
        assert_eq!(integrity.unmet.len(), 1);
        assert!(!integrity.complete);

        // A task that carries the criterion satisfies it.
        let task = crate::TaskRow {
            id: phoenix_core::TaskId::new().to_string(),
            goal_id: goal.to_string(),
            parent_id: None,
            title: "fix the parser".into(),
            description: None,
            role: None,
            state: "completed".into(),
            priority: 0,
            acceptance: None,
            result: Some("the parser is fixed".into()),
            error: None,
            attempts: 0,
            max_attempts: 1,
            model: None,
            created_at: chrono::Utc::now().to_rfc3339(),
            updated_at: None,
            started_at: None,
            ended_at: None,
            tokens_in: 0,
            tokens_out: 0,
            cost_micros: 0,
            owner_agent: None,
        };
        store.insert_task(&task).await.unwrap();
        // The result is written by the completion path, which needs a lease; the test is
        // about the integrity check, so the result is written directly.
        store
            .pool
            .with_conn(|connection| {
                connection
                    .execute(
                        "UPDATE tasks SET result = ?2, state = 'completed' WHERE id = ?1",
                        params![task.id, "the parser is fixed"],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
            .unwrap();
        let integrity = store.check_goal_integrity(goal).await.unwrap();
        assert!(integrity.unmet.is_empty());
        assert_eq!(integrity.met.len(), 1);
        assert!(integrity.complete);
    }

    #[tokio::test]
    async fn a_delivery_receipt_is_written_once() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("deliveries.db")).unwrap();
        let run = RunId::new();
        let (first, existed) = store
            .record_delivery(run, "report", Some("inbox"), None)
            .await
            .unwrap();
        assert!(!existed);
        let (second, existed) = store
            .record_delivery(run, "report", Some("inbox"), None)
            .await
            .unwrap();
        assert!(existed);
        assert_eq!(first.id, second.id);
        assert_eq!(store.list_deliveries(run).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_job_moves_through_its_states() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("jobs.db")).unwrap();
        let job = store
            .create_job("index", None, None, Some("indexing"))
            .await
            .unwrap();
        assert_eq!(job.state, "pending");
        assert!(store
            .update_job_state(&job.id, "running", None)
            .await
            .unwrap());
        assert!(store
            .update_job_state(&job.id, "completed", None)
            .await
            .unwrap());
        let jobs = store.list_jobs(Some("completed"), 10).await.unwrap();
        assert_eq!(jobs.len(), 1);
        assert!(jobs[0].started_at.is_some());
        assert!(jobs[0].ended_at.is_some());
    }
}
