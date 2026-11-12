//! Cron job repositories over `brain_cron_job` and `brain_cron_job_run`.

use chrono::{DateTime, Utc};
use surrealdb::types::SurrealValue;
use uuid::Uuid;

use crate::shim::db::models::{CronJob, CronJobPatch, CronJobRun};
use crate::shim::db::repository::{encode_time, parse_time};
use crate::shim::db::store::{optional, value, BrainStore};

/// The engine row for one job (string timestamps; the model carries
/// `DateTime`s for the call sites).
#[derive(SurrealValue)]
struct CronJobRow {
    record_id: String,
    name: String,
    enabled: bool,
    prompt: String,
    cron_expr: String,
    timezone: String,
    deliver_to: Option<String>,
    deliver_api_key: Option<String>,
    provider: Option<String>,
    model: Option<String>,
    profile_name: String,
    last_run_at: Option<String>,
    next_run_at: String,
    created_at: String,
}

impl CronJobRow {
    fn into_model(self) -> CronJob {
        CronJob {
            id: Uuid::parse_str(&self.record_id).unwrap_or_else(|_| Uuid::new_v4()),
            name: self.name,
            enabled: self.enabled,
            prompt: self.prompt,
            cron_expr: self.cron_expr,
            timezone: self.timezone,
            deliver_to: self.deliver_to,
            deliver_api_key: self.deliver_api_key,
            provider: self.provider,
            model: self.model,
            profile_name: self.profile_name,
            last_run_at: self.last_run_at.as_deref().map(parse_time),
            next_run_at: parse_time(&self.next_run_at),
            created_at: parse_time(&self.created_at),
        }
    }
}

/// Cron job reads and writes over `brain_cron_job`.
pub struct CronJobRepository {
    pool: BrainStore,
}

impl CronJobRepository {
    pub fn new(pool: BrainStore) -> Self {
        Self { pool }
    }

    /// Insert a job row.
    pub async fn create(&self, job: &CronJob) -> Result<(), String> {
        self.pool
            .db()
            .query(
                "UPSERT type::record('brain_cron_job', $record_id) CONTENT \
                 { record_id: $record_id, name: $name, enabled: $enabled, \
                 prompt: $prompt, cron_expr: $cron_expr, timezone: $timezone, \
                 deliver_to: $deliver_to, deliver_api_key: $deliver_api_key, \
                 provider: $provider, model: $model, profile_name: $profile_name, \
                 last_run_at: $last_run_at, next_run_at: $next_run_at, \
                 created_at: $created_at };",
            )
            .bind(("record_id", value(job.id.to_string())))
            .bind(("name", value(job.name.clone())))
            .bind(("enabled", value(job.enabled)))
            .bind(("prompt", value(job.prompt.clone())))
            .bind(("cron_expr", value(job.cron_expr.clone())))
            .bind(("timezone", value(job.timezone.clone())))
            .bind(("deliver_to", optional(job.deliver_to.clone())))
            .bind(("deliver_api_key", optional(job.deliver_api_key.clone())))
            .bind(("provider", optional(job.provider.clone())))
            .bind(("model", optional(job.model.clone())))
            .bind(("profile_name", value(job.profile_name.clone())))
            .bind(("last_run_at", optional(job.last_run_at.map(encode_time))))
            .bind(("next_run_at", value(encode_time(job.next_run_at))))
            .bind(("created_at", value(encode_time(job.created_at))))
            .await
            .map_err(|e| format!("cron job create failed: {e}"))?
            .check()
            .map_err(|e| format!("cron job create failed: {e}"))?;
        Ok(())
    }

    /// Every job, oldest first.
    pub async fn list_all(&self) -> Result<Vec<CronJob>, String> {
        let mut response = self
            .pool
            .db()
            .query("SELECT * FROM brain_cron_job ORDER BY created_at ASC;")
            .await
            .map_err(|e| format!("cron job query failed: {e}"))?
            .check()
            .map_err(|e| format!("cron job query failed: {e}"))?;
        take_jobs(response)
    }

    /// One job by id, if present.
    pub async fn find_by_id(&self, id: Uuid) -> Result<Option<CronJob>, String> {
        let mut response = self
            .pool
            .db()
            .query("SELECT * FROM brain_cron_job WHERE record_id = $id LIMIT 1;")
            .bind(("id", value(id.to_string())))
            .await
            .map_err(|e| format!("cron job query failed: {e}"))?
            .check()
            .map_err(|e| format!("cron job query failed: {e}"))?;
        Ok(take_jobs(response)?.into_iter().next())
    }

    /// One job by exact name, if present.
    pub async fn find_by_name(&self, name: &str) -> Result<Option<CronJob>, String> {
        let mut response = self
            .pool
            .db()
            .query("SELECT * FROM brain_cron_job WHERE name = $name LIMIT 1;")
            .bind(("name", value(name.to_string())))
            .await
            .map_err(|e| format!("cron job query failed: {e}"))?
            .check()
            .map_err(|e| format!("cron job query failed: {e}"))?;
        Ok(take_jobs(response)?.into_iter().next())
    }

    /// Apply a patch to a job; `Some(None)` clears a field, `None` leaves
    /// it untouched. Unprovided fields are not written.
    pub async fn patch(&self, id: Uuid, patch: &CronJobPatch) -> Result<(), String> {
        let mut sets: Vec<String> = Vec::new();
        let mut builder = self.pool.db().query("");
        if let Some(value) = &patch.provider {
            sets.push("provider: $provider".to_string());
            builder = builder.bind(("provider", optional(value.clone())));
        }
        if let Some(value) = &patch.model {
            sets.push("model: $model".to_string());
            builder = builder.bind(("model", optional(value.clone())));
        }
        if let Some(value) = &patch.deliver_to {
            sets.push("deliver_to: $deliver_to".to_string());
            builder = builder.bind(("deliver_to", optional(value.clone())));
        }
        if let Some(value) = &patch.deliver_api_key {
            sets.push("deliver_api_key: $deliver_api_key".to_string());
            builder = builder.bind(("deliver_api_key", optional(value.clone())));
        }
        if let Some(prompt) = &patch.prompt {
            sets.push("prompt: $prompt".to_string());
            builder = builder.bind(("prompt", value(prompt.clone())));
        }
        if let Some(cron_expr) = &patch.cron_expr {
            sets.push("cron_expr: $cron_expr".to_string());
            builder = builder.bind(("cron_expr", value(cron_expr.clone())));
        }
        if let Some(timezone) = &patch.timezone {
            sets.push("timezone: $timezone".to_string());
            builder = builder.bind(("timezone", value(timezone.clone())));
        }
        if let Some(enabled) = patch.enabled {
            sets.push("enabled: $enabled".to_string());
            builder = builder.bind(("enabled", value(enabled)));
        }
        if sets.is_empty() {
            return Ok(());
        }
        sets.push("updated_at: $now".to_string());
        let sql = format!(
            "UPDATE type::record('brain_cron_job', $record_id) SET {};",
            sets.join(", ")
        );
        builder = builder.query(&sql);
        builder = builder.bind(("record_id", value(id.to_string())));
        builder = builder.bind(("now", value(now())));
        builder
            .await
            .map_err(|e| format!("cron job patch failed: {e}"))?
            .check()
            .map_err(|e| format!("cron job patch failed: {e}"))?;
        Ok(())
    }

    /// Enable the job and pull its next run to now: the scheduler picks it
    /// up within a tick.
    pub async fn trigger_now(&self, id: &str) -> Result<bool, String> {
        let mut response = self
            .pool
            .db()
            .query(
                "UPDATE brain_cron_job SET enabled = true, next_run_at = $now \
                 WHERE record_id = $id RETURN AFTER;",
            )
            .bind(("id", value(id.to_string())))
            .bind(("now", value(now())))
            .await
            .map_err(|e| format!("cron job trigger failed: {e}"))?
            .check()
            .map_err(|e| format!("cron job trigger failed: {e}"))?;
        let rows: Vec<CronJobRow> = response
            .take(0)
            .map_err(|e| format!("cron job decode failed: {e}"))?;
        Ok(!rows.is_empty())
    }

    /// Stamp a completed run's bookkeeping on the job.
    pub async fn mark_ran(&self, id: Uuid, last_run_at: DateTime<Utc>) -> Result<(), String> {
        self.pool
            .db()
            .query(
                "UPDATE brain_cron_job SET last_run_at = $last WHERE record_id = $id;",
            )
            .bind(("id", value(id.to_string())))
            .bind(("last", value(encode_time(last_run_at))))
            .await
            .map_err(|e| format!("cron job update failed: {e}"))?
            .check()
            .map_err(|e| format!("cron job update failed: {e}"))?;
        Ok(())
    }

    /// Delete a job.
    pub async fn delete(&self, id: Uuid) -> Result<(), String> {
        self.pool
            .db()
            .query("DELETE FROM brain_cron_job WHERE record_id = $id;")
            .bind(("id", value(id.to_string())))
            .await
            .map_err(|e| format!("cron job delete failed: {e}"))?
            .check()
            .map_err(|e| format!("cron job delete failed: {e}"))?;
        Ok(())
    }
}

/// Cron run history over `brain_cron_job_run`.
pub struct CronJobRunRepository {
    pool: BrainStore,
}

impl CronJobRunRepository {
    pub fn new(pool: BrainStore) -> Self {
        Self { pool }
    }

    /// Append one run record.
    pub async fn record(
        &self,
        job_id: Uuid,
        status: &str,
        detail: Option<&str>,
    ) -> Result<(), String> {
        self.pool
            .db()
            .query(
                "CREATE brain_cron_job_run CONTENT \
                 { job_id: $job_id, status: $status, detail: $detail, ran_at: $now };",
            )
            .bind(("job_id", value(job_id.to_string())))
            .bind(("status", value(status.to_string())))
            .bind(("detail", optional(detail.map(str::to_string))))
            .bind(("now", value(now())))
            .await
            .map_err(|e| format!("cron run record failed: {e}"))?
            .check()
            .map_err(|e| format!("cron run record failed: {e}"))?;
        Ok(())
    }

    /// The most recent runs, newest first.
    pub async fn list_recent(&self, limit: usize) -> Result<Vec<CronJobRun>, String> {
        let mut response = self
            .pool
            .db()
            .query(
                "SELECT job_id, status, detail, ran_at FROM brain_cron_job_run \
                 ORDER BY ran_at DESC LIMIT $limit;",
            )
            .bind(("limit", value(limit as u32)))
            .await
            .map_err(|e| format!("cron run query failed: {e}"))?
            .check()
            .map_err(|e| format!("cron run query failed: {e}"))?;
        let rows: Vec<CronJobRun> = response
            .take(0)
            .map_err(|e| format!("cron run decode failed: {e}"))?;
        Ok(rows)
    }
}

fn take_jobs(mut response: surrealdb::method::Query<'_, surrealdb::engine::any::Any>) -> Result<Vec<CronJob>, String> {
    let rows: Vec<CronJobRow> = response
        .take(0)
        .map_err(|e| format!("cron job decode failed: {e}"))?;
    Ok(rows.into_iter().map(CronJobRow::into_model).collect())
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}
