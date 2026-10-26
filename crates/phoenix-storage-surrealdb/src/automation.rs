//! Automation scheduler persistence backed by SurrealDB.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use phoenix_storage::{
    AutomationReceiptRow, AutomationRepository, AutomationRow, AutomationRunRow,
};
use serde::{Deserialize, Serialize};
use surrealdb::types::{Datetime, RecordId, RecordIdKey, SurrealValue};

use crate::engine::{optional, value, SurrealEngine};
use crate::{SurrealError, SurrealResult};

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct AutomationRecord {
    id: RecordId,
    record_id: String,
    name: String,
    schedule_json: String,
    payload_json: String,
    session_target: String,
    thread_id: Option<RecordId>,
    enabled: bool,
    keep_after_run: bool,
    tools: String,
    model: Option<String>,
    delivery: String,
    delivery_url: Option<String>,
    owner_id: Option<String>,
    state_json: String,
    pacing_json: Option<String>,
    spec_json: Option<String>,
    next_run_at: Option<Datetime>,
    last_run_at: Option<Datetime>,
    last_status: Option<String>,
    consecutive_errors: i64,
    created_at: Datetime,
    updated_at: Datetime,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct AutomationRunRecord {
    id: RecordId,
    record_id: String,
    job_id: RecordId,
    status: String,
    trigger: String,
    started_at: Datetime,
    finished_at: Option<Datetime>,
    duration_ms: Option<i64>,
    output: Option<String>,
    error: Option<String>,
    silent: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct AutomationReceiptRecord {
    id: RecordId,
    record_id: String,
    job_id: RecordId,
    occurrence_at: Datetime,
    status: String,
    created_at: Datetime,
    updated_at: Datetime,
}

/// The scheduler's job rows, run history, and occurrence receipts in SurrealDB.
#[derive(Clone)]
pub struct SurrealAutomationRepository {
    engine: SurrealEngine,
}

impl SurrealAutomationRepository {
    pub fn new(engine: SurrealEngine) -> Self {
        Self { engine }
    }

    pub fn engine(&self) -> &SurrealEngine {
        &self.engine
    }

    fn storage_error(error: impl std::fmt::Display) -> PhoenixError {
        PhoenixError::Storage(error.to_string())
    }

    fn id(table: &str, key: &str) -> RecordId {
        RecordId::new(table, key)
    }

    fn key(key: &RecordIdKey) -> String {
        match key {
            RecordIdKey::String(value) => value.clone(),
            RecordIdKey::Uuid(value) => value.to_string(),
            RecordIdKey::Number(value) => value.to_string(),
            _ => serde_json::to_string(key).unwrap_or_default(),
        }
    }

    fn datetime(value: &str) -> SurrealResult<Datetime> {
        value.parse::<Datetime>().map_err(|error| {
            SurrealError::Record(format!("invalid automation timestamp {value:?}: {error}"))
        })
    }

    fn automation_record(row: &AutomationRow) -> SurrealResult<AutomationRecord> {
        Ok(AutomationRecord {
            id: Self::id("automation", &row.id),
            record_id: row.id.clone(),
            name: row.name.clone(),
            schedule_json: row.schedule_json.clone(),
            payload_json: row.payload_json.clone(),
            session_target: row.session_target.clone(),
            thread_id: row.thread_id.as_deref().map(|id| Self::id("thread", id)),
            enabled: row.enabled,
            keep_after_run: row.keep_after_run,
            tools: row.tools.clone(),
            model: row.model.clone(),
            delivery: row.delivery.clone(),
            delivery_url: row.delivery_url.clone(),
            owner_id: row.owner_id.clone(),
            state_json: row.state_json.clone(),
            pacing_json: row.pacing_json.clone(),
            spec_json: row.spec_json.clone(),
            next_run_at: row.next_run_at.as_deref().map(Self::datetime).transpose()?,
            last_run_at: row.last_run_at.as_deref().map(Self::datetime).transpose()?,
            last_status: row.last_status.clone(),
            consecutive_errors: row.consecutive_errors,
            created_at: Self::datetime(&row.created_at)?,
            updated_at: Self::datetime(&row.updated_at)?,
        })
    }

    fn automation_row(record: AutomationRecord) -> AutomationRow {
        AutomationRow {
            id: record.record_id,
            name: record.name,
            schedule_json: record.schedule_json,
            payload_json: record.payload_json,
            session_target: record.session_target,
            thread_id: record.thread_id.map(|id| Self::key(&id.key)),
            enabled: record.enabled,
            keep_after_run: record.keep_after_run,
            tools: record.tools,
            model: record.model,
            delivery: record.delivery,
            delivery_url: record.delivery_url,
            owner_id: record.owner_id,
            state_json: record.state_json,
            pacing_json: record.pacing_json,
            spec_json: record.spec_json,
            next_run_at: record.next_run_at.map(|time| time.to_string()),
            last_run_at: record.last_run_at.map(|time| time.to_string()),
            last_status: record.last_status,
            consecutive_errors: record.consecutive_errors,
            created_at: record.created_at.to_string(),
            updated_at: record.updated_at.to_string(),
        }
    }

    fn run_record(row: &AutomationRunRow) -> SurrealResult<AutomationRunRecord> {
        Ok(AutomationRunRecord {
            id: Self::id("automation_run", &row.id),
            record_id: row.id.clone(),
            job_id: Self::id("automation", &row.job_id),
            status: row.status.clone(),
            trigger: row.trigger.clone(),
            started_at: Self::datetime(&row.started_at)?,
            finished_at: row.finished_at.as_deref().map(Self::datetime).transpose()?,
            duration_ms: row.duration_ms,
            output: row.output.clone(),
            error: row.error.clone(),
            silent: row.silent,
        })
    }

    fn run_row(record: AutomationRunRecord) -> AutomationRunRow {
        AutomationRunRow {
            id: record.record_id,
            job_id: Self::key(&record.job_id.key),
            status: record.status,
            trigger: record.trigger,
            started_at: record.started_at.to_string(),
            finished_at: record.finished_at.map(|time| time.to_string()),
            duration_ms: record.duration_ms,
            output: record.output,
            error: record.error,
            silent: record.silent,
        }
    }

    fn receipt_row(record: AutomationReceiptRecord) -> AutomationReceiptRow {
        AutomationReceiptRow {
            id: record.record_id,
            job_id: Self::key(&record.job_id.key),
            occurrence_at: record.occurrence_at.to_string(),
            status: record.status,
            created_at: record.created_at.to_string(),
            updated_at: record.updated_at.to_string(),
        }
    }

    async fn write_receipt(
        &self,
        job_id: &str,
        occurrence_at: &str,
    ) -> SurrealResult<AutomationReceiptRow> {
        let job = Self::id("automation", job_id);
        let occurrence = Self::datetime(occurrence_at)?;
        let mut digest = sha2::Sha256::new();
        use sha2::Digest;
        digest.update(job_id.as_bytes());
        digest.update([0]);
        digest.update(occurrence_at.as_bytes());
        let record_id = format!("receipt_{:x}", digest.finalize());
        let now = Datetime::now();
        let receipt = AutomationReceiptRecord {
            id: Self::id("automation_receipt", &record_id),
            record_id: record_id.clone(),
            job_id: job,
            occurrence_at: occurrence,
            status: "started".to_string(),
            created_at: now.clone(),
            updated_at: now.clone(),
        };
        self.engine
            .db()
            .create::<Option<AutomationReceiptRecord>>(receipt.id.clone())
            .content(receipt)
            .await
            .map_err(|error| {
                SurrealError::Record(format!("cannot take automation receipt: {error}"))
            })?;
        Ok(AutomationReceiptRow {
            id: record_id,
            job_id: job_id.to_string(),
            occurrence_at: occurrence.to_string(),
            status: "started".to_string(),
            created_at: now.to_string(),
            updated_at: now.to_string(),
        })
    }
}

#[async_trait]
impl AutomationRepository for SurrealAutomationRepository {
    async fn insert_automation(&self, job: &AutomationRow) -> Result<()> {
        let record = Self::automation_record(job).map_err(Self::storage_error)?;
        self.engine
            .db()
            .create::<Option<AutomationRecord>>(record.id.clone())
            .content(record)
            .await
            .map_err(Self::storage_error)?;
        Ok(())
    }

    async fn get_automation(&self, id: &str) -> Result<Option<AutomationRow>> {
        self.engine
            .db()
            .select(Self::id("automation", id))
            .await
            .map_err(Self::storage_error)
            .map(|row: Option<AutomationRecord>| row.map(Self::automation_row))
    }

    async fn list_automations(
        &self,
        owner: Option<&str>,
        include_disabled: bool,
        limit: usize,
    ) -> Result<Vec<AutomationRow>> {
        let rows = self
            .engine
            .query_with::<AutomationRecord>(
                "SELECT * FROM automation WHERE ($owner = NONE OR owner_id = $owner) \
                 AND ($include_disabled = true OR enabled = true) \
                 ORDER BY created_at ASC, record_id ASC LIMIT $limit;",
                vec![
                    ("owner", optional(owner.map(str::to_string))),
                    ("include_disabled", value(include_disabled)),
                    ("limit", value(limit.clamp(1, 500) as i64)),
                ],
            )
            .await
            .map_err(Self::storage_error)?;
        Ok(rows.into_iter().map(Self::automation_row).collect())
    }

    async fn update_automation(&self, job: &AutomationRow) -> Result<bool> {
        let record = Self::automation_record(job).map_err(Self::storage_error)?;
        let rows = self
            .engine
            .query_with::<AutomationRecord>(
                "UPDATE $id CONTENT $record RETURN AFTER;",
                vec![("id", value(record.id.clone())), ("record", value(record))],
            )
            .await
            .map_err(Self::storage_error)?;
        Ok(!rows.is_empty())
    }

    async fn delete_automation(&self, id: &str) -> Result<bool> {
        let rows = self
            .engine
            .query_with::<AutomationRecord>(
                "DELETE $id RETURN BEFORE;",
                vec![("id", value(Self::id("automation", id)))],
            )
            .await
            .map_err(Self::storage_error)?;
        Ok(!rows.is_empty())
    }

    async fn claim_due_automations(&self, now: &str, limit: usize) -> Result<Vec<AutomationRow>> {
        let now = Self::datetime(now).map_err(Self::storage_error)?;
        let limit = limit.clamp(1, 64) as i64;
        for attempt in 0..4 {
            let engine = self.engine.clone();
            let attempt_now = now.clone();
            let result = engine
                .transaction(move |transaction| {
                Box::pin(async move {
                    let mut response = transaction
                        .query(
                            "SELECT * FROM automation WHERE enabled = true AND next_run_at != NONE AND next_run_at <= $now \
                             ORDER BY next_run_at ASC, record_id ASC LIMIT $limit;",
                        )
                        .bind(("now", value(attempt_now.clone())))
                        .bind(("limit", value(limit)))
                        .await
                        .map_err(|error| SurrealError::Query(error.to_string()))?
                        .check()
                        .map_err(|error| SurrealError::Query(error.to_string()))?;
                    let due: Vec<AutomationRecord> = response
                        .take(0)
                        .map_err(|error| SurrealError::Query(error.to_string()))?;
                    let mut claimed = Vec::with_capacity(due.len());
                    for job in due {
                        let mut response = transaction
                            .query(
                                "UPDATE $id SET next_run_at = NONE \
                                 WHERE enabled = true AND next_run_at != NONE AND next_run_at <= $now RETURN BEFORE;",
                            )
                            .bind(("id", value(job.id.clone())))
                            .bind(("now", value(attempt_now.clone())))
                            .await
                            .map_err(|error| SurrealError::Query(error.to_string()))?
                            .check()
                            .map_err(|error| SurrealError::Query(error.to_string()))?;
                        let rows: Vec<AutomationRecord> = response
                            .take(0)
                            .map_err(|error| SurrealError::Query(error.to_string()))?;
                        claimed.extend(rows);
                    }
                    Ok(claimed.into_iter().map(Self::automation_row).collect())
                })
            })
                .await;
            match result {
                Ok(claimed) => return Ok(claimed),
                Err(error)
                    if attempt < 3 && error.to_string().to_lowercase().contains("conflict") =>
                {
                    // Snapshot-isolated schedulers may select the same due record.
                    // The first writer commits; retrying makes the losing scheduler
                    // observe the cleared due timestamp and return no duplicate work.
                    tokio::task::yield_now().await;
                }
                Err(error) => return Err(Self::storage_error(error)),
            }
        }
        unreachable!("the bounded transaction retry loop always returns")
    }

    async fn insert_automation_run(&self, run: &AutomationRunRow) -> Result<()> {
        let record = Self::run_record(run).map_err(Self::storage_error)?;
        self.engine
            .db()
            .create::<Option<AutomationRunRecord>>(record.id.clone())
            .content(record)
            .await
            .map_err(Self::storage_error)?;
        Ok(())
    }

    async fn update_automation_run(&self, run: &AutomationRunRow) -> Result<bool> {
        let record = Self::run_record(run).map_err(Self::storage_error)?;
        let rows = self
            .engine
            .query_with::<AutomationRunRecord>(
                "UPDATE $id SET status = $status, finished_at = $finished, duration_ms = $duration, \
                 output = $output, error = $error RETURN AFTER;",
                vec![
                    ("id", value(record.id.clone())),
                    ("status", value(record.status)),
                    ("finished", optional(record.finished_at)),
                    ("duration", optional(record.duration_ms)),
                    ("output", optional(record.output)),
                    ("error", optional(record.error)),
                ],
            )
            .await
            .map_err(Self::storage_error)?;
        Ok(!rows.is_empty())
    }

    async fn list_automation_runs(
        &self,
        job_id: &str,
        limit: usize,
    ) -> Result<Vec<AutomationRunRow>> {
        let rows = self
            .engine
            .query_with::<AutomationRunRecord>(
                "SELECT * FROM automation_run WHERE job_id = $job ORDER BY started_at DESC, record_id DESC LIMIT $limit;",
                vec![
                    ("job", value(Self::id("automation", job_id))),
                    ("limit", value(limit.clamp(1, 500) as i64)),
                ],
            )
            .await
            .map_err(Self::storage_error)?;
        Ok(rows.into_iter().map(Self::run_row).collect())
    }

    async fn list_automation_runs_recent(&self, limit: usize) -> Result<Vec<AutomationRunRow>> {
        let rows = self
            .engine
            .query_with::<AutomationRunRecord>(
                "SELECT * FROM automation_run ORDER BY started_at DESC, record_id DESC LIMIT $limit;",
                vec![("limit", value(limit.clamp(1, 500) as i64))],
            )
            .await
            .map_err(Self::storage_error)?;
        Ok(rows.into_iter().map(Self::run_row).collect())
    }

    async fn take_automation_receipt(
        &self,
        job_id: &str,
        occurrence_at: &str,
    ) -> Result<AutomationReceiptRow> {
        if let Some(receipt) = self.get_automation_receipt(job_id, occurrence_at).await? {
            return Ok(receipt);
        }
        match self.write_receipt(job_id, occurrence_at).await {
            Ok(receipt) => Ok(receipt),
            Err(error) => self
                .get_automation_receipt(job_id, occurrence_at)
                .await?
                .ok_or_else(|| Self::storage_error(error)),
        }
    }

    async fn complete_automation_receipt(&self, id: &str) -> Result<bool> {
        let rows = self
            .engine
            .query_with::<AutomationReceiptRecord>(
                "UPDATE $id SET status = 'completed', updated_at = $now RETURN AFTER;",
                vec![
                    ("id", value(Self::id("automation_receipt", id))),
                    ("now", value(Datetime::now())),
                ],
            )
            .await
            .map_err(Self::storage_error)?;
        Ok(!rows.is_empty())
    }

    async fn get_automation_receipt(
        &self,
        job_id: &str,
        occurrence_at: &str,
    ) -> Result<Option<AutomationReceiptRow>> {
        let occurrence = Self::datetime(occurrence_at).map_err(Self::storage_error)?;
        let rows = self
            .engine
            .query_with::<AutomationReceiptRecord>(
                "SELECT * FROM automation_receipt WHERE job_id = $job AND occurrence_at = $occurrence LIMIT 1;",
                vec![
                    ("job", value(Self::id("automation", job_id))),
                    ("occurrence", value(occurrence)),
                ],
            )
            .await
            .map_err(Self::storage_error)?;
        Ok(rows.into_iter().next().map(Self::receipt_row))
    }
}
