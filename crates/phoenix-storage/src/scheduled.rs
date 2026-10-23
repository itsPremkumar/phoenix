//! Scheduled jobs.
//!
//! The store owns the durable half of the scheduler: the jobs, and the ledger of the
//! occurrences that have fired.
//!
//! The central invariant is **at-most-once per occurrence**. It is enforced twice, because
//! one mechanism is not enough:
//!
//! 1. [`Store::claim_due_occurrence`] advances `next_run_at` *and* stamps the occurrence in
//!    the same write, before the job is dispatched. A crash after the dispatch and before
//!    the advance would otherwise fire the job a second time.
//! 2. The `(job_id, scheduled_instant)` uniqueness constraint on `scheduled_runs` is the
//!    backstop. A second claim for the same occurrence fails, whatever the reason.
//!
//! A job that cannot be claimed is *not* fired. A missed occurrence is reported as missed,
//! not silently backfilled: running yesterday's report today is worse than not running it.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::store::Store;

/// The state of a scheduled job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    /// The job will fire when it is due.
    Active,
    /// The job is paused and will not fire.
    Paused,
    /// A one-shot job that has already fired.
    Completed,
    /// The job failed and will not fire again.
    Failed,
}

impl JobState {
    pub fn as_str(&self) -> &'static str {
        match self {
            JobState::Active => "active",
            JobState::Paused => "paused",
            JobState::Completed => "completed",
            JobState::Failed => "failed",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value {
            "paused" => JobState::Paused,
            "completed" => JobState::Completed,
            "failed" => JobState::Failed,
            _ => JobState::Active,
        }
    }
}

/// A scheduled job.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduledJob {
    pub id: String,
    pub name: String,
    pub prompt: String,
    /// The schedule as the operator wrote it.
    pub schedule: String,
    /// The parsed schedule kind: `every`, `cron` or `once`.
    pub schedule_kind: String,
    pub schedule_interval_seconds: Option<i64>,
    pub schedule_instant: Option<String>,
    pub schedule_cron: Option<String>,
    pub next_run_at: String,
    pub last_run_at: Option<String>,
    pub last_status: Option<String>,
    pub state: JobState,
    pub model: Option<String>,
    pub provider: Option<String>,
    pub workdir: Option<String>,
    pub context_from: Option<String>,
    pub owner_id: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

/// A new job.
#[derive(Debug, Clone, Default)]
pub struct NewScheduledJob {
    pub id: String,
    pub name: String,
    pub prompt: String,
    pub schedule: String,
    pub schedule_kind: String,
    pub schedule_interval_seconds: Option<i64>,
    pub schedule_instant: Option<String>,
    pub schedule_cron: Option<String>,
    pub next_run_at: String,
    pub model: Option<String>,
    pub provider: Option<String>,
    pub workdir: Option<String>,
    pub context_from: Option<String>,
    pub owner_id: Option<String>,
}

/// One occurrence of a job.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduledRun {
    pub id: String,
    pub job_id: String,
    pub scheduled_instant: String,
    pub started_at: String,
    pub finished_at: Option<String>,
    pub status: String,
    pub run_id: Option<String>,
    pub detail: Option<String>,
}

/// An occurrence that has been claimed and may be dispatched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaimedOccurrence {
    pub job: ScheduledJob,
    /// The exact instant the job fired for.
    pub instant: String,
    /// The next instant the job will fire for, already written.
    pub next_run_at: Option<String>,
}

/// Backend-neutral persistence contract for scheduled jobs and their occurrence ledger.
///
/// Implementations must claim an occurrence atomically with advancing the job and enforce
/// at-most-once dispatch for each `(job_id, scheduled_instant)` pair.
#[async_trait]
pub trait ScheduledJobRepository: Send + Sync {
    async fn create_scheduled_job(&self, job: &NewScheduledJob) -> Result<()>;
    async fn list_scheduled_jobs(&self) -> Result<Vec<ScheduledJob>>;
    async fn get_scheduled_job(&self, id: &str) -> Result<Option<ScheduledJob>>;
    async fn set_scheduled_job_state(&self, id: &str, state: JobState) -> Result<()>;
    async fn remove_scheduled_job(&self, id: &str) -> Result<bool>;
    async fn claim_due_occurrence(
        &self,
        job_id: &str,
        now: &str,
        next_run_at: Option<&str>,
    ) -> Result<Option<ClaimedOccurrence>>;
    async fn finish_scheduled_run(
        &self,
        job_id: &str,
        instant: &str,
        status: &str,
        run_id: Option<&str>,
        detail: Option<&str>,
    ) -> Result<()>;
    async fn list_scheduled_runs(&self, job_id: &str, limit: usize) -> Result<Vec<ScheduledRun>>;
}

impl Store {
    /// Create a scheduled job.
    pub async fn create_scheduled_job(&self, job: &NewScheduledJob) -> Result<()> {
        let pool = self.pool.clone();
        let job = job.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let now = chrono::Utc::now().to_rfc3339();
                conn.execute(
                    "INSERT INTO scheduled_jobs (id, name, prompt, schedule, schedule_kind,
                        schedule_interval_seconds, schedule_instant, schedule_cron, next_run_at,
                        state, model, provider, workdir, context_from, owner_id, created_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 'active', ?10, ?11, ?12, ?13, ?14, ?15, ?15)",
                    params![
                        job.id,
                        job.name,
                        job.prompt,
                        job.schedule,
                        job.schedule_kind,
                        job.schedule_interval_seconds,
                        job.schedule_instant,
                        job.schedule_cron,
                        job.next_run_at,
                        job.model,
                        job.provider,
                        job.workdir,
                        job.context_from,
                        job.owner_id,
                        now,
                    ],
                )
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// Every scheduled job, newest first.
    pub async fn list_scheduled_jobs(&self) -> Result<Vec<ScheduledJob>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut statement = conn
                    .prepare(
                        "SELECT id, name, prompt, schedule, schedule_kind, schedule_interval_seconds,
                                schedule_instant, schedule_cron, next_run_at, last_run_at, last_status,
                                state, model, provider, workdir, context_from, owner_id, created_at, updated_at
                         FROM scheduled_jobs ORDER BY created_at DESC",
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let rows = statement
                    .query_map([], scheduled_job_from_row)
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// One scheduled job.
    pub async fn get_scheduled_job(&self, id: &str) -> Result<Option<ScheduledJob>> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.query_row(
                    "SELECT id, name, prompt, schedule, schedule_kind, schedule_interval_seconds,
                            schedule_instant, schedule_cron, next_run_at, last_run_at, last_status,
                            state, model, provider, workdir, context_from, owner_id, created_at, updated_at
                     FROM scheduled_jobs WHERE id = ?1",
                    params![id],
                    scheduled_job_from_row,
                )
                .optional()
                .map_err(|e| PhoenixError::Storage(e.to_string()))
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// Set a job's state.
    pub async fn set_scheduled_job_state(&self, id: &str, state: JobState) -> Result<()> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let now = chrono::Utc::now().to_rfc3339();
                conn.execute(
                    "UPDATE scheduled_jobs SET state = ?2, updated_at = ?3 WHERE id = ?1",
                    params![id, state.as_str(), now],
                )
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// Remove a job and its occurrence ledger.
    pub async fn remove_scheduled_job(&self, id: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute("DELETE FROM scheduled_runs WHERE job_id = ?1", params![id])
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let removed = conn
                    .execute("DELETE FROM scheduled_jobs WHERE id = ?1", params![id])
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(removed > 0)
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// Claim the next due occurrence of a job, if there is one.
    ///
    /// The advance of `next_run_at` and the insertion of the occurrence stamp happen in the
    /// same write, and the stamp is unique per (job, instant). A second claim for the same
    /// occurrence therefore fails, whatever the reason.
    pub async fn claim_due_occurrence(
        &self,
        job_id: &str,
        now: &str,
        next_run_at: Option<&str>,
    ) -> Result<Option<ClaimedOccurrence>> {
        let pool = self.pool.clone();
        let job_id = job_id.to_string();
        let now = now.to_string();
        let next_run_at = next_run_at.map(|value| value.to_string());
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let job = conn
                    .query_row(
                        "SELECT id, name, prompt, schedule, schedule_kind, schedule_interval_seconds,
                                schedule_instant, schedule_cron, next_run_at, last_run_at, last_status,
                                state, model, provider, workdir, context_from, owner_id, created_at, updated_at
                         FROM scheduled_jobs WHERE id = ?1",
                        params![job_id],
                        scheduled_job_from_row,
                    )
                    .optional()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let Some(job) = job else {
                    return Ok(None);
                };
                if job.state != JobState::Active {
                    return Ok(None);
                }
                if job.next_run_at > now {
                    return Ok(None);
                }
                // The occurrence stamp and the advance are one write. The unique constraint
                // on (job_id, scheduled_instant) is what makes this at-most-once.
                let instant = job.next_run_at.clone();
                let stamp_id = format!("{job_id}:{instant}");
                let inserted = conn.execute(
                    "INSERT OR IGNORE INTO scheduled_runs (id, job_id, scheduled_instant, started_at, status)
                     VALUES (?1, ?2, ?3, ?4, 'running')",
                    params![stamp_id, job_id, instant, now],
                )
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                if inserted == 0 {
                    // The occurrence already fired. The job is advanced, and nothing is
                    // dispatched.
                    advance_job(conn, &job_id, next_run_at.as_deref(), &now)?;
                    return Ok(None);
                }
                advance_job(conn, &job_id, next_run_at.as_deref(), &now)?;
                Ok(Some(ClaimedOccurrence {
                    job,
                    instant,
                    next_run_at: next_run_at.map(|value| value.to_string()),
                }))
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// Record the outcome of an occurrence.
    pub async fn finish_scheduled_run(
        &self,
        job_id: &str,
        instant: &str,
        status: &str,
        run_id: Option<&str>,
        detail: Option<&str>,
    ) -> Result<()> {
        let pool = self.pool.clone();
        let job_id = job_id.to_string();
        let instant = instant.to_string();
        let status = status.to_string();
        let run_id = run_id.map(|value| value.to_string());
        let detail = detail.map(|value| value.to_string());
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let now = chrono::Utc::now().to_rfc3339();
                let stamp_id = format!("{job_id}:{instant}");
                conn.execute(
                    "UPDATE scheduled_runs
                     SET finished_at = ?2, status = ?3, run_id = ?4, detail = ?5
                     WHERE id = ?1",
                    params![stamp_id, now, status, run_id, detail],
                )
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                conn.execute(
                    "UPDATE scheduled_jobs SET last_run_at = ?2, last_status = ?3, updated_at = ?2
                     WHERE id = ?1",
                    params![job_id, now, status],
                )
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// The occurrence ledger of a job, newest first.
    pub async fn list_scheduled_runs(
        &self,
        job_id: &str,
        limit: usize,
    ) -> Result<Vec<ScheduledRun>> {
        let pool = self.pool.clone();
        let job_id = job_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut statement = conn
                    .prepare(
                        "SELECT id, job_id, scheduled_instant, started_at, finished_at, status, run_id, detail
                         FROM scheduled_runs WHERE job_id = ?1 ORDER BY started_at DESC LIMIT ?2",
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let rows = statement
                    .query_map(params![job_id, limit as i64], |row| {
                        Ok(ScheduledRun {
                            id: row.get(0)?,
                            job_id: row.get(1)?,
                            scheduled_instant: row.get(2)?,
                            started_at: row.get(3)?,
                            finished_at: row.get(4)?,
                            status: row.get(5)?,
                            run_id: row.get(6)?,
                            detail: row.get(7)?,
                        })
                    })
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }
}

#[async_trait]
impl ScheduledJobRepository for Store {
    async fn create_scheduled_job(&self, job: &NewScheduledJob) -> Result<()> {
        Store::create_scheduled_job(self, job).await
    }

    async fn list_scheduled_jobs(&self) -> Result<Vec<ScheduledJob>> {
        Store::list_scheduled_jobs(self).await
    }

    async fn get_scheduled_job(&self, id: &str) -> Result<Option<ScheduledJob>> {
        Store::get_scheduled_job(self, id).await
    }

    async fn set_scheduled_job_state(&self, id: &str, state: JobState) -> Result<()> {
        Store::set_scheduled_job_state(self, id, state).await
    }

    async fn remove_scheduled_job(&self, id: &str) -> Result<bool> {
        Store::remove_scheduled_job(self, id).await
    }

    async fn claim_due_occurrence(
        &self,
        job_id: &str,
        now: &str,
        next_run_at: Option<&str>,
    ) -> Result<Option<ClaimedOccurrence>> {
        Store::claim_due_occurrence(self, job_id, now, next_run_at).await
    }

    async fn finish_scheduled_run(
        &self,
        job_id: &str,
        instant: &str,
        status: &str,
        run_id: Option<&str>,
        detail: Option<&str>,
    ) -> Result<()> {
        Store::finish_scheduled_run(self, job_id, instant, status, run_id, detail).await
    }

    async fn list_scheduled_runs(&self, job_id: &str, limit: usize) -> Result<Vec<ScheduledRun>> {
        Store::list_scheduled_runs(self, job_id, limit).await
    }
}

/// Advance a job's next run and record that it ran.
fn advance_job(
    conn: &rusqlite::Connection,
    job_id: &str,
    next_run_at: Option<&str>,
    now: &str,
) -> Result<()> {
    match next_run_at {
        Some(next) => {
            conn.execute(
                "UPDATE scheduled_jobs SET next_run_at = ?2, updated_at = ?3 WHERE id = ?1",
                params![job_id, next, now],
            )
            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
        }
        None => {
            // A one-shot job with no next occurrence is finished.
            conn.execute(
                "UPDATE scheduled_jobs SET next_run_at = ?2, state = 'completed', updated_at = ?3
                 WHERE id = ?1",
                params![job_id, now, now],
            )
            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
        }
    }
    Ok(())
}

/// Read a scheduled job row.
fn scheduled_job_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ScheduledJob> {
    Ok(ScheduledJob {
        id: row.get(0)?,
        name: row.get(1)?,
        prompt: row.get(2)?,
        schedule: row.get(3)?,
        schedule_kind: row.get(4)?,
        schedule_interval_seconds: row.get(5)?,
        schedule_instant: row.get(6)?,
        schedule_cron: row.get(7)?,
        next_run_at: row.get(8)?,
        last_run_at: row.get(9)?,
        last_status: row.get(10)?,
        state: JobState::parse(&row.get::<_, String>(11)?),
        model: row.get(12)?,
        provider: row.get(13)?,
        workdir: row.get(14)?,
        context_from: row.get(15)?,
        owner_id: row.get(16)?,
        created_at: row.get(17)?,
        updated_at: row.get(18)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(&dir.path().join("phoenix.db")).unwrap();
        (dir, store)
    }

    fn new_job(id: &str, next_run_at: &str) -> NewScheduledJob {
        NewScheduledJob {
            id: id.into(),
            name: "nightly report".into(),
            prompt: "summarise the day".into(),
            schedule: "0 9 * * *".into(),
            schedule_kind: "cron".into(),
            next_run_at: next_run_at.into(),
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn a_job_is_created_and_read_back() {
        let (_dir, store) = store().await;
        store
            .create_scheduled_job(&new_job("job-1", "2026-01-01T09:00:00Z"))
            .await
            .unwrap();
        let job = store.get_scheduled_job("job-1").await.unwrap().unwrap();
        assert_eq!(job.name, "nightly report");
        assert_eq!(job.state, JobState::Active);
        assert_eq!(job.next_run_at, "2026-01-01T09:00:00Z");
    }

    #[tokio::test]
    async fn a_due_job_is_claimed_and_advanced() {
        let (_dir, store) = store().await;
        store
            .create_scheduled_job(&new_job("job-1", "2026-01-01T09:00:00Z"))
            .await
            .unwrap();
        let claimed = store
            .claim_due_occurrence(
                "job-1",
                "2026-01-01T09:00:01Z",
                Some("2026-01-02T09:00:00Z"),
            )
            .await
            .unwrap()
            .expect("the job is due");
        assert_eq!(claimed.instant, "2026-01-01T09:00:00Z");
        let job = store.get_scheduled_job("job-1").await.unwrap().unwrap();
        assert_eq!(job.next_run_at, "2026-01-02T09:00:00Z");
    }

    #[tokio::test]
    async fn an_occurrence_is_claimed_at_most_once() {
        let (_dir, store) = store().await;
        store
            .create_scheduled_job(&new_job("job-1", "2026-01-01T09:00:00Z"))
            .await
            .unwrap();
        let first = store
            .claim_due_occurrence(
                "job-1",
                "2026-01-01T09:00:01Z",
                Some("2026-01-02T09:00:00Z"),
            )
            .await
            .unwrap();
        assert!(first.is_some());
        // The job was advanced, so a second tick finds nothing due.
        let second = store
            .claim_due_occurrence(
                "job-1",
                "2026-01-01T09:00:02Z",
                Some("2026-01-03T09:00:00Z"),
            )
            .await
            .unwrap();
        assert!(second.is_none());
        let runs = store.list_scheduled_runs("job-1", 10).await.unwrap();
        assert_eq!(runs.len(), 1);
    }

    #[tokio::test]
    async fn a_job_that_is_not_due_is_not_claimed() {
        let (_dir, store) = store().await;
        store
            .create_scheduled_job(&new_job("job-1", "2026-01-02T09:00:00Z"))
            .await
            .unwrap();
        let claimed = store
            .claim_due_occurrence(
                "job-1",
                "2026-01-01T09:00:00Z",
                Some("2026-01-03T09:00:00Z"),
            )
            .await
            .unwrap();
        assert!(claimed.is_none());
    }

    #[tokio::test]
    async fn a_paused_job_is_not_claimed() {
        let (_dir, store) = store().await;
        store
            .create_scheduled_job(&new_job("job-1", "2026-01-01T09:00:00Z"))
            .await
            .unwrap();
        store
            .set_scheduled_job_state("job-1", JobState::Paused)
            .await
            .unwrap();
        let claimed = store
            .claim_due_occurrence(
                "job-1",
                "2026-01-01T09:00:01Z",
                Some("2026-01-02T09:00:00Z"),
            )
            .await
            .unwrap();
        assert!(claimed.is_none());
    }

    #[tokio::test]
    async fn a_one_shot_job_is_completed_after_it_fires() {
        let (_dir, store) = store().await;
        store
            .create_scheduled_job(&new_job("job-1", "2026-01-01T09:00:00Z"))
            .await
            .unwrap();
        let claimed = store
            .claim_due_occurrence("job-1", "2026-01-01T09:00:01Z", None)
            .await
            .unwrap();
        assert!(claimed.is_some());
        let job = store.get_scheduled_job("job-1").await.unwrap().unwrap();
        assert_eq!(job.state, JobState::Completed);
    }

    #[tokio::test]
    async fn the_outcome_of_an_occurrence_is_recorded() {
        let (_dir, store) = store().await;
        store
            .create_scheduled_job(&new_job("job-1", "2026-01-01T09:00:00Z"))
            .await
            .unwrap();
        store
            .claim_due_occurrence(
                "job-1",
                "2026-01-01T09:00:01Z",
                Some("2026-01-02T09:00:00Z"),
            )
            .await
            .unwrap();
        store
            .finish_scheduled_run(
                "job-1",
                "2026-01-01T09:00:00Z",
                "completed",
                Some("run-9"),
                None,
            )
            .await
            .unwrap();
        let runs = store.list_scheduled_runs("job-1", 10).await.unwrap();
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].status, "completed");
        assert_eq!(runs[0].run_id.as_deref(), Some("run-9"));
        let job = store.get_scheduled_job("job-1").await.unwrap().unwrap();
        assert_eq!(job.last_status.as_deref(), Some("completed"));
    }

    #[tokio::test]
    async fn a_removed_job_is_gone_with_its_ledger() {
        let (_dir, store) = store().await;
        store
            .create_scheduled_job(&new_job("job-1", "2026-01-01T09:00:00Z"))
            .await
            .unwrap();
        store
            .claim_due_occurrence(
                "job-1",
                "2026-01-01T09:00:01Z",
                Some("2026-01-02T09:00:00Z"),
            )
            .await
            .unwrap();
        assert!(store.remove_scheduled_job("job-1").await.unwrap());
        assert!(store.get_scheduled_job("job-1").await.unwrap().is_none());
        assert!(
            store
                .list_scheduled_runs("job-1", 10)
                .await
                .unwrap()
                .is_empty()
        );
    }
}
