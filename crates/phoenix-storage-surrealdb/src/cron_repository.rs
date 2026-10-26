//! Owner-scoped SurrealDB persistence for the cron API and scheduler ledger.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use phoenix_core::{PhoenixError, Result, ThreadId};
use phoenix_storage::{CronJobRow, CronJobRunRow, CronJobUpdate, CronRepository, NewCronJob};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use surrealdb::types::{RecordId, SurrealValue};

use crate::{engine::value, SurrealEngine};

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct CronJobRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    name: String,
    expression: String,
    timezone: String,
    prompt: String,
    session_mode: String,
    thread_id: Option<String>,
    model_id: Option<String>,
    deliver_to: Option<String>,
    enabled: bool,
    next_run_at: Option<String>,
    last_run_at: Option<String>,
    last_status: Option<String>,
    last_error: Option<String>,
    run_count: i64,
    created_at: String,
    updated_at: String,
}

impl CronJobRecord {
    fn into_row(self) -> CronJobRow {
        CronJobRow {
            id: self.record_id,
            owner_id: Some(self.owner_id),
            name: self.name,
            expression: self.expression,
            timezone: self.timezone,
            prompt: self.prompt,
            session_mode: self.session_mode,
            thread_id: self.thread_id,
            model_id: self.model_id,
            deliver_to: self.deliver_to,
            enabled: self.enabled,
            next_run_at: self.next_run_at,
            last_run_at: self.last_run_at,
            last_status: self.last_status,
            last_error: self.last_error,
            run_count: self.run_count,
            created_at: self.created_at,
            updated_at: self.updated_at,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct CronRunRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    job_id: String,
    thread_id: Option<String>,
    run_id: Option<String>,
    status: String,
    error: Option<String>,
    started_at: String,
    ended_at: Option<String>,
}

impl CronRunRecord {
    fn into_row(self) -> CronJobRunRow {
        CronJobRunRow {
            id: self.record_id,
            job_id: self.job_id,
            thread_id: self.thread_id,
            run_id: self.run_id,
            status: self.status,
            error: self.error,
            started_at: self.started_at,
            ended_at: self.ended_at,
        }
    }
}

#[derive(Clone)]
pub struct SurrealCronRepository {
    engine: SurrealEngine,
    owner_id: String,
}

impl SurrealCronRepository {
    pub fn new(engine: SurrealEngine, owner_id: impl Into<String>) -> Self {
        Self {
            engine,
            owner_id: owner_id.into(),
        }
    }

    fn record_key(owner_id: &str, id: &str) -> String {
        // Length prefixes keep the mapping injective even when either component
        // contains punctuation used by a delimiter-based encoding.
        format!("{}:{owner_id}{}:{id}", owner_id.len(), id.len())
    }

    fn storage(error: impl std::fmt::Display) -> PhoenixError {
        PhoenixError::Storage(error.to_string())
    }

    async fn get_record(&self, id: &str) -> Result<Option<CronJobRecord>> {
        let rows: Vec<CronJobRecord> = self
            .engine
            .query_with(
                "SELECT * FROM cron_job WHERE owner_id = $owner AND record_id = $id LIMIT 1;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("id", value(id.to_owned())),
                ],
            )
            .await
            .map_err(Self::storage)?;
        Ok(rows.into_iter().next())
    }
}

#[async_trait]
impl CronRepository for SurrealCronRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn CronRepository> {
        Arc::new(Self::new(self.engine.clone(), owner_id))
    }

    async fn create_cron_job(&self, job: NewCronJob) -> Result<CronJobRow> {
        if job.name.trim().is_empty() {
            return Err(PhoenixError::Invalid("a scheduled job needs a name".into()));
        }
        if job.prompt.trim().is_empty() {
            return Err(PhoenixError::Invalid(
                "a scheduled job needs a prompt to run".into(),
            ));
        }
        let id = phoenix_core::EventId::new().to_string();
        let now = Utc::now().to_rfc3339();
        let record = CronJobRecord {
            id: RecordId::new("cron_job", Self::record_key(&self.owner_id, &id).as_str()),
            record_id: id,
            owner_id: self.owner_id.clone(),
            name: job.name.trim().to_owned(),
            expression: job.expression.trim().to_owned(),
            timezone: job.timezone.trim().to_owned(),
            prompt: job.prompt,
            session_mode: if job.session_mode.is_empty() {
                "new".into()
            } else {
                job.session_mode
            },
            thread_id: job.thread_id,
            model_id: job.model_id,
            deliver_to: job.deliver_to,
            enabled: true,
            next_run_at: job.next_run_at,
            last_run_at: None,
            last_status: None,
            last_error: None,
            run_count: 0,
            created_at: now.clone(),
            updated_at: now,
        };
        let created: Option<CronJobRecord> = self
            .engine
            .db()
            .create(record.id.clone())
            .content(record)
            .await
            .map_err(Self::storage)?;
        created.map(CronJobRecord::into_row).ok_or_else(|| {
            PhoenixError::Storage("SurrealDB did not return the created cron job".into())
        })
    }

    async fn list_cron_jobs(&self, limit: usize) -> Result<Vec<CronJobRow>> {
        let records: Vec<CronJobRecord> = self.engine.query_with(
            "SELECT * FROM cron_job WHERE owner_id = $owner ORDER BY created_at ASC, record_id ASC LIMIT $limit;",
            vec![("owner", value(self.owner_id.clone())), ("limit", value(limit.clamp(1, 500) as i64))],
        ).await.map_err(Self::storage)?;
        Ok(records.into_iter().map(CronJobRecord::into_row).collect())
    }

    async fn get_cron_job(&self, id: &str) -> Result<Option<CronJobRow>> {
        Ok(self.get_record(id).await?.map(CronJobRecord::into_row))
    }

    async fn update_cron_job(&self, id: &str, update: CronJobUpdate) -> Result<CronJobRow> {
        let mut record = self
            .get_record(id)
            .await?
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "cron job",
                id: id.to_owned(),
            })?;
        if let Some(value) = update.name {
            record.name = value;
        }
        if let Some(value) = update.expression {
            record.expression = value;
        }
        if let Some(value) = update.timezone {
            record.timezone = value;
        }
        if let Some(value) = update.prompt {
            record.prompt = value;
        }
        if let Some(value) = update.session_mode {
            record.session_mode = value;
        }
        if let Some(value) = update.model_id {
            record.model_id = Some(value);
        }
        if let Some(value) = update.deliver_to {
            record.deliver_to = Some(value);
        }
        if let Some(value) = update.enabled {
            record.enabled = value;
        }
        if let Some(value) = update.next_run_at {
            record.next_run_at = value;
        }
        record.updated_at = Utc::now().to_rfc3339();
        let key = record.id.clone();
        let updated: Option<CronJobRecord> = self
            .engine
            .db()
            .update(key)
            .content(record)
            .await
            .map_err(Self::storage)?;
        updated
            .map(CronJobRecord::into_row)
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "cron job",
                id: id.to_owned(),
            })
    }

    async fn delete_cron_job(&self, id: &str) -> Result<bool> {
        let Some(record) = self.get_record(id).await? else {
            return Ok(false);
        };
        let deleted: Vec<CronJobRecord> = self
            .engine
            .query_with_at(
                "BEGIN TRANSACTION; \
                 DELETE cron_job_run WHERE owner_id = $owner AND job_id = $id; \
                 LET $deleted = (DELETE cron_job WHERE id = $job_record_id AND owner_id = $owner RETURN BEFORE); \
                 RETURN $deleted; \
                 COMMIT TRANSACTION;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("id", value(id.to_owned())),
                    ("job_record_id", value(record.id)),
                ],
                3,
            )
            .await
            .map_err(Self::storage)?;
        Ok(!deleted.is_empty())
    }

    async fn due_cron_jobs(&self, now: DateTime<Utc>, limit: usize) -> Result<Vec<CronJobRow>> {
        let records: Vec<CronJobRecord> = self.engine.query_with(
            "SELECT * FROM cron_job WHERE owner_id = $owner AND enabled = true AND next_run_at != NONE AND next_run_at <= $now ORDER BY next_run_at ASC LIMIT $limit;",
            vec![("owner", value(self.owner_id.clone())), ("now", value(now.to_rfc3339())), ("limit", value(limit.clamp(1, 500) as i64))],
        ).await.map_err(Self::storage)?;
        Ok(records.into_iter().map(CronJobRecord::into_row).collect())
    }

    async fn record_cron_run(
        &self,
        job_id: &str,
        thread_id: Option<ThreadId>,
        run_id: Option<String>,
        status: &str,
        error: Option<&str>,
        next_run_at: Option<String>,
    ) -> Result<CronJobRunRow> {
        let mut job = self
            .get_record(job_id)
            .await?
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "cron job",
                id: job_id.to_owned(),
            })?;
        let id = phoenix_core::EventId::new().to_string();
        let now = Utc::now().to_rfc3339();
        let record = CronRunRecord {
            id: RecordId::new(
                "cron_job_run",
                Self::record_key(&self.owner_id, &id).as_str(),
            ),
            record_id: id,
            owner_id: self.owner_id.clone(),
            job_id: job_id.to_owned(),
            thread_id: thread_id.map(|value| value.to_string()),
            run_id,
            status: status.to_owned(),
            error: error.map(str::to_owned),
            started_at: now.clone(),
            ended_at: Some(now.clone()),
        };
        job.last_run_at = Some(now.clone());
        job.last_status = Some(status.to_owned());
        job.last_error = error.map(str::to_owned);
        job.run_count += 1;
        job.next_run_at = next_run_at;
        job.updated_at = now;
        let created: Vec<CronRunRecord> = self
            .engine
            .query_with_at(
                "BEGIN TRANSACTION; \
                 LET $updated = (UPDATE cron_job SET last_run_at = $last_run_at, last_status = $last_status, \
                     last_error = $last_error, run_count = run_count + 1, next_run_at = $next_run_at, \
                     updated_at = $last_run_at \
                     WHERE id = $job_record_id AND owner_id = $owner AND record_id = $job_id RETURN AFTER); \
                 LET $created = IF array::len($updated) > 0 { \
                     CREATE $run_record_id CONTENT $run_record RETURN AFTER \
                 } ELSE { [] }; \
                 RETURN $created; \
                 COMMIT TRANSACTION;",
                vec![
                    ("run_record_id", value(record.id.clone())),
                    ("run_record", value(record)),
                    ("last_run_at", value(job.updated_at)),
                    ("last_status", value(status.to_owned())),
                    ("last_error", crate::engine::optional(error.map(str::to_owned))),
                    ("next_run_at", crate::engine::optional(job.next_run_at)),
                    ("job_record_id", value(job.id)),
                    ("job_id", value(job_id.to_owned())),
                    ("owner", value(self.owner_id.clone())),
                ],
                3,
            )
            .await
            .map_err(Self::storage)?;
        created
            .into_iter()
            .next()
            .map(CronRunRecord::into_row)
            .ok_or_else(|| {
                PhoenixError::Storage("SurrealDB did not return the created cron run".into())
            })
    }

    async fn list_cron_runs(&self, job_id: &str, limit: usize) -> Result<Vec<CronJobRunRow>> {
        if self.get_record(job_id).await?.is_none() {
            return Ok(Vec::new());
        }
        let records: Vec<CronRunRecord> = self.engine.query_with(
            "SELECT * FROM cron_job_run WHERE owner_id = $owner AND job_id = $job ORDER BY started_at DESC, record_id DESC LIMIT $limit;",
            vec![("owner", value(self.owner_id.clone())), ("job", value(job_id.to_owned())), ("limit", value(limit.clamp(1, 500) as i64))],
        ).await.map_err(Self::storage)?;
        Ok(records.into_iter().map(CronRunRecord::into_row).collect())
    }
}
