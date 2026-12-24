use crate::{
    proactive_priority, validate_candidate_input, ProactiveCandidate, ProactiveCandidateDecision,
    ProactiveCandidateEvent, ProactiveCandidateInput, ProactiveCandidateRepository,
    ProactiveCandidateUpsert, ProactiveNotificationPreferences, ProactiveNotificationReceipt,
    ProactiveOutcome, ProactiveOutcomeInput, ProactivePlanApproval, ProactiveReconciliationReport,
    ProactiveSignalEvent, ProactiveSignalReceipt,
};
use async_trait::async_trait;
use chrono::{DateTime, Duration, Utc};
use phoenix_core::{PhoenixError, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use surrealdb::types::{Datetime, RecordId, RecordIdKey, SurrealValue};
use uuid::Uuid;

use super::common::storage_error;
use crate::engine::{optional, value, SurrealEngine};
use crate::repositories::common::{conflict_retry_decision, RetryDecision};
use crate::{SurrealError, SurrealResult, TaskRecord, TaskRouteRecord};

/// Attempts before a repeatedly conflicting write is reported instead of
/// retried. Bounded so a persistent conflict can never loop forever.
const RETRY_ATTEMPTS: u32 = 4;

/// High-water mark of one owner's event stream. These replace the single
/// global source cursor, which allowed a busy owner to advance past another
/// owner's still-unconsumed events (S-09).
#[derive(Debug, Clone, SurrealValue)]
struct ProactiveOwnerCursorRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    source: String,
    last_event_at: Option<Datetime>,
    last_event_id: Option<String>,
}

type OwnerCursor = (Option<Datetime>, String);

/// Read one owner's high-water mark. Task-event sweeps are owner-scoped (S-09):
/// a busy owner must never advance another owner's cursor.
async fn load_owner_cursor(
    transaction: &mut surrealdb::method::Transaction<surrealdb::engine::any::Any>,
    source: &str,
    owner_id: &str,
) -> SurrealResult<Option<OwnerCursor>> {
    let mut response = transaction
        .query("SELECT * FROM proactive_owner_cursor WHERE source = $source AND owner_id = $owner LIMIT 1;")
        .bind(("source", value(source.to_owned())))
        .bind(("owner", value(owner_id.to_owned())))
        .await
        .map_err(|error| SurrealError::Query(error.to_string()))?
        .check()
        .map_err(|error| SurrealError::Query(error.to_string()))?;
    let rows: Vec<ProactiveOwnerCursorRecord> = response
        .take(0)
        .map_err(|error| SurrealError::Record(error.to_string()))?;
    Ok(rows
        .into_iter()
        .next()
        .map(|row| (row.last_event_at, row.last_event_id.unwrap_or_default())))
}

/// Persist one owner's high-water mark, keyed by `(source, owner_id)`.
async fn save_owner_cursor(
    transaction: &mut surrealdb::method::Transaction<surrealdb::engine::any::Any>,
    source: &str,
    owner_id: &str,
    high_water: &OwnerCursor,
) -> SurrealResult<()> {
    let record_id = format!("{source}::{owner_id}");
    let record = ProactiveOwnerCursorRecord {
        id: RecordId::new("proactive_owner_cursor", record_id.as_str()),
        record_id,
        owner_id: owner_id.to_owned(),
        source: source.to_owned(),
        last_event_at: high_water.0,
        last_event_id: Some(high_water.1.clone()),
    };
    transaction
        .query("UPSERT $id CONTENT $record;")
        .bind(("id", value(record.id.clone())))
        .bind(("record", value(record)))
        .await
        .map_err(|error| SurrealError::Query(error.to_string()))?
        .check()
        .map_err(|error| SurrealError::Query(error.to_string()))?;
    Ok(())
}

/// Bounded owner enumeration for the background sweep. Only non-empty,
/// non-legacy owners are swept; each is passed to an owner-filtered query.
async fn task_event_owners(engine: &SurrealEngine) -> SurrealResult<Vec<String>> {
    #[derive(Debug, Clone, Deserialize, SurrealValue)]
    struct TaskOwnerContext {
        owner_id: String,
    }
    let rows = engine
        .query_with::<TaskOwnerContext>(
            // Distinct owners, not the first 10 000 event rows: a raw LIMIT
            // silently stopped sweeping every owner whose events fell past the
            // window. GROUP BY owner_id walks the (owner_id, created_at) index
            // and returns one row per owner however large the event table is.
            "SELECT owner_id FROM task_event WHERE owner_id != NONE GROUP BY owner_id;",
            vec![],
        )
        .await
        .map_err(|error| SurrealError::Query(error.to_string()))?;
    let mut seen = std::collections::HashSet::new();
    let mut owners = Vec::new();
    for row in rows {
        let owner = row.owner_id.trim();
        if owner.is_empty() || owner == "__legacy__" {
            continue;
        }
        if seen.insert(owner.to_owned()) {
            owners.push(owner.to_owned());
        }
    }
    Ok(owners)
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct CandidateRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    project_id: Option<String>,
    dedup_key: String,
    source: String,
    source_event_id: String,
    title: String,
    summary: String,
    evidence_json: String,
    confidence: f64,
    urgency: f64,
    impact: f64,
    risk: f64,
    priority: f64,
    rationale: String,
    status: String,
    goal_id: Option<String>,
    promoted_goal_id: Option<String>,
    dispatched_card_id: Option<String>,
    decision_reason: Option<String>,
    suppress_until: Option<Datetime>,
    snoozed_until: Option<Datetime>,
    expires_at: Datetime,
    created_at: Datetime,
    updated_at: Datetime,
    last_seen_at: Datetime,
    score_version: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct CandidateEventRecord {
    id: RecordId,
    record_id: String,
    candidate_id: RecordId,
    owner_id: String,
    event_type: String,
    from_status: Option<String>,
    to_status: Option<String>,
    details_json: String,
    created_at: Datetime,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct SignalReceiptRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    source: String,
    source_event_id: String,
    candidate_id: Option<RecordId>,
    outcome: String,
    created_at: Datetime,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct SignalInboxRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    source: String,
    origin: Option<String>,
    source_event_id: String,
    input_json: String,
    status: String,
    attempts: i64,
    cycle_attempts: i64,
    retry_cycles: i64,
    available_at: Datetime,
    lease_until: Option<Datetime>,
    lease_token: Option<String>,
    last_error: Option<String>,
    created_at: Datetime,
    updated_at: Datetime,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct SignalEventRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    signal_id: RecordId,
    event_type: String,
    details_json: String,
    created_at: Datetime,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct ProactiveSourceCursorRecord {
    id: RecordId,
    record_id: String,
    source: String,
    last_event_at: Option<Datetime>,
    last_event_id: Option<String>,
    updated_at: Datetime,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct ProactiveNotificationPreferenceRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    enabled: bool,
    minimum_priority: f64,
    quiet_start: Option<String>,
    quiet_end: Option<String>,
    timezone: String,
    updated_at: Datetime,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct ProactiveNotificationOutboxRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    candidate_id: RecordId,
    state: String,
    attempts: i64,
    cycle_attempts: i64,
    channel: String,
    available_at: Datetime,
    lease_until: Option<Datetime>,
    lease_token: Option<String>,
    delivered_at: Option<Datetime>,
    last_error: Option<String>,
    created_at: Datetime,
    updated_at: Datetime,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct ProactivePlanApprovalRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    candidate_id: RecordId,
    goal_id: RecordId,
    plan_digest: String,
    state: String,
    approved_at: Datetime,
    activated_at: Option<Datetime>,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct ProactiveGoalEventRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    goal_id: RecordId,
    seq: i64,
    kind: String,
    from_state: Option<String>,
    to_state: Option<String>,
    detail: String,
    created_at: Datetime,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct ProactiveOutcomeRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    candidate_id: RecordId,
    kind: String,
    source: String,
    rating: Option<i64>,
    detail: String,
    created_at: Datetime,
}

#[derive(Debug, Clone, Deserialize, SurrealValue)]
struct GoalEventCursor {
    seq: i64,
}

#[derive(Debug, Clone, Deserialize, SurrealValue)]
struct StatusCount {
    status: String,
    total: i64,
}

#[derive(Debug, Clone, Deserialize, SurrealValue)]
struct StateCount {
    state: String,
    total: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct DependencyEdge {
    task: RecordId,
    dependency: RecordId,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct PhoenixTaskEventRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    task_id: RecordId,
    #[serde(default)]
    seq: i64,
    kind: String,
    to_state: Option<String>,
    detail: String,
    created_at: Datetime,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct ScheduledFailureEventRecord {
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

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct ScheduledFailureJobContext {
    record_id: String,
    name: String,
    owner_id: Option<String>,
}

#[derive(Debug, Clone, Deserialize, SurrealValue)]
struct FailedRunContext {
    record_id: String,
    owner_id: String,
    state: String,
    error: Option<String>,
    output: Option<String>,
    failure_class: Option<String>,
    started_at: Datetime,
    finished_at: Option<Datetime>,
    goal_id: Option<RecordId>,
}

#[derive(Debug, Clone, Deserialize, SurrealValue)]
struct CompletedGoalContext {
    record_id: String,
    owner_id: String,
    title: String,
    completed_at: Option<Datetime>,
    result: Option<String>,
}

#[derive(Debug, Clone, Deserialize, SurrealValue)]
struct GoalTaskState {
    state: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct FailedTaskContext {
    record_id: String,
    owner_id: String,
    title: String,
    error: Option<String>,
    attempt: i64,
    max_attempts: i64,
    goal_id: Option<RecordId>,
}

#[derive(Debug, Clone, Deserialize, SurrealValue)]
struct StalledTaskContext {
    record_id: String,
    owner_id: String,
    goal_id: Option<RecordId>,
    title: String,
    state: String,
    error: Option<String>,
    updated_at: Datetime,
    lease_expires: Option<Datetime>,
}

#[derive(Debug, Clone, Deserialize, SurrealValue)]
struct TaskFreshnessContext {
    state: String,
    updated_at: Datetime,
}

#[derive(Debug, Clone, Deserialize, SurrealValue)]
struct ProspectiveMemoryFreshnessContext {
    state: String,
    due_at: Option<Datetime>,
}

#[derive(Debug, Clone, Deserialize, SurrealValue)]
struct DueProspectiveMemoryContext {
    record_id: String,
    owner_id: String,
    scope: String,
    intent: String,
    due_at: Datetime,
    source_id: Option<String>,
}

#[derive(Debug, Clone, Deserialize, SurrealValue)]
struct ReadyTaskContext {
    record_id: String,
    title: String,
    state: String,
    goal_id: Option<RecordId>,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct SignalInboxIdentity {
    record_id: String,
}

#[derive(Clone)]
pub struct SurrealProactiveCandidateRepository {
    engine: SurrealEngine,
}

impl SurrealProactiveCandidateRepository {
    const SIGNAL_MAX_ATTEMPTS: i64 = 8;

    pub fn new(engine: SurrealEngine) -> Self {
        Self { engine }
    }

    fn id(table: &str, key: &str) -> RecordId {
        RecordId::new(table, key)
    }

    async fn source_signal_is_current(
        &self,
        owner_id: &str,
        input: &ProactiveCandidateInput,
    ) -> Result<bool> {
        let Some(evidence) = input.evidence.as_array().and_then(|items| items.first()) else {
            return if input.source == "phoenix_task_stalled" || input.source == "phoenix_memory_due"
            {
                Ok(false)
            } else {
                Ok(true)
            };
        };
        if input.source == "phoenix_memory_due" {
            let Some(memory_id) = evidence
                .get("memory_id")
                .and_then(serde_json::Value::as_str)
            else {
                return Ok(false);
            };
            let Some(due_at) = evidence.get("due_at").and_then(serde_json::Value::as_str) else {
                return Ok(false);
            };
            let rows = self.engine.query_with::<ProspectiveMemoryFreshnessContext>(
                "SELECT state, due_at FROM memory_prospective WHERE owner_id = $owner AND record_id = $memory LIMIT 1;",
                vec![
                    ("owner", value(owner_id.to_owned())),
                    ("memory", value(memory_id.to_owned())),
                ],
            ).await.map_err(storage_error)?;
            return Ok(rows.first().is_some_and(|memory| {
                memory.state == "pending"
                    && memory
                        .due_at
                        .as_ref()
                        .is_some_and(|current| current.to_string() == due_at)
            }));
        }
        if input.source != "phoenix_task_stalled" {
            return Ok(true);
        }
        let Some(task_id) = evidence.get("task_id").and_then(serde_json::Value::as_str) else {
            return Ok(false);
        };
        let Some(state) = evidence.get("state").and_then(serde_json::Value::as_str) else {
            return Ok(false);
        };
        let Some(updated_at) = evidence
            .get("updated_at")
            .and_then(serde_json::Value::as_str)
        else {
            return Ok(false);
        };
        let rows = self.engine.query_with::<TaskFreshnessContext>(
            "SELECT state, updated_at FROM task WHERE owner_id = $owner AND record_id = $task LIMIT 1;",
            vec![
                ("owner", value(owner_id.to_owned())),
                ("task", value(task_id.to_owned())),
            ],
        ).await.map_err(storage_error)?;
        Ok(rows
            .first()
            .is_some_and(|task| task.state == state && task.updated_at.to_string() == updated_at))
    }

    fn preference_row(
        record: ProactiveNotificationPreferenceRecord,
    ) -> ProactiveNotificationPreferences {
        ProactiveNotificationPreferences {
            owner_id: record.owner_id,
            enabled: record.enabled,
            minimum_priority: record.minimum_priority,
            quiet_start: record.quiet_start,
            quiet_end: record.quiet_end,
            timezone: record.timezone,
            updated_at: record.updated_at.to_string(),
        }
    }

    fn outcome_row(record: ProactiveOutcomeRecord) -> SurrealResult<ProactiveOutcome> {
        Ok(ProactiveOutcome {
            id: record.record_id,
            candidate_id: Self::key(&record.candidate_id.key),
            kind: record.kind,
            source: record.source,
            rating: record.rating.map(|rating| rating as i8),
            detail: serde_json::from_str(&record.detail)
                .map_err(|error| SurrealError::Record(error.to_string()))?,
            created_at: record.created_at.to_string(),
        })
    }

    fn notification_row(record: ProactiveNotificationOutboxRecord) -> ProactiveNotificationReceipt {
        ProactiveNotificationReceipt {
            id: record.record_id,
            candidate_id: Self::key(&record.candidate_id.key),
            state: record.state,
            channel: record.channel,
            available_at: record.available_at.to_string(),
            delivered_at: record.delivered_at.map(|value| value.to_string()),
            last_error: record.last_error,
            created_at: record.created_at.to_string(),
            updated_at: record.updated_at.to_string(),
        }
    }

    fn plan_approval_row(record: ProactivePlanApprovalRecord) -> ProactivePlanApproval {
        ProactivePlanApproval {
            id: record.record_id,
            candidate_id: Self::key(&record.candidate_id.key),
            goal_id: Self::key(&record.goal_id.key),
            plan_digest: record.plan_digest,
            approved_at: record.approved_at.to_string(),
        }
    }

    fn validate_preferences(preferences: &ProactiveNotificationPreferences) -> Result<()> {
        if preferences.owner_id.trim().is_empty() || preferences.owner_id.len() > 256 {
            return Err(PhoenixError::Invalid(
                "notification owner_id is required".into(),
            ));
        }
        if !preferences.minimum_priority.is_finite()
            || !(0.0..=100.0).contains(&preferences.minimum_priority)
        {
            return Err(PhoenixError::Invalid(
                "minimum_priority must be between 0 and 100".into(),
            ));
        }
        if preferences.quiet_start.is_some() != preferences.quiet_end.is_some() {
            return Err(PhoenixError::Invalid(
                "quiet_start and quiet_end must be configured together".into(),
            ));
        }
        for time in [&preferences.quiet_start, &preferences.quiet_end]
            .into_iter()
            .flatten()
        {
            if chrono::NaiveTime::parse_from_str(time, "%H:%M").is_err() {
                return Err(PhoenixError::Invalid(
                    "quiet hours must use HH:MM local time".into(),
                ));
            }
        }
        if preferences.timezone.parse::<chrono_tz::Tz>().is_err() {
            return Err(PhoenixError::Invalid(
                "timezone must be a valid IANA timezone".into(),
            ));
        }
        Ok(())
    }

    fn key(key: &RecordIdKey) -> String {
        super::common::record_key_from_key_ref(key)
    }

    fn digest(parts: &[&str]) -> String {
        let mut hash = Sha256::new();
        for part in parts {
            hash.update(part.as_bytes());
            hash.update([0]);
        }
        hex::encode(hash.finalize())
    }

    fn candidate_key(owner: &str, dedup_key: &str) -> String {
        format!("pcand_{}", Self::digest(&[owner, dedup_key]))
    }

    fn signal_key(owner: &str, source: &str, event_id: &str) -> String {
        format!("psig_{}", Self::digest(&[owner, source, event_id]))
    }

    fn datetime(value: &str) -> SurrealResult<Datetime> {
        value.parse::<Datetime>().map_err(|error| {
            SurrealError::Record(format!(
                "invalid proactive candidate timestamp {value:?}: {error}"
            ))
        })
    }

    fn candidate_record(
        input: &ProactiveCandidateInput,
        id: &str,
        expires_at: Datetime,
    ) -> SurrealResult<CandidateRecord> {
        let now = Datetime::now();
        let (priority, rationale) =
            proactive_priority(input.confidence, input.urgency, input.impact, input.risk);
        let evidence_json = serde_json::to_string(&input.evidence)
            .map_err(|error| SurrealError::Record(error.to_string()))?;
        Ok(CandidateRecord {
            id: Self::id("proactive_candidate", id),
            record_id: id.to_owned(),
            owner_id: input.owner_id.clone(),
            project_id: input.project_id.clone(),
            dedup_key: input.dedup_key.clone(),
            source: input.source.clone(),
            source_event_id: input.source_event_id.clone().unwrap_or_default(),
            title: input.title.trim().to_owned(),
            summary: input.summary.trim().to_owned(),
            evidence_json,
            confidence: input.confidence,
            urgency: input.urgency,
            impact: input.impact,
            risk: input.risk,
            priority,
            rationale,
            status: "proposed".to_owned(),
            goal_id: input.goal_id.clone(),
            promoted_goal_id: None,
            dispatched_card_id: None,
            decision_reason: None,
            suppress_until: None,
            snoozed_until: None,
            expires_at,
            created_at: now,
            updated_at: now,
            last_seen_at: now,
            score_version: 1,
        })
    }

    fn candidate_row(record: CandidateRecord) -> ProactiveCandidate {
        let evidence =
            serde_json::from_str(&record.evidence_json).unwrap_or(serde_json::Value::Null);
        ProactiveCandidate {
            id: record.record_id,
            owner_id: record.owner_id,
            project_id: record.project_id,
            dedup_key: record.dedup_key,
            source: record.source,
            source_event_id: (!record.source_event_id.is_empty()).then_some(record.source_event_id),
            title: record.title,
            summary: record.summary,
            evidence,
            confidence: record.confidence,
            urgency: record.urgency,
            impact: record.impact,
            risk: record.risk,
            priority: record.priority,
            rationale: record.rationale,
            status: record.status,
            goal_id: record.goal_id,
            promoted_goal_id: record.promoted_goal_id,
            dispatched_card_id: record.dispatched_card_id,
            decision_reason: record.decision_reason,
            snoozed_until: record.snoozed_until.map(|time| time.to_string()),
            expires_at: record.expires_at.to_string(),
            created_at: record.created_at.to_string(),
            updated_at: record.updated_at.to_string(),
            last_seen_at: record.last_seen_at.to_string(),
            score_version: record.score_version,
        }
    }

    fn event_row(record: CandidateEventRecord) -> ProactiveCandidateEvent {
        ProactiveCandidateEvent {
            id: record.record_id,
            candidate_id: Self::key(&record.candidate_id.key),
            event_type: record.event_type,
            from_status: record.from_status,
            to_status: record.to_status,
            details: serde_json::from_str(&record.details_json).unwrap_or(serde_json::Value::Null),
            created_at: record.created_at.to_string(),
        }
    }

    fn signal_row(record: SignalInboxRecord, deduplicated: bool) -> ProactiveSignalReceipt {
        ProactiveSignalReceipt {
            id: record.record_id,
            source: record.source,
            source_event_id: record.source_event_id,
            status: record.status,
            attempts: record.attempts,
            cycle_attempts: record.cycle_attempts,
            retry_cycles: record.retry_cycles,
            available_at: record.available_at.to_string(),
            last_error: record.last_error,
            created_at: record.created_at.to_string(),
            updated_at: record.updated_at.to_string(),
            deduplicated,
        }
    }

    fn truncate_utf8(value: &str, max_bytes: usize) -> String {
        if value.len() <= max_bytes {
            return value.to_owned();
        }
        let mut end = max_bytes;
        while !value.is_char_boundary(end) {
            end -= 1;
        }
        value[..end].to_owned()
    }

    async fn deliver_due_notifications(&self, limit: usize) -> SurrealResult<usize> {
        let batch_limit = limit.clamp(1, 50) as i64;
        let mut attempt = 0;
        loop {
            let now = Datetime::now();
            let engine = self.engine.clone();
            let result = engine.transaction(move |transaction| Box::pin(async move {
            let mut selected = transaction.query("SELECT * FROM proactive_notification_outbox WHERE available_at <= $now AND (state = 'queued' OR (state = 'leased' AND lease_until <= $now)) ORDER BY available_at ASC LIMIT $limit;")
                .bind(("now", value(now)))
                .bind(("limit", value(batch_limit)))
                .await.map_err(|error| SurrealError::Query(error.to_string()))?
                .check().map_err(|error| SurrealError::Query(error.to_string()))?;
            let receipts = selected.take::<Vec<ProactiveNotificationOutboxRecord>>(0)
                .map_err(|error| SurrealError::Record(error.to_string()))?;
            let mut delivered = 0usize;
            for mut receipt in receipts {
                let mut candidate_response = transaction.query("SELECT * FROM $id WHERE owner_id = $owner LIMIT 1;")
                    .bind(("id", value(receipt.candidate_id.clone())))
                    .bind(("owner", value(receipt.owner_id.clone())))
                    .await.map_err(|error| SurrealError::Query(error.to_string()))?
                    .check().map_err(|error| SurrealError::Query(error.to_string()))?;
                let candidate = candidate_response.take::<Vec<CandidateRecord>>(0)
                    .map_err(|error| SurrealError::Record(error.to_string()))?.into_iter().next();
                let preference_key = Self::digest(&[&receipt.owner_id]);
                let mut preference_response = transaction.query("SELECT * FROM $id WHERE owner_id = $owner LIMIT 1;")
                    .bind(("id", value(Self::id("proactive_notification_preference", &preference_key))))
                    .bind(("owner", value(receipt.owner_id.clone())))
                    .await.map_err(|error| SurrealError::Query(error.to_string()))?
                    .check().map_err(|error| SurrealError::Query(error.to_string()))?;
                let preferences = preference_response.take::<Vec<ProactiveNotificationPreferenceRecord>>(0)
                    .map_err(|error| SurrealError::Record(error.to_string()))?.into_iter().next()
                    .map(Self::preference_row);
                let candidate_eligible = candidate.as_ref().is_some_and(|candidate| candidate.status == "proposed" && candidate.expires_at > now);
                if let Some(candidate) = candidate.filter(|_| candidate_eligible) {
                    let preferences = preferences.unwrap_or_else(|| ProactiveNotificationPreferences {
                        owner_id: receipt.owner_id.clone(), enabled: true, minimum_priority: 65.0,
                        quiet_start: None, quiet_end: None, timezone: "UTC".to_owned(), updated_at: now.to_string(),
                    });
                    if !preferences.enabled || candidate.priority < preferences.minimum_priority {
                        receipt.state = "suppressed".to_owned();
                        receipt.last_error = Some("current owner notification preferences suppress this candidate".to_owned());
                    } else {
                        let defer_until = if let (Some(start), Some(end)) = (&preferences.quiet_start, &preferences.quiet_end) {
                            let start = chrono::NaiveTime::parse_from_str(start, "%H:%M").map_err(|error| SurrealError::Record(error.to_string()))?;
                            let end = chrono::NaiveTime::parse_from_str(end, "%H:%M").map_err(|error| SurrealError::Record(error.to_string()))?;
                            let zone = preferences.timezone.parse::<chrono_tz::Tz>().map_err(|error| SurrealError::Record(error.to_string()))?;
                            let local_now = Utc::now().with_timezone(&zone);
                            let local_time = local_now.time();
                            let quiet = if start <= end { local_time >= start && local_time < end } else { local_time >= start || local_time < end };
                            if quiet {
                                let end_date = if start > end && local_time >= start { local_now.date_naive().succ_opt() } else { Some(local_now.date_naive()) }
                                    .ok_or_else(|| SurrealError::Record("quiet-hour date overflow".into()))?;
                                let local_end = end_date.and_time(end);
                                Some(local_end.and_local_timezone(zone).single().or_else(|| local_end.and_local_timezone(zone).earliest())
                                    .map(|value| value.with_timezone(&Utc))
                                    .ok_or_else(|| SurrealError::Record("quiet-hour end cannot be resolved in timezone".into()))?)
                            } else { None }
                        } else { None };
                        if let Some(deferred) = defer_until {
                            receipt.state = "queued".to_owned();
                            receipt.available_at = Datetime::from(deferred);
                            receipt.last_error = None;
                        } else {
                            let notification_key = Self::digest(&[&receipt.owner_id, &receipt.record_id]);
                            let mut body = surrealdb::types::Object::new();
                            body.insert("record_id", value(notification_key));
                            body.insert("owner_id", value(receipt.owner_id.clone()));
                            body.insert("kind", value("proactive_candidate".to_owned()));
                            body.insert("title", value(candidate.title));
                            body.insert("body", value(Some(candidate.summary)));
                            body.insert("subject", value(serde_json::json!({
                                "candidate_id": Self::key(&receipt.candidate_id.key),
                                "source": candidate.source,
                                "source_event_id": candidate.source_event_id,
                                "priority": candidate.priority
                            }).to_string()));
                            body.insert("state", value("unread".to_owned()));
                            body.insert("read_at", surrealdb::types::Value::None);
                            body.insert("created_at", value(now.to_string()));
                            transaction.query("INSERT IGNORE INTO ops_notification $body;")
                                .bind(("body", surrealdb::types::Value::from(body)))
                                .await.map_err(|error| SurrealError::Query(error.to_string()))?
                                .check().map_err(|error| SurrealError::Query(error.to_string()))?;
                            receipt.state = "delivered".to_owned();
                            receipt.delivered_at = Some(now);
                            receipt.last_error = None;
                            receipt.attempts += 1;
                            receipt.cycle_attempts += 1;
                            delivered += 1;
                        }
                    }
                } else {
                    receipt.state = "suppressed".to_owned();
                    receipt.last_error = Some("candidate is no longer proposed or has expired".to_owned());
                }
                receipt.lease_until = None;
                receipt.lease_token = None;
                receipt.updated_at = now;
                transaction.query("UPDATE $id CONTENT $record WHERE owner_id = $record.owner_id;")
                    .bind(("id", value(receipt.id.clone())))
                    .bind(("record", value(receipt)))
                    .await.map_err(|error| SurrealError::Query(error.to_string()))?
                    .check().map_err(|error| SurrealError::Query(error.to_string()))?;
            }
            Ok(delivered)
            })).await;
            match result {
                Ok(delivered) => return Ok(delivered),
                Err(error) if attempt < 3 && error.is_conflict() => {
                    tokio::time::sleep(std::time::Duration::from_millis(10_u64 << attempt)).await;
                    attempt += 1;
                }
                Err(error) if error.is_conflict() => {
                    return Err(SurrealError::Transaction(
                        "retry budget exhausted for proactive notification delivery".into(),
                    ));
                }
                Err(error) => return Err(error),
            }
        }
    }

    async fn collect_scheduled_failure_signals(&self, limit: usize) -> SurrealResult<usize> {
        let cursor_id = Self::id("proactive_source_cursor", "phoenix_scheduled_failure_v1");
        self.engine.transaction(move |transaction| {
            Box::pin(async move {
                let mut cursor_response = transaction.query("SELECT * FROM $id LIMIT 1;")
                    .bind(("id", value(cursor_id.clone())))
                    .await.map_err(|error| SurrealError::Query(error.to_string()))?
                    .check().map_err(|error| SurrealError::Query(error.to_string()))?;
                let cursor = cursor_response.take::<Vec<ProactiveSourceCursorRecord>>(0)
                    .map_err(|error| SurrealError::Record(error.to_string()))?
                    .into_iter().next();
                let cursor_missing = cursor.is_none();
                let baseline = Datetime::now();
                let cursor_time = cursor.as_ref().and_then(|row| row.last_event_at).or(Some(baseline));
                let cursor_event = cursor.as_ref().and_then(|row| row.last_event_id.clone()).or_else(|| Some(String::new()));
                let mut response = transaction.query("SELECT * FROM scheduled_run WHERE status IN ['failed','succeeded','completed'] AND finished_at != NONE AND ($cursor_time = NONE OR finished_at > $cursor_time OR (finished_at = $cursor_time AND record_id > $cursor_event)) ORDER BY finished_at ASC, record_id ASC LIMIT $limit;")
                    .bind(("cursor_time", optional(cursor_time)))
                    .bind(("cursor_event", optional(cursor_event)))
                    .bind(("limit", value(limit.clamp(1, 200) as i64)))
                    .await.map_err(|error| SurrealError::Query(error.to_string()))?
                    .check().map_err(|error| SurrealError::Query(error.to_string()))?;
                let events = response.take::<Vec<ScheduledFailureEventRecord>>(0)
                    .map_err(|error| SurrealError::Record(error.to_string()))?;
                if events.is_empty() {
                    if cursor_missing {
                        let cursor = ProactiveSourceCursorRecord {
                            id: cursor_id.clone(), record_id: "phoenix_scheduled_failure_v1".into(),
                            source: "phoenix_scheduled_run".into(), last_event_at: Some(baseline),
                            last_event_id: Some(String::new()), updated_at: Datetime::now(),
                        };
                        transaction.query("CREATE $id CONTENT $record;")
                            .bind(("id", value(cursor.id.clone())))
                            .bind(("record", value(cursor)))
                            .await.map_err(|error| SurrealError::Query(error.to_string()))?
                            .check().map_err(|error| SurrealError::Query(error.to_string()))?;
                    }
                    return Ok(0);
                }
                let mut enqueued = 0;
                let mut last_event_at = None;
                let mut last_event_id = None;
                for event in &events {
                    let mut job_response = transaction.query("SELECT record_id, name, owner_id FROM $id LIMIT 1;")
                        .bind(("id", value(event.job_id.clone())))
                        .await.map_err(|error| SurrealError::Query(error.to_string()))?
                        .check().map_err(|error| SurrealError::Query(error.to_string()))?;
                    let job = job_response.take::<Vec<ScheduledFailureJobContext>>(0)
                        .map_err(|error| SurrealError::Record(error.to_string()))?.into_iter().next();
                    if let Some(job) = job.filter(|job| job.owner_id.as_deref().is_some_and(|owner| !owner.trim().is_empty() && owner.trim() != "__legacy__")) {
                        let owner_id = job.owner_id.unwrap_or_default();
                        let completed = matches!(event.status.as_str(), "succeeded" | "completed");
                        let source = "phoenix_scheduled_run".to_owned();
                        let event_id = event.record_id.clone();
                        let signal_key = Self::signal_key(&owner_id, &source, &event_id);
                        let mut exists = transaction.query("SELECT record_id FROM $id LIMIT 1;")
                            .bind(("id", value(Self::id("proactive_signal_inbox", &signal_key))))
                            .await.map_err(|error| SurrealError::Query(error.to_string()))?
                            .check().map_err(|error| SurrealError::Query(error.to_string()))?;
                        if exists.take::<Vec<SignalInboxIdentity>>(0)
                            .map_err(|error| SurrealError::Record(error.to_string()))?.is_empty()
                        {
                            let detail = Self::truncate_utf8(event.detail.as_deref().unwrap_or("No failure details were recorded."), 1_500);
                            let input = ProactiveCandidateInput {
                                owner_id: owner_id.clone(),
                                project_id: None,
                                dedup_key: format!("phoenix:scheduled-job:{}:{}", job.record_id, if completed { "completion" } else { "failure" }),
                                source: source.clone(),
                                source_event_id: Some(event_id.clone()),
                                title: format!("Scheduled job {}: {}", if completed { "completed" } else { "failed" }, Self::truncate_utf8(&job.name, 220)),
                                summary: if completed { format!("Scheduled job {} completed occurrence {}.", job.record_id, event.scheduled_instant) } else { format!("Scheduled job {} failed for occurrence {}: {}", job.record_id, event.scheduled_instant, detail) },
                                evidence: serde_json::json!([{
                                    "kind": if completed { "scheduled_run_completion" } else { "scheduled_run_failure" },
                                    "status": event.status,
                                    "trust": "untrusted_evidence",
                                    "scheduled_run_id": event.record_id,
                                    "job_id": job.record_id,
                                    "run_id": event.run_id,
                                    "scheduled_instant": event.scheduled_instant.to_string(),
                                    "started_at": event.started_at.to_string(),
                                    "finished_at": event.finished_at.as_ref().map(ToString::to_string),
                                    "detail": detail
                                }]),
                                confidence: 0.92, urgency: if completed { 0.2 } else { 0.65 }, impact: if completed { 0.35 } else { 0.6 }, risk: if completed { 0.05 } else { 0.2 },
                                goal_id: None, expires_at: None,
                            };
                            validate_candidate_input(&input).map_err(|error| SurrealError::Record(error.to_string()))?;
                            let now = Datetime::now();
                            let inbox = SignalInboxRecord {
                                id: Self::id("proactive_signal_inbox", &signal_key), record_id: signal_key,
                                owner_id, source, origin: Some("internal".into()), source_event_id: event_id,
                                input_json: serde_json::to_string(&input).map_err(|error| SurrealError::Record(error.to_string()))?,
                                status: "queued".into(), attempts: 0, cycle_attempts: 0, retry_cycles: 0,
                                available_at: now, lease_until: None, lease_token: None,
                                last_error: None, created_at: now, updated_at: now,
                            };
                            transaction.query("INSERT IGNORE INTO proactive_signal_inbox $record;")
                                .bind(("record", value(inbox)))
                                .await.map_err(|error| SurrealError::Query(error.to_string()))?
                                .check().map_err(|error| SurrealError::Query(error.to_string()))?;
                            enqueued += 1;
                        }
                    }
                    last_event_at = event.finished_at;
                    last_event_id = Some(event.record_id.clone());
                }
                let cursor = ProactiveSourceCursorRecord {
                    id: cursor_id.clone(), record_id: "phoenix_scheduled_failure_v1".into(),
                    source: "phoenix_scheduled_run".into(), last_event_at,
                    last_event_id, updated_at: Datetime::now(),
                };
                transaction.query("UPSERT $id CONTENT $record;")
                    .bind(("id", value(cursor.id.clone())))
                    .bind(("record", value(cursor)))
                    .await.map_err(|error| SurrealError::Query(error.to_string()))?
                    .check().map_err(|error| SurrealError::Query(error.to_string()))?;
                Ok(enqueued)
            })
        }).await
    }

    async fn collect_run_failure_signals(&self, limit: usize) -> SurrealResult<usize> {
        let cursor_id = Self::id("proactive_source_cursor", "phoenix_run_failure_v1");
        self.engine.transaction(move |transaction| Box::pin(async move {
            let mut cursor_response = transaction.query("SELECT * FROM $id LIMIT 1;")
                .bind(("id", value(cursor_id.clone())))
                .await.map_err(|error| SurrealError::Query(error.to_string()))?.check().map_err(|error| SurrealError::Query(error.to_string()))?;
            let cursor = cursor_response.take::<Vec<ProactiveSourceCursorRecord>>(0)
                .map_err(|error| SurrealError::Record(error.to_string()))?.into_iter().next();
            let cursor_missing = cursor.is_none();
            let baseline = Datetime::now();
            let cursor_time = cursor.as_ref().and_then(|row| row.last_event_at).unwrap_or(baseline);
            let cursor_event = cursor.as_ref().and_then(|row| row.last_event_id.clone()).unwrap_or_default();
            let mut response = transaction.query("SELECT record_id, owner_id, state, error, output, failure_class, started_at, finished_at, goal_id FROM run WHERE state IN ['failed','completed'] AND finished_at != NONE AND (finished_at > $cursor_time OR (finished_at = $cursor_time AND record_id > $cursor_event)) ORDER BY finished_at ASC, record_id ASC LIMIT $limit;")
                .bind(("cursor_time", value(cursor_time)))
                .bind(("cursor_event", value(cursor_event)))
                .bind(("limit", value(limit.clamp(1, 200) as i64)))
                .await.map_err(|error| SurrealError::Query(error.to_string()))?.check().map_err(|error| SurrealError::Query(error.to_string()))?;
            let events = response.take::<Vec<FailedRunContext>>(0)
                .map_err(|error| SurrealError::Record(error.to_string()))?;
            if events.is_empty() {
                if cursor_missing {
                    let cursor = ProactiveSourceCursorRecord { id: cursor_id.clone(), record_id: "phoenix_run_failure_v1".into(), source: "phoenix_run".into(), last_event_at: Some(baseline), last_event_id: Some(String::new()), updated_at: Datetime::now() };
                    transaction.query("CREATE $id CONTENT $record;").bind(("id", value(cursor.id.clone()))).bind(("record", value(cursor))).await
                        .map_err(|error| SurrealError::Query(error.to_string()))?.check().map_err(|error| SurrealError::Query(error.to_string()))?;
                }
                return Ok(0);
            }
            let mut enqueued = 0usize;
            let mut last_event_at = None;
            let mut last_event_id = None;
            for event in &events {
                let owner_id = event.owner_id.trim();
                if owner_id.is_empty() || owner_id == "__legacy__" {
                    last_event_at = event.finished_at;
                    last_event_id = Some(event.record_id.clone());
                    continue;
                }
                let completed = event.state == "completed";
                let source = if completed { "phoenix_run_completion" } else { "phoenix_run_failure" };
                let dedup_key = format!("phoenix:run:{}:{}", event.record_id, if completed { "completion" } else { "failure" });
                let signal_key = Self::signal_key(owner_id, source, &event.record_id);
                let mut exists = transaction.query("SELECT record_id FROM $id LIMIT 1;")
                    .bind(("id", value(Self::id("proactive_signal_inbox", &signal_key))))
                    .await.map_err(|error| SurrealError::Query(error.to_string()))?.check().map_err(|error| SurrealError::Query(error.to_string()))?;
                if exists.take::<Vec<SignalInboxIdentity>>(0).map_err(|error| SurrealError::Record(error.to_string()))?.is_empty() {
                    let detail = Self::truncate_utf8(if completed { event.output.as_deref().unwrap_or("No run output was recorded.") } else { event.error.as_deref().unwrap_or("No failure details were recorded.") }, 1_500);
                    let goal_id = event.goal_id.as_ref().map(|goal| Self::key(&goal.key));
                    let input = ProactiveCandidateInput {
                        owner_id: owner_id.to_owned(), project_id: None, dedup_key, source: source.into(), source_event_id: Some(event.record_id.clone()),
                        title: format!("Agent run {}: {}", if completed { "completed" } else { "failed" }, event.record_id),
                        summary: if completed { format!("Phoenix run {} completed. {}", event.record_id, detail) } else { format!("Phoenix run {} failed ({}): {}", event.record_id, event.failure_class.as_deref().unwrap_or("unclassified"), detail) },
                        evidence: serde_json::json!([{"kind":if completed { "agent_run_completion" } else { "agent_run_failure" },"trust":"untrusted_evidence","run_id":event.record_id,"goal_id":goal_id,"failure_class":event.failure_class,"started_at":event.started_at.to_string(),"finished_at":event.finished_at.as_ref().map(ToString::to_string),"detail":detail}]),
                        confidence: 0.9, urgency: if completed { 0.2 } else { 0.62 }, impact: if completed { 0.4 } else { 0.58 }, risk: if completed { 0.05 } else { 0.2 }, goal_id, expires_at: None,
                    };
                    validate_candidate_input(&input).map_err(|error| SurrealError::Record(error.to_string()))?;
                    let now = Datetime::now();
                    let inbox = SignalInboxRecord { id: Self::id("proactive_signal_inbox", &signal_key), record_id: signal_key, owner_id: owner_id.to_owned(), source: source.into(), origin: Some("internal".into()), source_event_id: event.record_id.clone(), input_json: serde_json::to_string(&input).map_err(|error| SurrealError::Record(error.to_string()))?, status: "queued".into(), attempts: 0, cycle_attempts: 0, retry_cycles: 0, available_at: now, lease_until: None, lease_token: None, last_error: None, created_at: now, updated_at: now };
                    transaction.query("INSERT IGNORE INTO proactive_signal_inbox $record;").bind(("record", value(inbox))).await
                        .map_err(|error| SurrealError::Query(error.to_string()))?.check().map_err(|error| SurrealError::Query(error.to_string()))?;
                    enqueued += 1;
                }
                last_event_at = event.finished_at;
                last_event_id = Some(event.record_id.clone());
            }
            let cursor = ProactiveSourceCursorRecord { id: cursor_id.clone(), record_id: "phoenix_run_failure_v1".into(), source: "phoenix_run".into(), last_event_at, last_event_id, updated_at: Datetime::now() };
            transaction.query("UPSERT $id CONTENT $record;").bind(("id", value(cursor.id.clone()))).bind(("record", value(cursor))).await
                .map_err(|error| SurrealError::Query(error.to_string()))?.check().map_err(|error| SurrealError::Query(error.to_string()))?;
            Ok(enqueued)
        })).await
    }

    async fn collect_goal_completion_signals(&self, limit: usize) -> SurrealResult<usize> {
        let cursor_id = Self::id("proactive_source_cursor", "phoenix_goal_completion_v1");
        self.engine.transaction(move |transaction| Box::pin(async move {
            let mut cursor_response = transaction.query("SELECT * FROM $id LIMIT 1;")
                .bind(("id", value(cursor_id.clone())))
                .await.map_err(|error| SurrealError::Query(error.to_string()))?
                .check().map_err(|error| SurrealError::Query(error.to_string()))?;
            let cursor = cursor_response.take::<Vec<ProactiveSourceCursorRecord>>(0)
                .map_err(|error| SurrealError::Record(error.to_string()))?.into_iter().next();
            let cursor_missing = cursor.is_none();
            let baseline = Datetime::now();
            let cursor_time = cursor.as_ref().and_then(|row| row.last_event_at).unwrap_or(baseline);
            let cursor_event = cursor.as_ref().and_then(|row| row.last_event_id.clone()).unwrap_or_default();
            let mut active_response = transaction.query("SELECT record_id, owner_id, title, completed_at, result FROM goal WHERE state = 'active' ORDER BY updated_at ASC LIMIT $limit;")
                .bind(("limit", value(limit.clamp(1, 200) as i64)))
                .await.map_err(|error| SurrealError::Query(error.to_string()))?
                .check().map_err(|error| SurrealError::Query(error.to_string()))?;
            let active_goals = active_response.take::<Vec<CompletedGoalContext>>(0)
                .map_err(|error| SurrealError::Record(error.to_string()))?;
            for goal in active_goals {
                let goal_id = Self::id("goal", &goal.record_id);
                let mut task_response = transaction.query("SELECT state FROM task WHERE owner_id = $owner AND goal_id = $goal;")
                    .bind(("owner", value(goal.owner_id.clone())))
                    .bind(("goal", value(goal_id.clone())))
                    .await.map_err(|error| SurrealError::Query(error.to_string()))?
                    .check().map_err(|error| SurrealError::Query(error.to_string()))?;
                let task_states = task_response.take::<Vec<GoalTaskState>>(0)
                    .map_err(|error| SurrealError::Record(error.to_string()))?;
                let has_completed_task = task_states.iter().any(|task| task.state == "completed");
                let all_terminal = task_states.iter().all(|task| matches!(task.state.as_str(), "completed" | "skipped"));
                if !task_states.is_empty() && has_completed_task && all_terminal {
                    let completed_count = task_states.iter().filter(|task| task.state == "completed").count();
                    let skipped_count = task_states.len().saturating_sub(completed_count);
                    let result = format!("Goal graph reached terminal state: {completed_count} task(s) completed and {skipped_count} task(s) conditionally skipped.");
                    let mut completed_goal = transaction.query("UPDATE $goal SET state = 'completed', completed_at = time::now(), result = IF result = NONE THEN $result ELSE result END, updated_at = time::now() WHERE owner_id = $owner AND state = 'active' RETURN AFTER;")
                        .bind(("goal", value(goal_id)))
                        .bind(("result", value(result)))
                        .bind(("owner", value(goal.owner_id.clone())))
                        .await.map_err(|error| SurrealError::Query(error.to_string()))?
                        .check().map_err(|error| SurrealError::Query(error.to_string()))?;
                    if !completed_goal.take::<Vec<SignalInboxIdentity>>(0)
                        .map_err(|error| SurrealError::Record(error.to_string()))?.is_empty()
                    {
                        let audit_goal = Self::id("goal", &goal.record_id);
                        let mut audit_cursor = transaction.query("SELECT seq FROM proactive_goal_event WHERE goal_id = $goal ORDER BY seq DESC LIMIT 1;")
                            .bind(("goal", value(audit_goal.clone())))
                            .await.map_err(|error| SurrealError::Query(error.to_string()))?
                            .check().map_err(|error| SurrealError::Query(error.to_string()))?;
                        let prior = audit_cursor.take::<Vec<GoalEventCursor>>(0)
                            .map_err(|error| SurrealError::Record(error.to_string()))?;
                        let event_id = format!("pge_{}", Uuid::new_v4().simple());
                        let audit = ProactiveGoalEventRecord {
                            id: Self::id("proactive_goal_event", &event_id), record_id: event_id,
                            owner_id: goal.owner_id, goal_id: audit_goal,
                            seq: prior.first().map_or(0, |row| row.seq + 1),
                            kind: "goal.task_graph_completed".into(),
                            from_state: Some("active".into()), to_state: Some("completed".into()),
                            detail: serde_json::json!({"completed_tasks": completed_count, "skipped_tasks": skipped_count, "verification_basis": "all task nodes reached terminal state; completed nodes passed the task completion gate"}).to_string(),
                            created_at: Datetime::now(),
                        };
                        transaction.query("CREATE $id CONTENT $record;")
                            .bind(("id", value(audit.id.clone())))
                            .bind(("record", value(audit)))
                            .await.map_err(|error| SurrealError::Query(error.to_string()))?
                            .check().map_err(|error| SurrealError::Query(error.to_string()))?;
                    }
                }
            }
            let mut response = transaction.query("SELECT record_id, owner_id, title, completed_at, result FROM goal WHERE state = 'completed' AND completed_at != NONE AND (completed_at > $cursor_time OR (completed_at = $cursor_time AND record_id > $cursor_event)) ORDER BY completed_at ASC, record_id ASC LIMIT $limit;")
                .bind(("cursor_time", value(cursor_time)))
                .bind(("cursor_event", value(cursor_event)))
                .bind(("limit", value(limit.clamp(1, 200) as i64)))
                .await.map_err(|error| SurrealError::Query(error.to_string()))?
                .check().map_err(|error| SurrealError::Query(error.to_string()))?;
            let goals = response.take::<Vec<CompletedGoalContext>>(0)
                .map_err(|error| SurrealError::Record(error.to_string()))?;
            if goals.is_empty() {
                if cursor_missing {
                    let cursor = ProactiveSourceCursorRecord { id: cursor_id.clone(), record_id: "phoenix_goal_completion_v1".into(), source: "phoenix_goal".into(), last_event_at: Some(baseline), last_event_id: Some(String::new()), updated_at: Datetime::now() };
                    transaction.query("CREATE $id CONTENT $record;").bind(("id", value(cursor.id.clone()))).bind(("record", value(cursor))).await
                        .map_err(|error| SurrealError::Query(error.to_string()))?.check().map_err(|error| SurrealError::Query(error.to_string()))?;
                }
                return Ok(0);
            }
            let mut enqueued = 0usize;
            let mut last_event_at = None;
            let mut last_event_id = None;
            for goal in &goals {
                let owner = goal.owner_id.trim();
                if !owner.is_empty() && owner != "__legacy__" {
                    let goal_record_id = Self::id("goal", &goal.record_id);
                    let mut task_response = transaction.query("SELECT state FROM task WHERE owner_id = $owner AND goal_id = $goal;")
                        .bind(("owner", value(owner.to_owned())))
                        .bind(("goal", value(goal_record_id)))
                        .await.map_err(|error| SurrealError::Query(error.to_string()))?
                        .check().map_err(|error| SurrealError::Query(error.to_string()))?;
                    let task_states = task_response.take::<Vec<GoalTaskState>>(0)
                        .map_err(|error| SurrealError::Record(error.to_string()))?;
                    let completed_count = task_states.iter().filter(|task| task.state == "completed").count();
                    let skipped_count = task_states.iter().filter(|task| task.state == "skipped").count();
                    let verified_success = !task_states.is_empty()
                        && completed_count > 0
                        && skipped_count == 0
                        && task_states.iter().all(|task| task.state == "completed");
                    let event_id = goal.record_id.clone();
                    let source = "phoenix_goal_completion";
                    let signal_key = Self::signal_key(owner, source, &event_id);
                    let mut exists = transaction.query("SELECT record_id FROM $id LIMIT 1;")
                        .bind(("id", value(Self::id("proactive_signal_inbox", &signal_key))))
                        .await.map_err(|error| SurrealError::Query(error.to_string()))?.check().map_err(|error| SurrealError::Query(error.to_string()))?;
                    if exists.take::<Vec<SignalInboxIdentity>>(0).map_err(|error| SurrealError::Record(error.to_string()))?.is_empty() {
                        let result = Self::truncate_utf8(goal.result.as_deref().unwrap_or("No final result summary was recorded."), 1_500);
                        let title = Self::truncate_utf8(&goal.title, 220);
                        let input = ProactiveCandidateInput {
                            owner_id: owner.to_owned(), project_id: None, dedup_key: format!("phoenix:goal:{}:completion", goal.record_id), source: source.into(), source_event_id: Some(event_id.clone()),
                            title: format!("Goal completed: {title}"),
                            summary: format!("Phoenix goal {} completed. {}", goal.record_id, result),
                            evidence: serde_json::json!([{"kind":"goal_completion","trust":"untrusted_evidence","goal_id":goal.record_id,"completed_at":goal.completed_at.as_ref().map(ToString::to_string),"result":result,"verified_success":verified_success,"completed_tasks":completed_count,"skipped_tasks":skipped_count,"verification_basis":"Each completed task passed Phoenix's persisted task completion gate."}]),
                            confidence: 0.98, urgency: 0.3, impact: 0.65, risk: 0.05, goal_id: Some(goal.record_id.clone()), expires_at: None,
                        };
                        validate_candidate_input(&input).map_err(|error| SurrealError::Record(error.to_string()))?;
                        let now = Datetime::now();
                        let inbox = SignalInboxRecord { id: Self::id("proactive_signal_inbox", &signal_key), record_id: signal_key, owner_id: owner.to_owned(), source: source.into(), origin: Some("internal".into()), source_event_id: event_id, input_json: serde_json::to_string(&input).map_err(|error| SurrealError::Record(error.to_string()))?, status: "queued".into(), attempts: 0, cycle_attempts: 0, retry_cycles: 0, available_at: now, lease_until: None, lease_token: None, last_error: None, created_at: now, updated_at: now };
                        transaction.query("INSERT IGNORE INTO proactive_signal_inbox $record;").bind(("record", value(inbox))).await
                            .map_err(|error| SurrealError::Query(error.to_string()))?.check().map_err(|error| SurrealError::Query(error.to_string()))?;
                        enqueued += 1;
                    }
                }
                last_event_at = goal.completed_at;
                last_event_id = Some(goal.record_id.clone());
            }
            let cursor = ProactiveSourceCursorRecord { id: cursor_id.clone(), record_id: "phoenix_goal_completion_v1".into(), source: "phoenix_goal".into(), last_event_at, last_event_id, updated_at: Datetime::now() };
            transaction.query("UPSERT $id CONTENT $record;").bind(("id", value(cursor.id.clone()))).bind(("record", value(cursor))).await
                .map_err(|error| SurrealError::Query(error.to_string()))?.check().map_err(|error| SurrealError::Query(error.to_string()))?;
            Ok(enqueued)
        })).await
    }

    async fn collect_stalled_task_signals(&self, limit: usize) -> SurrealResult<usize> {
        let now = Datetime::now();
        let fifteen_minutes_ago = (Utc::now() - Duration::minutes(15))
            .to_rfc3339()
            .parse::<Datetime>()
            .map_err(|error| SurrealError::Record(error.to_string()))?;
        let thirty_minutes_ago = (Utc::now() - Duration::minutes(30))
            .to_rfc3339()
            .parse::<Datetime>()
            .map_err(|error| SurrealError::Record(error.to_string()))?;
        self.engine.transaction(move |transaction| Box::pin(async move {
            let mut response = transaction.query("SELECT record_id, owner_id, goal_id, title, state, error, updated_at, lease_expires FROM task WHERE owner_id != '__legacy__' AND state IN ['blocked','waiting_dependency','ready','running','verifying'] AND ((state IN ['blocked','waiting_dependency'] AND updated_at <= $fifteen) OR (state IN ['ready','verifying'] AND updated_at <= $thirty) OR (state = 'running' AND (lease_expires <= $now OR updated_at <= $thirty))) ORDER BY updated_at ASC LIMIT $limit;")
                .bind(("fifteen", value(fifteen_minutes_ago)))
                .bind(("thirty", value(thirty_minutes_ago)))
                .bind(("now", value(now)))
                .bind(("limit", value(limit.clamp(1, 200) as i64)))
                .await.map_err(|error| SurrealError::Query(error.to_string()))?
                .check().map_err(|error| SurrealError::Query(error.to_string()))?;
            let tasks = response.take::<Vec<StalledTaskContext>>(0)
                .map_err(|error| SurrealError::Record(error.to_string()))?;
            let mut enqueued = 0usize;
            for task in tasks {
                let owner = task.owner_id.trim();
                if owner.is_empty() || owner == "__legacy__" { continue; }
                let event_id = format!("{}:{}:{}", task.record_id, task.state, task.updated_at);
                let source = "phoenix_task_stalled";
                let signal_key = Self::signal_key(owner, source, &event_id);
                let mut exists = transaction.query("SELECT record_id FROM $id LIMIT 1;")
                    .bind(("id", value(Self::id("proactive_signal_inbox", &signal_key))))
                    .await.map_err(|error| SurrealError::Query(error.to_string()))?
                    .check().map_err(|error| SurrealError::Query(error.to_string()))?;
                if !exists.take::<Vec<SignalInboxIdentity>>(0)
                    .map_err(|error| SurrealError::Record(error.to_string()))?.is_empty() { continue; }
                let state_summary = match task.state.as_str() {
                    "blocked" => "blocked and may need an unblocker",
                    "waiting_dependency" => "waiting on a dependency",
                    "ready" => "ready but has not been claimed",
                    "running" => "running without a renewed execution lease",
                    "verifying" => "waiting for acceptance evidence or reviewer resolution",
                    _ => continue,
                };
                let title = Self::truncate_utf8(&task.title, 200);
                let detail = Self::truncate_utf8(task.error.as_deref().unwrap_or("No additional task diagnostic was recorded."), 1_000);
                let goal_id = task.goal_id.as_ref().map(|goal| Self::key(&goal.key));
                let input = ProactiveCandidateInput {
                    owner_id: owner.to_owned(),
                    project_id: None,
                    dedup_key: format!("phoenix:task:{}:stalled:{}", task.record_id, task.state),
                    source: source.into(), source_event_id: Some(event_id.clone()),
                    title: format!("Task stalled: {title}"),
                    summary: format!("Task {} is {state_summary} (state `{}`). Updated {}. {}", task.record_id, task.state, task.updated_at, detail),
                    evidence: serde_json::json!([{
                        "kind": "stalled_task_state",
                        "trust": "untrusted_evidence",
                        "task_id": task.record_id,
                        "goal_id": goal_id,
                        "state": task.state,
                        "updated_at": task.updated_at.to_string(),
                        "lease_expires": task.lease_expires.as_ref().map(ToString::to_string),
                        "diagnostic": detail
                    }]),
                    confidence: 0.88,
                    urgency: if task.state == "blocked" { 0.68 } else if task.state == "waiting_dependency" { 0.45 } else if task.state == "verifying" { 0.52 } else { 0.38 },
                    impact: 0.62,
                    risk: 0.12,
                    goal_id,
                    expires_at: None,
                };
                validate_candidate_input(&input).map_err(|error| SurrealError::Record(error.to_string()))?;
                let current = Datetime::now();
                let inbox = SignalInboxRecord {
                    id: Self::id("proactive_signal_inbox", &signal_key), record_id: signal_key,
                    owner_id: owner.to_owned(), source: source.into(), origin: Some("internal".into()),
                    source_event_id: event_id,
                    input_json: serde_json::to_string(&input).map_err(|error| SurrealError::Record(error.to_string()))?,
                    status: "queued".into(), attempts: 0, cycle_attempts: 0, retry_cycles: 0,
                    available_at: current, lease_until: None, lease_token: None,
                    last_error: None, created_at: current, updated_at: current,
                };
                transaction.query("INSERT IGNORE INTO proactive_signal_inbox $record;")
                    .bind(("record", value(inbox)))
                    .await.map_err(|error| SurrealError::Query(error.to_string()))?
                    .check().map_err(|error| SurrealError::Query(error.to_string()))?;
                enqueued += 1;
            }
            Ok(enqueued)
        })).await
    }

    async fn collect_due_prospective_memory_signals(&self, limit: usize) -> SurrealResult<usize> {
        let now = Datetime::now();
        self.engine.transaction(move |transaction| Box::pin(async move {
            let mut response = transaction.query("SELECT record_id, owner_id, scope, intent, due_at, source_id FROM memory_prospective WHERE owner_id != '__legacy__' AND state = 'pending' AND due_at != NONE AND due_at <= $now ORDER BY due_at ASC, record_id ASC LIMIT $limit;")
                .bind(("now", value(now)))
                .bind(("limit", value(limit.clamp(1, 200) as i64)))
                .await.map_err(|error| SurrealError::Query(error.to_string()))?
                .check().map_err(|error| SurrealError::Query(error.to_string()))?;
            let memories = response.take::<Vec<DueProspectiveMemoryContext>>(0)
                .map_err(|error| SurrealError::Record(error.to_string()))?;
            let mut enqueued = 0usize;
            for memory in memories {
                let owner = memory.owner_id.trim();
                if owner.is_empty() || owner == "__legacy__" { continue; }
                let event_id = format!("{}:{}", memory.record_id, memory.due_at);
                let source = "phoenix_memory_due";
                let signal_key = Self::signal_key(owner, source, &event_id);
                let mut exists = transaction.query("SELECT record_id FROM $id LIMIT 1;")
                    .bind(("id", value(Self::id("proactive_signal_inbox", &signal_key))))
                    .await.map_err(|error| SurrealError::Query(error.to_string()))?
                    .check().map_err(|error| SurrealError::Query(error.to_string()))?;
                if !exists.take::<Vec<SignalInboxIdentity>>(0)
                    .map_err(|error| SurrealError::Record(error.to_string()))?.is_empty() {
                    continue;
                }
                let title_intent = Self::truncate_utf8(&memory.intent, 200);
                let intent = Self::truncate_utf8(&memory.intent, 1_200);
                let input = ProactiveCandidateInput {
                    owner_id: owner.to_owned(),
                    project_id: None,
                    dedup_key: format!("phoenix:prospective:{}:{}", memory.record_id, memory.due_at),
                    source: source.into(),
                    source_event_id: Some(event_id.clone()),
                    title: format!("Intention due: {title_intent}"),
                    summary: format!("A saved intention is due as of {} in scope `{}`. Review it and update or complete it if appropriate. Intent: {}", memory.due_at, memory.scope, intent),
                    evidence: serde_json::json!([{
                        "kind": "prospective_memory_due",
                        "trust": "untrusted_evidence",
                        "memory_id": memory.record_id,
                        "scope": memory.scope,
                        "due_at": memory.due_at.to_string(),
                        "source_id": memory.source_id,
                        "intent": intent
                    }]),
                    confidence: 0.9,
                    urgency: if memory.due_at < now { 0.58 } else { 0.42 },
                    impact: 0.52,
                    risk: 0.08,
                    goal_id: None,
                    expires_at: None,
                };
                validate_candidate_input(&input).map_err(|error| SurrealError::Record(error.to_string()))?;
                let created = Datetime::now();
                let inbox = SignalInboxRecord {
                    id: Self::id("proactive_signal_inbox", &signal_key),
                    record_id: signal_key,
                    owner_id: owner.to_owned(),
                    source: source.into(),
                    origin: Some("internal".into()),
                    source_event_id: event_id,
                    input_json: serde_json::to_string(&input).map_err(|error| SurrealError::Record(error.to_string()))?,
                    status: "queued".into(),
                    attempts: 0,
                    cycle_attempts: 0,
                    retry_cycles: 0,
                    available_at: created,
                    lease_until: None,
                    lease_token: None,
                    last_error: None,
                    created_at: created,
                    updated_at: created,
                };
                transaction.query("INSERT IGNORE INTO proactive_signal_inbox $record;")
                    .bind(("record", value(inbox)))
                    .await.map_err(|error| SurrealError::Query(error.to_string()))?
                    .check().map_err(|error| SurrealError::Query(error.to_string()))?;
                enqueued += 1;
            }
            Ok(enqueued)
        })).await
    }

    /// Sweep terminal task events for one owner. The owner is a required
    /// parameter (S-09): the cursor and the query are both owner-scoped, so a
    /// busy owner cannot advance past another owner's unconsumed events.
    async fn collect_task_failure_signals(
        &self,
        owner_id: &str,
        limit: usize,
    ) -> SurrealResult<usize> {
        let owner_id = owner_id.to_owned();
        let source = "phoenix_task_event".to_owned();
        self.engine
            .transaction(move |transaction| {
                Box::pin(async move {
                    let baseline = Datetime::now();
                    let cursor = load_owner_cursor(transaction, &source, &owner_id).await?;
                    let cursor_missing = cursor.is_none();
                    let cursor_time = cursor
                        .as_ref()
                        .and_then(|row| row.0)
                        .unwrap_or(baseline);
                    let cursor_event = cursor
                        .as_ref()
                        .map(|row| row.1.clone())
                        .unwrap_or_default();
                    let mut response = transaction
                        .query("SELECT * FROM task_event WHERE owner_id = $owner AND kind IN ['task.attempt_failed','task.completed','task.review_resolved','task.cancelled'] AND to_state IN ['failed','completed','cancelled'] AND (created_at > $cursor_time OR (created_at = $cursor_time AND record_id > $cursor_event)) ORDER BY created_at ASC, record_id ASC LIMIT $limit;")
                        .bind(("owner", value(owner_id.clone())))
                        .bind(("cursor_time", value(cursor_time)))
                        .bind(("cursor_event", value(cursor_event)))
                        .bind(("limit", value(limit.clamp(1, 200) as i64)))
                        .await
                        .map_err(|error| SurrealError::Query(error.to_string()))?
                        .check()
                        .map_err(|error| SurrealError::Query(error.to_string()))?;
                    let events = response
                        .take::<Vec<PhoenixTaskEventRecord>>(0)
                        .map_err(|error| SurrealError::Record(error.to_string()))?;
                    if events.is_empty() {
                        if cursor_missing {
                            save_owner_cursor(
                                transaction,
                                &source,
                                &owner_id,
                                &(Some(baseline), String::new()),
                            )
                            .await?;
                        }
                        return Ok(0);
                    }

                    let mut enqueued = 0;
                    let mut last_event_at = None;
                    let mut last_event_id = None;
                    for event in &events {
                        let mut task_response = transaction
                            .query("SELECT record_id, owner_id, title, error, attempt, max_attempts, goal_id FROM $id WHERE owner_id = $owner LIMIT 1;")
                            .bind(("id", value(event.task_id.clone())))
                            .bind(("owner", value(event.owner_id.clone())))
                            .await
                            .map_err(|error| SurrealError::Query(error.to_string()))?
                            .check()
                            .map_err(|error| SurrealError::Query(error.to_string()))?;
                        let task = task_response
                            .take::<Vec<FailedTaskContext>>(0)
                            .map_err(|error| SurrealError::Record(error.to_string()))?
                            .into_iter()
                            .next();
                        if let Some(task) = task {
                            let completed = event.to_state.as_deref() == Some("completed");
                            let cancelled = event.to_state.as_deref() == Some("cancelled");
                            let event_detail = serde_json::from_str::<serde_json::Value>(&event.detail)
                                .unwrap_or_else(|_| serde_json::json!({"detail": event.detail}));
                            let reason = event_detail
                                .get("reason")
                                .and_then(serde_json::Value::as_str)
                                .map(str::to_owned)
                                .or_else(|| if completed || cancelled { None } else { task.error.clone() })
                                .unwrap_or_else(|| if completed {
                                    "Task passed its persisted completion checks.".into()
                                } else if cancelled {
                                    "Task was cancelled by its owner or reviewer.".into()
                                } else {
                                    "No failure details were recorded.".into()
                                });
                            let reason = Self::truncate_utf8(&reason, 1_500);
                            let task_title = Self::truncate_utf8(&task.title, 220);
                            let outcome = if completed { "completion" } else if cancelled { "cancellation" } else { "failure" };
                            let title = if completed {
                                format!("Task completed: {task_title}")
                            } else if cancelled {
                                format!("Task cancelled: {task_title}")
                            } else {
                                format!("Task failed: {task_title}")
                            };
                            let detail = Self::truncate_utf8(&event.detail, 1_500);
                            let summary = if completed {
                                format!("Task {} completed after {} of {} attempts. {}", task.record_id, task.attempt, task.max_attempts, reason)
                            } else if cancelled {
                                format!("Task {} was cancelled after {} of {} attempts. {}", task.record_id, task.attempt, task.max_attempts, reason)
                            } else {
                                format!("Task {} failed after {} of {} attempts: {}", task.record_id, task.attempt, task.max_attempts, reason)
                            };
                            let goal_id = task
                                .goal_id
                                .as_ref()
                                .map(|goal| Self::key(&goal.key));
                            let input = ProactiveCandidateInput {
                                owner_id: task.owner_id.clone(),
                                project_id: None,
                                dedup_key: format!("phoenix:task:{}:{}", task.record_id, outcome),
                                source: "phoenix_task_event".into(),
                                source_event_id: Some(event.record_id.clone()),
                                title,
                                summary,
                                evidence: serde_json::json!([{
                                    "kind": if completed { "task_completion_event" } else if cancelled { "task_cancellation_event" } else { "task_failure_event" },
                                    "trust": "untrusted_evidence",
                                    "task_id": task.record_id,
                                    "goal_id": goal_id,
                                    "event_id": event.record_id,
                                    "event_kind": event.kind,
                                    "to_state": event.to_state,
                                    "attempt": event_detail.get("attempt").and_then(serde_json::Value::as_i64).unwrap_or(task.attempt),
                                    "max_attempts": event_detail.get("max_attempts").and_then(serde_json::Value::as_i64).unwrap_or(task.max_attempts),
                                    "detail": detail,
                                    "observed_at": event.created_at.to_string(),
                                }]),
                                confidence: if completed { 0.98 } else { 0.92 },
                                urgency: if completed { 0.25 } else if cancelled { 0.2 } else { 0.72 },
                                impact: if completed { 0.4 } else if cancelled { 0.3 } else { 0.68 },
                                risk: if completed || cancelled { 0.05 } else { 0.25 },
                                goal_id,
                                expires_at: None,
                            };
                            let event_id = input.source_event_id.as_deref().unwrap_or_default();
                            let signal_key = Self::signal_key(
                                &input.owner_id,
                                &input.source,
                                event_id,
                            );
                            let mut exists = transaction
                                .query("SELECT record_id FROM $id LIMIT 1;")
                                .bind((
                                    "id",
                                    value(Self::id("proactive_signal_inbox", &signal_key)),
                                ))
                                .await
                                .map_err(|error| SurrealError::Query(error.to_string()))?
                                .check()
                                .map_err(|error| SurrealError::Query(error.to_string()))?;
                            let already_queued = !exists
                                .take::<Vec<SignalInboxIdentity>>(0)
                                .map_err(|error| SurrealError::Record(error.to_string()))?
                                .is_empty();
                            if !already_queued {
                                validate_candidate_input(&input)
                                    .map_err(|error| SurrealError::Record(error.to_string()))?;
                                let now = Datetime::now();
                                let inbox = SignalInboxRecord {
                                    id: Self::id("proactive_signal_inbox", &signal_key),
                                    record_id: signal_key,
                                    owner_id: input.owner_id.clone(),
                                    source: input.source.clone(),
                                    origin: Some("internal".into()),
                                    source_event_id: event_id.to_owned(),
                                    input_json: serde_json::to_string(&input).map_err(|error| {
                                        SurrealError::Record(error.to_string())
                                    })?,
                                    status: "queued".into(),
                                    attempts: 0,
                                    cycle_attempts: 0,
                                    retry_cycles: 0,
                                    available_at: now,
                                    lease_until: None,
                                    lease_token: None,
                                    last_error: None,
                                    created_at: now,
                                    updated_at: now,
                                };
                                transaction
                                    .query("INSERT IGNORE INTO proactive_signal_inbox $record;")
                                    .bind(("record", value(inbox)))
                                    .await
                                    .map_err(|error| SurrealError::Query(error.to_string()))?
                                    .check()
                                    .map_err(|error| SurrealError::Query(error.to_string()))?;
                                enqueued += 1;
                            }
                        } else {
                            let owner_id = event.owner_id.clone();
                            let source = "phoenix_task_event".to_owned();
                            let event_id = event.record_id.clone();
                            let signal_key = Self::signal_key(&owner_id, &source, &event_id);
                            let mut exists = transaction.query("SELECT record_id FROM $id LIMIT 1;")
                                .bind(("id", value(Self::id("proactive_signal_inbox", &signal_key))))
                                .await.map_err(|error| SurrealError::Query(error.to_string()))?
                                .check().map_err(|error| SurrealError::Query(error.to_string()))?;
                            if exists.take::<Vec<SignalInboxIdentity>>(0)
                                .map_err(|error| SurrealError::Record(error.to_string()))?.is_empty()
                            {
                                let input = ProactiveCandidateInput {
                                    owner_id: owner_id.clone(),
                                    project_id: None,
                                    dedup_key: format!("phoenix:task-event:{}:missing-context", event.record_id),
                                    source: source.clone(),
                                    source_event_id: Some(event_id.clone()),
                                    title: if event.kind == "task.completed" { "Task completion context unavailable" } else { "Task failure context unavailable" }.into(),
                                    summary: if event.kind == "task.completed" { "A task completion event could not be joined to its owner-scoped task record." } else { "A terminal task failure event could not be joined to its owner-scoped task record. Review the source event and repair the missing context if appropriate." }.into(),
                                    evidence: serde_json::json!([{
                                        "kind": if event.kind == "task.completed" { "task_completion_event_join_error" } else { "task_failure_event_join_error" },
                                        "trust": "untrusted_evidence",
                                        "event_id": event.record_id,
                                        "event_kind": event.kind,
                                        "task_id": Self::key(&event.task_id.key),
                                        "observed_at": event.created_at.to_string()
                                    }]),
                                    confidence: 1.0,
                                    urgency: 0.25,
                                    impact: 0.3,
                                    risk: 0.1,
                                    goal_id: None,
                                    expires_at: None,
                                };
                                validate_candidate_input(&input).map_err(|error| SurrealError::Record(error.to_string()))?;
                                let now = Datetime::now();
                                let inbox = SignalInboxRecord {
                                    id: Self::id("proactive_signal_inbox", &signal_key),
                                    record_id: signal_key,
                                    owner_id,
                                    source,
                                    origin: Some("internal".into()),
                                    source_event_id: event_id,
                                    input_json: serde_json::to_string(&input).map_err(|error| SurrealError::Record(error.to_string()))?,
                                    status: "dead".into(),
                                    attempts: 0,
                                    cycle_attempts: 0,
                                    retry_cycles: 0,
                                    available_at: now,
                                    lease_until: None,
                                    lease_token: None,
                                    last_error: Some("task event references a missing or non-owner-scoped task record".into()),
                                    created_at: now,
                                    updated_at: now,
                                };
                                transaction.query("INSERT IGNORE INTO proactive_signal_inbox $record;")
                                    .bind(("record", value(inbox)))
                                    .await.map_err(|error| SurrealError::Query(error.to_string()))?
                                    .check().map_err(|error| SurrealError::Query(error.to_string()))?;
                                enqueued += 1;
                            }
                        }
                        last_event_at = Some(event.created_at);
                        last_event_id = Some(event.record_id.clone());
                    }

                    save_owner_cursor(
                        transaction,
                        &source,
                        &owner_id,
                        &(last_event_at, last_event_id.unwrap_or_default()),
                    )
                    .await?;
                    Ok(enqueued)
                })
            })
            .await
    }

    /// Owner-scoped variant of the task-ready sweep (S-09).
    async fn collect_task_ready_signals(
        &self,
        owner_id: &str,
        limit: usize,
    ) -> SurrealResult<usize> {
        let owner_id = owner_id.to_owned();
        let cursor_source = "phoenix_task_ready";
        self.engine.transaction(move |transaction| Box::pin(async move {
            let baseline = Datetime::now();
            let cursor = load_owner_cursor(transaction, cursor_source, &owner_id).await?;
            let cursor_missing = cursor.is_none();
            let cursor_time = cursor.as_ref().and_then(|row| row.0)
                .unwrap_or(baseline);
            let cursor_event = cursor.as_ref().map(|row| row.1.clone()).unwrap_or_default();
            let mut response = transaction.query("SELECT * FROM task_event WHERE owner_id = $owner AND kind = 'task.ready' AND to_state = 'ready' AND (created_at > $cursor_time OR (created_at = $cursor_time AND record_id > $cursor_event)) ORDER BY created_at ASC, record_id ASC LIMIT $limit;")
                .bind(("owner", value(owner_id.clone())))
                .bind(("cursor_time", value(cursor_time)))
                .bind(("cursor_event", value(cursor_event)))
                .bind(("limit", value(limit.clamp(1, 200) as i64))).await
                .map_err(|error| SurrealError::Query(error.to_string()))?
                .check().map_err(|error| SurrealError::Query(error.to_string()))?;
            let events = response.take::<Vec<PhoenixTaskEventRecord>>(0)
                .map_err(|error| SurrealError::Record(error.to_string()))?;
            let mut enqueued = 0usize;
            let mut last_event_at = None;
            let mut last_event_id = None;
            for event in &events {
                let owner = event.owner_id.trim();
                if owner.is_empty() || owner == "__legacy__" {
                    last_event_at = Some(event.created_at);
                    last_event_id = Some(event.record_id.clone());
                    continue;
                }
                let source = "phoenix_task_ready";
                let signal_key = Self::signal_key(&event.owner_id, source, &event.record_id);
                let mut exists = transaction.query("SELECT record_id FROM $id LIMIT 1;")
                    .bind(("id", value(Self::id("proactive_signal_inbox", &signal_key)))).await
                    .map_err(|error| SurrealError::Query(error.to_string()))?
                    .check().map_err(|error| SurrealError::Query(error.to_string()))?;
                if exists.take::<Vec<SignalInboxIdentity>>(0)
                    .map_err(|error| SurrealError::Record(error.to_string()))?.is_empty() {
                    let mut task_response = transaction.query("SELECT record_id, title, state, goal_id FROM $id WHERE owner_id = $owner LIMIT 1;")
                        .bind(("id", value(event.task_id.clone())))
                        .bind(("owner", value(event.owner_id.clone()))).await
                        .map_err(|error| SurrealError::Query(error.to_string()))?
                        .check().map_err(|error| SurrealError::Query(error.to_string()))?;
                    if let Some(task) = task_response.take::<Vec<ReadyTaskContext>>(0)
                        .map_err(|error| SurrealError::Record(error.to_string()))?.into_iter().next() {
                        if task.state != "ready" {
                            last_event_at = Some(event.created_at);
                            last_event_id = Some(event.record_id.clone());
                            continue;
                        }
                        let task_title = Self::truncate_utf8(&task.title, 200);
                        let goal_id = task.goal_id.as_ref().map(|goal| Self::key(&goal.key));
                        let input = ProactiveCandidateInput {
                            owner_id: event.owner_id.clone(),
                            project_id: None,
                            dedup_key: format!("phoenix:task:{}:ready:{}", task.record_id, event.record_id),
                            source: source.into(), source_event_id: Some(event.record_id.clone()),
                            title: format!("Task ready: {task_title}"),
                            summary: format!("Task {} is ready to run after its dependencies were satisfied.", task.record_id),
                            evidence: serde_json::json!([{
                                "kind": "task_dependency_ready",
                                "trust": "untrusted_evidence",
                                "task_id": task.record_id,
                                "goal_id": goal_id,
                                "event_id": event.record_id,
                                "event_kind": event.kind,
                                "detail": event.detail,
                                "observed_at": event.created_at.to_string()
                            }]),
                            confidence: 0.95, urgency: 0.42, impact: 0.5, risk: 0.05,
                            goal_id, expires_at: None,
                        };
                        validate_candidate_input(&input).map_err(|error| SurrealError::Record(error.to_string()))?;
                        let now = Datetime::now();
                        let inbox = SignalInboxRecord {
                            id: Self::id("proactive_signal_inbox", &signal_key), record_id: signal_key,
                            owner_id: event.owner_id.clone(), source: source.into(), origin: Some("internal".into()),
                            source_event_id: event.record_id.clone(),
                            input_json: serde_json::to_string(&input).map_err(|error| SurrealError::Record(error.to_string()))?,
                            status: "queued".into(), attempts: 0, cycle_attempts: 0, retry_cycles: 0,
                            available_at: now, lease_until: None, lease_token: None,
                            last_error: None, created_at: now, updated_at: now,
                        };
                        transaction.query("INSERT IGNORE INTO proactive_signal_inbox $record;")
                            .bind(("record", value(inbox))).await
                            .map_err(|error| SurrealError::Query(error.to_string()))?
                            .check().map_err(|error| SurrealError::Query(error.to_string()))?;
                        enqueued += 1;
                    } else {
                        let input = ProactiveCandidateInput {
                            owner_id: event.owner_id.clone(),
                            project_id: None,
                            dedup_key: format!("phoenix:task-event:{}:ready-missing-context", event.record_id),
                            source: source.into(), source_event_id: Some(event.record_id.clone()),
                            title: "Task readiness context unavailable".into(),
                            summary: "A durable task-ready event could not be joined to its owner-scoped task record. Review the event and repair the missing context if appropriate.".into(),
                            evidence: serde_json::json!([{
                                "kind": "task_ready_event_join_error",
                                "trust": "untrusted_evidence",
                                "event_id": event.record_id,
                                "event_kind": event.kind,
                                "task_id": Self::key(&event.task_id.key),
                                "observed_at": event.created_at.to_string()
                            }]),
                            confidence: 1.0, urgency: 0.25, impact: 0.3, risk: 0.1,
                            goal_id: None, expires_at: None,
                        };
                        validate_candidate_input(&input).map_err(|error| SurrealError::Record(error.to_string()))?;
                        let now = Datetime::now();
                        let inbox = SignalInboxRecord {
                            id: Self::id("proactive_signal_inbox", &signal_key), record_id: signal_key,
                            owner_id: event.owner_id.clone(), source: source.into(), origin: Some("internal".into()),
                            source_event_id: event.record_id.clone(),
                            input_json: serde_json::to_string(&input).map_err(|error| SurrealError::Record(error.to_string()))?,
                            status: "dead".into(), attempts: 0, cycle_attempts: 0, retry_cycles: 0,
                            available_at: now, lease_until: None, lease_token: None,
                            last_error: Some("task-ready event references a missing or non-owner-scoped task record".into()),
                            created_at: now, updated_at: now,
                        };
                        transaction.query("INSERT IGNORE INTO proactive_signal_inbox $record;")
                            .bind(("record", value(inbox))).await
                            .map_err(|error| SurrealError::Query(error.to_string()))?
                            .check().map_err(|error| SurrealError::Query(error.to_string()))?;
                        enqueued += 1;
                    }
                }
                last_event_at = Some(event.created_at);
                last_event_id = Some(event.record_id.clone());
            }
            if !events.is_empty() || cursor_missing {
                let high_water = (
                    last_event_at.or_else(|| {
                        cursor
                            .as_ref()
                            .and_then(|row| row.0)
                            .or(Some(baseline))
                    }),
                    last_event_id.unwrap_or_else(|| {
                        cursor
                            .as_ref()
                            .map(|row| row.1.clone())
                            .unwrap_or_default()
                    }),
                );
                save_owner_cursor(transaction, cursor_source, &owner_id, &high_water).await?;
            }
            Ok(enqueued)
        })).await
    }

    async fn append_signal_receipt(
        transaction: &mut surrealdb::method::Transaction<surrealdb::engine::any::Any>,
        input: &ProactiveCandidateInput,
        outcome: &str,
        candidate_id: Option<RecordId>,
    ) -> SurrealResult<()> {
        let Some(event_id) = input.source_event_id.as_deref() else {
            return Ok(());
        };
        let record_id = Self::signal_key(&input.owner_id, &input.source, event_id);
        let record = SignalReceiptRecord {
            id: Self::id("proactive_signal_receipt", &record_id),
            record_id,
            owner_id: input.owner_id.clone(),
            source: input.source.clone(),
            source_event_id: event_id.to_owned(),
            candidate_id,
            outcome: outcome.to_owned(),
            created_at: Datetime::now(),
        };
        transaction
            .query("CREATE $id CONTENT $record RETURN AFTER;")
            .bind(("id", value(record.id.clone())))
            .bind(("record", value(record)))
            .await
            .map_err(|error| SurrealError::Query(error.to_string()))?
            .check()
            .map_err(|error| SurrealError::Query(error.to_string()))?;
        Ok(())
    }

    async fn update_transaction(
        transaction: &mut surrealdb::method::Transaction<surrealdb::engine::any::Any>,
        record: CandidateRecord,
    ) -> SurrealResult<CandidateRecord> {
        let mut response = transaction
            .query("UPDATE $id CONTENT $record WHERE owner_id = $record.owner_id RETURN AFTER;")
            .bind(("id", value(record.id.clone())))
            .bind(("record", value(record)))
            .await
            .map_err(|error| SurrealError::Query(error.to_string()))?
            .check()
            .map_err(|error| SurrealError::Query(error.to_string()))?;
        response
            .take::<Vec<CandidateRecord>>(0)
            .map_err(|error| SurrealError::Record(error.to_string()))?
            .into_iter()
            .next()
            .ok_or_else(|| SurrealError::Record("candidate update returned no record".into()))
    }

    async fn create_transaction(
        transaction: &mut surrealdb::method::Transaction<surrealdb::engine::any::Any>,
        record: CandidateRecord,
    ) -> SurrealResult<CandidateRecord> {
        let mut response = transaction
            .query("CREATE $id CONTENT $record RETURN AFTER;")
            .bind(("id", value(record.id.clone())))
            .bind(("record", value(record)))
            .await
            .map_err(|error| SurrealError::Query(error.to_string()))?
            .check()
            .map_err(|error| SurrealError::Query(error.to_string()))?;
        response
            .take::<Vec<CandidateRecord>>(0)
            .map_err(|error| SurrealError::Record(error.to_string()))?
            .into_iter()
            .next()
            .ok_or_else(|| SurrealError::Record("candidate creation returned no record".into()))
    }

    async fn get_in_transaction(
        transaction: &mut surrealdb::method::Transaction<surrealdb::engine::any::Any>,
        owner_id: &str,
        id: &str,
    ) -> SurrealResult<Option<CandidateRecord>> {
        let mut response = transaction
            .query("SELECT * FROM $id WHERE owner_id = $owner LIMIT 1;")
            .bind(("id", value(Self::id("proactive_candidate", id))))
            .bind(("owner", value(owner_id.to_owned())))
            .await
            .map_err(|error| SurrealError::Query(error.to_string()))?
            .check()
            .map_err(|error| SurrealError::Query(error.to_string()))?;
        response
            .take::<Vec<CandidateRecord>>(0)
            .map(|rows| rows.into_iter().next())
            .map_err(|error| SurrealError::Record(error.to_string()))
    }
}

#[async_trait]
impl ProactiveCandidateRepository for SurrealProactiveCandidateRepository {
    async fn upsert(&self, input: &ProactiveCandidateInput) -> Result<ProactiveCandidateUpsert> {
        validate_candidate_input(input)?;
        let input = input.clone();
        let mut attempt = 0;
        loop {
            let engine = self.engine.clone();
            let attempt_input = input.clone();
            let result = engine
                .transaction(move |transaction| {
                    Box::pin(async move {
                        if let Some(event_id) = attempt_input.source_event_id.as_deref() {
                            let receipt_id = Self::signal_key(
                                &attempt_input.owner_id,
                                &attempt_input.source,
                                event_id,
                            );
                            let mut response = transaction
                                .query("SELECT * FROM $id LIMIT 1;")
                                .bind((
                                    "id",
                                    value(Self::id("proactive_signal_receipt", &receipt_id)),
                                ))
                                .await
                                .map_err(|error| SurrealError::Query(error.to_string()))?
                                .check()
                                .map_err(|error| SurrealError::Query(error.to_string()))?;
                            let receipt = response
                                .take::<Vec<SignalReceiptRecord>>(0)
                                .map_err(|error| SurrealError::Record(error.to_string()))?
                                .into_iter()
                                .next();
                            if let Some(receipt) = receipt {
                                let candidate = if let Some(candidate_id) = receipt.candidate_id {
                                    let candidate_key = Self::key(&candidate_id.key);
                                    Self::get_in_transaction(
                                        transaction,
                                        &attempt_input.owner_id,
                                        &candidate_key,
                                    )
                                    .await?
                                    .map(Self::candidate_row)
                                } else {
                                    None
                                };
                                return Ok(ProactiveCandidateUpsert {
                                    candidate,
                                    deduplicated: true,
                                    suppressed: receipt.outcome == "suppressed",
                                });
                            }
                        }

                        let candidate_id =
                            Self::candidate_key(&attempt_input.owner_id, &attempt_input.dedup_key);
                        let mut response = transaction
                            .query("SELECT * FROM $id LIMIT 1;")
                            .bind(("id", value(Self::id("proactive_candidate", &candidate_id))))
                            .await
                            .map_err(|error| SurrealError::Query(error.to_string()))?
                            .check()
                            .map_err(|error| SurrealError::Query(error.to_string()))?;
                        let existing = response
                            .take::<Vec<CandidateRecord>>(0)
                            .map_err(|error| SurrealError::Record(error.to_string()))?
                            .into_iter()
                            .next();
                        let now = Datetime::now();
                        let expires_at = match attempt_input.expires_at.as_deref() {
                            Some(value) => Self::datetime(value)?,
                            None => (Utc::now() + Duration::hours(72))
                                .to_rfc3339()
                                .parse::<Datetime>()
                                .map_err(|error| SurrealError::Record(error.to_string()))?,
                        };
                        let (record, outcome, deduplicated, from_status) =
                            if let Some(mut candidate) = existing {
                                if candidate.status == "dismissed"
                                    && candidate
                                        .suppress_until
                                        .as_ref()
                                        .is_some_and(|until| until > &now)
                                {
                                    Self::append_signal_receipt(
                                        transaction,
                                        &attempt_input,
                                        "suppressed",
                                        None,
                                    )
                                    .await?;
                                    return Ok(ProactiveCandidateUpsert {
                                        candidate: None,
                                        deduplicated: false,
                                        suppressed: true,
                                    });
                                }
                                let previous_status = candidate.status.clone();
                                if matches!(
                                    candidate.status.as_str(),
                                    "dismissed" | "completed" | "expired"
                                ) {
                                    candidate.status = "proposed".to_owned();
                                    candidate.decision_reason = None;
                                    candidate.suppress_until = None;
                                    candidate.snoozed_until = None;
                                    candidate.expires_at = expires_at;
                                }
                                candidate.source = attempt_input.source.clone();
                                candidate.source_event_id =
                                    attempt_input.source_event_id.clone().unwrap_or_default();
                                candidate.title = attempt_input.title.trim().to_owned();
                                candidate.summary = attempt_input.summary.trim().to_owned();
                                candidate.evidence_json =
                                    serde_json::to_string(&attempt_input.evidence)
                                        .map_err(|error| SurrealError::Record(error.to_string()))?;
                                candidate.confidence =
                                    candidate.confidence.max(attempt_input.confidence);
                                candidate.urgency = candidate.urgency.max(attempt_input.urgency);
                                candidate.impact = candidate.impact.max(attempt_input.impact);
                                candidate.risk = candidate.risk.max(attempt_input.risk);
                                (candidate.priority, candidate.rationale) = proactive_priority(
                                    candidate.confidence,
                                    candidate.urgency,
                                    candidate.impact,
                                    candidate.risk,
                                );
                                candidate.goal_id =
                                    attempt_input.goal_id.clone().or(candidate.goal_id);
                                if attempt_input.project_id.is_some() {
                                    candidate.project_id = attempt_input.project_id.clone();
                                }
                                candidate.updated_at = now;
                                candidate.last_seen_at = now;
                                let outcome = if previous_status != candidate.status {
                                    "reopened"
                                } else {
                                    "refreshed"
                                };
                                let from_status = if outcome == "reopened" {
                                    Some(previous_status)
                                } else {
                                    Some(candidate.status.clone())
                                };
                                (candidate, outcome, true, from_status)
                            } else {
                                let record = Self::candidate_record(
                                    &attempt_input,
                                    &candidate_id,
                                    expires_at,
                                )?;
                                (record, "created", false, None)
                            };
                        let record = if deduplicated {
                            Self::update_transaction(transaction, record).await?
                        } else {
                            Self::create_transaction(transaction, record).await?
                        };
                        Self::append_signal_receipt(
                            transaction,
                            &attempt_input,
                            "recorded",
                            Some(record.id.clone()),
                        )
                        .await?;
                        let details =
                            serde_json::json!({"source": attempt_input.source, "score_version": 1});
                        let record_id = format!("pce_{}", Uuid::new_v4().simple());
                        let event = CandidateEventRecord {
                            id: Self::id("proactive_candidate_event", &record_id),
                            record_id,
                            candidate_id: record.id.clone(),
                            owner_id: record.owner_id.clone(),
                            event_type: outcome.to_owned(),
                            from_status,
                            to_status: Some(record.status.clone()),
                            details_json: serde_json::to_string(&details)
                                .unwrap_or_else(|_| "{}".to_owned()),
                            created_at: now,
                        };
                        transaction
                            .query("CREATE $id CONTENT $record RETURN AFTER;")
                            .bind(("id", value(event.id.clone())))
                            .bind(("record", value(event)))
                            .await
                            .map_err(|error| SurrealError::Query(error.to_string()))?
                            .check()
                            .map_err(|error| SurrealError::Query(error.to_string()))?;
                        Ok(ProactiveCandidateUpsert {
                            candidate: Some(Self::candidate_row(record)),
                            deduplicated,
                            suppressed: false,
                        })
                    })
                })
                .await;
            match result {
                Ok(value) => return Ok(value),
                Err(error) => match conflict_retry_decision(
                    "upserting a proactive candidate",
                    attempt,
                    RETRY_ATTEMPTS,
                    error,
                ) {
                    RetryDecision::RetryAfter(delay) => {
                        tokio::time::sleep(delay).await;
                        attempt += 1;
                    }
                    RetryDecision::Return(error) => return Err(storage_error(error)),
                },
            }
        }
    }

    async fn list(
        &self,
        owner_id: &str,
        status: Option<&str>,
        project_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<ProactiveCandidate>> {
        let owner_id = owner_id.to_owned();
        let status = status.map(str::to_owned);
        let project_id = project_id.map(str::to_owned);
        let now = Datetime::now();
        let engine = self.engine.clone();
        engine.transaction(move |transaction| {
            Box::pin(async move {
                for (old_status, new_status, event_type, condition) in [
                    ("proposed", "expired", "expired", "expires_at <= $now"),
                    ("snoozed", "expired", "expired", "expires_at <= $now"),
                    ("snoozed", "proposed", "unsnoozed", "snoozed_until != NONE AND snoozed_until <= $now AND expires_at > $now"),
                ] {
                    let query = format!("UPDATE proactive_candidate SET status = '{new_status}', updated_at = $now, snoozed_until = NONE WHERE owner_id = $owner AND status = '{old_status}' AND {condition} RETURN BEFORE;");
                    let mut response = transaction.query(&query)
                        .bind(("owner", value(owner_id.clone())))
                        .bind(("now", value(now)))
                        .await.map_err(|error| SurrealError::Query(error.to_string()))?
                        .check().map_err(|error| SurrealError::Query(error.to_string()))?;
                    let changed = response.take::<Vec<CandidateRecord>>(0).map_err(|error| SurrealError::Record(error.to_string()))?;
                    for previous in changed {
                        let event_id = format!("pce_{}", Uuid::new_v4().simple());
                        let event = CandidateEventRecord {
                            id: Self::id("proactive_candidate_event", &event_id), record_id: event_id,
                            candidate_id: previous.id.clone(), owner_id: owner_id.clone(), event_type: event_type.to_owned(),
                            from_status: Some(previous.status.clone()), to_status: Some(new_status.to_owned()),
                            details_json: "{}".to_owned(), created_at: now,
                        };
                        transaction.query("CREATE $id CONTENT $record RETURN AFTER;")
                            .bind(("id", value(event.id.clone())))
                            .bind(("record", value(event)))
                            .await.map_err(|error| SurrealError::Query(error.to_string()))?
                            .check().map_err(|error| SurrealError::Query(error.to_string()))?;
                    }
                }
                let mut response = transaction.query("SELECT * FROM proactive_candidate WHERE owner_id = $owner AND ($status = NONE OR status = $status) AND ($project_id = NONE OR project_id = $project_id) ORDER BY priority DESC, created_at ASC LIMIT $limit;")
                    .bind(("owner", value(owner_id)))
                    .bind(("status", optional(status)))
                    .bind(("project_id", optional(project_id)))
                    .bind(("limit", value(limit.clamp(1, 200) as i64)))
                    .await.map_err(|error| SurrealError::Query(error.to_string()))?
                    .check().map_err(|error| SurrealError::Query(error.to_string()))?;
                response.take::<Vec<CandidateRecord>>(0)
                    .map(|rows| rows.into_iter().map(Self::candidate_row).collect())
                    .map_err(|error| SurrealError::Record(error.to_string()))
            })
        }).await.map_err(storage_error)
    }

    async fn get(&self, owner_id: &str, id: &str) -> Result<Option<ProactiveCandidate>> {
        let rows = self.engine.query_with::<CandidateRecord>(
            "SELECT * FROM proactive_candidate WHERE record_id = $id AND owner_id = $owner LIMIT 1;",
            vec![("id", value(id.to_owned())), ("owner", value(owner_id.to_owned()))],
        ).await.map_err(storage_error)?;
        Ok(rows.into_iter().next().map(Self::candidate_row))
    }

    async fn list_undispatched(
        &self,
        owner_id: &str,
        limit: usize,
    ) -> Result<Vec<ProactiveCandidate>> {
        let rows = self
            .engine
            .query_with::<CandidateRecord>(
                "SELECT * FROM proactive_candidate WHERE owner_id = $owner \
                 AND status = 'accepted' AND dispatched_card_id = NONE \
                 ORDER BY priority DESC, created_at ASC LIMIT $limit;",
                vec![
                    ("owner", value(owner_id.to_owned())),
                    ("limit", value(limit.clamp(1, 200) as i64)),
                ],
            )
            .await
            .map_err(storage_error)?;
        Ok(rows.into_iter().map(Self::candidate_row).collect())
    }

    async fn decide(
        &self,
        owner_id: &str,
        id: &str,
        decision: ProactiveCandidateDecision,
        reason: Option<&str>,
        snoozed_until: Option<&str>,
    ) -> Result<Option<ProactiveCandidate>> {
        let reason = reason
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_owned);
        if reason.as_ref().is_some_and(|text| text.len() > 2_000) {
            return Err(PhoenixError::Invalid(
                "decision reason exceeds 2000 bytes".into(),
            ));
        }
        let snoozed_until = match snoozed_until {
            Some(value) => {
                let timestamp = DateTime::parse_from_rfc3339(value)
                    .map_err(|_| PhoenixError::Invalid("snoozed_until must be RFC3339".into()))?
                    .with_timezone(&Utc);
                if timestamp <= Utc::now() {
                    return Err(PhoenixError::Invalid(
                        "snoozed_until must be in the future".into(),
                    ));
                }
                Some(timestamp.to_rfc3339())
            }
            None => None,
        };
        if decision == ProactiveCandidateDecision::Snooze && snoozed_until.is_none() {
            return Err(PhoenixError::Invalid(
                "snoozed_until is required when snoozing".into(),
            ));
        }
        let owner_id = owner_id.to_owned();
        let id = id.to_owned();
        let engine = self.engine.clone();
        engine
            .transaction(move |transaction| {
                Box::pin(async move {
                    let Some(mut current) =
                        Self::get_in_transaction(transaction, &owner_id, &id).await?
                    else {
                        return Ok(None);
                    };
                    let previous_status = current.status.clone();
                    let (event_type, next_status) = match decision {
                        ProactiveCandidateDecision::Accept if current.status == "proposed" => {
                            ("accepted", "accepted")
                        }
                        ProactiveCandidateDecision::Dismiss
                            if matches!(
                                current.status.as_str(),
                                "proposed" | "accepted" | "snoozed"
                            ) =>
                        {
                            ("dismissed", "dismissed")
                        }
                        ProactiveCandidateDecision::Snooze
                            if matches!(current.status.as_str(), "proposed" | "accepted") =>
                        {
                            ("snoozed", "snoozed")
                        }
                        ProactiveCandidateDecision::Unsnooze if current.status == "snoozed" => {
                            ("unsnoozed", "proposed")
                        }
                        ProactiveCandidateDecision::Complete if current.status == "accepted" => {
                            ("completed", "completed")
                        }
                        _ => {
                            return Err(SurrealError::Record(format!(
                                "cannot apply {decision:?} to a {} proactive candidate",
                                current.status
                            )));
                        }
                    };
                    current.status = next_status.to_owned();
                    current.decision_reason = reason.clone();
                    current.snoozed_until = if decision == ProactiveCandidateDecision::Snooze {
                        snoozed_until.as_deref().map(Self::datetime).transpose()?
                    } else {
                        None
                    };
                    current.suppress_until = if decision == ProactiveCandidateDecision::Dismiss {
                        Some(
                            (Utc::now() + Duration::hours(24))
                                .to_rfc3339()
                                .parse::<Datetime>()
                                .map_err(|error| SurrealError::Record(error.to_string()))?,
                        )
                    } else {
                        None
                    };
                    current.updated_at = Datetime::now();
                    let updated = Self::update_transaction(transaction, current).await?;
                    let event_id = format!("pce_{}", Uuid::new_v4().simple());
                    let event = CandidateEventRecord {
                        id: Self::id("proactive_candidate_event", &event_id),
                        record_id: event_id,
                        candidate_id: updated.id.clone(),
                        owner_id,
                        event_type: event_type.to_owned(),
                        from_status: Some(previous_status),
                        to_status: Some(next_status.to_owned()),
                        details_json: serde_json::to_string(
                            &serde_json::json!({"reason": reason, "snoozed_until": snoozed_until}),
                        )
                        .unwrap_or_else(|_| "{}".to_owned()),
                        created_at: Datetime::now(),
                    };
                    transaction
                        .query("CREATE $id CONTENT $record RETURN AFTER;")
                        .bind(("id", value(event.id.clone())))
                        .bind(("record", value(event)))
                        .await
                        .map_err(|error| SurrealError::Query(error.to_string()))?
                        .check()
                        .map_err(|error| SurrealError::Query(error.to_string()))?;
                    Ok(Some(Self::candidate_row(updated)))
                })
            })
            .await
            .map_err(storage_error)
    }

    async fn expire_candidate(
        &self,
        owner_id: &str,
        dedup_key: &str,
        reason: &str,
    ) -> Result<bool> {
        let reason = reason.trim().to_owned();
        if reason.is_empty() || reason.len() > 2_000 {
            return Err(PhoenixError::Invalid(
                "expiration reason must contain 1 to 2000 bytes".into(),
            ));
        }
        let owner_id = owner_id.to_owned();
        let id = Self::candidate_key(&owner_id, dedup_key);
        self.engine
            .transaction(move |transaction| {
                Box::pin(async move {
                    let Some(mut current) =
                        Self::get_in_transaction(transaction, &owner_id, &id).await?
                    else {
                        return Ok(false);
                    };
                    // Only an unactioned candidate is silently expired:
                    // proposed or snoozed. An accepted, dismissed or completed
                    // row carries an operator decision and is never expired.
                    if !matches!(current.status.as_str(), "proposed" | "snoozed") {
                        return Ok(false);
                    }
                    let previous_status = current.status.clone();
                    current.status = "expired".to_owned();
                    current.decision_reason = Some(reason.clone());
                    current.updated_at = Datetime::now();
                    let updated = Self::update_transaction(transaction, current).await?;
                    let event_id = format!("pce_{}", Uuid::new_v4().simple());
                    let event = CandidateEventRecord {
                        id: Self::id("proactive_candidate_event", &event_id),
                        record_id: event_id,
                        candidate_id: updated.id.clone(),
                        owner_id,
                        event_type: "expired".to_owned(),
                        from_status: Some(previous_status.clone()),
                        to_status: Some("expired".to_owned()),
                        details_json: serde_json::to_string(&serde_json::json!({
                            "reason": reason,
                            "previous_status": previous_status,
                        }))
                        .map_err(|error| SurrealError::Record(error.to_string()))?,
                        created_at: Datetime::now(),
                    };
                    transaction
                        .query("CREATE $id CONTENT $record RETURN AFTER;")
                        .bind(("id", value(event.id.clone())))
                        .bind(("record", value(event)))
                        .await
                        .map_err(|error| SurrealError::Query(error.to_string()))?
                        .check()
                        .map_err(|error| SurrealError::Query(error.to_string()))?;
                    Ok(true)
                })
            })
            .await
            .map_err(storage_error)
    }

    async fn record_dispatch(
        &self,
        owner_id: &str,
        candidate_id: &str,
        board_card_id: &str,
    ) -> Result<Option<ProactiveCandidateEvent>> {
        let board_card_id = board_card_id.trim().to_owned();
        if board_card_id.is_empty() || board_card_id.len() > 512 {
            return Err(PhoenixError::Invalid(
                "board card id must contain 1 to 512 bytes".into(),
            ));
        }
        let owner_id = owner_id.to_owned();
        let id = candidate_id.to_owned();
        self.engine
            .transaction(move |transaction| {
                Box::pin(async move {
                    let Some(mut current) =
                        Self::get_in_transaction(transaction, &owner_id, &id).await?
                    else {
                        return Ok(None);
                    };
                    // Exactly-once: only a still-accepted candidate without a
                    // marker is recorded, so a concurrent or replayed pass can
                    // never claim a second board card.
                    if current.status != "accepted" || current.dispatched_card_id.is_some() {
                        return Ok(None);
                    }
                    current.dispatched_card_id = Some(board_card_id.clone());
                    current.updated_at = Datetime::now();
                    let updated = Self::update_transaction(transaction, current).await?;
                    let event_id = format!("pce_{}", Uuid::new_v4().simple());
                    let event = CandidateEventRecord {
                        id: Self::id("proactive_candidate_event", &event_id),
                        record_id: event_id,
                        candidate_id: updated.id.clone(),
                        owner_id,
                        event_type: "dispatched".to_owned(),
                        from_status: Some("accepted".to_owned()),
                        to_status: Some("accepted".to_owned()),
                        details_json: serde_json::to_string(
                            &serde_json::json!({"board_card_id": board_card_id}),
                        )
                        .map_err(|error| SurrealError::Record(error.to_string()))?,
                        created_at: Datetime::now(),
                    };
                    let row = Self::event_row(event.clone());
                    transaction
                        .query("CREATE $id CONTENT $record RETURN AFTER;")
                        .bind(("id", value(event.id.clone())))
                        .bind(("record", value(event)))
                        .await
                        .map_err(|error| SurrealError::Query(error.to_string()))?
                        .check()
                        .map_err(|error| SurrealError::Query(error.to_string()))?;
                    Ok(Some(row))
                })
            })
            .await
            .map_err(storage_error)
    }

    async fn reserve_goal(
        &self,
        owner_id: &str,
        id: &str,
    ) -> Result<Option<(ProactiveCandidate, String, bool)>> {
        let owner_id = owner_id.to_owned();
        let id = id.to_owned();
        self.engine
            .transaction(move |transaction| {
                Box::pin(async move {
                    let Some(mut candidate) =
                        Self::get_in_transaction(transaction, &owner_id, &id).await?
                    else {
                        return Ok(None);
                    };
                    if candidate.status != "accepted" {
                        return Err(SurrealError::Record(
                            "only accepted proactive candidates can be promoted".into(),
                        ));
                    }
                    if let Some(goal_id) = candidate.promoted_goal_id.clone() {
                        return Ok(Some((Self::candidate_row(candidate), goal_id, false)));
                    }

                    let goal_id = Uuid::new_v4().to_string();
                    candidate.promoted_goal_id = Some(goal_id.clone());
                    candidate.updated_at = Datetime::now();
                    let candidate = Self::update_transaction(transaction, candidate).await?;
                    let event_id = format!("pce_{}", Uuid::new_v4().simple());
                    let event = CandidateEventRecord {
                        id: Self::id("proactive_candidate_event", &event_id),
                        record_id: event_id,
                        candidate_id: candidate.id.clone(),
                        owner_id,
                        event_type: "goal_reserved".to_owned(),
                        from_status: Some("accepted".to_owned()),
                        to_status: Some("accepted".to_owned()),
                        details_json: serde_json::to_string(
                            &serde_json::json!({"goal_id": goal_id}),
                        )
                        .unwrap_or_else(|_| "{}".to_owned()),
                        created_at: Datetime::now(),
                    };
                    transaction
                        .query("CREATE $id CONTENT $record RETURN AFTER;")
                        .bind(("id", value(event.id.clone())))
                        .bind(("record", value(event)))
                        .await
                        .map_err(|error| SurrealError::Query(error.to_string()))?
                        .check()
                        .map_err(|error| SurrealError::Query(error.to_string()))?;
                    Ok(Some((Self::candidate_row(candidate), goal_id, true)))
                })
            })
            .await
            .map_err(storage_error)
    }

    async fn events(
        &self,
        owner_id: &str,
        candidate_id: &str,
        limit: usize,
    ) -> Result<Vec<ProactiveCandidateEvent>> {
        let rows = self.engine.query_with::<CandidateEventRecord>(
            "SELECT * FROM proactive_candidate_event WHERE owner_id = $owner AND candidate_id = $candidate ORDER BY created_at ASC, record_id ASC LIMIT $limit;",
            vec![
                ("owner", value(owner_id.to_owned())),
                ("candidate", value(Self::id("proactive_candidate", candidate_id))),
                ("limit", value(limit.clamp(1, 200) as i64)),
            ],
        ).await.map_err(storage_error)?;
        Ok(rows.into_iter().map(Self::event_row).collect())
    }

    async fn enqueue_signal(
        &self,
        input: &ProactiveCandidateInput,
    ) -> Result<ProactiveSignalReceipt> {
        validate_candidate_input(input)?;
        if input.source_event_id.is_none() {
            return Err(PhoenixError::Invalid(
                "source_event_id is required for durable proactive signal intake".into(),
            ));
        }
        let input = input.clone();
        let event_id = input
            .source_event_id
            .as_deref()
            .expect("candidate validation requires a source event id")
            .to_owned();
        let record_id = Self::signal_key(&input.owner_id, &input.source, &event_id);
        let input_json = serde_json::to_string(&input)
            .map_err(|error| PhoenixError::Invalid(error.to_string()))?;
        let now = Datetime::now();
        let record = SignalInboxRecord {
            id: Self::id("proactive_signal_inbox", &record_id),
            record_id: record_id.clone(),
            owner_id: input.owner_id.clone(),
            source: input.source.clone(),
            origin: Some("api".into()),
            source_event_id: event_id,
            input_json,
            status: "queued".to_owned(),
            attempts: 0,
            cycle_attempts: 0,
            retry_cycles: 0,
            available_at: now,
            lease_until: None,
            lease_token: None,
            last_error: None,
            created_at: now,
            updated_at: now,
        };
        let mut attempt = 0;
        loop {
            let engine = self.engine.clone();
            let candidate = record.clone();
            let result = engine
                .transaction(move |transaction| {
                    Box::pin(async move {
                        let mut response = transaction
                            .query("SELECT * FROM $id LIMIT 1;")
                            .bind(("id", value(candidate.id.clone())))
                            .await
                            .map_err(|error| SurrealError::Query(error.to_string()))?
                            .check()
                            .map_err(|error| SurrealError::Query(error.to_string()))?;
                        if let Some(existing) = response
                            .take::<Vec<SignalInboxRecord>>(0)
                            .map_err(|error| SurrealError::Record(error.to_string()))?
                            .into_iter()
                            .next()
                        {
                            return Ok((existing, true));
                        }
                        transaction
                            .query("CREATE $id CONTENT $record RETURN AFTER;")
                            .bind(("id", value(candidate.id.clone())))
                            .bind(("record", value(candidate.clone())))
                            .await
                            .map_err(|error| SurrealError::Query(error.to_string()))?
                            .check()
                            .map_err(|error| SurrealError::Query(error.to_string()))?;
                        Ok((candidate, false))
                    })
                })
                .await;
            match result {
                Ok((record, deduplicated)) => {
                    return Ok(Self::signal_row(record, deduplicated));
                }
                Err(error) => match conflict_retry_decision(
                    "enqueueing a proactive signal",
                    attempt,
                    RETRY_ATTEMPTS,
                    error,
                ) {
                    RetryDecision::RetryAfter(delay) => {
                        tokio::time::sleep(delay).await;
                        attempt += 1;
                    }
                    RetryDecision::Return(error) => return Err(storage_error(error)),
                },
            }
        }
    }

    async fn list_signals(
        &self,
        owner_id: &str,
        status: Option<&str>,
        limit: usize,
    ) -> Result<Vec<ProactiveSignalReceipt>> {
        if status.is_some_and(|value| !matches!(value, "queued" | "leased" | "completed" | "dead"))
        {
            return Err(PhoenixError::Invalid(
                "unknown proactive signal status".into(),
            ));
        }
        let rows = self.engine.query_with::<SignalInboxRecord>(
            "SELECT * FROM proactive_signal_inbox WHERE owner_id = $owner AND ($status = NONE OR status = $status) ORDER BY updated_at DESC LIMIT $limit;",
            vec![
                ("owner", value(owner_id.to_owned())),
                ("status", optional(status.map(str::to_owned))),
                ("limit", value(limit.clamp(1, 200) as i64)),
            ],
        ).await.map_err(storage_error)?;
        Ok(rows
            .into_iter()
            .map(|record| Self::signal_row(record, false))
            .collect())
    }

    async fn get_signal(&self, owner_id: &str, id: &str) -> Result<Option<ProactiveSignalReceipt>> {
        let rows = self.engine.query_with::<SignalInboxRecord>(
            "SELECT * FROM proactive_signal_inbox WHERE owner_id = $owner AND record_id = $id LIMIT 1;",
            vec![("owner", value(owner_id.to_owned())), ("id", value(id.to_owned()))],
        ).await.map_err(storage_error)?;
        Ok(rows
            .into_iter()
            .next()
            .map(|row| Self::signal_row(row, false)))
    }

    async fn retry_signal(
        &self,
        owner_id: &str,
        id: &str,
    ) -> Result<Option<ProactiveSignalReceipt>> {
        let owner_id = owner_id.to_owned();
        let id = id.to_owned();
        let mut attempt = 0;
        loop {
            let now = Datetime::now();
            let engine = self.engine.clone();
            let owner_id = owner_id.clone();
            let id = id.clone();
            let result = engine.transaction(move |transaction| {
                Box::pin(async move {
                let mut response = transaction.query("SELECT * FROM proactive_signal_inbox WHERE record_id = $id AND owner_id = $owner LIMIT 1;")
                    .bind(("id", value(id.clone())))
                    .bind(("owner", value(owner_id)))
                    .await.map_err(|error| SurrealError::Query(error.to_string()))?
                    .check().map_err(|error| SurrealError::Query(error.to_string()))?;
                let record = response.take::<Vec<SignalInboxRecord>>(0)
                    .map_err(|error| SurrealError::Record(error.to_string()))?
                    .into_iter().next();
                let Some(mut record) = record else { return Ok(None); };
                if record.status != "dead" {
                    return Err(SurrealError::Record("only dead-lettered proactive signals can be retried".into()));
                }
                if record.retry_cycles >= 3 {
                    return Err(SurrealError::Record("proactive signal retry limit reached".into()));
                }
                record.status = "queued".to_owned();
                record.retry_cycles += 1;
                record.cycle_attempts = 0;
                record.available_at = now;
                record.lease_until = None;
                record.lease_token = None;
                record.updated_at = now;
                let mut updated = transaction.query("UPDATE $id CONTENT $record RETURN AFTER;")
                    .bind(("id", value(record.id.clone())))
                    .bind(("record", value(record)))
                    .await.map_err(|error| SurrealError::Query(error.to_string()))?
                    .check().map_err(|error| SurrealError::Query(error.to_string()))?;
                let updated = updated.take::<Vec<SignalInboxRecord>>(0)
                    .map_err(|error| SurrealError::Record(error.to_string()))?
                    .into_iter().next()
                    .ok_or_else(|| SurrealError::Record("signal retry returned no record".into()))?;
                let event_id = format!("pse_{}", Uuid::new_v4().simple());
                let event = SignalEventRecord {
                    id: Self::id("proactive_signal_event", &event_id),
                    record_id: event_id,
                    owner_id: updated.owner_id.clone(),
                    signal_id: updated.id.clone(),
                    event_type: "operator_retry".to_owned(),
                    details_json: serde_json::json!({"retry_cycle": updated.retry_cycles, "prior_error": updated.last_error}).to_string(),
                    created_at: Datetime::now(),
                };
                transaction.query("CREATE $id CONTENT $record RETURN AFTER;")
                    .bind(("id", value(event.id.clone())))
                    .bind(("record", value(event)))
                    .await.map_err(|error| SurrealError::Query(error.to_string()))?
                    .check().map_err(|error| SurrealError::Query(error.to_string()))?;
                Ok(Some(Self::signal_row(updated, false)))
                })
            }).await;
            match result {
                Ok(value) => return Ok(value),
                Err(error) => match conflict_retry_decision(
                    "retrying a proactive signal",
                    attempt,
                    RETRY_ATTEMPTS,
                    error,
                ) {
                    RetryDecision::RetryAfter(delay) => {
                        tokio::time::sleep(delay).await;
                        attempt += 1;
                    }
                    RetryDecision::Return(error) => return Err(storage_error(error)),
                },
            }
        }
    }

    async fn signal_events(
        &self,
        owner_id: &str,
        id: &str,
        limit: usize,
    ) -> Result<Vec<ProactiveSignalEvent>> {
        let rows = self.engine.query_with::<SignalEventRecord>(
            "SELECT * FROM proactive_signal_event WHERE owner_id = $owner AND signal_id = $signal ORDER BY created_at ASC LIMIT $limit;",
            vec![("owner", value(owner_id.to_owned())), ("signal", value(Self::id("proactive_signal_inbox", id))), ("limit", value(limit.clamp(1, 200) as i64))],
        ).await.map_err(storage_error)?;
        Ok(rows
            .into_iter()
            .map(|row| ProactiveSignalEvent {
                id: row.record_id,
                signal_id: Self::key(&row.signal_id.key),
                event_type: row.event_type,
                details: serde_json::from_str(&row.details_json).unwrap_or(serde_json::Value::Null),
                created_at: row.created_at.to_string(),
            })
            .collect())
    }

    async fn reconcile_candidates(&self) -> Result<ProactiveReconciliationReport> {
        let now = Datetime::now();
        self.engine.transaction(move |transaction| {
            Box::pin(async move {
                let mut report = ProactiveReconciliationReport::default();
                for (old_status, new_status, event_type, condition, count_expiry) in [
                    ("proposed", "expired", "expired", "expires_at <= $now", true),
                    ("snoozed", "expired", "expired", "expires_at <= $now", true),
                    ("snoozed", "proposed", "unsnoozed", "snoozed_until != NONE AND snoozed_until <= $now AND expires_at > $now", false),
                ] {
                    let query = format!("UPDATE proactive_candidate SET status = '{new_status}', updated_at = $now, snoozed_until = NONE WHERE status = '{old_status}' AND {condition} RETURN BEFORE;");
                    let mut response = transaction.query(&query)
                        .bind(("now", value(now)))
                        .await.map_err(|error| SurrealError::Query(error.to_string()))?
                        .check().map_err(|error| SurrealError::Query(error.to_string()))?;
                    let changed = response.take::<Vec<CandidateRecord>>(0)
                        .map_err(|error| SurrealError::Record(error.to_string()))?;
                    if count_expiry { report.expired += changed.len(); } else { report.unsnoozed += changed.len(); }
                    for previous in changed {
                        let event_id = format!("pce_{}", Uuid::new_v4().simple());
                        let event = CandidateEventRecord {
                            id: Self::id("proactive_candidate_event", &event_id), record_id: event_id,
                            candidate_id: previous.id, owner_id: previous.owner_id,
                            event_type: event_type.to_owned(), from_status: Some(old_status.to_owned()),
                            to_status: Some(new_status.to_owned()), details_json: "{}".to_owned(), created_at: now,
                        };
                        transaction.query("CREATE $id CONTENT $record RETURN AFTER;")
                            .bind(("id", value(event.id.clone())))
                            .bind(("record", value(event)))
                            .await.map_err(|error| SurrealError::Query(error.to_string()))?
                            .check().map_err(|error| SurrealError::Query(error.to_string()))?;
                    }
                }
                Ok(report)
            })
        }).await.map_err(storage_error)
    }

    async fn notification_preferences(
        &self,
        owner_id: &str,
    ) -> Result<ProactiveNotificationPreferences> {
        let key = Self::digest(&[owner_id]);
        let rows = self
            .engine
            .query_with::<ProactiveNotificationPreferenceRecord>(
                "SELECT * FROM $id LIMIT 1;",
                vec![(
                    "id",
                    value(Self::id("proactive_notification_preference", &key)),
                )],
            )
            .await
            .map_err(storage_error)?;
        if let Some(row) = rows.into_iter().next() {
            return Ok(Self::preference_row(row));
        }
        Ok(ProactiveNotificationPreferences {
            owner_id: owner_id.to_owned(),
            enabled: true,
            minimum_priority: 65.0,
            quiet_start: None,
            quiet_end: None,
            timezone: "UTC".to_owned(),
            updated_at: Utc::now().to_rfc3339(),
        })
    }

    async fn set_notification_preferences(
        &self,
        preferences: &ProactiveNotificationPreferences,
    ) -> Result<ProactiveNotificationPreferences> {
        Self::validate_preferences(preferences)?;
        let key = Self::digest(&[&preferences.owner_id]);
        let record = ProactiveNotificationPreferenceRecord {
            id: Self::id("proactive_notification_preference", &key),
            record_id: key,
            owner_id: preferences.owner_id.clone(),
            enabled: preferences.enabled,
            minimum_priority: preferences.minimum_priority,
            quiet_start: preferences.quiet_start.clone(),
            quiet_end: preferences.quiet_end.clone(),
            timezone: preferences.timezone.clone(),
            updated_at: Datetime::now(),
        };
        let rows = self
            .engine
            .query_with::<ProactiveNotificationPreferenceRecord>(
                "UPSERT $id CONTENT $record RETURN AFTER;",
                vec![("id", value(record.id.clone())), ("record", value(record))],
            )
            .await
            .map_err(storage_error)?;
        rows.into_iter()
            .next()
            .map(Self::preference_row)
            .ok_or_else(|| {
                PhoenixError::Storage("notification preference upsert returned no record".into())
            })
    }

    async fn enqueue_candidate_notifications(&self, limit: usize) -> Result<usize> {
        let candidates = self.engine.query_with::<CandidateRecord>(
            "SELECT * FROM proactive_candidate WHERE status = 'proposed' AND expires_at > time::now() ORDER BY priority DESC, created_at ASC LIMIT $limit;",
            vec![("limit", value(limit.clamp(1, 200) as i64))],
        ).await.map_err(storage_error)?;
        let mut queued = 0usize;
        for candidate in candidates {
            let preferences = self.notification_preferences(&candidate.owner_id).await?;
            if !preferences.enabled || candidate.priority < preferences.minimum_priority {
                continue;
            }
            let now = Utc::now();
            let tz = preferences.timezone.parse::<chrono_tz::Tz>().map_err(|_| {
                PhoenixError::Storage("stored notification timezone is invalid".into())
            })?;
            let local_now = now.with_timezone(&tz);
            let available_at = if let (Some(start), Some(end)) =
                (&preferences.quiet_start, &preferences.quiet_end)
            {
                let start = chrono::NaiveTime::parse_from_str(start, "%H:%M")
                    .map_err(|_| PhoenixError::Storage("stored quiet start is invalid".into()))?;
                let end = chrono::NaiveTime::parse_from_str(end, "%H:%M")
                    .map_err(|_| PhoenixError::Storage("stored quiet end is invalid".into()))?;
                let current = local_now.time();
                let quiet = if start <= end {
                    current >= start && current < end
                } else {
                    current >= start || current < end
                };
                if quiet {
                    let end_date = if start > end && current >= start {
                        local_now.date_naive().succ_opt()
                    } else {
                        Some(local_now.date_naive())
                    }
                    .ok_or_else(|| PhoenixError::Storage("quiet-hour date overflow".into()))?;
                    let local_end = end_date.and_time(end);
                    local_end
                        .and_local_timezone(tz)
                        .single()
                        .or_else(|| local_end.and_local_timezone(tz).earliest())
                        .map(|value| value.with_timezone(&Utc))
                        .ok_or_else(|| {
                            PhoenixError::Storage(
                                "quiet-hour end cannot be resolved in timezone".into(),
                            )
                        })?
                } else {
                    now
                }
            } else {
                now
            };
            let key = Self::digest(&[&candidate.owner_id, &candidate.record_id]);
            let record = ProactiveNotificationOutboxRecord {
                id: Self::id("proactive_notification_outbox", &key),
                record_id: key,
                owner_id: candidate.owner_id,
                candidate_id: candidate.id,
                state: "queued".to_owned(),
                attempts: 0,
                channel: "in_app".to_owned(),
                available_at: Datetime::from(available_at),
                cycle_attempts: 0,
                lease_until: None,
                lease_token: None,
                delivered_at: None,
                last_error: None,
                created_at: Datetime::now(),
                updated_at: Datetime::now(),
            };
            let inserted = self
                .engine
                .query_with::<ProactiveNotificationOutboxRecord>(
                    "INSERT IGNORE INTO proactive_notification_outbox $record RETURN AFTER;",
                    vec![("record", value(record))],
                )
                .await
                .map_err(storage_error)?;
            queued += inserted.len();
        }
        Ok(queued)
    }

    async fn list_notification_receipts(
        &self,
        owner_id: &str,
        limit: usize,
    ) -> Result<Vec<ProactiveNotificationReceipt>> {
        let rows = self.engine.query_with::<ProactiveNotificationOutboxRecord>(
            "SELECT * FROM proactive_notification_outbox WHERE owner_id = $owner ORDER BY created_at DESC LIMIT $limit;",
            vec![("owner", value(owner_id.to_owned())), ("limit", value(limit.clamp(1, 200) as i64))],
        ).await.map_err(storage_error)?;
        Ok(rows.into_iter().map(Self::notification_row).collect())
    }

    async fn claim_notification(
        &self,
        owner_id: &str,
    ) -> Result<Option<ProactiveNotificationReceipt>> {
        let now = Datetime::now();
        let lease_until = Datetime::from(Utc::now() + Duration::minutes(2));
        let token = Uuid::new_v4().to_string();
        let owner_id = owner_id.to_owned();
        let engine = self.engine.clone();
        let claimed = engine.transaction(move |transaction| {
            Box::pin(async move {
                let mut selected = transaction.query("SELECT * FROM proactive_notification_outbox WHERE owner_id = $owner AND ((state = 'queued' AND available_at <= $now) OR (state = 'leased' AND lease_until <= $now)) ORDER BY available_at ASC LIMIT 1;")
                    .bind(("owner", value(owner_id.clone())))
                    .bind(("now", value(now)))
                    .await.map_err(|error| SurrealError::Query(error.to_string()))?
                    .check().map_err(|error| SurrealError::Query(error.to_string()))?;
                let Some(mut record) = selected.take::<Vec<ProactiveNotificationOutboxRecord>>(0)
                    .map_err(|error| SurrealError::Record(error.to_string()))?.into_iter().next() else {
                    return Ok(None);
                };
                record.state = "leased".to_owned();
                record.attempts += 1;
                record.cycle_attempts += 1;
                record.lease_token = Some(token);
                record.lease_until = Some(lease_until);
                record.updated_at = now;
                let mut response = transaction.query("UPDATE $id CONTENT $record RETURN AFTER;")
                    .bind(("id", value(record.id.clone())))
                    .bind(("record", value(record)))
                    .await.map_err(|error| SurrealError::Query(error.to_string()))?
                    .check().map_err(|error| SurrealError::Query(error.to_string()))?;
                response.take::<Vec<ProactiveNotificationOutboxRecord>>(0)
                    .map_err(|error| SurrealError::Record(error.to_string()))?
                    .into_iter().next().map(Self::notification_row).ok_or_else(|| SurrealError::Record("notification claim returned no record".into())).map(Some)
            })
        }).await.map_err(storage_error)?;
        Ok(claimed)
    }

    async fn complete_notification(
        &self,
        owner_id: &str,
        id: &str,
        delivered: bool,
        error: Option<&str>,
    ) -> Result<Option<ProactiveNotificationReceipt>> {
        let now_utc = Utc::now();
        let now = Datetime::from(now_utc);
        let bounded_error = error.map(|value| value.chars().take(1000).collect::<String>());
        let max_attempts = 8i64;
        let (state, available_at, cycle_attempts) = if delivered {
            ("delivered", now, 0)
        } else {
            let current = self.engine.query_with::<ProactiveNotificationOutboxRecord>(
                "SELECT * FROM proactive_notification_outbox WHERE owner_id = $owner AND record_id = $id AND state = 'leased' LIMIT 1;",
                vec![("owner", value(owner_id.to_owned())), ("id", value(id.to_owned()))],
            ).await.map_err(storage_error)?.into_iter().next();
            let Some(current) = current else {
                return Ok(None);
            };
            let cycle = current.cycle_attempts;
            if cycle >= max_attempts {
                ("failed", now, cycle)
            } else {
                let delay = 5i64
                    .saturating_mul(1i64 << (cycle.saturating_sub(1).clamp(0, 10) as u32))
                    .min(3600);
                (
                    "queued",
                    Datetime::from(now_utc + Duration::seconds(delay)),
                    cycle,
                )
            }
        };
        let rows = self.engine.query_with::<ProactiveNotificationOutboxRecord>(
            "UPDATE proactive_notification_outbox SET state = $state, available_at = $available_at, cycle_attempts = $cycle_attempts, delivered_at = $delivered_at, last_error = $error, lease_token = NONE, lease_until = NONE, updated_at = $now WHERE owner_id = $owner AND record_id = $id AND state = 'leased' RETURN AFTER;",
            vec![("owner", value(owner_id.to_owned())), ("id", value(id.to_owned())), ("state", value(state.to_owned())), ("available_at", value(available_at)), ("cycle_attempts", value(cycle_attempts)), ("delivered_at", value(if delivered { Some(now) } else { None })), ("error", value(bounded_error)), ("now", value(now))],
        ).await.map_err(storage_error)?;
        Ok(rows.into_iter().next().map(Self::notification_row))
    }

    async fn current_plan_digest(
        &self,
        owner_id: &str,
        candidate_id: &str,
        goal_id: &str,
    ) -> Result<String> {
        let candidate =
            self.get(owner_id, candidate_id)
                .await?
                .ok_or_else(|| PhoenixError::NotFound {
                    entity: "proactive candidate",
                    id: candidate_id.into(),
                })?;
        if candidate.status != "accepted" || candidate.promoted_goal_id.as_deref() != Some(goal_id)
        {
            return Err(PhoenixError::Invalid(
                "plan digest requires an accepted candidate and its reserved promoted goal".into(),
            ));
        }
        let goal_record = Self::id("goal", goal_id);
        let goal = self.engine.query_with::<crate::GoalRecord>(
            "SELECT * FROM $id WHERE owner_id = $owner AND state IN ['draft','planning'] AND plan != NONE LIMIT 1;",
            vec![("id", value(goal_record.clone())), ("owner", value(owner_id.to_owned()))],
        ).await.map_err(storage_error)?.into_iter().next().ok_or_else(|| PhoenixError::Invalid("goal has no owner-scoped draft plan".into()))?;
        let tasks = self.engine.query_with::<TaskRecord>(
            "SELECT * FROM task WHERE owner_id = $owner AND goal_id = $goal ORDER BY record_id ASC;",
            vec![("owner", value(owner_id.to_owned())), ("goal", value(goal_record.clone()))],
        ).await.map_err(storage_error)?;
        if tasks.is_empty() || tasks.len() > 64 {
            return Err(PhoenixError::Invalid(
                "plan must contain 1 to 64 persisted tasks".into(),
            ));
        }
        let edges = self.engine.query_with::<DependencyEdge>(
            "SELECT in AS task, out AS dependency FROM task_dep WHERE in IN (SELECT VALUE id FROM task WHERE owner_id = $owner AND goal_id = $goal) ORDER BY in, out;",
            vec![("owner", value(owner_id.to_owned())), ("goal", value(goal_record.clone()))],
        ).await.map_err(storage_error)?;
        let routes = self.engine.query_with::<TaskRouteRecord>(
            "SELECT * FROM task_route WHERE owner_id = $owner AND goal_id = $goal ORDER BY record_id ASC;",
            vec![("owner", value(owner_id.to_owned())), ("goal", value(goal_record))],
        ).await.map_err(storage_error)?;
        let graph = serde_json::json!({
            "goal_id": goal_id, "plan": goal.plan, "budget": goal.budget,
            "tasks": tasks.iter().map(|task| serde_json::json!({
                "id": task.record_id, "title": task.title, "description": task.description,
                "role": task.role, "acceptance": task.acceptance, "priority": task.priority,
            })).collect::<Vec<_>>(),
            "edges": edges.iter().map(|edge| (Self::key(&edge.task.key), Self::key(&edge.dependency.key))).collect::<Vec<_>>(),
            "routes": routes.iter().map(|route| serde_json::json!({
                "source": Self::key(&route.source_task_id.key), "target": Self::key(&route.target_task_id.key),
                "condition": route.condition_json,
            })).collect::<Vec<_>>(),
        });
        Ok(hex::encode(Sha256::digest(
            serde_json::to_vec(&graph).map_err(|error| PhoenixError::Storage(error.to_string()))?,
        )))
    }

    async fn approve_plan(
        &self,
        owner_id: &str,
        candidate_id: &str,
        goal_id: &str,
        plan_digest: &str,
    ) -> Result<ProactivePlanApproval> {
        if plan_digest.len() != 64 || !plan_digest.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(PhoenixError::Invalid(
                "plan_digest must be a SHA-256 hex digest".into(),
            ));
        }
        let candidate =
            self.get(owner_id, candidate_id)
                .await?
                .ok_or_else(|| PhoenixError::NotFound {
                    entity: "proactive candidate",
                    id: candidate_id.into(),
                })?;
        if candidate.status != "accepted" || candidate.promoted_goal_id.as_deref() != Some(goal_id)
        {
            return Err(PhoenixError::Invalid(
                "plan approval requires an accepted candidate and its reserved promoted goal"
                    .into(),
            ));
        }
        let goal_record = Self::id("goal", goal_id);
        let goal_rows = self.engine.query_with::<crate::GoalRecord>(
            "SELECT * FROM $id WHERE owner_id = $owner AND state IN ['draft','planning'] AND plan != NONE LIMIT 1;",
            vec![("id", value(goal_record.clone())), ("owner", value(owner_id.to_owned()))],
        ).await.map_err(storage_error)?;
        let goal = goal_rows.into_iter().next().ok_or_else(|| {
            PhoenixError::Invalid(
                "approved plan must be persisted on an owner-scoped draft/planning goal".into(),
            )
        })?;
        let tasks = self.engine.query_with::<TaskRecord>(
            "SELECT * FROM task WHERE owner_id = $owner AND goal_id = $goal ORDER BY record_id ASC;",
            vec![("owner", value(owner_id.to_owned())), ("goal", value(goal_record.clone()))],
        ).await.map_err(storage_error)?;
        if tasks.is_empty() || tasks.len() > 64 {
            return Err(PhoenixError::Invalid(
                "approved plan must contain 1 to 64 persisted tasks".into(),
            ));
        }
        let edges = self.engine.query_with::<DependencyEdge>(
            "SELECT in AS task, out AS dependency FROM task_dep WHERE in IN (SELECT VALUE id FROM task WHERE owner_id = $owner AND goal_id = $goal) ORDER BY in, out;",
            vec![("owner", value(owner_id.to_owned())), ("goal", value(goal_record.clone()))],
        ).await.map_err(storage_error)?;
        let routes = self.engine.query_with::<TaskRouteRecord>(
            "SELECT * FROM task_route WHERE owner_id = $owner AND goal_id = $goal ORDER BY record_id ASC;",
            vec![("owner", value(owner_id.to_owned())), ("goal", value(goal_record.clone()))],
        ).await.map_err(storage_error)?;
        let graph = serde_json::json!({
            "goal_id": goal_id,
            "plan": goal.plan,
            "budget": goal.budget,
            "tasks": tasks.iter().map(|task| serde_json::json!({
                "id": task.record_id, "title": task.title, "description": task.description,
                "role": task.role, "acceptance": task.acceptance, "priority": task.priority,
            })).collect::<Vec<_>>(),
            "edges": edges.iter().map(|edge| (Self::key(&edge.task.key), Self::key(&edge.dependency.key))).collect::<Vec<_>>(),
            "routes": routes.iter().map(|route| serde_json::json!({
                "source": Self::key(&route.source_task_id.key), "target": Self::key(&route.target_task_id.key),
                "condition": route.condition_json,
            })).collect::<Vec<_>>(),
        });
        let canonical =
            serde_json::to_vec(&graph).map_err(|error| PhoenixError::Storage(error.to_string()))?;
        let actual_digest = hex::encode(Sha256::digest(canonical));
        if actual_digest != plan_digest {
            return Err(PhoenixError::Invalid(
                "plan digest does not match the current persisted plan and task graph".into(),
            ));
        }
        let approval_key = Self::digest(&[owner_id, candidate_id, goal_id, plan_digest]);
        if let Some(existing) = self
            .engine
            .query_with::<ProactivePlanApprovalRecord>(
                "SELECT * FROM $id WHERE owner_id = $owner LIMIT 1;",
                vec![
                    (
                        "id",
                        value(Self::id("proactive_plan_approval", &approval_key)),
                    ),
                    ("owner", value(owner_id.to_owned())),
                ],
            )
            .await
            .map_err(storage_error)?
            .into_iter()
            .next()
        {
            if existing.state == "approved" {
                return Ok(Self::plan_approval_row(existing));
            }
            return Err(PhoenixError::Invalid(
                "this exact plan approval has already been consumed or superseded".into(),
            ));
        }
        let record = ProactivePlanApprovalRecord {
            id: Self::id("proactive_plan_approval", &approval_key),
            record_id: approval_key,
            owner_id: owner_id.to_owned(),
            candidate_id: Self::id("proactive_candidate", candidate_id),
            goal_id: goal_record.clone(),
            plan_digest: plan_digest.to_owned(),
            state: "approved".to_owned(),
            approved_at: Datetime::now(),
            activated_at: None,
        };
        let engine = self.engine.clone();
        let record_clone = record.clone();
        let approval_event_id = format!("pce_{}", Uuid::new_v4().simple());
        let approval_event = CandidateEventRecord {
            id: Self::id("proactive_candidate_event", &approval_event_id),
            record_id: approval_event_id,
            candidate_id: Self::id("proactive_candidate", candidate_id),
            owner_id: owner_id.to_owned(),
            event_type: "plan_approved".to_owned(),
            from_status: Some("accepted".to_owned()),
            to_status: Some("accepted".to_owned()),
            details_json: serde_json::json!({"goal_id": goal_id, "plan_digest": plan_digest})
                .to_string(),
            created_at: Datetime::now(),
        };
        let goal_event_id = format!("pge_{}", Uuid::new_v4().simple());
        let goal_approval_event = ProactiveGoalEventRecord {
            id: Self::id("proactive_goal_event", &goal_event_id),
            record_id: goal_event_id,
            owner_id: owner_id.to_owned(),
            goal_id: goal_record.clone(),
            seq: 0,
            kind: "goal.plan_approved".to_owned(),
            from_state: Some("draft_or_planning".to_owned()),
            to_state: Some("draft_or_planning".to_owned()),
            detail: serde_json::json!({"candidate_id": candidate_id, "plan_digest": plan_digest})
                .to_string(),
            created_at: Datetime::now(),
        };
        let candidate_key = Self::id("proactive_candidate", candidate_id);
        let goal_key = goal_record.clone();
        let goal_id_owned = goal_id.to_owned();
        let expected_digest = actual_digest;
        let result = engine.transaction(move |transaction| Box::pin(async move {
            let mut current_candidate = transaction.query("SELECT * FROM $candidate WHERE owner_id = $owner AND status = 'accepted' AND promoted_goal_id = $goal LIMIT 1;")
                .bind(("candidate", value(candidate_key.clone())))
                .bind(("owner", value(record_clone.owner_id.clone())))
                .bind(("goal", value(goal_id_owned.clone())))
                .await.map_err(|error| SurrealError::Query(error.to_string()))?.check().map_err(|error| SurrealError::Query(error.to_string()))?;
            if current_candidate.take::<Vec<CandidateRecord>>(0).map_err(|error| SurrealError::Record(error.to_string()))?.is_empty() {
                return Err(SurrealError::Record("candidate is no longer accepted for this goal".into()));
            }
            let mut current_goal = transaction.query("SELECT * FROM $goal WHERE owner_id = $owner AND state IN ['draft','planning'] AND plan != NONE LIMIT 1;")
                .bind(("goal", value(goal_key.clone())))
                .bind(("owner", value(record_clone.owner_id.clone())))
                .await.map_err(|error| SurrealError::Query(error.to_string()))?.check().map_err(|error| SurrealError::Query(error.to_string()))?;
            let goal_rows = current_goal.take::<Vec<crate::GoalRecord>>(0).map_err(|error| SurrealError::Record(error.to_string()))?;
            let Some(current_goal) = goal_rows.into_iter().next() else { return Err(SurrealError::Record("approved goal is no longer reviewable".into())); };
            let tasks = {
                let mut response = transaction.query("SELECT * FROM task WHERE owner_id = $owner AND goal_id = $goal ORDER BY record_id ASC;")
                    .bind(("owner", value(record_clone.owner_id.clone())))
                    .bind(("goal", value(goal_key.clone())))
                    .await.map_err(|error| SurrealError::Query(error.to_string()))?.check().map_err(|error| SurrealError::Query(error.to_string()))?;
                response.take::<Vec<TaskRecord>>(0).map_err(|error| SurrealError::Record(error.to_string()))?
            };
            let edges = {
                let mut response = transaction.query("SELECT in AS task, out AS dependency FROM task_dep WHERE in IN (SELECT VALUE id FROM task WHERE owner_id = $owner AND goal_id = $goal) ORDER BY in, out;")
                    .bind(("owner", value(record_clone.owner_id.clone())))
                    .bind(("goal", value(goal_key.clone())))
                    .await.map_err(|error| SurrealError::Query(error.to_string()))?.check().map_err(|error| SurrealError::Query(error.to_string()))?;
                response.take::<Vec<DependencyEdge>>(0).map_err(|error| SurrealError::Record(error.to_string()))?
            };
            let routes = {
                let mut response = transaction.query("SELECT * FROM task_route WHERE owner_id = $owner AND goal_id = $goal ORDER BY record_id ASC;")
                    .bind(("owner", value(record_clone.owner_id.clone())))
                    .bind(("goal", value(goal_key.clone())))
                    .await.map_err(|error| SurrealError::Query(error.to_string()))?.check().map_err(|error| SurrealError::Query(error.to_string()))?;
                response.take::<Vec<TaskRouteRecord>>(0).map_err(|error| SurrealError::Record(error.to_string()))?
            };
            if tasks.is_empty() || tasks.len() > 64 { return Err(SurrealError::Record("plan task count is no longer valid".into())); }
            let graph = serde_json::json!({
                "goal_id": goal_id_owned, "plan": current_goal.plan, "budget": current_goal.budget,
                "tasks": tasks.iter().map(|task| serde_json::json!({"id": task.record_id, "title": task.title, "description": task.description, "role": task.role, "acceptance": task.acceptance, "priority": task.priority})).collect::<Vec<_>>(),
                "edges": edges.iter().map(|edge| (Self::key(&edge.task.key), Self::key(&edge.dependency.key))).collect::<Vec<_>>(),
                "routes": routes.iter().map(|route| serde_json::json!({"source": Self::key(&route.source_task_id.key), "target": Self::key(&route.target_task_id.key), "condition": route.condition_json})).collect::<Vec<_>>(),
            });
            let transaction_digest = hex::encode(Sha256::digest(serde_json::to_vec(&graph).map_err(|error| SurrealError::Record(error.to_string()))?));
            if transaction_digest != expected_digest || transaction_digest != record_clone.plan_digest {
                return Err(SurrealError::Record("plan changed during approval; request a new digest".into()));
            }
            transaction.query("UPDATE proactive_plan_approval SET state = 'superseded' WHERE owner_id = $owner AND candidate_id = $candidate AND state = 'approved';")
                .bind(("owner", value(record_clone.owner_id.clone())))
                .bind(("candidate", value(record_clone.candidate_id.clone())))
                .await.map_err(|error| SurrealError::Query(error.to_string()))?.check().map_err(|error| SurrealError::Query(error.to_string()))?;
            transaction.query("INSERT IGNORE INTO proactive_plan_approval $record;")
                .bind(("record", value(record_clone.clone())))
                .await.map_err(|error| SurrealError::Query(error.to_string()))?.check().map_err(|error| SurrealError::Query(error.to_string()))?;
            let mut goal_event_cursor = transaction.query("SELECT seq FROM proactive_goal_event WHERE goal_id = $goal ORDER BY seq DESC LIMIT 1;")
                .bind(("goal", value(goal_approval_event.goal_id.clone())))
                .await.map_err(|error| SurrealError::Query(error.to_string()))?.check().map_err(|error| SurrealError::Query(error.to_string()))?;
            let prior = goal_event_cursor.take::<Vec<GoalEventCursor>>(0).map_err(|error| SurrealError::Record(error.to_string()))?;
            let mut goal_approval_event = goal_approval_event;
            goal_approval_event.seq = prior.first().map_or(0, |row| row.seq + 1);
            transaction.query("CREATE $id CONTENT $record;")
                .bind(("id", value(goal_approval_event.id.clone())))
                .bind(("record", value(goal_approval_event)))
                .await.map_err(|error| SurrealError::Query(error.to_string()))?.check().map_err(|error| SurrealError::Query(error.to_string()))?;
            transaction.query("CREATE $id CONTENT $record;")
                .bind(("id", value(approval_event.id.clone())))
                .bind(("record", value(approval_event)))
                .await.map_err(|error| SurrealError::Query(error.to_string()))?.check().map_err(|error| SurrealError::Query(error.to_string()))?;
            Ok(())
        })).await.map_err(storage_error)?;
        let _ = result;
        Ok(Self::plan_approval_row(record))
    }

    async fn activate_approved_plan(
        &self,
        owner_id: &str,
        candidate_id: &str,
        goal_id: &str,
        plan_digest: &str,
    ) -> Result<ProactivePlanApproval> {
        let approved = self.engine.query_with::<ProactivePlanApprovalRecord>(
            "SELECT * FROM proactive_plan_approval WHERE owner_id = $owner AND candidate_id = $candidate AND goal_id = $goal AND plan_digest = $digest AND state = 'approved' LIMIT 1;",
            vec![("owner", value(owner_id.to_owned())), ("candidate", value(Self::id("proactive_candidate", candidate_id))), ("goal", value(Self::id("goal", goal_id))), ("digest", value(plan_digest.to_owned()))],
        ).await.map_err(storage_error)?.into_iter().next().ok_or_else(|| PhoenixError::Invalid("no approval exists for this exact candidate, goal, and plan digest".into()))?;
        let goal = Self::id("goal", goal_id);
        let candidate =
            self.get(owner_id, candidate_id)
                .await?
                .ok_or_else(|| PhoenixError::NotFound {
                    entity: "proactive candidate",
                    id: candidate_id.into(),
                })?;
        if candidate.status != "accepted" || candidate.promoted_goal_id.as_deref() != Some(goal_id)
        {
            return Err(PhoenixError::Invalid(
                "candidate is no longer eligible for activation".into(),
            ));
        }
        let current_goal = self.engine.query_with::<crate::GoalRecord>(
            "SELECT * FROM $id WHERE owner_id = $owner AND state IN ['draft','planning'] AND plan != NONE LIMIT 1;",
            vec![("id", value(goal.clone())), ("owner", value(owner_id.to_owned()))],
        ).await.map_err(storage_error)?.into_iter().next().ok_or_else(|| PhoenixError::Invalid("goal is missing or no longer activatable".into()))?;
        let goal_budget: Option<phoenix_core::Budget> = current_goal
            .budget
            .as_deref()
            .map(serde_json::from_str)
            .transpose()
            .map_err(|error| {
                PhoenixError::Invalid(format!("goal budget is invalid JSON: {error}"))
            })?;
        if goal_budget.is_none_or(|budget| budget.is_unlimited()) {
            return Err(PhoenixError::Invalid(
                "proactive goal activation requires an explicit finite execution budget".into(),
            ));
        }
        let tasks = self.engine.query_with::<TaskRecord>(
            "SELECT * FROM task WHERE owner_id = $owner AND goal_id = $goal ORDER BY record_id ASC;",
            vec![("owner", value(owner_id.to_owned())), ("goal", value(goal.clone()))],
        ).await.map_err(storage_error)?;
        let edges = self.engine.query_with::<DependencyEdge>(
            "SELECT in AS task, out AS dependency FROM task_dep WHERE in IN (SELECT VALUE id FROM task WHERE owner_id = $owner AND goal_id = $goal) ORDER BY in, out;",
            vec![("owner", value(owner_id.to_owned())), ("goal", value(goal.clone()))],
        ).await.map_err(storage_error)?;
        let routes = self.engine.query_with::<TaskRouteRecord>(
            "SELECT * FROM task_route WHERE owner_id = $owner AND goal_id = $goal ORDER BY record_id ASC;",
            vec![("owner", value(owner_id.to_owned())), ("goal", value(goal.clone()))],
        ).await.map_err(storage_error)?;
        let graph = serde_json::json!({
            "goal_id": goal_id, "plan": current_goal.plan, "budget": current_goal.budget,
            "tasks": tasks.iter().map(|task| serde_json::json!({
                "id": task.record_id, "title": task.title, "description": task.description,
                "role": task.role, "acceptance": task.acceptance, "priority": task.priority,
            })).collect::<Vec<_>>(),
            "edges": edges.iter().map(|edge| (Self::key(&edge.task.key), Self::key(&edge.dependency.key))).collect::<Vec<_>>(),
            "routes": routes.iter().map(|route| serde_json::json!({
                "source": Self::key(&route.source_task_id.key), "target": Self::key(&route.target_task_id.key),
                "condition": route.condition_json,
            })).collect::<Vec<_>>(),
        });
        let actual_digest = hex::encode(Sha256::digest(
            serde_json::to_vec(&graph).map_err(|error| PhoenixError::Storage(error.to_string()))?,
        ));
        if actual_digest != approved.plan_digest || actual_digest != plan_digest {
            return Err(PhoenixError::Invalid(
                "plan changed after approval; review and approve the new digest".into(),
            ));
        }
        let engine = self.engine.clone();
        let owner = owner_id.to_owned();
        let candidate_record = Self::id("proactive_candidate", candidate_id);
        let expected_goal_id = goal_id.to_owned();
        let approval_record_id = approved.id.clone();
        let digest = plan_digest.to_owned();
        let now = Datetime::now();
        let activation_event_id = format!("pce_{}", Uuid::new_v4().simple());
        let activation_event = CandidateEventRecord {
            id: Self::id("proactive_candidate_event", &activation_event_id),
            record_id: activation_event_id,
            candidate_id: candidate_record.clone(),
            owner_id: owner.clone(),
            event_type: "plan_activated".to_owned(),
            from_status: Some("accepted".to_owned()),
            to_status: Some("accepted".to_owned()),
            details_json: serde_json::json!({"goal_id": goal_id, "plan_digest": plan_digest})
                .to_string(),
            created_at: now,
        };
        engine.transaction(move |transaction| Box::pin(async move {
            let mut candidate_response = transaction.query("SELECT * FROM $candidate WHERE owner_id = $owner AND status = 'accepted' AND promoted_goal_id = $goal_id LIMIT 1;")
                .bind(("candidate", value(candidate_record.clone())))
                .bind(("owner", value(owner.clone())))
                .bind(("goal_id", value(expected_goal_id.clone())))
                .await.map_err(|error| SurrealError::Query(error.to_string()))?.check().map_err(|error| SurrealError::Query(error.to_string()))?;
            if candidate_response.take::<Vec<CandidateRecord>>(0).map_err(|error| SurrealError::Record(error.to_string()))?.is_empty() {
                return Err(SurrealError::Record("candidate is no longer accepted for this promoted goal".into()));
            }
            let mut goal_update = transaction.query("UPDATE $goal SET state = 'active', updated_at = $now WHERE owner_id = $owner AND state IN ['draft','planning'] RETURN AFTER;")
                .bind(("goal", value(goal)))
                .bind(("owner", value(owner.clone())))
                .bind(("now", value(now)))
                .await.map_err(|error| SurrealError::Query(error.to_string()))?.check().map_err(|error| SurrealError::Query(error.to_string()))?;
            if goal_update.take::<Vec<crate::GoalRecord>>(0).map_err(|error| SurrealError::Record(error.to_string()))?.is_empty() {
                return Err(SurrealError::Record("approved goal could not be activated from its current state".into()));
            }
            let goal_event_id = format!("pge_{}", Uuid::new_v4().simple());
            let goal_audit = ProactiveGoalEventRecord {
                id: Self::id("proactive_goal_event", &goal_event_id),
                record_id: goal_event_id,
                owner_id: owner.clone(),
                goal_id: Self::id("goal", &expected_goal_id),
                seq: 0,
                kind: "goal.plan_activated".to_owned(),
                from_state: Some("draft_or_planning".to_owned()),
                to_state: Some("active".to_owned()),
                detail: serde_json::json!({"candidate_id": Self::key(&candidate_record.key), "plan_digest": digest}).to_string(),
                created_at: now,
            };
            let mut approval_update = transaction.query("UPDATE $approval SET state = 'activated', activated_at = $now WHERE owner_id = $owner AND state = 'approved' AND plan_digest = $digest RETURN AFTER;")
                .bind(("approval", value(approval_record_id)))
                .bind(("owner", value(owner)))
                .bind(("now", value(now)))
                .bind(("digest", value(digest)))
                .await.map_err(|error| SurrealError::Query(error.to_string()))?.check().map_err(|error| SurrealError::Query(error.to_string()))?;
            if approval_update.take::<Vec<ProactivePlanApprovalRecord>>(0).map_err(|error| SurrealError::Record(error.to_string()))?.is_empty() {
                return Err(SurrealError::Record("approval was already consumed or superseded".into()));
            }
            let mut goal_event_cursor = transaction.query("SELECT seq FROM proactive_goal_event WHERE goal_id = $goal ORDER BY seq DESC LIMIT 1;")
                .bind(("goal", value(goal_audit.goal_id.clone())))
                .await.map_err(|error| SurrealError::Query(error.to_string()))?.check().map_err(|error| SurrealError::Query(error.to_string()))?;
            let prior = goal_event_cursor.take::<Vec<GoalEventCursor>>(0).map_err(|error| SurrealError::Record(error.to_string()))?;
            let mut goal_audit = goal_audit;
            goal_audit.seq = prior.first().map_or(0, |row| row.seq + 1);
            transaction.query("CREATE $id CONTENT $record;")
                .bind(("id", value(goal_audit.id.clone())))
                .bind(("record", value(goal_audit)))
                .await.map_err(|error| SurrealError::Query(error.to_string()))?.check().map_err(|error| SurrealError::Query(error.to_string()))?;
            transaction.query("CREATE $id CONTENT $record;")
                .bind(("id", value(activation_event.id.clone())))
                .bind(("record", value(activation_event)))
                .await.map_err(|error| SurrealError::Query(error.to_string()))?.check().map_err(|error| SurrealError::Query(error.to_string()))?;
            Ok(())
        })).await.map_err(storage_error)?;
        Ok(Self::plan_approval_row(approved))
    }

    async fn goal_events(
        &self,
        owner_id: &str,
        goal_id: &str,
        limit: usize,
    ) -> Result<Vec<crate::ProactiveGoalEvent>> {
        let rows = self.engine.query_with::<ProactiveGoalEventRecord>(
            "SELECT * FROM proactive_goal_event WHERE owner_id = $owner AND goal_id = $goal ORDER BY seq ASC LIMIT $limit;",
            vec![("owner", value(owner_id.to_owned())), ("goal", value(Self::id("goal", goal_id))), ("limit", value(limit.clamp(1, 200) as i64))],
        ).await.map_err(storage_error)?;
        Ok(rows
            .into_iter()
            .map(|row| crate::ProactiveGoalEvent {
                id: row.record_id,
                goal_id: Self::key(&row.goal_id.key),
                sequence: row.seq,
                kind: row.kind,
                from_state: row.from_state,
                to_state: row.to_state,
                detail: serde_json::from_str(&row.detail).unwrap_or(serde_json::Value::Null),
                created_at: row.created_at.to_string(),
            })
            .collect())
    }

    async fn metrics(&self, owner_id: &str) -> Result<crate::ProactiveMetrics> {
        let candidates = self.engine.query_with::<StatusCount>(
            "SELECT status, count() AS total FROM proactive_candidate WHERE owner_id = $owner GROUP BY status;",
            vec![("owner", value(owner_id.to_owned()))],
        ).await.map_err(storage_error)?;
        let signals = self.engine.query_with::<StatusCount>(
            "SELECT status, count() AS total FROM proactive_signal_inbox WHERE owner_id = $owner GROUP BY status;",
            vec![("owner", value(owner_id.to_owned()))],
        ).await.map_err(storage_error)?;
        let notifications = self.engine.query_with::<StateCount>(
            "SELECT state, count() AS total FROM proactive_notification_outbox WHERE owner_id = $owner GROUP BY state;",
            vec![("owner", value(owner_id.to_owned()))],
        ).await.map_err(storage_error)?;
        let feedback = self.engine.query_with::<StatusCount>(
            "SELECT kind AS status, count() AS total FROM proactive_outcome WHERE owner_id = $owner AND source = 'owner_feedback' GROUP BY kind;",
            vec![("owner", value(owner_id.to_owned()))],
        ).await.map_err(storage_error)?;
        let verified = self.engine.query_with::<StatusCount>(
            "SELECT kind AS status, count() AS total FROM proactive_outcome WHERE owner_id = $owner AND source = 'system' GROUP BY kind;",
            vec![("owner", value(owner_id.to_owned()))],
        ).await.map_err(storage_error)?;
        let mut metrics = crate::ProactiveMetrics::default();
        for row in candidates {
            let total = row.total.max(0) as u64;
            metrics.candidates_total = metrics.candidates_total.saturating_add(total);
            match row.status.as_str() {
                "proposed" => metrics.candidates_proposed = total,
                "accepted" => metrics.candidates_accepted = total,
                "dismissed" => metrics.candidates_dismissed = total,
                "snoozed" => metrics.candidates_snoozed = total,
                "completed" => metrics.candidates_completed = total,
                "expired" => metrics.candidates_expired = total,
                _ => {}
            }
        }
        for row in signals {
            match row.status.as_str() {
                "queued" | "leased" => {
                    metrics.signals_queued = metrics
                        .signals_queued
                        .saturating_add(row.total.max(0) as u64)
                }
                "dead" => metrics.signals_dead = row.total.max(0) as u64,
                _ => {}
            }
        }
        for row in notifications {
            match row.state.as_str() {
                "delivered" => metrics.notifications_delivered = row.total.max(0) as u64,
                "suppressed" | "failed" => {
                    metrics.notifications_suppressed = metrics
                        .notifications_suppressed
                        .saturating_add(row.total.max(0) as u64)
                }
                _ => {}
            }
        }
        for row in feedback {
            let total = row.total.max(0) as u64;
            metrics.feedback_total = metrics.feedback_total.saturating_add(total);
            match row.status.as_str() {
                "useful" => metrics.feedback_useful = total,
                "not_useful" => metrics.feedback_not_useful = total,
                "false_positive" => metrics.feedback_false_positive = total,
                _ => {}
            }
        }
        for row in verified {
            if row.status == "verified_success" {
                metrics.verified_successes = row.total.max(0) as u64;
            }
        }
        metrics.candidate_decisions = metrics
            .candidates_accepted
            .saturating_add(metrics.candidates_dismissed)
            .saturating_add(metrics.candidates_completed);
        if metrics.candidate_decisions > 0 {
            let decisions = metrics.candidate_decisions as f64;
            metrics.acceptance_rate = metrics.candidates_accepted as f64 / decisions;
            metrics.dismissal_rate = metrics.candidates_dismissed as f64 / decisions;
            metrics.completion_rate = metrics.candidates_completed as f64 / decisions;
        }
        Ok(metrics)
    }

    async fn record_outcome(
        &self,
        owner_id: &str,
        candidate_id: &str,
        input: &ProactiveOutcomeInput,
    ) -> Result<Option<ProactiveOutcome>> {
        if !matches!(
            input.kind.as_str(),
            "useful" | "not_useful" | "false_positive"
        ) || input
            .rating
            .is_some_and(|rating| !(-2..=2).contains(&rating))
            || serde_json::to_vec(&input.detail).map_or(true, |detail| detail.len() > 4_000)
        {
            return Err(PhoenixError::Invalid("invalid proactive outcome".into()));
        }
        let candidate_key = candidate_id.to_owned();
        let record_id = Uuid::new_v4().to_string();
        let owner = owner_id.to_owned();
        let kind = input.kind.clone();
        let detail = serde_json::to_string(&input.detail)
            .map_err(|error| PhoenixError::Invalid(error.to_string()))?;
        let rating = input.rating.map(i64::from);
        self.engine.transaction(move |transaction| Box::pin(async move {
            let mut current = transaction.query("SELECT record_id FROM proactive_candidate WHERE owner_id = $owner AND record_id = $candidate LIMIT 1;")
                .bind(("owner", value(owner.clone())))
                .bind(("candidate", value(candidate_key.clone())))
                .await.map_err(|error| SurrealError::Query(error.to_string()))?
                .check().map_err(|error| SurrealError::Query(error.to_string()))?;
            if current.take::<Vec<SignalInboxIdentity>>(0).map_err(|error| SurrealError::Record(error.to_string()))?.is_empty() {
                return Ok(None);
            }
            let outcome = ProactiveOutcomeRecord {
                id: Self::id("proactive_outcome", &record_id), record_id: record_id.clone(),
                owner_id: owner, candidate_id: Self::id("proactive_candidate", &candidate_key),
                kind, source: "owner_feedback".into(), rating, detail, created_at: Datetime::now(),
            };
            transaction.query("CREATE $id CONTENT $record;")
                .bind(("id", value(outcome.id.clone())))
                .bind(("record", value(outcome.clone())))
                .await.map_err(|error| SurrealError::Query(error.to_string()))?
                .check().map_err(|error| SurrealError::Query(error.to_string()))?;
            Ok(Some(outcome))
        })).await.map_err(storage_error)?.map(|row| Self::outcome_row(row).map_err(storage_error)).transpose()
    }

    async fn outcomes(
        &self,
        owner_id: &str,
        candidate_id: &str,
        limit: usize,
    ) -> Result<Vec<ProactiveOutcome>> {
        let rows = self.engine.query_with::<ProactiveOutcomeRecord>(
            "SELECT * FROM proactive_outcome WHERE owner_id = $owner AND candidate_id = $candidate ORDER BY created_at DESC LIMIT $limit;",
            vec![("owner", value(owner_id.to_owned())), ("candidate", value(Self::id("proactive_candidate", candidate_id))), ("limit", value(limit.clamp(1, 100) as i64))],
        ).await.map_err(storage_error)?;
        rows.into_iter()
            .map(|row| Self::outcome_row(row).map_err(storage_error))
            .collect()
    }

    async fn process_pending_signals(&self, limit: usize) -> Result<usize> {
        self.collect_due_prospective_memory_signals(limit.clamp(1, 200))
            .await
            .map_err(|error| {
                PhoenixError::Storage(format!("collect due prospective-memory signals: {error}"))
            })?;
        self.collect_goal_completion_signals(limit.clamp(1, 200))
            .await
            .map_err(|error| {
                PhoenixError::Storage(format!("collect goal-completion signals: {error}"))
            })?;
        self.collect_scheduled_failure_signals(limit.clamp(1, 200))
            .await
            .map_err(|error| {
                PhoenixError::Storage(format!("collect scheduled-failure signals: {error}"))
            })?;
        self.collect_run_failure_signals(limit.clamp(1, 200))
            .await
            .map_err(|error| {
                PhoenixError::Storage(format!("collect run-failure signals: {error}"))
            })?;
        self.collect_stalled_task_signals(limit.clamp(1, 200))
            .await
            .map_err(|error| {
                PhoenixError::Storage(format!("collect stalled-task signals: {error}"))
            })?;
        // S-09: task-event sweeps run once per owner with an owner-filtered
        // query and a per-owner persisted cursor. The enumeration is bounded;
        // owners with no task events simply have nothing to sweep.
        let task_owners = task_event_owners(&self.engine).await.map_err(|error| {
            PhoenixError::Storage(format!("enumerate task-event owners: {error}"))
        })?;
        for owner in task_owners {
            self.collect_task_ready_signals(&owner, limit.clamp(1, 200))
                .await
                .map_err(|error| {
                    PhoenixError::Storage(format!("collect task-ready signals: {error}"))
                })?;
            self.collect_task_failure_signals(&owner, limit.clamp(1, 200))
                .await
                .map_err(|error| {
                    PhoenixError::Storage(format!("collect task-failure signals: {error}"))
                })?;
        }
        let now = Datetime::now();
        let lease_until = (Utc::now() + Duration::seconds(60))
            .to_rfc3339()
            .parse::<Datetime>()
            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
        let batch_limit = limit.clamp(1, 50) as i64;
        let engine = self.engine.clone();
        let claims = engine
            .transaction(move |transaction| {
                Box::pin(async move {
                    let mut response = transaction
                        .query("SELECT * FROM proactive_signal_inbox WHERE available_at <= $now AND (status = 'queued' OR (status = 'leased' AND lease_until <= $now)) ORDER BY created_at ASC LIMIT $limit;")
                        .bind(("now", value(now)))
                        .bind(("limit", value(batch_limit)))
                        .await
                        .map_err(|error| SurrealError::Query(error.to_string()))?
                        .check()
                        .map_err(|error| SurrealError::Query(error.to_string()))?;
                    let records = response
                        .take::<Vec<SignalInboxRecord>>(0)
                        .map_err(|error| SurrealError::Record(error.to_string()))?;
                    let mut claimed = Vec::with_capacity(records.len());
                    for mut record in records {
                        record.status = "leased".to_owned();
                        record.attempts += 1;
                        record.cycle_attempts += 1;
                        record.lease_token = Some(Uuid::new_v4().to_string());
                        record.lease_until = Some(lease_until);
                        record.updated_at = now;
                        let mut update = transaction
                            .query("UPDATE $id CONTENT $record RETURN AFTER;")
                            .bind(("id", value(record.id.clone())))
                            .bind(("record", value(record)))
                            .await
                            .map_err(|error| SurrealError::Query(error.to_string()))?
                            .check()
                            .map_err(|error| SurrealError::Query(error.to_string()))?;
                        let claimed_record = update
                            .take::<Vec<SignalInboxRecord>>(0)
                            .map_err(|error| SurrealError::Record(error.to_string()))?
                            .into_iter()
                            .next()
                            .ok_or_else(|| {
                                SurrealError::Record("signal claim returned no record".into())
                            })?;
                        claimed.push(claimed_record);
                    }
                    Ok(claimed)
                })
            })
            .await
            .map_err(storage_error)?;

        let mut processed = 0;
        for claim in claims {
            processed += 1;
            let token = claim.lease_token.clone().unwrap_or_default();
            let decoded = serde_json::from_str::<ProactiveCandidateInput>(&claim.input_json)
                .map_err(|error| PhoenixError::Invalid(error.to_string()))
                .and_then(|input| {
                    if input.owner_id != claim.owner_id
                        || input.source != claim.source
                        || input.source_event_id.as_deref() != Some(&claim.source_event_id)
                    {
                        return Err(PhoenixError::Invalid(
                            "signal payload identity does not match its inbox record".into(),
                        ));
                    }
                    Ok(input)
                });
            let mut verified_goal_outcome = None;
            let outcome = match decoded {
                Ok(input) => {
                    let verified_success = claim.origin.as_deref() == Some("internal")
                        && input.source == "phoenix_goal_completion"
                        && input
                            .evidence
                            .as_array()
                            .and_then(|items| items.first())
                            .and_then(|item| item.get("verified_success"))
                            .and_then(serde_json::Value::as_bool)
                            == Some(true);
                    match self.source_signal_is_current(&input.owner_id, &input).await {
                        Err(error) => Err(error),
                        Ok(false) => Ok(()),
                        Ok(true) => match self.upsert(&input).await {
                            Ok(upsert) => {
                                if verified_success {
                                    if let Some(candidate) = upsert.candidate {
                                        let goal_id = input
                                            .evidence
                                            .as_array()
                                            .and_then(|items| items.first())
                                            .and_then(|item| item.get("goal_id"))
                                            .and_then(serde_json::Value::as_str)
                                            .unwrap_or_default();
                                        let record_id = format!(
                                            "pout_{}",
                                            Self::digest(&[
                                                &input.owner_id,
                                                &candidate.id,
                                                &claim.source_event_id,
                                                "verified_success",
                                            ])
                                        );
                                        let detail = serde_json::json!({
                                        "source": claim.source,
                                        "source_event_id": claim.source_event_id,
                                        "goal_id": goal_id,
                                        "verification_basis": "all goal tasks reached completed state through the persisted task completion gate",
                                    }).to_string();
                                        verified_goal_outcome = Some(ProactiveOutcomeRecord {
                                            id: Self::id("proactive_outcome", &record_id),
                                            record_id,
                                            owner_id: input.owner_id.clone(),
                                            candidate_id: Self::id(
                                                "proactive_candidate",
                                                &candidate.id,
                                            ),
                                            kind: "verified_success".into(),
                                            source: "system".into(),
                                            rating: Some(2),
                                            detail,
                                            created_at: Datetime::now(),
                                        });
                                    }
                                }
                                Ok(())
                            }
                            Err(error) => Err(error),
                        },
                    }
                }
                Err(error) => Err(error),
            };
            let terminal = match &outcome {
                Ok(()) => true,
                Err(PhoenixError::Invalid(_)) => true,
                Err(_) => claim.cycle_attempts >= Self::SIGNAL_MAX_ATTEMPTS,
            };
            let (status, delay, last_error) = match outcome {
                Ok(()) => ("completed", 0_i64, None),
                Err(error) if terminal => ("dead", 0_i64, Some(error.to_string())),
                Err(error) => {
                    let exponent = claim.cycle_attempts.saturating_sub(1).clamp(0, 8) as u32;
                    let delay = (5_i64.saturating_mul(2_i64.pow(exponent))).min(300);
                    ("queued", delay, Some(error.to_string()))
                }
            };
            let new_available_at = (Utc::now() + Duration::seconds(delay))
                .to_rfc3339()
                .parse::<Datetime>()
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
            let now = Datetime::now();
            let engine = self.engine.clone();
            let verified_goal_outcome = verified_goal_outcome;
            engine
                .transaction(move |transaction| {
                    Box::pin(async move {
                        let mut response = transaction
                            .query("SELECT * FROM $id WHERE status = 'leased' AND lease_token = $lease_token LIMIT 1;")
                            .bind(("id", value(claim.id.clone())))
                            .bind(("lease_token", value(token)))
                            .await
                            .map_err(|error| SurrealError::Query(error.to_string()))?
                            .check()
                            .map_err(|error| SurrealError::Query(error.to_string()))?;
                        let current = response
                            .take::<Vec<SignalInboxRecord>>(0)
                            .map_err(|error| SurrealError::Record(error.to_string()))?
                            .into_iter()
                            .next();
                        let Some(mut current) = current else {
                            return Ok(());
                        };
                        if let Some(verified) = verified_goal_outcome {
                            let mut existing = transaction.query("SELECT record_id FROM $id LIMIT 1;")
                                .bind(("id", value(verified.id.clone())))
                                .await.map_err(|error| SurrealError::Query(error.to_string()))?
                                .check().map_err(|error| SurrealError::Query(error.to_string()))?;
                            if existing.take::<Vec<SignalInboxIdentity>>(0)
                                .map_err(|error| SurrealError::Record(error.to_string()))?.is_empty()
                            {
                                transaction.query("CREATE $id CONTENT $record;")
                                    .bind(("id", value(verified.id.clone())))
                                    .bind(("record", value(verified)))
                                    .await.map_err(|error| SurrealError::Query(error.to_string()))?
                                    .check().map_err(|error| SurrealError::Query(error.to_string()))?;
                            }
                        }
                        current.status = status.to_owned();
                        current.available_at = new_available_at;
                        current.lease_until = None;
                        current.lease_token = None;
                        current.last_error = last_error.map(|error| error.chars().take(2_000).collect());
                        current.updated_at = now;
                        transaction
                            .query("UPDATE $id CONTENT $record RETURN AFTER;")
                            .bind(("id", value(current.id.clone())))
                            .bind(("record", value(current)))
                            .await
                            .map_err(|error| SurrealError::Query(error.to_string()))?
                            .check()
                            .map_err(|error| SurrealError::Query(error.to_string()))?;
                        Ok(())
                    })
                })
                .await
                .map_err(storage_error)?;
        }
        self.enqueue_candidate_notifications(limit.clamp(1, 50))
            .await?;
        self.deliver_due_notifications(limit.clamp(1, 50))
            .await
            .map_err(storage_error)?;
        Ok(processed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use surrealdb::types::Datetime;

    #[tokio::test]
    async fn insert_ignore_idempotent_duplicate_key_within_transaction() {
        let engine = SurrealEngine::open_isolated().await.expect("open isolated");
        let repo = SurrealProactiveCandidateRepository::new(engine.clone());

        let owner_id = "test-owner";
        let source = "phoenix_run_failure";
        let record_id = "test-event-001";
        let signal_key =
            SurrealProactiveCandidateRepository::signal_key(owner_id, source, record_id);

        let baseline = "2000-01-01T00:00:00Z"
            .parse::<Datetime>()
            .expect("parse baseline");

        #[derive(Serialize, SurrealValue)]
        struct FailingRunSeed {
            record_id: String,
            owner_id: String,
            state: String,
            error: String,
            failure_class: String,
            steps: i64,
            tokens_in: i64,
            tokens_out: i64,
            cost_micros: i64,
            created_at: Datetime,
            started_at: Datetime,
            finished_at: Datetime,
        }

        let seeded_at = "2001-01-01T00:00:00Z"
            .parse::<Datetime>()
            .expect("parse seeded_at");
        let seed_cursor = |last_event_at: Option<Datetime>, last_event_id: Option<String>| {
            ProactiveSourceCursorRecord {
                id: RecordId::new("proactive_source_cursor", "phoenix_run_failure_v1"),
                record_id: "phoenix_run_failure_v1".into(),
                source: "phoenix_run".into(),
                last_event_at,
                last_event_id,
                updated_at: seeded_at.clone(),
            }
        };
        engine
            .execute_with(
                "CREATE $id CONTENT $record;",
                vec![
                    (
                        "id",
                        value(RecordId::new(
                            "proactive_source_cursor",
                            "phoenix_run_failure_v1",
                        )),
                    ),
                    (
                        "record",
                        value(seed_cursor(Some(baseline.clone()), Some(String::new()))),
                    ),
                ],
            )
            .await
            .expect("seed source cursor");
        engine
            .execute_with(
                "CREATE $id CONTENT $record;",
                vec![
                    ("id", value(RecordId::new("run", record_id))),
                    (
                        "record",
                        value(FailingRunSeed {
                            record_id: record_id.to_string(),
                            owner_id: owner_id.to_string(),
                            state: "failed".into(),
                            error: "boom".into(),
                            failure_class: "test".into(),
                            steps: 1,
                            tokens_in: 0,
                            tokens_out: 0,
                            cost_micros: 0,
                            created_at: baseline.clone(),
                            started_at: baseline.clone(),
                            finished_at: seeded_at,
                        }),
                    ),
                ],
            )
            .await
            .expect("seed failing run");

        let first = repo
            .collect_run_failure_signals(10)
            .await
            .expect("first pass");
        assert_eq!(first, 1, "the failing run should be enqueued exactly once");
        let second = repo
            .collect_run_failure_signals(10)
            .await
            .expect("second pass");
        assert_eq!(second, 0, "the advanced cursor suppresses re-enqueueing");

        engine
            .execute_with(
                "UPSERT $id CONTENT $record;",
                vec![
                    (
                        "id",
                        value(RecordId::new(
                            "proactive_source_cursor",
                            "phoenix_run_failure_v1",
                        )),
                    ),
                    (
                        "record",
                        value(seed_cursor(Some(baseline.clone()), Some(String::new()))),
                    ),
                ],
            )
            .await
            .expect("rewind source cursor");
        let third = repo
            .collect_run_failure_signals(10)
            .await
            .expect("overlapping pass");
        assert_eq!(
            third, 0,
            "an overlapping pass must not duplicate the signal"
        );

        let rows = engine
            .query_with::<SignalInboxRecord>(
                "SELECT * FROM proactive_signal_inbox WHERE record_id = $key LIMIT 1;",
                vec![("key", value(signal_key.clone()))],
            )
            .await
            .expect("query inbox");
        assert_eq!(
            rows.len(),
            1,
            "exactly one inbox record should exist (idempotent INSERT IGNORE)"
        );
        assert_eq!(rows[0].source, source);
        assert_eq!(rows[0].source_event_id, record_id);
        assert_eq!(rows[0].owner_id, owner_id);
        assert_eq!(rows[0].status, "queued");
    }

    /// S-09 regression: two owners' task-ready events at different timestamps
    /// must each be consumed, with a distinct persisted high-water mark. A
    /// shared global cursor would skip the older owner's event.
    #[tokio::test]
    async fn task_event_sweeps_are_owner_filtered_with_per_owner_cursors() {
        let engine = SurrealEngine::open_isolated().await.expect("open isolated");
        let repo = SurrealProactiveCandidateRepository::new(engine.clone());
        let baseline = "2000-01-01T00:00:00Z"
            .parse::<Datetime>()
            .expect("parse baseline");
        let a_at = "2001-01-01T00:00:00Z"
            .parse::<Datetime>()
            .expect("parse a_at");
        let b_at = "2001-02-01T00:00:00Z"
            .parse::<Datetime>()
            .expect("parse b_at");
        let source = "phoenix_task_ready";

        #[derive(Serialize, SurrealValue)]
        struct ReadyTaskSeed {
            record_id: String,
            owner_id: String,
            title: String,
            state: String,
            goal_id: Option<RecordId>,
            created_at: Datetime,
            updated_at: Datetime,
        }

        let seed_owner_cursor = |owner: &str| {
            let record_id = format!("{source}::{owner}");
            ProactiveOwnerCursorRecord {
                id: RecordId::new("proactive_owner_cursor", record_id.as_str()),
                record_id,
                owner_id: owner.to_owned(),
                source: source.to_owned(),
                last_event_at: Some(baseline.clone()),
                last_event_id: Some(String::new()),
            }
        };
        for owner in ["owner-a", "owner-b"] {
            engine
                .execute_with(
                    "CREATE $id CONTENT $record;",
                    vec![
                        (
                            "id",
                            value(RecordId::new(
                                "proactive_owner_cursor",
                                format!("{source}::{owner}"),
                            )),
                        ),
                        ("record", value(seed_owner_cursor(owner))),
                    ],
                )
                .await
                .expect("seed owner cursor");
        }

        for (owner, event_id, task_id, at) in [
            ("owner-a", "event-a", "task-a", a_at.clone()),
            ("owner-b", "event-b", "task-b", b_at.clone()),
        ] {
            engine
                .execute_with(
                    "CREATE $id CONTENT $record;",
                    vec![
                        ("id", value(RecordId::new("task", task_id))),
                        (
                            "record",
                            value(ReadyTaskSeed {
                                record_id: task_id.to_owned(),
                                owner_id: owner.to_owned(),
                                title: format!("Task {task_id}"),
                                state: "ready".into(),
                                goal_id: None,
                                created_at: at.clone(),
                                updated_at: at.clone(),
                            }),
                        ),
                    ],
                )
                .await
                .expect("seed ready task");
            engine
                .execute_with(
                    "CREATE $id CONTENT $record;",
                    vec![
                        ("id", value(RecordId::new("task_event", event_id))),
                        (
                            "record",
                            value(PhoenixTaskEventRecord {
                                id: RecordId::new("task_event", event_id),
                                record_id: event_id.to_owned(),
                                owner_id: owner.to_owned(),
                                task_id: RecordId::new("task", task_id),
                                seq: 1,
                                kind: "task.ready".into(),
                                to_state: Some("ready".into()),
                                detail: "{}".into(),
                                created_at: at,
                            }),
                        ),
                    ],
                )
                .await
                .expect("seed task event");
        }

        // The older owner is swept first; its cursor must not hide the newer
        // owner's event, and vice versa.
        assert_eq!(
            repo.collect_task_ready_signals("owner-a", 10)
                .await
                .expect("owner-a sweep"),
            1
        );
        assert_eq!(
            repo.collect_task_ready_signals("owner-b", 10)
                .await
                .expect("owner-b sweep"),
            1
        );

        let inbox = engine
            .query_with::<SignalInboxRecord>("SELECT * FROM proactive_signal_inbox;", vec![])
            .await
            .expect("query inbox");
        assert_eq!(inbox.len(), 2, "one signal per owner, none cross-posted");
        assert!(inbox
            .iter()
            .any(|row| row.owner_id == "owner-a" && row.source_event_id == "event-a"));
        assert!(inbox
            .iter()
            .any(|row| row.owner_id == "owner-b" && row.source_event_id == "event-b"));

        let cursors = engine
            .query_with::<ProactiveOwnerCursorRecord>(
                "SELECT * FROM proactive_owner_cursor WHERE source = $source;",
                vec![("source", value(source.to_owned()))],
            )
            .await
            .expect("query owner cursors");
        assert_eq!(cursors.len(), 2);
        let a_cursor = cursors
            .iter()
            .find(|row| row.owner_id == "owner-a")
            .expect("owner-a cursor");
        let b_cursor = cursors
            .iter()
            .find(|row| row.owner_id == "owner-b")
            .expect("owner-b cursor");
        assert_eq!(a_cursor.last_event_id.as_deref(), Some("event-a"));
        assert_eq!(b_cursor.last_event_id.as_deref(), Some("event-b"));
        assert_ne!(a_cursor.last_event_at, b_cursor.last_event_at);

        assert_eq!(
            repo.collect_task_ready_signals("owner-a", 10)
                .await
                .expect("owner-a repeat sweep"),
            0,
            "an owner's own advanced cursor suppresses its already-seen events"
        );
    }

    /// Task 14a regression: the sweep enumerates owners with a raw
    /// `SELECT ... LIMIT 10000`, so an owner whose events fall behind the
    /// first 10 000 rows is never swept. Enumerating distinct owners must not
    /// truncate: every owner with events is returned, however many rows exist.
    #[tokio::test]
    async fn every_owner_is_swept_once_the_event_table_exceeds_the_limit() {
        let engine = SurrealEngine::open_isolated().await.expect("open isolated");
        let at = "2001-01-01T00:00:00Z"
            .parse::<Datetime>()
            .expect("parse at");
        // Explicit, ordered record ids keep the pre-fix failure deterministic:
        // every alpha id sorts before every zeta id, so a 10 000-row LIMIT can
        // only ever return alpha rows.
        for (owner, count) in [("alpha", 10_000_i64), ("zeta", 10_001_i64)] {
            let range: Vec<i64> = (0..count).collect();
            engine
                .execute_with(
                    "FOR $i IN $range { \
                        CREATE type::record('task_event', string::concat($owner, '-', <string>$i)) SET \
                            record_id = string::concat($owner, '-', <string>$i), \
                            owner_id = $owner, \
                            task_id = type::record('task', $owner), \
                            seq = $i, \
                            kind = 'task.ready', \
                            to_state = 'ready', \
                            detail = '{}', \
                            created_at = $at; \
                    };",
                    vec![
                        ("range", value(range)),
                        ("owner", value(owner.to_owned())),
                        ("at", value(at.clone())),
                    ],
                )
                .await
                .expect("seed task events");
        }

        let owners = task_event_owners(&engine).await.expect("enumerate owners");
        assert!(
            owners.iter().any(|owner| owner == "alpha"),
            "alpha owns events and must be enumerated: {owners:?}"
        );
        assert!(
            owners.iter().any(|owner| owner == "zeta"),
            "zeta owns events past the 10 000-row window and must still be enumerated: {owners:?}"
        );
    }

    #[test]
    fn an_exhausted_retry_returns_an_error_instead_of_panicking() {
        let decision = conflict_retry_decision(
            "retrying a proactive signal",
            RETRY_ATTEMPTS - 1,
            RETRY_ATTEMPTS,
            SurrealError::Query("Transaction conflict".into()),
        );
        match decision {
            RetryDecision::Return(SurrealError::Transaction(message)) => assert!(
                message.contains("retry budget exhausted for retrying a proactive signal"),
                "{message}"
            ),
            other => panic!("expected an exhausted-retry error, got {other:?}"),
        }
    }
}
