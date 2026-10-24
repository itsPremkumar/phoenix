//! Persistence for automations: the scheduler's job rows and run history.
//!
//! The row types here are deliberately *opaque* about the job definition: the schedule and
//! the payload are stored as JSON so the storage layer does not need to know the domain
//! types, and so a payload kind can gain a field without a schema migration. The columns the
//! scheduler needs on every tick — `enabled` and `next_run_at` — are real columns, so the
//! due-job query is an index scan.

use std::sync::Arc;

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use rusqlite::{OptionalExtension, Row, params};

use crate::Store;

/// One persisted automation job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutomationRow {
    pub id: String,
    pub name: String,
    /// The schedule, as a JSON document.
    pub schedule_json: String,
    /// The payload, as a JSON document.
    pub payload_json: String,
    /// `main`, `isolated` or `custom`.
    pub session_target: String,
    pub thread_id: Option<String>,
    pub enabled: bool,
    pub keep_after_run: bool,
    /// The tool allowlist, comma separated.
    pub tools: String,
    pub model: Option<String>,
    /// `none` or `webhook`.
    pub delivery: String,
    pub delivery_url: Option<String>,
    pub owner_id: Option<String>,
    /// The runtime state, as a JSON document.
    pub state_json: String,
    /// The pacing bounds, as a JSON document.
    pub pacing_json: Option<String>,
    /// The structured execution contract, as a JSON document.
    pub spec_json: Option<String>,
    pub next_run_at: Option<String>,
    pub last_run_at: Option<String>,
    pub last_status: Option<String>,
    pub consecutive_errors: i64,
    pub created_at: String,
    pub updated_at: String,
}

/// One recorded run of an automation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutomationRunRow {
    pub id: String,
    pub job_id: String,
    /// `ok`, `error` or `skipped`.
    pub status: String,
    /// `scheduled`, `manual` or `catch_up`.
    pub trigger: String,
    pub started_at: String,
    pub finished_at: Option<String>,
    pub duration_ms: Option<i64>,
    pub output: Option<String>,
    pub error: Option<String>,
    /// Whether the output was deliberately suppressed.
    pub silent: bool,
}

/// One scheduled occurrence of an automation.
///
/// The receipt is the proof that an occurrence was taken. A `completed` receipt for an
/// occurrence means the work already happened, so the scheduler must not run it again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutomationReceiptRow {
    pub id: String,
    pub job_id: String,
    /// The occurrence the receipt covers, as an RFC 3339 timestamp.
    pub occurrence_at: String,
    /// `started` or `completed`.
    pub status: String,
    pub created_at: String,
    pub updated_at: String,
}

/// Backend-neutral persistence contract for the automation scheduler.
///
/// Implementations must claim due jobs atomically and make receipt acquisition
/// idempotent by `(job_id, occurrence_at)`, so concurrent schedulers cannot replay
/// the same occurrence.
#[async_trait]
pub trait AutomationRepository: Send + Sync {
    async fn insert_automation(&self, job: &AutomationRow) -> Result<()>;
    async fn get_automation(&self, id: &str) -> Result<Option<AutomationRow>>;
    async fn list_automations(
        &self,
        owner: Option<&str>,
        include_disabled: bool,
        limit: usize,
    ) -> Result<Vec<AutomationRow>>;
    async fn update_automation(&self, job: &AutomationRow) -> Result<bool>;
    async fn delete_automation(&self, id: &str) -> Result<bool>;
    async fn claim_due_automations(&self, now: &str, limit: usize) -> Result<Vec<AutomationRow>>;
    async fn insert_automation_run(&self, run: &AutomationRunRow) -> Result<()>;
    async fn update_automation_run(&self, run: &AutomationRunRow) -> Result<bool>;
    async fn list_automation_runs(
        &self,
        job_id: &str,
        limit: usize,
    ) -> Result<Vec<AutomationRunRow>>;
    async fn list_automation_runs_recent(&self, limit: usize) -> Result<Vec<AutomationRunRow>>;
    async fn take_automation_receipt(
        &self,
        job_id: &str,
        occurrence_at: &str,
    ) -> Result<AutomationReceiptRow>;
    async fn complete_automation_receipt(&self, id: &str) -> Result<bool>;
    async fn get_automation_receipt(
        &self,
        job_id: &str,
        occurrence_at: &str,
    ) -> Result<Option<AutomationReceiptRow>>;
}

const AUTOMATION_COLUMNS: &str = "id, name, schedule_json, payload_json, session_target, thread_id, enabled, keep_after_run, tools, model, delivery, delivery_url, owner_id, state_json, pacing_json, next_run_at, last_run_at, last_status, consecutive_errors, created_at, updated_at, spec_json";

const AUTOMATION_RUN_COLUMNS: &str =
    "id, job_id, status, trigger, started_at, finished_at, duration_ms, output, error, silent";

fn automation_row(row: &Row<'_>) -> rusqlite::Result<AutomationRow> {
    Ok(AutomationRow {
        id: row.get(0)?,
        name: row.get(1)?,
        schedule_json: row.get(2)?,
        payload_json: row.get(3)?,
        session_target: row.get(4)?,
        thread_id: row.get(5)?,
        enabled: row.get::<_, i64>(6)? != 0,
        keep_after_run: row.get::<_, i64>(7)? != 0,
        tools: row.get(8)?,
        model: row.get(9)?,
        delivery: row.get(10)?,
        delivery_url: row.get(11)?,
        owner_id: row.get(12)?,
        state_json: row.get(13)?,
        pacing_json: row.get(14)?,
        next_run_at: row.get(15)?,
        last_run_at: row.get(16)?,
        last_status: row.get(17)?,
        consecutive_errors: row.get(18)?,
        created_at: row.get(19)?,
        updated_at: row.get(20)?,
        spec_json: row.get(21)?,
    })
}

fn automation_run_row(row: &Row<'_>) -> rusqlite::Result<AutomationRunRow> {
    Ok(AutomationRunRow {
        id: row.get(0)?,
        job_id: row.get(1)?,
        status: row.get(2)?,
        trigger: row.get(3)?,
        started_at: row.get(4)?,
        finished_at: row.get(5)?,
        duration_ms: row.get(6)?,
        output: row.get(7)?,
        error: row.get(8)?,
        silent: row.get::<_, i64>(9)? != 0,
    })
}

impl crate::Store {
    /// Insert a new automation job.
    pub async fn insert_automation(&self, job: &AutomationRow) -> Result<()> {
        let pool = self.pool.clone();
        let job = job.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "INSERT INTO automations(id, name, schedule_json, payload_json, session_target, thread_id, enabled, keep_after_run, tools, model, delivery, delivery_url, owner_id, state_json, pacing_json, next_run_at, last_run_at, last_status, consecutive_errors, created_at, updated_at, spec_json) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22)",
                        params![
                            job.id,
                            job.name,
                            job.schedule_json,
                            job.payload_json,
                            job.session_target,
                            job.thread_id,
                            job.enabled as i64,
                            job.keep_after_run as i64,
                            job.tools,
                            job.model,
                            job.delivery,
                            job.delivery_url,
                            job.owner_id,
                            job.state_json,
                            job.pacing_json,
                            job.next_run_at,
                            job.last_run_at,
                            job.last_status,
                            job.consecutive_errors,
                            job.created_at,
                            job.updated_at,
                            job.spec_json,
                        ],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Replace the stored definition and state of an automation.
    pub async fn update_automation(&self, job: &AutomationRow) -> Result<bool> {
        let pool = self.pool.clone();
        let job = job.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let changed = connection
                    .execute(
                        "UPDATE automations SET name = ?2, schedule_json = ?3, payload_json = ?4, session_target = ?5, thread_id = ?6, enabled = ?7, keep_after_run = ?8, tools = ?9, model = ?10, delivery = ?11, delivery_url = ?12, state_json = ?13, pacing_json = ?14, next_run_at = ?15, last_run_at = ?16, last_status = ?17, consecutive_errors = ?18, updated_at = ?19, spec_json = ?20 WHERE id = ?1",
                        params![
                            job.id,
                            job.name,
                            job.schedule_json,
                            job.payload_json,
                            job.session_target,
                            job.thread_id,
                            job.enabled as i64,
                            job.keep_after_run as i64,
                            job.tools,
                            job.model,
                            job.delivery,
                            job.delivery_url,
                            job.state_json,
                            job.pacing_json,
                            job.next_run_at,
                            job.last_run_at,
                            job.last_status,
                            job.consecutive_errors,
                            job.updated_at,
                            job.spec_json,
                        ],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Fetch one automation job.
    pub async fn get_automation(&self, id: &str) -> Result<Option<AutomationRow>> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .query_row(
                        &format!("SELECT {AUTOMATION_COLUMNS} FROM automations WHERE id = ?1"),
                        params![id],
                        automation_row,
                    )
                    .optional()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List automation jobs.
    ///
    /// When `owner` is given, only that owner's jobs are returned. Disabled jobs are hidden
    /// unless `include_disabled` is set, mirroring the reference's `list --all`.
    pub async fn list_automations(
        &self,
        owner: Option<&str>,
        include_disabled: bool,
        limit: usize,
    ) -> Result<Vec<AutomationRow>> {
        let pool = self.pool.clone();
        let owner = owner.map(|value| value.to_string());
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(&format!(
                        "SELECT {AUTOMATION_COLUMNS} FROM automations WHERE (?1 IS NULL OR owner_id = ?1) AND (?2 = 1 OR enabled = 1) ORDER BY created_at ASC, id ASC LIMIT ?3"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(
                        params![owner, if include_disabled { 1i64 } else { 0i64 }, limit.clamp(1, 500) as i64],
                        automation_row,
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Delete an automation job and its run history.
    pub async fn delete_automation(&self, id: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let tx = connection
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                tx.execute("DELETE FROM automation_runs WHERE job_id = ?1", params![id])
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let changed = tx
                    .execute("DELETE FROM automations WHERE id = ?1", params![id])
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                tx.commit()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Claim the jobs that are due at or before `now`.
    ///
    /// The claim is one immediate transaction: the due jobs are selected and their
    /// `next_run_at` is cleared, so a second scheduler cannot fire the same job while the
    /// first is still running it. A crash between the claim and the run leaves the job
    /// without a next run, which startup recovery repairs.
    pub async fn claim_due_automations(
        &self,
        now: &str,
        limit: usize,
    ) -> Result<Vec<AutomationRow>> {
        let pool = self.pool.clone();
        let now = now.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let tx = connection
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let ids: Vec<String> = {
                    let mut statement = tx
                        .prepare(
                            "SELECT id FROM automations WHERE enabled = 1 AND next_run_at IS NOT NULL AND next_run_at <= ?1 ORDER BY next_run_at ASC LIMIT ?2",
                        )
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                    let rows = statement
                        .query_map(
                            params![now, limit.clamp(1, 64) as i64],
                            |row| row.get::<_, String>(0),
                        )
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                    rows.collect::<std::result::Result<Vec<_>, _>>()
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?
                };
                let mut claimed = Vec::with_capacity(ids.len());
                for id in &ids {
                    tx.execute(
                        "UPDATE automations SET next_run_at = NULL WHERE id = ?1",
                        params![id],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                    let row = tx
                        .query_row(
                            &format!("SELECT {AUTOMATION_COLUMNS} FROM automations WHERE id = ?1"),
                            params![id],
                            automation_row,
                        )
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                    claimed.push(row);
                }
                tx.commit()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(claimed)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Record the start of a run.
    pub async fn insert_automation_run(&self, run: &AutomationRunRow) -> Result<()> {
        let pool = self.pool.clone();
        let run = run.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "INSERT INTO automation_runs(id, job_id, status, trigger, started_at, finished_at, duration_ms, output, error, silent) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                        params![
                            run.id,
                            run.job_id,
                            run.status,
                            run.trigger,
                            run.started_at,
                            run.finished_at,
                            run.duration_ms,
                            run.output,
                            run.error,
                            run.silent as i64,
                        ],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Record the outcome of a run.
    pub async fn update_automation_run(&self, run: &AutomationRunRow) -> Result<bool> {
        let pool = self.pool.clone();
        let run = run.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let changed = connection
                    .execute(
                        "UPDATE automation_runs SET status = ?2, finished_at = ?3, duration_ms = ?4, output = ?5, error = ?6 WHERE id = ?1",
                        params![
                            run.id,
                            run.status,
                            run.finished_at,
                            run.duration_ms,
                            run.output,
                            run.error,
                        ],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List the recorded runs of one job, newest first.
    pub async fn list_automation_runs(
        &self,
        job_id: &str,
        limit: usize,
    ) -> Result<Vec<AutomationRunRow>> {
        let pool = self.pool.clone();
        let job_id = job_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(&format!(
                        "SELECT {AUTOMATION_RUN_COLUMNS} FROM automation_runs WHERE job_id = ?1 ORDER BY started_at DESC, id DESC LIMIT ?2"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(
                        params![job_id, limit.clamp(1, 500) as i64],
                        automation_run_row,
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List every recorded run, newest first, across all jobs.
    pub async fn list_automation_runs_recent(&self, limit: usize) -> Result<Vec<AutomationRunRow>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(&format!(
                        "SELECT {AUTOMATION_RUN_COLUMNS} FROM automation_runs ORDER BY started_at DESC, id DESC LIMIT ?1"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![limit.clamp(1, 500) as i64], automation_run_row)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Take the receipt for one scheduled occurrence.
    ///
    /// The insert is idempotent on `(job_id, occurrence_at)`: taking a receipt that already
    /// exists returns the stored one instead of failing, so a retry after a crash does not
    /// create a second receipt for the same occurrence.
    pub async fn take_automation_receipt(
        &self,
        job_id: &str,
        occurrence_at: &str,
    ) -> Result<AutomationReceiptRow> {
        let pool = self.pool.clone();
        let job_id = job_id.to_string();
        let occurrence_at = occurrence_at.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let now = chrono::Utc::now().to_rfc3339();
                connection
                    .execute(
                        "INSERT OR IGNORE INTO automation_receipts(id, job_id, occurrence_at, status, created_at, updated_at) VALUES (?1, ?2, ?3, 'started', ?4, ?4)",
                        params![
                            format!("rcpt_{}", uuid::Uuid::new_v4().simple()),
                            job_id,
                            occurrence_at,
                            now
                        ],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                connection
                    .query_row(
                        "SELECT id, job_id, occurrence_at, status, created_at, updated_at FROM automation_receipts WHERE job_id = ?1 AND occurrence_at = ?2",
                        params![job_id, occurrence_at],
                        |row| {
                            Ok(AutomationReceiptRow {
                                id: row.get(0)?,
                                job_id: row.get(1)?,
                                occurrence_at: row.get(2)?,
                                status: row.get(3)?,
                                created_at: row.get(4)?,
                                updated_at: row.get(5)?,
                            })
                        },
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Mark a receipt complete.
    pub async fn complete_automation_receipt(&self, id: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let changed = connection
                    .execute(
                        "UPDATE automation_receipts SET status = 'completed', updated_at = ?2 WHERE id = ?1",
                        params![id, chrono::Utc::now().to_rfc3339()],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The receipt for one scheduled occurrence, if there is one.
    pub async fn get_automation_receipt(
        &self,
        job_id: &str,
        occurrence_at: &str,
    ) -> Result<Option<AutomationReceiptRow>> {
        let pool = self.pool.clone();
        let job_id = job_id.to_string();
        let occurrence_at = occurrence_at.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .query_row(
                        "SELECT id, job_id, occurrence_at, status, created_at, updated_at FROM automation_receipts WHERE job_id = ?1 AND occurrence_at = ?2",
                        params![job_id, occurrence_at],
                        |row| {
                            Ok(AutomationReceiptRow {
                                id: row.get(0)?,
                                job_id: row.get(1)?,
                                occurrence_at: row.get(2)?,
                                status: row.get(3)?,
                                created_at: row.get(4)?,
                                updated_at: row.get(5)?,
                            })
                        },
                    )
                    .optional()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }
}

#[async_trait]
impl AutomationRepository for Store {
    async fn insert_automation(&self, job: &AutomationRow) -> Result<()> {
        Store::insert_automation(self, job).await
    }

    async fn get_automation(&self, id: &str) -> Result<Option<AutomationRow>> {
        Store::get_automation(self, id).await
    }

    async fn list_automations(
        &self,
        owner: Option<&str>,
        include_disabled: bool,
        limit: usize,
    ) -> Result<Vec<AutomationRow>> {
        Store::list_automations(self, owner, include_disabled, limit).await
    }

    async fn update_automation(&self, job: &AutomationRow) -> Result<bool> {
        Store::update_automation(self, job).await
    }

    async fn delete_automation(&self, id: &str) -> Result<bool> {
        Store::delete_automation(self, id).await
    }

    async fn claim_due_automations(&self, now: &str, limit: usize) -> Result<Vec<AutomationRow>> {
        Store::claim_due_automations(self, now, limit).await
    }

    async fn insert_automation_run(&self, run: &AutomationRunRow) -> Result<()> {
        Store::insert_automation_run(self, run).await
    }

    async fn update_automation_run(&self, run: &AutomationRunRow) -> Result<bool> {
        Store::update_automation_run(self, run).await
    }

    async fn list_automation_runs(
        &self,
        job_id: &str,
        limit: usize,
    ) -> Result<Vec<AutomationRunRow>> {
        Store::list_automation_runs(self, job_id, limit).await
    }

    async fn list_automation_runs_recent(&self, limit: usize) -> Result<Vec<AutomationRunRow>> {
        Store::list_automation_runs_recent(self, limit).await
    }

    async fn take_automation_receipt(
        &self,
        job_id: &str,
        occurrence_at: &str,
    ) -> Result<AutomationReceiptRow> {
        Store::take_automation_receipt(self, job_id, occurrence_at).await
    }

    async fn complete_automation_receipt(&self, id: &str) -> Result<bool> {
        Store::complete_automation_receipt(self, id).await
    }

    async fn get_automation_receipt(
        &self,
        job_id: &str,
        occurrence_at: &str,
    ) -> Result<Option<AutomationReceiptRow>> {
        Store::get_automation_receipt(self, job_id, occurrence_at).await
    }
}

/// Convenience constructor mirroring the other storage helpers.
pub fn automation_service(store: Arc<crate::Store>) -> Arc<crate::Store> {
    store
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn job(id: &str, next_run_at: Option<&str>) -> AutomationRow {
        AutomationRow {
            id: id.to_string(),
            name: "job".into(),
            schedule_json: "{}".into(),
            payload_json: "{}".into(),
            session_target: "isolated".into(),
            thread_id: None,
            enabled: true,
            keep_after_run: false,
            tools: String::new(),
            model: None,
            delivery: "none".into(),
            delivery_url: None,
            owner_id: Some("owner-1".into()),
            state_json: "{}".into(),
            pacing_json: None,
            spec_json: None,
            next_run_at: next_run_at.map(|value| value.to_string()),
            last_run_at: None,
            last_status: None,
            consecutive_errors: 0,
            created_at: "2026-03-01T00:00:00Z".into(),
            updated_at: "2026-03-01T00:00:00Z".into(),
        }
    }

    #[tokio::test]
    async fn automations_round_trip_and_are_owner_scoped() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("automations.db")).unwrap();
        store.insert_automation(&job("auto_1", None)).await.unwrap();

        let stored = store.get_automation("auto_1").await.unwrap().unwrap();
        assert_eq!(stored.name, "job");
        assert!(stored.enabled);

        let visible = store
            .list_automations(Some("owner-1"), false, 10)
            .await
            .unwrap();
        assert_eq!(visible.len(), 1);

        let hidden = store
            .list_automations(Some("owner-2"), false, 10)
            .await
            .unwrap();
        assert!(hidden.is_empty());
    }

    #[tokio::test]
    async fn a_due_job_is_claimed_exactly_once() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("automations.db")).unwrap();
        store
            .insert_automation(&job("auto_1", Some("2026-03-01T00:00:00Z")))
            .await
            .unwrap();

        let claimed = store
            .claim_due_automations("2026-03-01T00:01:00Z", 10)
            .await
            .unwrap();
        assert_eq!(claimed.len(), 1);
        assert_eq!(claimed[0].id, "auto_1");

        // The claim cleared the next run, so a second tick does not fire it again.
        let again = store
            .claim_due_automations("2026-03-01T00:02:00Z", 10)
            .await
            .unwrap();
        assert!(again.is_empty());
    }

    #[tokio::test]
    async fn a_job_that_is_not_due_is_not_claimed() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("automations.db")).unwrap();
        store
            .insert_automation(&job("auto_1", Some("2026-03-01T09:00:00Z")))
            .await
            .unwrap();
        let claimed = store
            .claim_due_automations("2026-03-01T00:00:00Z", 10)
            .await
            .unwrap();
        assert!(claimed.is_empty());
    }

    #[tokio::test]
    async fn runs_are_recorded_and_listed_newest_first() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("automations.db")).unwrap();
        store.insert_automation(&job("auto_1", None)).await.unwrap();
        let run = AutomationRunRow {
            id: "run_1".into(),
            job_id: "auto_1".into(),
            status: "ok".into(),
            trigger: "scheduled".into(),
            started_at: "2026-03-01T00:00:00Z".into(),
            finished_at: None,
            duration_ms: None,
            output: None,
            error: None,
            silent: false,
        };
        store.insert_automation_run(&run).await.unwrap();
        let finished = AutomationRunRow {
            id: "run_1".into(),
            job_id: "auto_1".into(),
            status: "ok".into(),
            trigger: "scheduled".into(),
            started_at: "2026-03-01T00:00:00Z".into(),
            finished_at: Some("2026-03-01T00:00:02Z".into()),
            duration_ms: Some(2000),
            output: Some("done".into()),
            error: None,
            silent: false,
        };
        assert!(store.update_automation_run(&finished).await.unwrap());
        let runs = store.list_automation_runs("auto_1", 10).await.unwrap();
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].status, "ok");
        assert_eq!(runs[0].output.as_deref(), Some("done"));
    }

    #[tokio::test]
    async fn deleting_a_job_removes_its_runs() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("automations.db")).unwrap();
        store.insert_automation(&job("auto_1", None)).await.unwrap();
        store
            .insert_automation_run(&AutomationRunRow {
                id: "run_1".into(),
                job_id: "auto_1".into(),
                status: "ok".into(),
                trigger: "scheduled".into(),
                started_at: "2026-03-01T00:00:00Z".into(),
                finished_at: None,
                duration_ms: None,
                output: None,
                error: None,
                silent: false,
            })
            .await
            .unwrap();
        assert!(store.delete_automation("auto_1").await.unwrap());
        assert!(
            store
                .list_automation_runs("auto_1", 10)
                .await
                .unwrap()
                .is_empty()
        );
    }
}
