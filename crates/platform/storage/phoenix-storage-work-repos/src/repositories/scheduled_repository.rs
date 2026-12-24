use crate::{
    ClaimedOccurrence, JobState, NewScheduledJob, ScheduledJob, ScheduledJobPage,
    ScheduledJobRepository, ScheduledRun,
};
use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};
use surrealdb::types::{Datetime, RecordId, SurrealValue};

use crate::engine::{value, SurrealEngine};

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct ScheduledJobRecord {
    id: RecordId,
    record_id: String,
    name: String,
    prompt: String,
    schedule: String,
    schedule_kind: String,
    schedule_interval_seconds: Option<i64>,
    schedule_instant: Option<Datetime>,
    schedule_cron: Option<String>,
    next_run_at: Datetime,
    last_run_at: Option<Datetime>,
    last_status: Option<String>,
    state: String,
    model: Option<String>,
    provider: Option<String>,
    workdir: Option<String>,
    context_from: Option<String>,
    owner_id: Option<String>,
    created_at: Datetime,
    updated_at: Datetime,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct ScheduledRunRecord {
    id: RecordId,
    record_id: String,
    job_id: RecordId,
    scheduled_instant: Datetime,
    started_at: Datetime,
    finished_at: Option<Datetime>,
    status: String,
    run_id: Option<String>,
    detail: Option<String>,
}

/// The definition values one atomic scheduled-job update writes. Cloned per
/// transaction attempt, so every field is owned.
#[derive(Clone)]
struct ScheduledJobDefinition {
    job_key: RecordId,
    owner_id: Option<String>,
    name: String,
    prompt: String,
    schedule: String,
    schedule_kind: String,
    schedule_interval_seconds: Option<i64>,
    schedule_instant: Option<Datetime>,
    schedule_cron: Option<String>,
    next_run_at: Datetime,
    model: Option<String>,
    provider: Option<String>,
    workdir: Option<String>,
    context_from: Option<String>,
    state: Option<String>,
}

fn query_error(error: impl std::fmt::Display) -> crate::SurrealError {
    crate::SurrealError::Query(error.to_string())
}

impl ScheduledJobDefinition {
    fn build(
        id: &str,
        job: &NewScheduledJob,
        state: Option<JobState>,
        owner_id: Option<String>,
    ) -> Result<Self> {
        Ok(Self {
            job_key: SurrealScheduledJobRepository::id("scheduled_job", id),
            owner_id,
            name: job.name.clone(),
            prompt: job.prompt.clone(),
            schedule: job.schedule.clone(),
            schedule_kind: job.schedule_kind.clone(),
            schedule_interval_seconds: job.schedule_interval_seconds,
            schedule_instant: job
                .schedule_instant
                .as_deref()
                .map(|raw| SurrealScheduledJobRepository::timestamp(raw, "schedule instant"))
                .transpose()?,
            schedule_cron: job.schedule_cron.clone(),
            next_run_at: SurrealScheduledJobRepository::timestamp(&job.next_run_at, "next run")?,
            model: job.model.clone(),
            provider: job.provider.clone(),
            workdir: job.workdir.clone(),
            context_from: job.context_from.clone(),
            state: state.map(|state| state.as_str().to_owned()),
        })
    }

    async fn apply(
        self,
        transaction: &mut surrealdb::method::Transaction<surrealdb::engine::any::Any>,
    ) -> std::result::Result<Option<ScheduledJobRecord>, crate::SurrealError> {
        let mut response = transaction
            .query("SELECT * FROM $id;")
            .bind(("id", value(self.job_key.clone())))
            .await
            .map_err(query_error)?
            .check()
            .map_err(query_error)?;
        let jobs: Vec<ScheduledJobRecord> = response.take(0).map_err(query_error)?;
        let Some(existing) = jobs.into_iter().next() else {
            return Ok(None);
        };
        if self
            .owner_id
            .as_ref()
            .is_some_and(|owner| existing.owner_id.as_deref() != Some(owner))
        {
            return Ok(None);
        }
        let mut statement = String::from(
            "UPDATE $id SET name = $name, prompt = $prompt, \
             schedule = $schedule, schedule_kind = $kind, \
             schedule_interval_seconds = $interval, \
             schedule_instant = $instant, schedule_cron = $cron, \
             next_run_at = $next, model = $model, provider = $provider, \
             workdir = $workdir, context_from = $context, \
             updated_at = time::now()",
        );
        if self.state.is_some() {
            statement.push_str(", state = $state");
        }
        if self.owner_id.is_some() {
            statement.push_str(" WHERE owner_id = $owner");
        }
        statement.push_str(" RETURN AFTER;");
        let mut query = transaction
            .query(statement)
            .bind(("id", value(self.job_key)))
            .bind(("name", value(self.name)))
            .bind(("prompt", value(self.prompt)))
            .bind(("schedule", value(self.schedule)))
            .bind(("kind", value(self.schedule_kind)))
            .bind((
                "interval",
                crate::engine::optional(self.schedule_interval_seconds),
            ))
            .bind(("instant", crate::engine::optional(self.schedule_instant)))
            .bind(("cron", crate::engine::optional(self.schedule_cron)))
            .bind(("next", value(self.next_run_at)))
            .bind(("model", crate::engine::optional(self.model)))
            .bind(("provider", crate::engine::optional(self.provider)))
            .bind(("workdir", crate::engine::optional(self.workdir)))
            .bind(("context", crate::engine::optional(self.context_from)));
        if let Some(state) = self.state {
            query = query.bind(("state", value(state)));
        }
        if let Some(owner) = self.owner_id {
            query = query.bind(("owner", value(owner)));
        }
        let mut response = query
            .await
            .map_err(query_error)?
            .check()
            .map_err(query_error)?;
        let rows: Vec<ScheduledJobRecord> = response.take(0).map_err(query_error)?;
        Ok(rows.into_iter().next())
    }
}

#[derive(Clone)]
pub struct SurrealScheduledJobRepository {
    engine: SurrealEngine,
    owner_id: Option<String>,
}

impl SurrealScheduledJobRepository {
    pub fn new(engine: SurrealEngine) -> Self {
        Self {
            engine,
            owner_id: None,
        }
    }

    fn error(error: impl std::fmt::Display) -> PhoenixError {
        PhoenixError::Storage(error.to_string())
    }

    fn id(table: &str, key: &str) -> RecordId {
        RecordId::new(table, key)
    }

    /// Opaque keyset cursor: the ordering tuple `(created_at, record_id)` of the
    /// last row of a page, joined by a unit separator that cannot appear in a
    /// record id or an RFC 3339 timestamp.
    const CURSOR_SEPARATOR: char = '\u{1f}';

    // The plain list carries the page bound into SQL too, so no caller can
    // read the whole table through it. The owner variant is ordered exactly
    // like the 0108 `scheduled_job_owner_created` index.
    const LIST_SCHEDULED_JOBS_BY_OWNER_STATEMENT: &str =
        "SELECT * FROM scheduled_job WHERE owner_id = $owner \
         ORDER BY created_at DESC, record_id DESC LIMIT $limit START $offset;";
    const LIST_SCHEDULED_JOBS_STATEMENT: &str =
        "SELECT * FROM scheduled_job ORDER BY created_at DESC, record_id DESC \
         LIMIT $limit START $offset;";

    fn page_cursor(created_at: &Datetime, record_id: &str) -> String {
        format!("{created_at}{}{record_id}", Self::CURSOR_SEPARATOR)
    }

    fn parse_page_cursor(raw: &str) -> Result<(Datetime, String)> {
        let (created_at, record_id) = raw
            .split_once(Self::CURSOR_SEPARATOR)
            .ok_or_else(|| PhoenixError::Invalid("invalid scheduled-job cursor".to_owned()))?;
        let created_at = created_at.parse::<Datetime>().map_err(|error| {
            PhoenixError::Invalid(format!("invalid scheduled-job cursor timestamp: {error}"))
        })?;
        Ok((created_at, record_id.to_owned()))
    }

    /// Set-based stale-run sweep.
    ///
    /// `statements` counts the statements issued on the transaction, so a test
    /// can pin the loop-free shape: two statements regardless of how many runs
    /// are interrupted.
    async fn sweep_stale_runs(
        &self,
        older_than: &str,
        detail: &str,
        statements: Arc<AtomicU64>,
    ) -> Result<usize> {
        let cutoff = Self::timestamp(older_than, "stale-run cutoff")?;
        let detail = detail.chars().take(2048).collect::<String>();
        let now = Datetime::now();
        let owner_id = self.owner_id.clone();
        self.engine
            .transaction_with_retry(move || {
                let cutoff = cutoff.clone();
                let detail = detail.clone();
                let now = now.clone();
                let owner_id = owner_id.clone();
                let statements = statements.clone();
                move |transaction| {
                    Box::pin(async move {
                        // One set-based UPDATE replaces the scan-then-update-per-row
                        // loop: the number of statements no longer grows with the
                        // number of stale runs, and the whole sweep is atomic.
                        let mut statement = String::from(
                            "UPDATE scheduled_run SET finished_at = $now, status = 'interrupted', \
                             detail = $detail WHERE status = 'running' AND started_at <= $cutoff",
                        );
                        let mut bindings = vec![
                            ("now", value(now.clone())),
                            ("detail", value(detail.clone())),
                            ("cutoff", value(cutoff.clone())),
                        ];
                        if let Some(owner_id) = &owner_id {
                            statement.push_str(" AND job_id.owner_id = $owner");
                            bindings.push(("owner", value(owner_id.clone())));
                        }
                        statement.push_str(" RETURN AFTER;");
                        let mut query = transaction.query(&statement);
                        for (key, binding) in bindings {
                            query = query.bind((key, binding));
                        }
                        statements.fetch_add(1, Ordering::Relaxed);
                        let mut response = query
                            .await
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?
                            .check()
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                        let interrupted: Vec<ScheduledRunRecord> = response
                            .take(0)
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                        if interrupted.is_empty() {
                            return Ok(0usize);
                        }
                        let mut job_ids: Vec<RecordId> = Vec::new();
                        for run in &interrupted {
                            if !job_ids.contains(&run.job_id) {
                                job_ids.push(run.job_id.clone());
                            }
                        }
                        statements.fetch_add(1, Ordering::Relaxed);
                        transaction
                            .query(
                                "UPDATE scheduled_job SET last_run_at = $now, \
                                 last_status = 'interrupted', updated_at = $now \
                                 WHERE id IN $jobs;",
                            )
                            .bind(("jobs", value(job_ids)))
                            .bind(("now", value(now)))
                            .await
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?
                            .check()
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                        Ok(interrupted.len())
                    })
                }
            })
            .await
            .map_err(Self::error)
    }

    fn timestamp(raw: &str, field: &str) -> Result<Datetime> {
        raw.parse::<Datetime>().map_err(|error| {
            PhoenixError::Invalid(format!("invalid scheduled-job {field} timestamp: {error}"))
        })
    }

    fn job_record(job: &NewScheduledJob, now: Datetime) -> Result<ScheduledJobRecord> {
        Ok(ScheduledJobRecord {
            id: Self::id("scheduled_job", &job.id),
            record_id: job.id.clone(),
            name: job.name.clone(),
            prompt: job.prompt.clone(),
            schedule: job.schedule.clone(),
            schedule_kind: job.schedule_kind.clone(),
            schedule_interval_seconds: job.schedule_interval_seconds,
            schedule_instant: job
                .schedule_instant
                .as_deref()
                .map(|raw| Self::timestamp(raw, "schedule instant"))
                .transpose()?,
            schedule_cron: job.schedule_cron.clone(),
            next_run_at: Self::timestamp(&job.next_run_at, "next run")?,
            last_run_at: None,
            last_status: None,
            state: JobState::Active.as_str().to_string(),
            model: job.model.clone(),
            provider: job.provider.clone(),
            workdir: job.workdir.clone(),
            context_from: job.context_from.clone(),
            owner_id: job.owner_id.clone(),
            created_at: now,
            updated_at: now,
        })
    }

    fn job_row(record: ScheduledJobRecord) -> ScheduledJob {
        ScheduledJob {
            id: record.record_id,
            name: record.name,
            prompt: record.prompt,
            schedule: record.schedule,
            schedule_kind: record.schedule_kind,
            schedule_interval_seconds: record.schedule_interval_seconds,
            schedule_instant: record.schedule_instant.map(|time| time.to_string()),
            schedule_cron: record.schedule_cron,
            next_run_at: record.next_run_at.to_string(),
            last_run_at: record.last_run_at.map(|time| time.to_string()),
            last_status: record.last_status,
            state: JobState::parse(&record.state),
            model: record.model,
            provider: record.provider,
            workdir: record.workdir,
            context_from: record.context_from,
            owner_id: record.owner_id,
            created_at: record.created_at.to_string(),
            updated_at: record.updated_at.to_string(),
        }
    }

    fn run_id(job_id: &str, instant: &str) -> String {
        let mut digest = Sha256::new();
        digest.update(job_id.as_bytes());
        digest.update([0]);
        digest.update(instant.as_bytes());
        format!("scheduled_{}", hex::encode(digest.finalize()))
    }
}

#[async_trait]
impl ScheduledJobRepository for SurrealScheduledJobRepository {
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn ScheduledJobRepository> {
        std::sync::Arc::new(Self {
            engine: self.engine.clone(),
            owner_id: Some(owner_id.to_owned()),
        })
    }

    async fn create_scheduled_job(&self, job: &NewScheduledJob) -> Result<()> {
        let mut job = job.clone();
        if let Some(owner_id) = &self.owner_id {
            if job
                .owner_id
                .as_deref()
                .is_some_and(|provided| provided != owner_id)
            {
                return Err(PhoenixError::Invalid(
                    "scheduled-job owner does not match the repository scope".into(),
                ));
            }
            job.owner_id = Some(owner_id.clone());
        }
        let record = Self::job_record(&job, Datetime::now())?;
        self.engine
            .db()
            .create::<Option<ScheduledJobRecord>>(record.id.clone())
            .content(record)
            .await
            .map_err(Self::error)?;
        Ok(())
    }

    async fn list_scheduled_jobs(&self, limit: usize, offset: usize) -> Result<Vec<ScheduledJob>> {
        let (limit, offset) = crate::page_bounds(limit, offset);
        let mut bindings = vec![("limit", value(limit)), ("offset", value(offset))];
        let statement = match &self.owner_id {
            Some(owner_id) => {
                bindings.push(("owner", value(owner_id.clone())));
                Self::LIST_SCHEDULED_JOBS_BY_OWNER_STATEMENT
            }
            None => Self::LIST_SCHEDULED_JOBS_STATEMENT,
        };
        let rows = self
            .engine
            .query_with::<ScheduledJobRecord>(statement, bindings)
            .await
            .map_err(Self::error)?;
        Ok(rows.into_iter().map(Self::job_row).collect())
    }

    async fn list_scheduled_jobs_page(
        &self,
        cursor: Option<&str>,
        limit: usize,
        state: Option<&str>,
    ) -> Result<ScheduledJobPage> {
        let limit = limit.clamp(1, 500);
        // One row past the page tells us whether a next page exists without a
        // second count query over the whole table.
        let fetch = limit.saturating_add(1);
        let mut filters: Vec<&str> = Vec::new();
        let mut bindings = vec![("limit", value(fetch as i64))];
        if let Some(owner_id) = &self.owner_id {
            filters.push("owner_id = $owner");
            bindings.push(("owner", value(owner_id.clone())));
        }
        if let Some(state) = state {
            filters.push("state = $state");
            bindings.push(("state", value(state.to_owned())));
        }
        if let Some(cursor) = cursor {
            let (created_at, record_id) = Self::parse_page_cursor(cursor)?;
            // Same ordering tuple as ORDER BY: strictly after the cursor row.
            filters.push(
                "(created_at < $cursor_created OR \
                 (created_at = $cursor_created AND record_id < $cursor_id))",
            );
            bindings.push(("cursor_created", value(created_at)));
            bindings.push(("cursor_id", value(record_id)));
        }
        let where_clause = if filters.is_empty() {
            String::new()
        } else {
            format!(" WHERE {}", filters.join(" AND "))
        };
        let statement = format!(
            "SELECT * FROM scheduled_job{where_clause} \
             ORDER BY created_at DESC, record_id DESC LIMIT $limit;"
        );
        let mut rows = self
            .engine
            .query_with::<ScheduledJobRecord>(&statement, bindings)
            .await
            .map_err(Self::error)?;
        let next_cursor = if rows.len() > limit {
            rows.truncate(limit);
            rows.last()
                .map(|row| Self::page_cursor(&row.created_at, &row.record_id))
        } else {
            None
        };
        Ok(ScheduledJobPage {
            jobs: rows.into_iter().map(Self::job_row).collect(),
            next_cursor,
        })
    }

    async fn get_scheduled_job(&self, id: &str) -> Result<Option<ScheduledJob>> {
        let rows = match &self.owner_id {
            Some(owner_id) => {
                self.engine
                    .query_with::<ScheduledJobRecord>(
                        "SELECT * FROM scheduled_job WHERE record_id = $id AND owner_id = $owner LIMIT 1;",
                        vec![("id", value(id)), ("owner", value(owner_id.clone()))],
                    )
                    .await
            }
            None => {
                self.engine
                    .query_with::<ScheduledJobRecord>(
                        "SELECT * FROM scheduled_job WHERE record_id = $id LIMIT 1;",
                        vec![("id", value(id))],
                    )
                    .await
            }
        }
        .map_err(Self::error)?;
        Ok(rows.into_iter().next().map(Self::job_row))
    }

    async fn set_scheduled_job_state(&self, id: &str, state: JobState) -> Result<()> {
        let (statement, bindings) = match &self.owner_id {
            Some(owner_id) => (
                "UPDATE $id SET state = $state, updated_at = time::now() WHERE owner_id = $owner RETURN AFTER;",
                vec![
                    ("id", value(Self::id("scheduled_job", id))),
                    ("state", value(state.as_str())),
                    ("owner", value(owner_id.clone())),
                ],
            ),
            None => (
                "UPDATE $id SET state = $state, updated_at = time::now() RETURN AFTER;",
                vec![
                    ("id", value(Self::id("scheduled_job", id))),
                    ("state", value(state.as_str())),
                ],
            ),
        };
        let updated = self
            .engine
            .query_with::<ScheduledJobRecord>(statement, bindings)
            .await
            .map_err(Self::error)?;
        if updated.is_empty() {
            return Err(PhoenixError::NotFound {
                entity: "scheduled job",
                id: id.to_owned(),
            });
        }
        Ok(())
    }

    async fn update_scheduled_job(
        &self,
        id: &str,
        job: &NewScheduledJob,
        state: Option<JobState>,
    ) -> Result<Option<ScheduledJob>> {
        let definition = ScheduledJobDefinition::build(id, job, state, self.owner_id.clone())?;
        let outcome = self
            .engine
            .transaction_with_retry(move || {
                let definition = definition.clone();
                move |transaction| {
                    let definition = definition.clone();
                    Box::pin(async move { definition.apply(transaction).await })
                }
            })
            .await
            .map_err(Self::error)?;
        Ok(outcome.map(Self::job_row))
    }

    async fn queue_scheduled_job_now(&self, id: &str, now: &str) -> Result<bool> {
        if self.owner_id.is_some() && self.get_scheduled_job(id).await?.is_none() {
            return Ok(false);
        }
        let now = Self::timestamp(now, "manual trigger")?;
        let job_key = Self::id("scheduled_job", id);
        let owner_id = self.owner_id.clone();
        self.engine
            .transaction_with_retry(move || {
                let job_key = job_key.clone();
                let owner_id = owner_id.clone();
                move |transaction| {
                    Box::pin(async move {
                        let mut response = transaction
                            .query("SELECT * FROM $id;")
                            .bind(("id", value(job_key.clone())))
                            .await
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?
                            .check()
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                        let jobs: Vec<ScheduledJobRecord> = response
                            .take(0)
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                        let Some(job) = jobs.into_iter().next() else {
                            return Ok(false);
                        };
                        if job.state != JobState::Active.as_str()
                            || owner_id
                                .as_ref()
                                .is_some_and(|owner| job.owner_id.as_deref() != Some(owner))
                        {
                            return Ok(false);
                        }

                        let mut response = transaction
                            .query(
                                "SELECT * FROM scheduled_run WHERE job_id = $id \
                             AND status = 'running' LIMIT 1;",
                            )
                            .bind(("id", value(job_key.clone())))
                            .await
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?
                            .check()
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                        let active_runs: Vec<ScheduledRunRecord> = response
                            .take(0)
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                        if !active_runs.is_empty() {
                            return Ok(false);
                        }

                        let statement = if owner_id.is_some() {
                            "UPDATE $id SET next_run_at = $now, updated_at = $now \
                         WHERE state = 'active' AND owner_id = $owner RETURN AFTER;"
                        } else {
                            "UPDATE $id SET next_run_at = $now, updated_at = $now \
                         WHERE state = 'active' RETURN AFTER;"
                        };
                        let mut query = transaction
                            .query(statement)
                            .bind(("id", value(job_key)))
                            .bind(("now", value(now)));
                        if let Some(owner) = owner_id {
                            query = query.bind(("owner", value(owner)));
                        }
                        let mut response = query
                            .await
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?
                            .check()
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                        let updated: Vec<ScheduledJobRecord> = response
                            .take(0)
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                        Ok(!updated.is_empty())
                    })
                }
            })
            .await
            .map_err(Self::error)
    }

    async fn remove_scheduled_job(&self, id: &str) -> Result<bool> {
        let (statement, bindings) = match &self.owner_id {
            Some(owner_id) => (
                "DELETE $id WHERE owner_id = $owner RETURN BEFORE;",
                vec![
                    ("id", value(Self::id("scheduled_job", id))),
                    ("owner", value(owner_id.clone())),
                ],
            ),
            None => (
                "DELETE $id RETURN BEFORE;",
                vec![("id", value(Self::id("scheduled_job", id)))],
            ),
        };
        self.engine
            .query_with::<ScheduledJobRecord>(statement, bindings)
            .await
            .map_err(Self::error)
            .map(|rows| !rows.is_empty())
    }

    async fn claim_due_occurrence(
        &self,
        job_id: &str,
        now: &str,
        next_run_at: Option<&str>,
    ) -> Result<Option<ClaimedOccurrence>> {
        if self.owner_id.is_some() && self.get_scheduled_job(job_id).await?.is_none() {
            return Ok(None);
        }
        let now = Self::timestamp(now, "claim")?;
        let next_run_at = next_run_at
            .map(|raw| Self::timestamp(raw, "next run"))
            .transpose()?;
        let job_key = Self::id("scheduled_job", job_id);
        let run_job_key = job_key.clone();
        let job_record_id = job_id.to_string();

        self.engine
            .transaction_with_retry(move || {
                let job_key = job_key.clone();
                let run_job_key = run_job_key.clone();
                let job_record_id = job_record_id.clone();
                move |transaction| {
                    Box::pin(async move {
                        let mut response = transaction
                            .query("SELECT * FROM $id;")
                            .bind(("id", value(job_key.clone())))
                            .await
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?
                            .check()
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                        let jobs: Vec<ScheduledJobRecord> = response
                            .take(0)
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                        let Some(job) = jobs.into_iter().next() else {
                            return Ok(None);
                        };
                        if job.state != JobState::Active.as_str() || job.next_run_at > now {
                            return Ok(None);
                        }
                        let instant = job.next_run_at.clone();
                        let run_record_id = Self::run_id(&job_record_id, &instant.to_string());
                        let run_key = Self::id("scheduled_run", &run_record_id);
                        let mut response = transaction
                            .query(
                                "UPDATE $id SET next_run_at = $next, state = $state, \
                             updated_at = $now WHERE state = 'active' AND next_run_at <= $now \
                             RETURN BEFORE;",
                            )
                            .bind((
                                "next",
                                value(next_run_at.clone().unwrap_or_else(|| now.clone())),
                            ))
                            .bind((
                                "state",
                                value(if next_run_at.is_some() {
                                    JobState::Active.as_str()
                                } else {
                                    JobState::Completed.as_str()
                                }),
                            ))
                            .bind(("now", value(now.clone())))
                            .bind(("id", value(job_key.clone())))
                            .await
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?
                            .check()
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                        let claimed: Vec<ScheduledJobRecord> = response
                            .take(0)
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                        let Some(before) = claimed.into_iter().next() else {
                            return Ok(None);
                        };
                        let run = ScheduledRunRecord {
                            id: run_key.clone(),
                            record_id: run_record_id,
                            job_id: run_job_key,
                            scheduled_instant: instant.clone(),
                            started_at: now,
                            finished_at: None,
                            status: "running".to_string(),
                            run_id: None,
                            detail: None,
                        };
                        transaction
                            .query("CREATE $id CONTENT $run;")
                            .bind(("id", value(run_key)))
                            .bind(("run", value(run)))
                            .await
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?
                            .check()
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                        Ok(Some(ClaimedOccurrence {
                            job: Self::job_row(before),
                            instant: instant.to_string(),
                            next_run_at: next_run_at.map(|time| time.to_string()),
                        }))
                    })
                }
            })
            .await
            .map_err(Self::error)
    }

    async fn finish_scheduled_run(
        &self,
        job_id: &str,
        instant: &str,
        status: &str,
        run_id: Option<&str>,
        detail: Option<&str>,
    ) -> Result<()> {
        if self.owner_id.is_some() && self.get_scheduled_job(job_id).await?.is_none() {
            return Err(PhoenixError::Invalid(
                "scheduled job is outside the repository owner scope".into(),
            ));
        }
        let instant = Self::timestamp(instant, "occurrence")?;
        let now = Datetime::now();
        let run_key = Self::id("scheduled_run", &Self::run_id(job_id, &instant.to_string()));
        let job_key = Self::id("scheduled_job", job_id);
        let status = status.to_string();
        let run_id = run_id.map(str::to_string);
        let detail = detail.map(str::to_string);
        self.engine
            .transaction_with_retry(move || {
                let run_key = run_key.clone();
                let job_key = job_key.clone();
                let status = status.clone();
                let run_id = run_id.clone();
                let detail = detail.clone();
                move |transaction| {
                    Box::pin(async move {
                        let mut response = transaction
                            .query(
                                "UPDATE $run SET finished_at = $now, status = $status, \
                             run_id = $run_id, detail = $detail \
                             WHERE status = 'running' RETURN AFTER;",
                            )
                            .bind(("run", value(run_key)))
                            .bind(("now", value(now.clone())))
                            .bind(("status", value(status.clone())))
                            .bind(("run_id", crate::engine::optional(run_id)))
                            .bind(("detail", crate::engine::optional(detail)))
                            .await
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?
                            .check()
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                        let updated: Vec<ScheduledRunRecord> = response
                            .take(0)
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                        if updated.is_empty() {
                            return Err(crate::SurrealError::Query(
                                "scheduled occurrence is no longer running".into(),
                            ));
                        }
                        transaction
                            .query(
                                "UPDATE $job SET last_run_at = $now, last_status = $status, \
                             updated_at = $now;",
                            )
                            .bind(("job", value(job_key)))
                            .bind(("now", value(now)))
                            .bind(("status", value(status)))
                            .await
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?
                            .check()
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                        Ok(())
                    })
                }
            })
            .await
            .map_err(Self::error)
    }

    async fn interrupt_stale_scheduled_runs(
        &self,
        older_than: &str,
        detail: &str,
    ) -> Result<usize> {
        self.sweep_stale_runs(older_than, detail, Arc::new(AtomicU64::new(0)))
            .await
    }

    async fn list_scheduled_runs(&self, job_id: &str, limit: usize) -> Result<Vec<ScheduledRun>> {
        if self.owner_id.is_some() && self.get_scheduled_job(job_id).await?.is_none() {
            return Ok(Vec::new());
        }
        let job_key = Self::id("scheduled_job", job_id);
        let limit = limit.clamp(1, 10_000) as i64;
        let rows = self
            .engine
            .query_with::<ScheduledRunRecord>(
                "SELECT * FROM scheduled_run WHERE job_id = $job \
                 ORDER BY started_at DESC LIMIT $limit;",
                vec![("job", value(job_key)), ("limit", value(limit))],
            )
            .await
            .map_err(Self::error)?;
        Ok(rows
            .into_iter()
            .map(|row| ScheduledRun {
                id: row.record_id,
                job_id: job_id.to_string(),
                scheduled_instant: row.scheduled_instant.to_string(),
                started_at: row.started_at.to_string(),
                finished_at: row.finished_at.map(|time| time.to_string()),
                status: row.status,
                run_id: row.run_id,
                detail: row.detail,
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(id: &str, kind: &str, next_run_at: &str) -> NewScheduledJob {
        NewScheduledJob {
            id: id.to_string(),
            name: format!("job {id}"),
            prompt: "run the scheduled task".to_string(),
            schedule: if kind == "once" {
                "at 2026-01-01T09:00:00Z".to_string()
            } else {
                "every 60 seconds".to_string()
            },
            schedule_kind: kind.to_string(),
            schedule_interval_seconds: (kind == "every").then_some(60),
            schedule_instant: None,
            schedule_cron: None,
            next_run_at: next_run_at.to_string(),
            model: None,
            provider: None,
            workdir: None,
            context_from: None,
            owner_id: Some("owner-a".to_string()),
        }
    }

    #[tokio::test]
    async fn claims_an_occurrence_once_and_finishes_its_ledger_row() {
        let engine = SurrealEngine::open_isolated().await.unwrap();
        let repository = SurrealScheduledJobRepository::new(engine);
        let due = job("job-claim", "every", "2026-01-01T09:00:00Z");
        repository.create_scheduled_job(&due).await.unwrap();

        let first = repository
            .claim_due_occurrence(
                &due.id,
                "2026-01-01T09:00:00Z",
                Some("2026-01-01T09:01:00Z"),
            )
            .await
            .unwrap()
            .expect("the due occurrence is claimed");
        assert_eq!(first.instant, "2026-01-01T09:00:00Z");
        assert_eq!(first.next_run_at.as_deref(), Some("2026-01-01T09:01:00Z"));
        assert!(repository
            .claim_due_occurrence(
                &due.id,
                "2026-01-01T09:00:00Z",
                Some("2026-01-01T09:01:00Z"),
            )
            .await
            .unwrap()
            .is_none());

        repository
            .finish_scheduled_run(
                &due.id,
                &first.instant,
                "ok",
                Some("run-1"),
                Some("completed"),
            )
            .await
            .unwrap();
        let runs = repository.list_scheduled_runs(&due.id, 10).await.unwrap();
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].status, "ok");
        assert_eq!(runs[0].run_id.as_deref(), Some("run-1"));
        assert_eq!(runs[0].detail.as_deref(), Some("completed"));
        let stored = repository
            .get_scheduled_job(&due.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(stored.last_status.as_deref(), Some("ok"));
    }

    #[tokio::test]
    async fn concurrent_workers_claim_only_one_occurrence() {
        let engine = SurrealEngine::open_isolated().await.unwrap();
        let first_repository = SurrealScheduledJobRepository::new(engine.clone());
        let second_repository = SurrealScheduledJobRepository::new(engine);
        let due = job("job-concurrent-claim", "every", "2026-01-01T09:00:00Z");
        first_repository.create_scheduled_job(&due).await.unwrap();

        let barrier = std::sync::Arc::new(tokio::sync::Barrier::new(3));
        let first = {
            let barrier = barrier.clone();
            let repository = first_repository.clone();
            let job_id = due.id.clone();
            tokio::spawn(async move {
                barrier.wait().await;
                repository
                    .claim_due_occurrence(
                        &job_id,
                        "2026-01-01T09:00:00Z",
                        Some("2026-01-01T09:01:00Z"),
                    )
                    .await
            })
        };
        let second = {
            let barrier = barrier.clone();
            let repository = second_repository.clone();
            let job_id = due.id.clone();
            tokio::spawn(async move {
                barrier.wait().await;
                repository
                    .claim_due_occurrence(
                        &job_id,
                        "2026-01-01T09:00:00Z",
                        Some("2026-01-01T09:01:00Z"),
                    )
                    .await
            })
        };
        barrier.wait().await;
        let first = first.await.unwrap().unwrap();
        let second = second.await.unwrap().unwrap();
        assert_eq!(
            usize::from(first.is_some()) + usize::from(second.is_some()),
            1,
            "exactly one concurrent worker may receive the claim"
        );

        let runs = first_repository
            .list_scheduled_runs(&due.id, 10)
            .await
            .unwrap();
        assert_eq!(runs.len(), 1, "the ledger contains one occurrence");
        assert_eq!(runs[0].status, "running");
    }

    #[tokio::test]
    async fn manual_trigger_queues_for_worker_and_rejects_in_flight_runs() {
        let engine = SurrealEngine::open_isolated().await.unwrap();
        let repository = SurrealScheduledJobRepository::new(engine);
        let due = job("job-manual-trigger", "every", "2026-01-01T09:00:00Z");
        repository.create_scheduled_job(&due).await.unwrap();

        let now = "2026-01-01T09:00:00Z";
        assert!(repository
            .queue_scheduled_job_now(&due.id, now)
            .await
            .unwrap());
        assert!(
            repository
                .list_scheduled_runs(&due.id, 10)
                .await
                .unwrap()
                .is_empty(),
            "queueing must not forge a running occurrence"
        );
        assert_eq!(
            repository
                .get_scheduled_job(&due.id)
                .await
                .unwrap()
                .unwrap()
                .next_run_at,
            now
        );

        let claimed = repository
            .claim_due_occurrence(&due.id, now, Some("2026-01-01T09:01:00Z"))
            .await
            .unwrap()
            .expect("the worker claims the queued manual trigger");
        assert_eq!(claimed.instant, now);
        assert!(
            !repository
                .queue_scheduled_job_now(&due.id, "2026-01-01T09:00:30Z")
                .await
                .unwrap(),
            "a running job cannot accumulate a duplicate trigger"
        );
        let runs = repository.list_scheduled_runs(&due.id, 10).await.unwrap();
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].status, "running");
    }

    #[tokio::test]
    async fn stale_claims_are_interrupted_once_and_recovery_respects_owner_scope() {
        let engine = SurrealEngine::open_isolated().await.unwrap();
        let repository = SurrealScheduledJobRepository::new(engine);
        let stale_owner_a = job("job-stale-a", "every", "2026-01-01T09:00:00Z");
        repository
            .create_scheduled_job(&stale_owner_a)
            .await
            .unwrap();
        let mut stale_owner_b = job("job-stale-b", "every", "2026-01-01T09:00:00Z");
        stale_owner_b.owner_id = Some("owner-b".into());
        repository
            .create_scheduled_job(&stale_owner_b)
            .await
            .unwrap();
        for due in [&stale_owner_a, &stale_owner_b] {
            repository
                .claim_due_occurrence(&due.id, "2026-01-01T09:00:00Z", None)
                .await
                .unwrap()
                .expect("the due occurrence is claimed");
        }

        let owner_a_repository = repository.scoped_to("owner-a");
        assert_eq!(
            owner_a_repository
                .interrupt_stale_scheduled_runs(
                    "2026-01-01T09:30:00Z",
                    "interrupted after restart",
                )
                .await
                .unwrap(),
            1
        );
        let owner_a_runs = owner_a_repository
            .list_scheduled_runs(&stale_owner_a.id, 10)
            .await
            .unwrap();
        assert_eq!(owner_a_runs[0].status, "interrupted");
        assert!(owner_a_runs[0].finished_at.is_some());
        assert_eq!(
            owner_a_runs[0].detail.as_deref(),
            Some("interrupted after restart")
        );
        assert!(
            repository
                .finish_scheduled_run(
                    &stale_owner_a.id,
                    &owner_a_runs[0].scheduled_instant,
                    "succeeded",
                    Some("late-run"),
                    Some("late worker result"),
                )
                .await
                .is_err(),
            "a late worker cannot overwrite the interrupted state"
        );
        assert_eq!(
            owner_a_repository
                .list_scheduled_runs(&stale_owner_a.id, 10)
                .await
                .unwrap()[0]
                .status,
            "interrupted"
        );
        assert_eq!(
            repository
                .scoped_to("owner-b")
                .list_scheduled_runs(&stale_owner_b.id, 10)
                .await
                .unwrap()[0]
                .status,
            "running",
            "owner A's recovery cannot mutate owner B's occurrence"
        );
        assert_eq!(
            owner_a_repository
                .interrupt_stale_scheduled_runs(
                    "2026-01-01T09:30:00Z",
                    "interrupted after restart",
                )
                .await
                .unwrap(),
            0,
            "an interrupted occurrence is not recovered twice"
        );
    }

    #[tokio::test]
    async fn interrupted_claim_recovery_survives_a_datastore_restart() {
        // The pinned client has no embedded engine, so the simulated restart
        // is a shutdown and reopen of the same isolated external database.
        let config = phoenix_surreal_engine::SurrealConfig::isolated_for_tests().unwrap();
        let engine = SurrealEngine::open(&config).await.unwrap();
        let repository = SurrealScheduledJobRepository::new(engine.clone());
        let due = job("job-restart-interrupted", "once", "2026-01-01T09:00:00Z");
        repository.create_scheduled_job(&due).await.unwrap();
        repository
            .claim_due_occurrence(&due.id, "2026-01-01T09:00:00Z", None)
            .await
            .unwrap()
            .expect("the occurrence is claimed before simulated shutdown");
        engine.shutdown().await.unwrap();
        drop(repository);
        drop(engine);

        let restarted_engine = SurrealEngine::open(&config).await.unwrap();
        let restarted_repository = SurrealScheduledJobRepository::new(restarted_engine.clone());
        assert_eq!(
            restarted_repository
                .list_scheduled_runs(&due.id, 10)
                .await
                .unwrap()[0]
                .status,
            "running",
            "the claimed occurrence survives the datastore restart"
        );
        assert_eq!(
            restarted_repository
                .interrupt_stale_scheduled_runs(
                    "2026-01-01T09:30:00Z",
                    "worker stopped before recording an outcome",
                )
                .await
                .unwrap(),
            1
        );
        let recovered = restarted_repository
            .list_scheduled_runs(&due.id, 10)
            .await
            .unwrap();
        assert_eq!(recovered[0].status, "interrupted");
        assert!(recovered[0].finished_at.is_some());
        assert_eq!(
            restarted_repository
                .get_scheduled_job(&due.id)
                .await
                .unwrap()
                .unwrap()
                .last_status
                .as_deref(),
            Some("interrupted")
        );
        restarted_engine.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn paused_jobs_do_not_claim_and_one_shot_jobs_complete_on_claim() {
        let engine = SurrealEngine::open_isolated().await.unwrap();
        let repository = SurrealScheduledJobRepository::new(engine);

        let paused = job("job-paused", "every", "2026-01-01T09:00:00Z");
        repository.create_scheduled_job(&paused).await.unwrap();
        repository
            .set_scheduled_job_state(&paused.id, JobState::Paused)
            .await
            .unwrap();
        assert!(repository
            .claim_due_occurrence(&paused.id, "2026-01-01T09:00:00Z", None)
            .await
            .unwrap()
            .is_none());

        let once = job("job-once", "once", "2026-01-01T09:00:00Z");
        repository.create_scheduled_job(&once).await.unwrap();
        let claimed = repository
            .claim_due_occurrence(&once.id, "2026-01-01T09:00:00Z", None)
            .await
            .unwrap()
            .expect("the one-shot occurrence is claimed");
        assert!(claimed.next_run_at.is_none());
        assert_eq!(
            repository
                .get_scheduled_job(&once.id)
                .await
                .unwrap()
                .unwrap()
                .state,
            JobState::Completed
        );
    }

    #[tokio::test]
    async fn scoped_views_isolate_scheduled_jobs_and_reject_owner_spoofing() {
        let engine = SurrealEngine::open_isolated().await.unwrap();
        let system = SurrealScheduledJobRepository::new(engine);
        let owner_a = system.scoped_to("owner-a");
        let owner_b = system.scoped_to("owner-b");

        let mut owned_a = job("job-owner-a", "every", "2026-01-01T09:00:00Z");
        owned_a.owner_id = Some("owner-a".into());
        owner_a.create_scheduled_job(&owned_a).await.unwrap();
        let mut owned_b = job("job-owner-b", "every", "2026-01-01T09:00:00Z");
        owned_b.owner_id = Some("owner-b".into());
        owner_b.create_scheduled_job(&owned_b).await.unwrap();

        let visible_to_a = owner_a.list_scheduled_jobs(100, 0).await.unwrap();
        assert_eq!(visible_to_a.len(), 1);
        assert_eq!(visible_to_a[0].id, owned_a.id);
        assert!(owner_a
            .get_scheduled_job(&owned_b.id)
            .await
            .unwrap()
            .is_none());
        assert!(owner_a
            .list_scheduled_runs(&owned_b.id, 10)
            .await
            .unwrap()
            .is_empty());
        assert!(owner_a
            .claim_due_occurrence(&owned_b.id, "2026-01-01T09:00:00Z", None)
            .await
            .unwrap()
            .is_none());
        assert!(owner_a
            .finish_scheduled_run(&owned_b.id, "2026-01-01T09:00:00Z", "ok", None, None,)
            .await
            .is_err());

        assert!(owner_a
            .set_scheduled_job_state(&owned_b.id, JobState::Paused)
            .await
            .is_err());
        assert!(!owner_a.remove_scheduled_job(&owned_b.id).await.unwrap());
        assert_eq!(
            system
                .get_scheduled_job(&owned_b.id)
                .await
                .unwrap()
                .unwrap()
                .state,
            JobState::Active
        );

        let mut spoofed = job("job-spoofed", "every", "2026-01-01T09:00:00Z");
        spoofed.owner_id = Some("owner-b".into());
        assert!(owner_a.create_scheduled_job(&spoofed).await.is_err());
    }

    /// Task 10: list paths must be bounded by the datastore, not by an
    /// in-memory `.take()`. 200 rows for one owner, page size 50: each page is
    /// at most 50 rows, the cursor walks every row exactly once, and the last
    /// page reports no cursor.
    #[tokio::test]
    async fn list_queries_never_return_unbounded_rows() {
        let engine = SurrealEngine::open_isolated().await.unwrap();
        let system = SurrealScheduledJobRepository::new(engine.clone());
        let owner_a = system.scoped_to("owner-a");
        // Deliberately reuse a handful of timestamps so the cursor's
        // record_id tie-breaker is exercised, not just created_at.
        let base = chrono::DateTime::parse_from_rfc3339("2026-01-01T00:00:00Z")
            .unwrap()
            .with_timezone(&chrono::Utc);
        for i in 0..200 {
            let mut seed = job(&format!("job-{i:03}"), "every", "2026-01-01T09:00:00Z");
            seed.owner_id = Some("owner-a".into());
            let created = Datetime::from(base + chrono::Duration::seconds((i % 7) as i64));
            let record = SurrealScheduledJobRepository::job_record(&seed, created).unwrap();
            engine
                .execute_with(
                    "CREATE $id CONTENT $record;",
                    vec![("id", value(record.id.clone())), ("record", value(record))],
                )
                .await
                .unwrap();
        }
        for i in 0..5 {
            let mut seed = job(&format!("other-{i:03}"), "every", "2026-01-01T09:00:00Z");
            seed.owner_id = Some("owner-b".into());
            let record = SurrealScheduledJobRepository::job_record(&seed, Datetime::now()).unwrap();
            engine
                .execute_with(
                    "CREATE $id CONTENT $record;",
                    vec![("id", value(record.id.clone())), ("record", value(record))],
                )
                .await
                .unwrap();
        }

        let mut seen = Vec::new();
        let mut cursor: Option<String> = None;
        let mut pages = 0;
        loop {
            let page = owner_a
                .list_scheduled_jobs_page(cursor.as_deref(), 50, None)
                .await
                .unwrap();
            assert!(
                page.jobs.len() <= 50,
                "page {} returned {} rows for a limit of 50",
                pages + 1,
                page.jobs.len()
            );
            assert!(
                page.jobs
                    .iter()
                    .all(|row| row.owner_id.as_deref() == Some("owner-a")),
                "a scoped page never leaks another owner's rows"
            );
            pages += 1;
            seen.extend(page.jobs.iter().map(|row| row.id.clone()));
            match page.next_cursor {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        assert_eq!(pages, 4, "200 rows at 50 per page is exactly four pages");
        assert_eq!(seen.len(), 200, "the cursor retrieves every row once");
        let unique: std::collections::HashSet<&String> = seen.iter().collect();
        assert_eq!(unique.len(), 200, "no row is returned by two pages");
    }

    /// Task 11: the stale-run sweep used to scan every running run and issue two
    /// UPDATEs per row inside one long transaction. The set-based sweep must
    /// interrupt every stale run exactly once, leave fresh runs alone, and
    /// stamp each affected job.
    #[tokio::test]
    async fn stale_run_sweep_interrupts_every_run_in_a_fixed_statement_count() {
        let engine = SurrealEngine::open_isolated().await.unwrap();
        let repository = SurrealScheduledJobRepository::new(engine.clone());
        let mut job_ids = Vec::new();
        for index in 0..8 {
            let seed = job(
                &format!("sweep-job-{index}"),
                "every",
                "2026-01-01T09:00:00Z",
            );
            repository.create_scheduled_job(&seed).await.unwrap();
            job_ids.push(seed.id);
        }
        let stale_started = "2026-01-01T08:00:00Z".parse::<Datetime>().unwrap();
        let fresh_started = "2026-01-01T10:00:00Z".parse::<Datetime>().unwrap();
        let seed_run =
            |key: String, job_id: &str, started_at: Datetime, sequence: i64| ScheduledRunRecord {
                id: RecordId::new("scheduled_run", key.as_str()),
                record_id: key,
                job_id: RecordId::new("scheduled_job", job_id),
                // `(job_id, scheduled_instant)` is UNIQUE; each seeded run gets
                // its own instant so many runs can share one job.
                scheduled_instant: Datetime::from(
                    *started_at + chrono::Duration::seconds(sequence),
                ),
                started_at,
                finished_at: None,
                status: "running".into(),
                run_id: None,
                detail: None,
            };
        for index in 0..64 {
            let run = seed_run(
                format!("stale-{index}"),
                &job_ids[index % job_ids.len()],
                stale_started.clone(),
                index as i64,
            );
            engine
                .execute_with(
                    "CREATE $id CONTENT $record;",
                    vec![("id", value(run.id.clone())), ("record", value(run))],
                )
                .await
                .unwrap();
        }
        for index in 0..3 {
            let run = seed_run(
                format!("fresh-{index}"),
                &job_ids[index],
                fresh_started.clone(),
                index as i64,
            );
            engine
                .execute_with(
                    "CREATE $id CONTENT $record;",
                    vec![("id", value(run.id.clone())), ("record", value(run))],
                )
                .await
                .unwrap();
        }

        let statements = Arc::new(AtomicU64::new(0));
        let interrupted = repository
            .sweep_stale_runs(
                "2026-01-01T09:00:00Z",
                "interrupted after restart",
                statements.clone(),
            )
            .await
            .unwrap();
        assert_eq!(interrupted, 64, "every stale run is interrupted once");
        assert_eq!(
            statements.load(Ordering::Relaxed),
            2,
            "64 stale runs are interrupted and their jobs stamped by exactly two set-based statements"
        );

        let runs = engine
            .query_with::<ScheduledRunRecord>("SELECT * FROM scheduled_run;", vec![])
            .await
            .unwrap();
        assert_eq!(
            runs.iter()
                .filter(|run| run.status == "interrupted")
                .count(),
            64
        );
        assert_eq!(runs.iter().filter(|run| run.status == "running").count(), 3);
        assert!(runs
            .iter()
            .filter(|run| run.status == "interrupted")
            .all(|run| run.finished_at.is_some()
                && run.detail.as_deref() == Some("interrupted after restart")));
        let jobs = engine
            .query_with::<ScheduledJobRecord>("SELECT * FROM scheduled_job;", vec![])
            .await
            .unwrap();
        assert_eq!(jobs.len(), 8);
        assert!(jobs
            .iter()
            .all(|job| job.last_status.as_deref() == Some("interrupted")));

        assert_eq!(
            repository
                .interrupt_stale_scheduled_runs(
                    "2026-01-01T09:00:00Z",
                    "interrupted after restart",
                )
                .await
                .unwrap(),
            0,
            "an interrupted run is not interrupted twice"
        );
    }

    #[tokio::test]
    async fn updating_a_job_replaces_its_definition_and_keeps_history() {
        let engine = SurrealEngine::open_isolated().await.unwrap();
        let repository = SurrealScheduledJobRepository::new(engine);
        let original = job("job-update", "every", "2026-01-01T09:00:00Z");
        repository.create_scheduled_job(&original).await.unwrap();
        let claimed = repository
            .claim_due_occurrence(
                &original.id,
                "2026-01-01T09:00:00Z",
                Some("2026-01-01T09:05:00Z"),
            )
            .await
            .unwrap()
            .expect("the due occurrence is claimed");
        repository
            .finish_scheduled_run(&original.id, &claimed.instant, "ok", None, Some("done"))
            .await
            .unwrap();

        let mut replacement = original.clone();
        replacement.name = "renamed".into();
        replacement.schedule = "0 4 * * 0".into();
        replacement.schedule_kind = "cron".into();
        replacement.schedule_interval_seconds = None;
        replacement.schedule_cron = Some("0 4 * * 0".into());
        replacement.next_run_at = "2026-02-01T04:00:00Z".into();
        replacement.model = Some("model-x".into());
        let updated = repository
            .update_scheduled_job(&original.id, &replacement, Some(JobState::Paused))
            .await
            .unwrap()
            .expect("the job is updated");
        assert_eq!(updated.name, "renamed");
        assert_eq!(updated.schedule_kind, "cron");
        assert_eq!(updated.schedule_cron.as_deref(), Some("0 4 * * 0"));
        assert_eq!(updated.schedule_interval_seconds, None);
        assert_eq!(updated.next_run_at, "2026-02-01T04:00:00Z");
        assert_eq!(updated.state, JobState::Paused);
        assert_eq!(updated.model.as_deref(), Some("model-x"));
        assert_eq!(
            updated.last_status.as_deref(),
            Some("ok"),
            "the denormalised run columns are preserved"
        );
        assert_eq!(
            repository
                .list_scheduled_runs(&original.id, 10)
                .await
                .unwrap()
                .len(),
            1,
            "run history is untouched"
        );

        // An explicit clear removes an optional column.
        replacement.model = None;
        let cleared = repository
            .update_scheduled_job(&original.id, &replacement, None)
            .await
            .unwrap()
            .expect("the job is updated");
        assert_eq!(cleared.model, None);
    }

    #[tokio::test]
    async fn a_field_only_update_keeps_a_finished_jobs_terminal_state() {
        let engine = SurrealEngine::open_isolated().await.unwrap();
        let repository = SurrealScheduledJobRepository::new(engine);
        let finished = job("job-finished", "once", "2026-01-01T09:00:00Z");
        repository.create_scheduled_job(&finished).await.unwrap();
        repository
            .claim_due_occurrence(&finished.id, "2026-01-01T09:00:00Z", None)
            .await
            .unwrap()
            .expect("the one-shot occurrence is claimed");
        assert_eq!(
            repository
                .get_scheduled_job(&finished.id)
                .await
                .unwrap()
                .unwrap()
                .state,
            JobState::Completed
        );

        // No state is requested, so the terminal state survives the edit; the
        // handler owns the rule that a finished job never changes state.
        let mut replacement = finished.clone();
        replacement.name = "edited".into();
        let updated = repository
            .update_scheduled_job(&finished.id, &replacement, None)
            .await
            .unwrap()
            .expect("the job is updated");
        assert_eq!(updated.name, "edited");
        assert_eq!(updated.state, JobState::Completed);
    }

    #[tokio::test]
    async fn updating_a_job_outside_the_owner_scope_is_not_found() {
        let engine = SurrealEngine::open_isolated().await.unwrap();
        let repository = SurrealScheduledJobRepository::new(engine);
        let mut owned = job("job-scope-update", "every", "2026-01-01T09:00:00Z");
        owned.owner_id = Some("owner-a".into());
        repository
            .scoped_to("owner-a")
            .create_scheduled_job(&owned)
            .await
            .unwrap();
        let mut replacement = owned.clone();
        replacement.name = "hijacked".into();
        assert!(repository
            .scoped_to("owner-b")
            .update_scheduled_job(&owned.id, &replacement, None)
            .await
            .unwrap()
            .is_none());
        assert_eq!(
            repository
                .get_scheduled_job(&owned.id)
                .await
                .unwrap()
                .unwrap()
                .name,
            "job job-scope-update"
        );
    }

    /// Task E2: the list endpoint must be bounded by the datastore, not by an
    /// in-memory truncation of a full table read. Four rows with a page of
    /// three must return three rows, and the second page the remaining one.
    #[tokio::test]
    async fn list_endpoints_bound_the_datastore_work_not_just_the_response() {
        let engine = SurrealEngine::open_isolated().await.unwrap();
        let system = SurrealScheduledJobRepository::new(engine.clone());
        for index in 0..4 {
            let seed = job(
                &format!("page-job-{index}"),
                "every",
                "2026-01-01T09:00:00Z",
            );
            system.create_scheduled_job(&seed).await.unwrap();
        }
        let limit = 3;
        assert_eq!(
            system.list_scheduled_jobs(limit, 0).await.unwrap().len(),
            limit,
            "list_scheduled_jobs must carry the page bound into SQL"
        );
        assert_eq!(
            system
                .list_scheduled_jobs(limit, limit)
                .await
                .unwrap()
                .len(),
            1,
            "the second page carries the offset into SQL"
        );
        for statement in [
            SurrealScheduledJobRepository::LIST_SCHEDULED_JOBS_BY_OWNER_STATEMENT,
            SurrealScheduledJobRepository::LIST_SCHEDULED_JOBS_STATEMENT,
        ] {
            assert!(
                statement.contains("LIMIT $limit START $offset"),
                "the list statement must bound the datastore work: {statement}"
            );
        }
        let plan: String = engine
            .query_with(
                &format!(
                    "EXPLAIN {}",
                    SurrealScheduledJobRepository::LIST_SCHEDULED_JOBS_BY_OWNER_STATEMENT
                ),
                vec![
                    ("owner", value("owner-a")),
                    ("limit", value(limit as i64)),
                    ("offset", value(0i64)),
                ],
            )
            .await
            .unwrap()
            .into_iter()
            .next()
            .unwrap();
        assert!(
            plan.contains("scheduled_job_owner_created"),
            "the owner page must ride the 0108 index: {plan}"
        );
    }
}
