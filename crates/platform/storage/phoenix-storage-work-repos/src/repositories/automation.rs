use crate::{
    AutomationClaim, AutomationClaimRequest, AutomationReceiptRow, AutomationRepository,
    AutomationRow, AutomationRunCompletion, AutomationRunRow, ClaimedAutomationOccurrence,
};
use async_trait::async_trait;
use chrono::{DateTime, Duration, Utc};
use phoenix_core::{PhoenixError, Result};
use serde::{Deserialize, Serialize};
use surrealdb::types::{Datetime, RecordId, RecordIdKey, SurrealValue};

use crate::engine::{optional, value, Param, SurrealEngine};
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

/// Owned form of one claim request, cloned per transaction retry.
#[derive(Clone)]
struct ClaimPlan {
    job_key: RecordId,
    job_id: String,
    trigger: String,
    now: Datetime,
    next: Option<Datetime>,
    due_only: bool,
    lease: Duration,
}

// Both writes are keyed only by a caller-supplied record id. The owner
// predicate is the only thing that prevents one tenant from rewriting or
// deleting another tenant's automation; `$owner` must always be bound from
// `self.owner_id`, never from the caller's row.
const UPDATE_AUTOMATION_STATEMENT: &str =
    "UPDATE $id CONTENT $record WHERE owner_id = $owner RETURN AFTER;";
const DELETE_AUTOMATION_STATEMENT: &str = "DELETE $id WHERE owner_id = $owner RETURN BEFORE;";

#[derive(Clone)]
pub struct SurrealAutomationRepository {
    engine: SurrealEngine,
    owner_id: String,
}

impl SurrealAutomationRepository {
    phoenix_storage_contracts::storage_repo_new!(engine, SurrealEngine);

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
        super::common::record_key_from_key_ref(key)
    }

    fn datetime(value: &str) -> SurrealResult<Datetime> {
        value.parse::<Datetime>().map_err(|error| {
            SurrealError::Record(format!("invalid automation timestamp {value:?}: {error}"))
        })
    }

    /// Deterministic occurrence receipt id: one receipt per (job, occurrence),
    /// which the unique index also enforces. The timestamp is canonicalized so
    /// every spelling of one instant addresses the same receipt.
    fn receipt_id(job_id: &str, occurrence_at: &str) -> String {
        use sha2::Digest;
        let canonical = occurrence_at
            .parse::<Datetime>()
            .map(|at| at.to_string())
            .unwrap_or_else(|_| occurrence_at.to_string());
        let mut digest = sha2::Sha256::new();
        digest.update(job_id.as_bytes());
        digest.update([0]);
        digest.update(canonical.as_bytes());
        format!("receipt_{}", hex::encode(digest.finalize()))
    }

    /// Deterministic run id reserved for an occurrence. Deriving it from the
    /// occurrence is the durable link between receipt and run without a new
    /// schema field.
    fn reserved_run_id(job_id: &str, occurrence_at: &str) -> String {
        use sha2::Digest;
        let canonical = occurrence_at
            .parse::<Datetime>()
            .map(|at| at.to_string())
            .unwrap_or_else(|_| occurrence_at.to_string());
        let mut digest = sha2::Sha256::new();
        digest.update(job_id.as_bytes());
        digest.update([0]);
        digest.update(canonical.as_bytes());
        digest.update([1]);
        digest.update(b"run");
        format!("run_{}", hex::encode(digest.finalize()))
    }

    /// Run one statement inside a transaction and decode its first result.
    async fn tx_rows<T>(
        tx: &mut surrealdb::method::Transaction<surrealdb::engine::any::Any>,
        statement: &str,
        bindings: Vec<Param>,
    ) -> SurrealResult<Vec<T>>
    where
        T: SurrealValue,
    {
        let mut query = tx.query(statement);
        for (key, binding) in bindings {
            query = query.bind((key, binding));
        }
        let mut response = query
            .await
            .map_err(|error| SurrealError::Query(error.to_string()))?
            .check()
            .map_err(|error| SurrealError::Query(error.to_string()))?;
        response
            .take(0)
            .map_err(|error| SurrealError::Query(error.to_string()))
    }

    async fn tx_read<T>(
        tx: &mut surrealdb::method::Transaction<surrealdb::engine::any::Any>,
        id: &RecordId,
    ) -> SurrealResult<Option<T>>
    where
        T: SurrealValue,
    {
        Ok(
            Self::tx_rows(tx, "SELECT * FROM $id;", vec![("id", value(id.clone()))])
                .await?
                .into_iter()
                .next(),
        )
    }

    /// One claim attempt inside its transaction: gate on the job and any live
    /// reservation, then reserve the occurrence.
    async fn claim_step(
        tx: &mut surrealdb::method::Transaction<surrealdb::engine::any::Any>,
        plan: &ClaimPlan,
    ) -> SurrealResult<Option<AutomationClaim>> {
        let Some(job) = Self::tx_read::<AutomationRecord>(tx, &plan.job_key).await? else {
            return Ok(None);
        };
        if plan.due_only
            && (!job.enabled || !job.next_run_at.as_ref().is_some_and(|at| at <= &plan.now))
        {
            return Ok(None);
        }
        // A live reservation of any occurrence serializes runs for one job, so
        // a recovered occurrence never races its successor.
        let open: Vec<AutomationReceiptRecord> = Self::tx_rows(
            tx,
            "SELECT * FROM automation_receipt WHERE job_id = $job AND status = 'started' \
             ORDER BY updated_at DESC LIMIT 1;",
            vec![("job", value(plan.job_key.clone()))],
        )
        .await?;
        if let Some(receipt) = open.first() {
            let run_key = Self::id(
                "automation_run",
                &Self::reserved_run_id(&plan.job_id, &receipt.occurrence_at.to_string()),
            );
            let run = Self::tx_read::<AutomationRunRecord>(tx, &run_key).await?;
            let lease_until =
                Datetime::from(DateTime::<Utc>::from(receipt.updated_at) + plan.lease);
            return Ok(match run {
                Some(run) if lease_until > plan.now => {
                    Some(AutomationClaim::InFlight(Self::run_row(run)))
                }
                // An expired reservation is recovered before new claims.
                _ => None,
            });
        }
        Self::reserve_step(tx, plan, job).await
    }

    /// Reclaim one abandoned receipt with a new fence, or reconcile it when its
    /// reserved run already reported.
    async fn recover_step(
        tx: &mut surrealdb::method::Transaction<surrealdb::engine::any::Any>,
        receipt: &AutomationReceiptRecord,
        now: &Datetime,
    ) -> SurrealResult<Option<ClaimedAutomationOccurrence>> {
        let renewed: Vec<AutomationReceiptRecord> = Self::tx_rows(
            tx,
            "UPDATE $id SET updated_at = $now \
             WHERE status = 'started' AND updated_at = $previous RETURN AFTER;",
            vec![
                ("id", value(receipt.id.clone())),
                ("now", value(*now)),
                ("previous", value(receipt.updated_at)),
            ],
        )
        .await?;
        let Some(receipt) = renewed.into_iter().next() else {
            return Ok(None);
        };
        let Some(job) = Self::tx_read::<AutomationRecord>(tx, &receipt.job_id).await? else {
            return Ok(None);
        };
        let job_row = Self::automation_row(job);
        let occurrence_text = receipt.occurrence_at.to_string();
        let run_record_id = Self::reserved_run_id(&job_row.id, &occurrence_text);
        let run_key = Self::id("automation_run", &run_record_id);
        let run: Vec<AutomationRunRecord> =
            match Self::tx_read::<AutomationRunRecord>(tx, &run_key).await? {
                Some(run) if run.status != "running" => {
                    // The reserved attempt already reported; reconcile the
                    // receipt instead of re-running it.
                    let status = if matches!(run.status.as_str(), "ok" | "skipped") {
                        "completed"
                    } else {
                        "failed"
                    };
                    Self::tx_rows::<AutomationReceiptRecord>(
                        tx,
                        "UPDATE $id SET status = $status, updated_at = $now;",
                        vec![
                            ("id", value(receipt.id)),
                            ("status", value(status.to_string())),
                            ("now", value(*now)),
                        ],
                    )
                    .await?;
                    return Ok(None);
                }
                Some(_) => {
                    // A new fence invalidates the crashed owner's finish.
                    Self::tx_rows(
                        tx,
                        "UPDATE $id SET started_at = $now WHERE status = 'running' RETURN AFTER;",
                        vec![("id", value(run_key.clone())), ("now", value(*now))],
                    )
                    .await?
                }
                None => {
                    let run = AutomationRunRecord {
                        id: run_key.clone(),
                        record_id: run_record_id,
                        job_id: receipt.job_id,
                        status: "running".to_string(),
                        trigger: "scheduled".to_string(),
                        started_at: *now,
                        finished_at: None,
                        duration_ms: None,
                        output: None,
                        error: None,
                        silent: false,
                    };
                    Self::tx_rows::<AutomationRunRecord>(
                        tx,
                        "CREATE $id CONTENT $record;",
                        vec![("id", value(run_key)), ("record", value(run.clone()))],
                    )
                    .await?;
                    vec![run]
                }
            };
        let Some(run) = run.into_iter().next() else {
            return Ok(None);
        };
        Ok(Some(ClaimedAutomationOccurrence {
            next_run_at: job_row.next_run_at.clone(),
            job: job_row,
            occurrence_at: occurrence_text,
            receipt_id: receipt.record_id,
            run: Self::run_row(run),
            reclaimed: true,
        }))
    }

    /// Reserve the occurrence: the schedule CAS, the occurrence receipt and the
    /// run record commit together, so a crash leaves a recoverable occurrence.
    async fn reserve_step(
        tx: &mut surrealdb::method::Transaction<surrealdb::engine::any::Any>,
        plan: &ClaimPlan,
        job: AutomationRecord,
    ) -> SurrealResult<Option<AutomationClaim>> {
        let armed = job.next_run_at;
        let occurrence = armed.unwrap_or(plan.now);
        let occurrence_text = occurrence.to_string();
        let job_before = Self::automation_row(job);
        // An unarmed (manual ad-hoc) claim leaves the schedule untouched, so it
        // must not report a successor that was never written.
        let claimed_next = if armed.is_some() {
            plan.next.as_ref().map(|at| at.to_string())
        } else {
            None
        };
        if armed.is_some() {
            // Single-winner gate: only one claim may advance the schedule.
            let advanced: Vec<AutomationRecord> = Self::tx_rows(
                tx,
                "UPDATE $id SET next_run_at = $next, updated_at = $now \
                 WHERE next_run_at = $occurrence RETURN BEFORE;",
                vec![
                    ("id", value(plan.job_key.clone())),
                    ("next", optional(plan.next)),
                    ("now", value(plan.now)),
                    ("occurrence", value(occurrence)),
                ],
            )
            .await?;
            if advanced.is_empty() {
                return Ok(None);
            }
        }
        let receipt_id = Self::receipt_id(&plan.job_id, &occurrence_text);
        let receipt_key = Self::id("automation_receipt", &receipt_id);
        let run_record_id = Self::reserved_run_id(&plan.job_id, &occurrence_text);
        let run_key = Self::id("automation_run", &run_record_id);
        let receipt = Self::tx_read::<AutomationReceiptRecord>(tx, &receipt_key).await?;
        match receipt {
            Some(receipt) if receipt.status != "started" => {
                let run = Self::tx_read::<AutomationRunRecord>(tx, &run_key).await?;
                Ok(Some(AutomationClaim::Consumed {
                    job: job_before,
                    run: run.map(Self::run_row),
                }))
            }
            Some(_) => {
                let run = Self::tx_read::<AutomationRunRecord>(tx, &run_key).await?;
                Ok(run.map(|run| AutomationClaim::InFlight(Self::run_row(run))))
            }
            None => {
                let created_at = plan.now;
                let receipt = AutomationReceiptRecord {
                    id: receipt_key.clone(),
                    record_id: receipt_id.clone(),
                    job_id: plan.job_key.clone(),
                    occurrence_at: occurrence,
                    status: "started".to_string(),
                    created_at,
                    updated_at: created_at,
                };
                Self::tx_rows::<AutomationReceiptRecord>(
                    tx,
                    "CREATE $id CONTENT $record;",
                    vec![("id", value(receipt_key)), ("record", value(receipt))],
                )
                .await?;
                let run = AutomationRunRecord {
                    id: run_key.clone(),
                    record_id: run_record_id,
                    job_id: plan.job_key.clone(),
                    status: "running".to_string(),
                    trigger: plan.trigger.clone(),
                    started_at: plan.now,
                    finished_at: None,
                    duration_ms: None,
                    output: None,
                    error: None,
                    silent: false,
                };
                Self::tx_rows::<AutomationRunRecord>(
                    tx,
                    "CREATE $id CONTENT $record;",
                    vec![("id", value(run_key)), ("record", value(run.clone()))],
                )
                .await?;
                Ok(Some(AutomationClaim::Reserved(
                    ClaimedAutomationOccurrence {
                        job: job_before,
                        occurrence_at: occurrence_text,
                        next_run_at: claimed_next,
                        receipt_id,
                        run: Self::run_row(run),
                        reclaimed: false,
                    },
                )))
            }
        }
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

    fn scoped_automation_record(
        row: &AutomationRow,
        owner: &str,
    ) -> SurrealResult<AutomationRecord> {
        let mut record = Self::automation_record(row)?;
        // CONTENT replaces the whole record, so the caller must not be able to
        // persist a different owner than the one this repository is scoped to.
        record.owner_id = Some(owner.to_owned());
        Ok(record)
    }

    fn update_automation_params(record: &AutomationRecord, owner: &str) -> Vec<Param> {
        vec![
            ("id", value(record.id.clone())),
            ("record", value(record.clone())),
            ("owner", value(owner.to_owned())),
        ]
    }

    fn delete_automation_params(id: &str, owner: &str) -> Vec<Param> {
        vec![
            ("id", value(Self::id("automation", id))),
            ("owner", value(owner.to_owned())),
        ]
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
        let record_id = Self::receipt_id(job_id, occurrence_at);
        let now = Datetime::now();
        let receipt = AutomationReceiptRecord {
            id: Self::id("automation_receipt", &record_id),
            record_id: record_id.clone(),
            job_id: job,
            occurrence_at: occurrence,
            status: "started".to_string(),
            created_at: now,
            updated_at: now,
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
        let record =
            Self::scoped_automation_record(job, &self.owner_id).map_err(Self::storage_error)?;
        let rows = self
            .engine
            .query_with::<AutomationRecord>(
                UPDATE_AUTOMATION_STATEMENT,
                Self::update_automation_params(&record, &self.owner_id),
            )
            .await
            .map_err(Self::storage_error)?;
        Ok(!rows.is_empty())
    }

    async fn delete_automation(&self, id: &str) -> Result<bool> {
        let rows = self
            .engine
            .query_with::<AutomationRecord>(
                DELETE_AUTOMATION_STATEMENT,
                Self::delete_automation_params(id, &self.owner_id),
            )
            .await
            .map_err(Self::storage_error)?;
        Ok(!rows.is_empty())
    }

    async fn list_due_automations(&self, now: &str, limit: usize) -> Result<Vec<AutomationRow>> {
        let now = Self::datetime(now).map_err(Self::storage_error)?;
        let limit = limit.clamp(1, 64) as i64;
        let due: Vec<AutomationRecord> = self
            .engine
            .query_with(
                "SELECT * FROM automation WHERE enabled = true AND next_run_at != NONE AND next_run_at <= $now \
                 ORDER BY next_run_at ASC, record_id ASC LIMIT $limit;",
                vec![("now", value(now)), ("limit", value(limit))],
            )
            .await
            .map_err(Self::storage_error)?;
        Ok(due.into_iter().map(Self::automation_row).collect())
    }

    async fn claim_automation_occurrence(
        &self,
        request: AutomationClaimRequest<'_>,
    ) -> Result<Option<AutomationClaim>> {
        let plan = ClaimPlan {
            job_key: Self::id("automation", request.job_id),
            job_id: request.job_id.to_string(),
            trigger: request.trigger.to_string(),
            now: Self::datetime(request.now).map_err(Self::storage_error)?,
            next: request
                .next_run_at
                .map(Self::datetime)
                .transpose()
                .map_err(Self::storage_error)?,
            due_only: request.due_only,
            lease: Duration::seconds(request.lease_seconds.max(1)),
        };
        self.engine
            .transaction_with_retry(move || {
                let plan = plan.clone();
                move |transaction| {
                    Box::pin(async move { Self::claim_step(transaction, &plan).await })
                }
            })
            .await
            .map_err(Self::storage_error)
    }

    async fn recover_automation_occurrences(
        &self,
        now: &str,
        older_than: &str,
        limit: usize,
    ) -> Result<Vec<ClaimedAutomationOccurrence>> {
        let now = Self::datetime(now).map_err(Self::storage_error)?;
        let cutoff = Self::datetime(older_than).map_err(Self::storage_error)?;
        let limit = limit.clamp(1, 64) as i64;
        let abandoned: Vec<AutomationReceiptRecord> = self
            .engine
            .query_with(
                "SELECT * FROM automation_receipt WHERE status = 'started' AND updated_at <= $cutoff \
                 ORDER BY updated_at ASC LIMIT $limit;",
                vec![("cutoff", value(cutoff)), ("limit", value(limit))],
            )
            .await
            .map_err(Self::storage_error)?;
        let mut recovered = Vec::with_capacity(abandoned.len());
        for receipt in abandoned {
            let claim = self
                .engine
                .transaction_with_retry(move || {
                    let receipt = receipt.clone();
                    move |transaction| {
                        Box::pin(
                            async move { Self::recover_step(transaction, &receipt, &now).await },
                        )
                    }
                })
                .await
                .map_err(Self::storage_error)?;
            if let Some(claim) = claim {
                recovered.push(claim);
            }
        }
        Ok(recovered)
    }

    async fn renew_automation_occurrence(
        &self,
        run_id: &str,
        receipt_id: &str,
        fence: &str,
        now: &str,
    ) -> Result<bool> {
        let now = Self::datetime(now).map_err(Self::storage_error)?;
        let fence = Self::datetime(fence).map_err(Self::storage_error)?;
        let run_key = Self::id("automation_run", run_id);
        let receipt_key = Self::id("automation_receipt", receipt_id);
        self.engine
            .transaction_with_retry(move || {
                let run_key = run_key.clone();
                let receipt_key = receipt_key.clone();
                move |transaction| {
                    Box::pin(async move {
                        let run =
                            Self::tx_read::<AutomationRunRecord>(transaction, &run_key).await?;
                        let Some(run) = run else {
                            return Ok(false);
                        };
                        if run.status != "running" || run.started_at != fence {
                            return Ok(false);
                        }
                        let renewed: Vec<AutomationReceiptRecord> = Self::tx_rows(
                            transaction,
                            "UPDATE $id SET updated_at = $now \
                                 WHERE status = 'started' RETURN AFTER;",
                            vec![("id", value(receipt_key)), ("now", value(now))],
                        )
                        .await?;
                        Ok(!renewed.is_empty())
                    })
                }
            })
            .await
            .map_err(Self::storage_error)
    }

    async fn complete_automation_occurrence(
        &self,
        completion: &AutomationRunCompletion,
    ) -> Result<bool> {
        let run_key = Self::id("automation_run", &completion.run_id);
        let receipt_key = Self::id("automation_receipt", &completion.receipt_id);
        let fence = Self::datetime(&completion.fence).map_err(Self::storage_error)?;
        let finished = Self::datetime(&completion.finished_at).map_err(Self::storage_error)?;
        let status = completion.status.clone();
        // A failed execution is terminal for the attempt but is deliberately
        // not "completed": history must distinguish it from a delivered run.
        let receipt_status = if matches!(status.as_str(), "ok" | "skipped") {
            "completed"
        } else {
            "failed"
        };
        let duration = completion.duration_ms;
        let output = completion.output.clone();
        let error = completion.error.clone();
        let silent = completion.silent;
        self.engine
            .transaction_with_retry(move || {
                let run_key = run_key.clone();
                let receipt_key = receipt_key.clone();
                let status = status.clone();
                let receipt_status = receipt_status.to_string();
                let output = output.clone();
                let error = error.clone();
                move |transaction| {
                    Box::pin(async move {
                        let updated: Vec<AutomationRunRecord> = Self::tx_rows(
                            transaction,
                            "UPDATE $id SET status = $status, finished_at = $finished, \
                                 duration_ms = $duration, output = $output, error = $error, \
                                 silent = $silent WHERE status = 'running' AND started_at = $fence \
                                 RETURN AFTER;",
                            vec![
                                ("id", value(run_key)),
                                ("status", value(status)),
                                ("finished", value(finished)),
                                ("duration", value(duration)),
                                ("output", optional(output)),
                                ("error", optional(error)),
                                ("silent", value(silent)),
                                ("fence", value(fence)),
                            ],
                        )
                        .await?;
                        if updated.is_empty() {
                            // The attempt was superseded; never close its successor's receipt.
                            return Ok(false);
                        }
                        let receipts: Vec<AutomationReceiptRecord> = Self::tx_rows(
                            transaction,
                            "UPDATE $id SET status = $status, updated_at = $now \
                                 WHERE status = 'started' RETURN AFTER;",
                            vec![
                                ("id", value(receipt_key)),
                                ("status", value(receipt_status)),
                                ("now", value(finished)),
                            ],
                        )
                        .await?;
                        if receipts.is_empty() {
                            return Err(SurrealError::Query(
                                "the automation occurrence is no longer claimed".into(),
                            ));
                        }
                        Ok(true)
                    })
                }
            })
            .await
            .map_err(Self::storage_error)
    }

    async fn find_in_flight_automation_run(
        &self,
        job_id: &str,
    ) -> Result<Option<AutomationRunRow>> {
        let receipts: Vec<AutomationReceiptRecord> = self
            .engine
            .query_with(
                "SELECT * FROM automation_receipt WHERE job_id = $job AND status = 'started' \
                 ORDER BY updated_at DESC LIMIT 1;",
                vec![("job", value(Self::id("automation", job_id)))],
            )
            .await
            .map_err(Self::storage_error)?;
        let Some(receipt) = receipts.into_iter().next() else {
            return Ok(None);
        };
        let run_key = Self::id(
            "automation_run",
            &Self::reserved_run_id(job_id, &receipt.occurrence_at.to_string()),
        );
        self.engine
            .db()
            .select(run_key)
            .await
            .map_err(Self::storage_error)
            .map(|run: Option<AutomationRunRecord>| run.map(Self::run_row))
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

#[cfg(test)]
mod tests {
    use super::*;

    // SQL-shape assertions only. There is no embedded engine to open, so
    // these pure checks avoid the external SurrealDB test store; they pin the
    // exact predicate and bindings that keep update/delete inside the
    // repository's owner scope.

    fn foreign_owner_row() -> AutomationRow {
        AutomationRow {
            id: "job-1".to_string(),
            name: "nightly".to_string(),
            schedule_json: "{}".to_string(),
            payload_json: "{}".to_string(),
            session_target: "isolated".to_string(),
            thread_id: None,
            enabled: true,
            keep_after_run: false,
            tools: "memory_search".to_string(),
            model: None,
            delivery: "none".to_string(),
            delivery_url: None,
            owner_id: Some("tenant-b".to_string()),
            state_json: "{}".to_string(),
            pacing_json: None,
            spec_json: None,
            next_run_at: None,
            last_run_at: None,
            last_status: None,
            consecutive_errors: 0,
            created_at: "2026-01-01T00:00:00Z".to_string(),
            updated_at: "2026-01-01T00:00:00Z".to_string(),
        }
    }

    #[test]
    fn update_cannot_take_over_or_match_a_foreign_owner_row() {
        let row = foreign_owner_row();
        let record =
            SurrealAutomationRepository::scoped_automation_record(&row, "tenant-a").unwrap();
        assert_eq!(
            record.id,
            SurrealAutomationRepository::id("automation", &row.id)
        );
        assert_eq!(record.owner_id.as_deref(), Some("tenant-a"));

        assert!(
            UPDATE_AUTOMATION_STATEMENT.contains("WHERE owner_id = $owner"),
            "update must be owner-scoped: {UPDATE_AUTOMATION_STATEMENT}"
        );
        let params = SurrealAutomationRepository::update_automation_params(&record, "tenant-a");
        assert_eq!(params.len(), 3, "id, record and owner must be bound");
        assert_eq!(
            params
                .iter()
                .find(|(key, _)| *key == "owner")
                .map(|(_, bound)| bound),
            Some(&value("tenant-a".to_owned())),
            "owner binding must come from the repository owner"
        );
        assert!(
            !params
                .iter()
                .any(|(_, bound)| *bound == value("tenant-b".to_owned())),
            "the written record must never carry the foreign owner"
        );
    }

    #[test]
    fn delete_is_scoped_to_the_repository_owner() {
        assert!(
            DELETE_AUTOMATION_STATEMENT.contains("WHERE owner_id = $owner"),
            "delete must be owner-scoped: {DELETE_AUTOMATION_STATEMENT}"
        );
        let params = SurrealAutomationRepository::delete_automation_params("job-1", "tenant-a");
        assert_eq!(params.len(), 2, "id and owner must be bound");
        assert_eq!(
            params
                .iter()
                .find(|(key, _)| *key == "owner")
                .map(|(_, bound)| bound),
            Some(&value("tenant-a".to_owned()))
        );
        assert!(
            !params
                .iter()
                .any(|(_, bound)| *bound == value("tenant-b".to_owned())),
            "a foreign owner must never be bound to the delete"
        );
    }

    // The tests below exercise the durable claim against the isolated external
    // SurrealDB test store (never an embedded engine).

    fn job(id: &str, next_run_at: Option<String>) -> AutomationRow {
        let now = chrono::Utc::now().to_rfc3339();
        AutomationRow {
            id: id.to_string(),
            name: "nightly".to_string(),
            schedule_json:
                r#"{"kind":"every","every_seconds":300,"anchor":"2026-01-01T00:00:00Z"}"#
                    .to_string(),
            payload_json: r#"{"kind":"system_event","text":"check"}"#.to_string(),
            session_target: "isolated".to_string(),
            thread_id: None,
            enabled: true,
            keep_after_run: false,
            tools: String::new(),
            model: None,
            delivery: "none".to_string(),
            delivery_url: None,
            owner_id: Some("owner-a".to_string()),
            state_json: "{}".to_string(),
            pacing_json: None,
            spec_json: None,
            next_run_at,
            last_run_at: None,
            last_status: None,
            consecutive_errors: 0,
            created_at: now.clone(),
            updated_at: now,
        }
    }

    async fn repository() -> SurrealAutomationRepository {
        let engine = SurrealEngine::open_isolated()
            .await
            .expect("open the isolated external SurrealDB test store");
        SurrealAutomationRepository::new(engine, "owner-a")
    }

    async fn reserve(
        repository: &SurrealAutomationRepository,
        job_id: &str,
        now: &str,
        next: &str,
    ) -> ClaimedAutomationOccurrence {
        match repository
            .claim_automation_occurrence(AutomationClaimRequest {
                job_id,
                now,
                next_run_at: Some(next),
                trigger: "scheduled",
                lease_seconds: 60,
                due_only: true,
            })
            .await
            .expect("claim the occurrence")
        {
            Some(AutomationClaim::Reserved(claimed)) => claimed,
            other => panic!("expected a reservation, got {other:?}"),
        }
    }

    fn completion(
        claim: &ClaimedAutomationOccurrence,
        status: &str,
        finished_at: &str,
    ) -> AutomationRunCompletion {
        AutomationRunCompletion {
            run_id: claim.run.id.clone(),
            receipt_id: claim.receipt_id.clone(),
            fence: claim.run.started_at.clone(),
            status: status.to_string(),
            finished_at: finished_at.to_string(),
            duration_ms: 5,
            output: Some("done".to_string()),
            error: None,
            silent: false,
        }
    }

    #[tokio::test]
    async fn a_due_occurrence_is_reserved_once_with_its_run() {
        let repository = repository().await;
        let due = (chrono::Utc::now() - chrono::Duration::minutes(1)).to_rfc3339();
        repository
            .insert_automation(&job("job-claim", Some(due)))
            .await
            .unwrap();
        let now = chrono::Utc::now().to_rfc3339();
        let next = (chrono::Utc::now() + chrono::Duration::minutes(5)).to_rfc3339();

        let claimed = reserve(&repository, "job-claim", &now, &next).await;
        assert_eq!(claimed.run.status, "running");
        assert!(!claimed.reclaimed);
        let stored = repository
            .get_automation("job-claim")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            stored
                .next_run_at
                .as_deref()
                .and_then(|at| DateTime::parse_from_rfc3339(at).ok()),
            DateTime::parse_from_rfc3339(&next).ok(),
            "the claim advances the schedule"
        );
        assert_eq!(
            repository
                .list_automation_runs("job-claim", 10)
                .await
                .unwrap()
                .len(),
            1,
            "the run is reserved before dispatch"
        );

        let second = repository
            .claim_automation_occurrence(AutomationClaimRequest {
                job_id: "job-claim",
                now: &now,
                next_run_at: Some(&next),
                trigger: "scheduled",
                lease_seconds: 60,
                due_only: false,
            })
            .await
            .unwrap();
        assert!(
            matches!(second, Some(AutomationClaim::InFlight(_)) | None),
            "a live reservation is never claimed twice"
        );
        assert_eq!(
            repository
                .list_automation_runs("job-claim", 10)
                .await
                .unwrap()
                .len(),
            1
        );
    }

    #[tokio::test]
    async fn an_expired_reservation_is_recovered_with_a_new_fence() {
        let repository = repository().await;
        let due = (chrono::Utc::now() - chrono::Duration::minutes(1)).to_rfc3339();
        repository
            .insert_automation(&job("job-crash", Some(due)))
            .await
            .unwrap();
        let claimed_at = chrono::Utc::now();
        let next = (claimed_at + chrono::Duration::minutes(5)).to_rfc3339();
        let claim = reserve(&repository, "job-crash", &claimed_at.to_rfc3339(), &next).await;

        let recovered_at = claimed_at + chrono::Duration::seconds(61);
        let recovered = repository
            .recover_automation_occurrences(
                &recovered_at.to_rfc3339(),
                &(claimed_at + chrono::Duration::seconds(1)).to_rfc3339(),
                10,
            )
            .await
            .unwrap();
        assert_eq!(recovered.len(), 1);
        assert!(recovered[0].reclaimed);
        assert_ne!(
            recovered[0].run.started_at, claim.run.started_at,
            "recovery takes a new fence"
        );

        let stale = repository
            .complete_automation_occurrence(&completion(&claim, "ok", &recovered_at.to_rfc3339()))
            .await
            .unwrap();
        assert!(!stale, "a superseded attempt must not record its outcome");

        let recorded = repository
            .complete_automation_occurrence(&completion(
                &recovered[0],
                "ok",
                &recovered_at.to_rfc3339(),
            ))
            .await
            .unwrap();
        assert!(recorded, "the fenced attempt records");
        let receipt = repository
            .get_automation_receipt("job-crash", &claim.occurrence_at)
            .await
            .unwrap()
            .expect("the receipt exists");
        assert_eq!(receipt.status, "completed");
    }

    #[tokio::test]
    async fn a_failed_execution_is_recorded_but_never_completed() {
        let repository = repository().await;
        let due = (chrono::Utc::now() - chrono::Duration::minutes(1)).to_rfc3339();
        repository
            .insert_automation(&job("job-fail", Some(due)))
            .await
            .unwrap();
        let now = chrono::Utc::now();
        let next = (now + chrono::Duration::minutes(5)).to_rfc3339();
        let claim = reserve(&repository, "job-fail", &now.to_rfc3339(), &next).await;

        assert!(repository
            .complete_automation_occurrence(&completion(
                &claim,
                "error",
                &(now + chrono::Duration::seconds(1)).to_rfc3339(),
            ))
            .await
            .unwrap());
        let receipt = repository
            .get_automation_receipt("job-fail", &claim.occurrence_at)
            .await
            .unwrap()
            .expect("the receipt exists");
        assert_eq!(receipt.status, "failed");
        assert_ne!(receipt.status, "completed");
    }

    #[tokio::test]
    async fn a_consumed_occurrence_is_reported_not_reserved_again() {
        let repository = repository().await;
        let due = (chrono::Utc::now() - chrono::Duration::minutes(1)).to_rfc3339();
        repository
            .insert_automation(&job("job-replay", Some(due.clone())))
            .await
            .unwrap();
        let now = chrono::Utc::now();
        let next = (now + chrono::Duration::minutes(5)).to_rfc3339();
        let claim = reserve(&repository, "job-replay", &now.to_rfc3339(), &next).await;
        repository
            .complete_automation_occurrence(&completion(
                &claim,
                "ok",
                &(now + chrono::Duration::seconds(1)).to_rfc3339(),
            ))
            .await
            .unwrap();

        // A replay re-arms the past instant; it must observe the consumed
        // occurrence instead of reserving a second run.
        let mut row = repository
            .get_automation("job-replay")
            .await
            .unwrap()
            .unwrap();
        row.next_run_at = Some(due);
        repository.update_automation(&row).await.unwrap();
        let replay = repository
            .claim_automation_occurrence(AutomationClaimRequest {
                job_id: "job-replay",
                now: &chrono::Utc::now().to_rfc3339(),
                next_run_at: Some(&next),
                trigger: "manual",
                lease_seconds: 60,
                due_only: false,
            })
            .await
            .unwrap();
        match replay {
            Some(AutomationClaim::Consumed { run, .. }) => {
                assert_eq!(run.expect("the existing run is returned").id, claim.run.id);
            }
            other => panic!("expected a consumed occurrence, got {other:?}"),
        }
        assert_eq!(
            repository
                .list_automation_runs("job-replay", 10)
                .await
                .unwrap()
                .len(),
            1
        );
    }
}
