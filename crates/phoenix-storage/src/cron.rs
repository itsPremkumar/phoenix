//! The wall-clock scheduler's job store.
//!
//! A job is a schedule, a prompt, and a delivery target. The scheduler reads the due
//! jobs, dispatches them, and records what happened. The store never evaluates a
//! schedule itself: that is [`phoenix_cron`]'s job, and keeping the two apart means a
//! schedule can be parsed and tested without a database.

use chrono::{DateTime, Utc};
use phoenix_core::{PhoenixError, Result, ThreadId};
use rusqlite::OptionalExtension;

/// A scheduled job.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CronJobRow {
    pub id: String,
    pub owner_id: Option<String>,
    pub name: String,
    /// The five-field cron expression.
    pub expression: String,
    /// The IANA timezone the expression is evaluated in.
    pub timezone: String,
    pub prompt: String,
    /// `new` creates a thread per run; `reuse` reuses the bound thread.
    pub session_mode: String,
    pub thread_id: Option<String>,
    pub model_id: Option<String>,
    pub deliver_to: Option<String>,
    pub enabled: bool,
    /// The next fire time, in UTC.
    pub next_run_at: Option<String>,
    pub last_run_at: Option<String>,
    pub last_status: Option<String>,
    pub last_error: Option<String>,
    pub run_count: i64,
    pub created_at: String,
    pub updated_at: String,
}

impl CronJobRow {
    /// The next fire time as an instant.
    pub fn next_run(&self) -> Option<DateTime<Utc>> {
        self.next_run_at
            .as_deref()
            .and_then(|value| DateTime::parse_from_rfc3339(value).ok())
            .map(|value| value.with_timezone(&Utc))
    }
}

/// One run of a scheduled job.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CronJobRunRow {
    pub id: String,
    pub job_id: String,
    pub thread_id: Option<String>,
    pub run_id: Option<String>,
    pub status: String,
    pub error: Option<String>,
    pub started_at: String,
    pub ended_at: Option<String>,
}

/// The fields a job is created with.
#[derive(Debug, Clone, Default)]
pub struct NewCronJob {
    pub name: String,
    pub expression: String,
    pub timezone: String,
    pub prompt: String,
    pub session_mode: String,
    pub thread_id: Option<String>,
    pub model_id: Option<String>,
    pub deliver_to: Option<String>,
    pub owner_id: Option<String>,
    /// The first fire time, computed by the caller from the schedule.
    pub next_run_at: Option<String>,
}

/// The fields a job can be updated with.
#[derive(Debug, Clone, Default)]
pub struct CronJobUpdate {
    pub name: Option<String>,
    pub expression: Option<String>,
    pub timezone: Option<String>,
    pub prompt: Option<String>,
    pub session_mode: Option<String>,
    pub model_id: Option<String>,
    pub deliver_to: Option<String>,
    pub enabled: Option<bool>,
    pub next_run_at: Option<Option<String>>,
}

impl crate::Store {
    /// Create a scheduled job.
    pub async fn create_cron_job(&self, job: NewCronJob) -> Result<CronJobRow> {
        if job.name.trim().is_empty() {
            return Err(PhoenixError::Invalid("a scheduled job needs a name".into()));
        }
        if job.prompt.trim().is_empty() {
            return Err(PhoenixError::Invalid(
                "a scheduled job needs a prompt to run".into(),
            ));
        }
        let id = phoenix_core::EventId::new().to_string();
        let name = job.name.trim().to_string();
        let expression = job.expression.trim().to_string();
        let timezone = job.timezone.trim().to_string();
        let prompt = job.prompt.clone();
        let session_mode = job.session_mode.clone();
        let thread_id = job.thread_id.clone();
        let model_id = job.model_id.clone();
        let deliver_to = job.deliver_to.clone();
        let owner_id = job.owner_id.clone();
        let next_run_at = job.next_run_at.clone();
        let pool = self.pool.clone();

        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "INSERT INTO cron_jobs(id, owner_id, name, expression, timezone, prompt, \
                         session_mode, thread_id, model_id, deliver_to, enabled, next_run_at, \
                         run_count, created_at, updated_at) \
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 1, ?11, 0, \
                         datetime('now'), datetime('now'))",
                        rusqlite::params![
                            id,
                            owner_id,
                            name,
                            expression,
                            timezone,
                            prompt,
                            session_mode,
                            thread_id,
                            model_id,
                            deliver_to,
                            next_run_at
                        ],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                connection
                    .query_row(
                        "SELECT id, owner_id, name, expression, timezone, prompt, session_mode, \
                         thread_id, model_id, deliver_to, enabled, next_run_at, last_run_at, \
                         last_status, last_error, run_count, created_at, updated_at \
                         FROM cron_jobs WHERE id = ?1",
                        rusqlite::params![id],
                        |row| cron_job_from_row(row),
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The scheduled jobs.
    pub async fn list_cron_jobs(&self, limit: usize) -> Result<Vec<CronJobRow>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(
                        "SELECT id, owner_id, name, expression, timezone, prompt, session_mode, \
                         thread_id, model_id, deliver_to, enabled, next_run_at, last_run_at, \
                         last_status, last_error, run_count, created_at, updated_at \
                         FROM cron_jobs ORDER BY created_at ASC, id ASC LIMIT ?1",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(rusqlite::params![limit.clamp(1, 500) as i64], |row| {
                        cron_job_from_row(row)
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List jobs for one owner before applying the result limit.
    ///
    /// The legacy HTTP adapter uses this query so another owner's jobs cannot
    /// consume the caller's page before the in-process ownership filter runs.
    pub async fn list_cron_jobs_for_owner(
        &self,
        owner_id: &str,
        limit: usize,
    ) -> Result<Vec<CronJobRow>> {
        let pool = self.pool.clone();
        let owner_id = owner_id.to_owned();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(
                        "SELECT id, owner_id, name, expression, timezone, prompt, session_mode, \
                     thread_id, model_id, deliver_to, enabled, next_run_at, last_run_at, \
                     last_status, last_error, run_count, created_at, updated_at \
                     FROM cron_jobs WHERE owner_id = ?1 ORDER BY created_at ASC, id ASC LIMIT ?2",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(
                        rusqlite::params![owner_id, limit.clamp(1, 500) as i64],
                        cron_job_from_row,
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// One scheduled job.
    pub async fn get_cron_job(&self, id: &str) -> Result<Option<CronJobRow>> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .query_row(
                        "SELECT id, owner_id, name, expression, timezone, prompt, session_mode, \
                         thread_id, model_id, deliver_to, enabled, next_run_at, last_run_at, \
                         last_status, last_error, run_count, created_at, updated_at \
                         FROM cron_jobs WHERE id = ?1",
                        rusqlite::params![id],
                        |row| cron_job_from_row(row),
                    )
                    .optional()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Update a scheduled job.
    pub async fn update_cron_job(&self, id: &str, update: CronJobUpdate) -> Result<CronJobRow> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut sets: Vec<String> = Vec::new();
                let mut values: Vec<Box<dyn rusqlite::ToSql>> = Vec::new();
                let mut push = |column: &str, value: Box<dyn rusqlite::ToSql>| {
                    sets.push(format!("{column} = ?{}", values.len() + 1));
                    values.push(value);
                };
                if let Some(name) = update.name {
                    push("name", Box::new(name));
                }
                if let Some(expression) = update.expression {
                    push("expression", Box::new(expression));
                }
                if let Some(timezone) = update.timezone {
                    push("timezone", Box::new(timezone));
                }
                if let Some(prompt) = update.prompt {
                    push("prompt", Box::new(prompt));
                }
                if let Some(session_mode) = update.session_mode {
                    push("session_mode", Box::new(session_mode));
                }
                if let Some(model_id) = update.model_id {
                    push("model_id", Box::new(model_id));
                }
                if let Some(deliver_to) = update.deliver_to {
                    push("deliver_to", Box::new(deliver_to));
                }
                if let Some(enabled) = update.enabled {
                    push("enabled", Box::new(if enabled { 1i64 } else { 0i64 }));
                }
                if let Some(next_run_at) = update.next_run_at {
                    push("next_run_at", Box::new(next_run_at));
                }
                if sets.is_empty() {
                    // Nothing to change: return the row as it stands.
                } else {
                    sets.push("updated_at = datetime('now')".to_string());
                    let sql = format!(
                        "UPDATE cron_jobs SET {} WHERE id = ?{}",
                        sets.join(", "),
                        values.len() + 1
                    );
                    let mut bound: Vec<&dyn rusqlite::ToSql> =
                        values.iter().map(|value| value.as_ref()).collect();
                    bound.push(&id);
                    connection
                        .execute(&sql, bound.as_slice())
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                }
                connection
                    .query_row(
                        "SELECT id, owner_id, name, expression, timezone, prompt, session_mode, \
                         thread_id, model_id, deliver_to, enabled, next_run_at, last_run_at, \
                         last_status, last_error, run_count, created_at, updated_at \
                         FROM cron_jobs WHERE id = ?1",
                        rusqlite::params![id],
                        |row| cron_job_from_row(row),
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Delete a scheduled job and its run history.
    pub async fn delete_cron_job(&self, id: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "DELETE FROM cron_job_runs WHERE job_id = ?1",
                        rusqlite::params![id],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let removed = connection
                    .execute("DELETE FROM cron_jobs WHERE id = ?1", rusqlite::params![id])
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(removed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The jobs that are due at or before `now`.
    ///
    /// The comparison is done in SQL on the stored UTC timestamp, so a job's fire time is
    /// not affected by the clock of the machine that reads it.
    pub async fn due_cron_jobs(&self, now: DateTime<Utc>, limit: usize) -> Result<Vec<CronJobRow>> {
        let pool = self.pool.clone();
        let now = now.to_rfc3339();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(
                        "SELECT id, owner_id, name, expression, timezone, prompt, session_mode, \
                         thread_id, model_id, deliver_to, enabled, next_run_at, last_run_at, \
                         last_status, last_error, run_count, created_at, updated_at \
                         FROM cron_jobs WHERE enabled = 1 AND next_run_at IS NOT NULL \
                         AND next_run_at <= ?1 ORDER BY next_run_at ASC LIMIT ?2",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(rusqlite::params![now, limit.clamp(1, 500) as i64], |row| {
                        cron_job_from_row(row)
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The due jobs for one owner.
    pub async fn due_cron_jobs_for_owner(
        &self,
        owner_id: &str,
        now: DateTime<Utc>,
        limit: usize,
    ) -> Result<Vec<CronJobRow>> {
        let pool = self.pool.clone();
        let owner_id = owner_id.to_owned();
        let now = now.to_rfc3339();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection.prepare(
                    "SELECT id, owner_id, name, expression, timezone, prompt, session_mode, \
                     thread_id, model_id, deliver_to, enabled, next_run_at, last_run_at, \
                     last_status, last_error, run_count, created_at, updated_at \
                     FROM cron_jobs WHERE owner_id = ?1 AND enabled = 1 AND next_run_at IS NOT NULL \
                     AND next_run_at <= ?2 ORDER BY next_run_at ASC LIMIT ?3",
                ).map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement.query_map(
                    rusqlite::params![owner_id, now, limit.clamp(1, 500) as i64],
                    cron_job_from_row,
                ).map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Record the outcome of a run and advance the job's next fire time.
    pub async fn record_cron_run(
        &self,
        job_id: &str,
        thread_id: Option<ThreadId>,
        run_id: Option<String>,
        status: &str,
        error: Option<&str>,
        next_run_at: Option<String>,
    ) -> Result<CronJobRunRow> {
        let id = phoenix_core::EventId::new().to_string();
        let pool = self.pool.clone();
        let job_id = job_id.to_string();
        let thread_id = thread_id.map(|value| value.to_string());
        let run_id = run_id.clone();
        let status = status.to_string();
        let error = error.map(|value| value.to_string());
        let next_run_at = next_run_at.clone();

        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "INSERT INTO cron_job_runs(id, job_id, thread_id, run_id, status, error, \
                         started_at, ended_at) \
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, datetime('now'), datetime('now'))",
                        rusqlite::params![id, job_id, thread_id, run_id, status, error],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                connection
                    .execute(
                        "UPDATE cron_jobs SET last_run_at = datetime('now'), last_status = ?2, \
                         last_error = ?3, run_count = run_count + 1, next_run_at = ?4, \
                         updated_at = datetime('now') WHERE id = ?1",
                        rusqlite::params![job_id, status, error, next_run_at],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                connection
                    .query_row(
                        "SELECT id, job_id, thread_id, run_id, status, error, started_at, ended_at \
                         FROM cron_job_runs WHERE id = ?1",
                        rusqlite::params![id],
                        |row| {
                            Ok(CronJobRunRow {
                                id: row.get(0)?,
                                job_id: row.get(1)?,
                                thread_id: row.get(2)?,
                                run_id: row.get(3)?,
                                status: row.get(4)?,
                                error: row.get(5)?,
                                started_at: row.get(6)?,
                                ended_at: row.get(7)?,
                            })
                        },
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The run history of a job, newest first.
    pub async fn list_cron_runs(&self, job_id: &str, limit: usize) -> Result<Vec<CronJobRunRow>> {
        let pool = self.pool.clone();
        let job_id = job_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(
                        "SELECT id, job_id, thread_id, run_id, status, error, started_at, ended_at \
                         FROM cron_job_runs WHERE job_id = ?1 ORDER BY started_at DESC, id DESC \
                         LIMIT ?2",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(
                        rusqlite::params![job_id, limit.clamp(1, 500) as i64],
                        |row| {
                            Ok(CronJobRunRow {
                                id: row.get(0)?,
                                job_id: row.get(1)?,
                                thread_id: row.get(2)?,
                                run_id: row.get(3)?,
                                status: row.get(4)?,
                                error: row.get(5)?,
                                started_at: row.get(6)?,
                                ended_at: row.get(7)?,
                            })
                        },
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }
}

/// Read a job row.
fn cron_job_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<CronJobRow> {
    Ok(CronJobRow {
        id: row.get(0)?,
        owner_id: row.get(1)?,
        name: row.get(2)?,
        expression: row.get(3)?,
        timezone: row.get(4)?,
        prompt: row.get(5)?,
        session_mode: row.get(6)?,
        thread_id: row.get(7)?,
        model_id: row.get(8)?,
        deliver_to: row.get(9)?,
        enabled: row.get::<_, i64>(10)? != 0,
        next_run_at: row.get(11)?,
        last_run_at: row.get(12)?,
        last_status: row.get(13)?,
        last_error: row.get(14)?,
        run_count: row.get(15)?,
        created_at: row.get(16)?,
        updated_at: row.get(17)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn new_job() -> NewCronJob {
        NewCronJob {
            name: "nightly".into(),
            expression: "0 3 * * *".into(),
            timezone: "UTC".into(),
            prompt: "summarise the day".into(),
            session_mode: "new".into(),
            next_run_at: Some("2026-10-01T03:00:00+00:00".into()),
            ..NewCronJob::default()
        }
    }

    #[tokio::test]
    async fn a_job_is_created_and_read_back() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("cron.db")).unwrap();
        let job = store.create_cron_job(new_job()).await.unwrap();
        assert_eq!(job.name, "nightly");
        assert!(job.enabled);

        let fetched = store.get_cron_job(&job.id).await.unwrap().unwrap();
        assert_eq!(fetched.expression, "0 3 * * *");
        assert_eq!(
            fetched.next_run().unwrap().to_rfc3339(),
            "2026-10-01T03:00:00+00:00"
        );
    }

    #[tokio::test]
    async fn only_the_due_jobs_are_returned() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("cron.db")).unwrap();
        let mut job = new_job();
        job.next_run_at = Some("2026-10-01T03:00:00+00:00".into());
        store.create_cron_job(job).await.unwrap();

        let due = store
            .due_cron_jobs(
                DateTime::parse_from_rfc3339("2026-10-01T04:00:00Z")
                    .unwrap()
                    .with_timezone(&Utc),
                10,
            )
            .await
            .unwrap();
        assert_eq!(due.len(), 1);

        let not_due = store
            .due_cron_jobs(
                DateTime::parse_from_rfc3339("2026-10-01T02:00:00Z")
                    .unwrap()
                    .with_timezone(&Utc),
                10,
            )
            .await
            .unwrap();
        assert!(not_due.is_empty());
    }

    #[tokio::test]
    async fn a_run_is_recorded_and_the_job_advances() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("cron.db")).unwrap();
        let job = store.create_cron_job(new_job()).await.unwrap();

        let run = store
            .record_cron_run(
                &job.id,
                Some(ThreadId::new()),
                Some("run-1".into()),
                "completed",
                None,
                Some("2026-10-02T03:00:00+00:00".into()),
            )
            .await
            .unwrap();
        assert_eq!(run.status, "completed");

        let updated = store.get_cron_job(&job.id).await.unwrap().unwrap();
        assert_eq!(updated.run_count, 1);
        assert_eq!(updated.last_status.as_deref(), Some("completed"));
        assert_eq!(
            updated.next_run().unwrap().to_rfc3339(),
            "2026-10-02T03:00:00+00:00"
        );

        let runs = store.list_cron_runs(&job.id, 10).await.unwrap();
        assert_eq!(runs.len(), 1);
    }

    #[tokio::test]
    async fn a_disabled_job_is_not_due() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("cron.db")).unwrap();
        let job = store.create_cron_job(new_job()).await.unwrap();
        store
            .update_cron_job(
                &job.id,
                CronJobUpdate {
                    enabled: Some(false),
                    ..CronJobUpdate::default()
                },
            )
            .await
            .unwrap();

        let due = store
            .due_cron_jobs(Utc::now() + chrono::Duration::days(1), 10)
            .await
            .unwrap();
        assert!(due.is_empty());
    }

    #[tokio::test]
    async fn a_job_without_a_prompt_is_rejected() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("cron.db")).unwrap();
        let mut job = new_job();
        job.prompt = "   ".into();
        assert!(store.create_cron_job(job).await.is_err());
    }

    #[tokio::test]
    async fn deleting_a_job_removes_its_history() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("cron.db")).unwrap();
        let job = store.create_cron_job(new_job()).await.unwrap();
        store
            .record_cron_run(&job.id, None, None, "failed", Some("boom"), None)
            .await
            .unwrap();
        assert!(store.delete_cron_job(&job.id).await.unwrap());
        assert!(store.list_cron_runs(&job.id, 10).await.unwrap().is_empty());
    }
}
