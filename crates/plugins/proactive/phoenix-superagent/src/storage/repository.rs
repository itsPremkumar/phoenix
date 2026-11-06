//! SurrealDB Repository Implementation for Phoenix Superagent.

use chrono::Utc;
use phoenix_storage_surrealdb::SurrealEngine;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Arc;

use crate::domain::{
    model::{Assignment, AssignmentReport, OutboxItem, Source, Thread, Ticket, Trigger},
    policy::Policy,
    stage::TicketStage,
};
use crate::retrospective::RetrospectiveRecord;

pub type SuperagentResult<T> = Result<T, String>;

fn parse_rows<T: serde::de::DeserializeOwned>(
    values: Vec<surrealdb::types::Value>,
) -> SuperagentResult<Vec<T>> {
    let mut results = Vec::with_capacity(values.len());
    for val in values {
        // The SDK's total `Value -> JSON` conversion: record ids and datetimes
        // become plain strings. (`serde_json::to_value(&val)` would instead
        // produce the SDK's internally-tagged enum shape, which no domain
        // struct deserializes from.)
        let mut json_val = val.into_json_value();
        // Record ids decode as `table:key`; the domain structs carry the bare
        // key. Table names never contain `:`, so stripping up to the first
        // colon restores the key the writer used (keys may themselves contain
        // colons, e.g. `issue:42`).
        if let Some(id) = json_val.get_mut("id") {
            if let serde_json::Value::String(id) = id {
                if let Some(pos) = id.find(':') {
                    let mut key = id[pos + 1..].to_string();
                    // The SDK renders escaped record keys wrapped in
                    // backticks (hyphenated UUID keys and keys containing
                    // `:` both come back as `table:`key``); the writers used
                    // the bare key, so unwrap it. (`⟨...⟩` is the other
                    // SurrealDB escaping form — handled the same way.)
                    for (open, close) in [('`', '`'), ('\u{27E8}', '\u{27E9}')] {
                        if key.starts_with(open) && key.ends_with(close) && key.len() >= 2 {
                            key = key[1..key.len() - 1].to_string();
                        }
                    }
                    *id = key;
                }
            }
        }
        let item: T = serde_json::from_value(json_val).map_err(|e| e.to_string())?;
        results.push(item);
    }
    Ok(results)
}

// ---------------------------------------------------------------------------
// A5 shadow audits + A7 ticket approvals (additive records; see schema.rs
// tables 12 and 13). These are the storage rows of the superagent's own
// tables: every field is `#[serde(default)]` so rows written before a field
// existed stay readable, and Option fields are `skip_serializing_if` (an
// explicit JSON `null` is rejected on SCHEMAFULL `option<...>` writes).
// ---------------------------------------------------------------------------

/// One persisted would-accept observation (plan §5.A A5): a row of the
/// `superagent_shadow_audit` table behind the panel's would-have-done feed
/// and the per-rule promotion card. The record id is deterministic from
/// `(decision_id, rule_id)` (`crate::ids::key`), so re-persisting the same
/// observation is an idempotent upsert.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShadowAuditRecord {
    /// Deterministic record id (`ids::key(["shadow-audit", decision_id,
    /// rule_id])`).
    #[serde(default)]
    pub id: String,
    /// The durable decision record this audit belongs to.
    #[serde(default)]
    pub decision_id: String,
    /// The rule the observation is attributed to (per-rule promotion).
    #[serde(default)]
    pub rule_id: String,
    /// Whether the assessment would have accepted for this rule.
    #[serde(default)]
    pub would_accept: bool,
    /// When the assessment ran, RFC 3339.
    #[serde(default)]
    pub evaluated_at: String,
    /// The would-be ticket title (observe mode creates no ticket; the thread
    /// title or the trigger's would-be title is the display summary).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ticket_title: Option<String>,
    /// Human-readable scope summary the assessment would have worked under.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope_summary: Option<String>,
    /// Human-verdict precision signals, filled in as people act on the
    /// observation (default: no verdict yet). Carries the per-rule promotion
    /// arithmetic's inputs (A5).
    #[serde(default)]
    pub precision_signals: crate::shadow::PrecisionSignals,
}

/// A person's durable approval decision on a ticket (plan §5.A A7):
/// `{approved, by, at, note}`. Stored inside the ticket's
/// [`TicketApproval`] row once the person decides.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ApprovalRecord {
    /// Whether the request was approved (`false` = denied).
    #[serde(default)]
    pub approved: bool,
    /// Who decided (operator identity from the panel call, when available).
    #[serde(default)]
    pub by: String,
    /// When the decision was recorded, RFC 3339.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    /// The person's note carried back to the worker on approval.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// The durable approval state of one ticket (plan §5.A A7): the pending
/// request and, once a person decides, the resolved [`ApprovalRecord`].
///
/// Stored as `superagent_ticket_approval`, **not** as fields on
/// [`crate::domain::model::Ticket`]: `Ticket` struct literals exist in
/// modules this change must not touch, so the approval state is a separate
/// record keyed by the ticket id. A row with `resolved = false` is the
/// pending state — it is what puts the ticket in the panel's
/// `person/approval` stage (the stage is derived from this record, never
/// stored on the ticket).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TicketApproval {
    /// Deterministic record id (`ids::key(["ticket-approval", ticket_id])`),
    /// so re-requesting coalesces onto the same row.
    #[serde(default)]
    pub id: String,
    /// The ticket awaiting (or having received) the decision.
    #[serde(default)]
    pub ticket_id: String,
    /// The right awaiting approval (merge / deploy / spend, plan A7).
    #[serde(default)]
    pub capability: String,
    /// Who (or what) requested the approval.
    #[serde(default)]
    pub requested_by: String,
    /// Why the right was requested.
    #[serde(default)]
    pub reason: String,
    /// When the request was opened, RFC 3339.
    #[serde(default)]
    pub requested_at: String,
    /// `false` while the decision is pending.
    #[serde(default)]
    pub resolved: bool,
    /// The person's decision, once recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approval: Option<ApprovalRecord>,
}

#[derive(Clone)]
pub struct SuperagentRepository {
    engine: Arc<SurrealEngine>,
}

impl SuperagentRepository {
    pub fn new(engine: Arc<SurrealEngine>) -> Self {
        Self { engine }
    }

    pub fn engine(&self) -> &Arc<SurrealEngine> {
        &self.engine
    }

    /// Initializes tables and indexes idempotently.
    pub async fn initialize_schema(&self) -> SuperagentResult<()> {
        self.engine
            .execute(super::schema::SUPERAGENT_SURREAL_SCHEMA)
            .await
            .map_err(|e| format!("failed to initialize superagent schema: {e}"))
    }

    // ------------------------------------------------------------------------
    // Sources
    // ------------------------------------------------------------------------

    pub async fn upsert_source(&self, source: &Source) -> SuperagentResult<()> {
        let stmt = format!(
            "UPSERT superagent_source:`{}` CONTENT {}",
            source.id,
            serde_json::to_string(source).map_err(|e| e.to_string())?
        );
        self.engine
            .execute(&stmt)
            .await
            .map_err(|e| format!("failed to upsert source: {e}"))
    }

    pub async fn get_source(&self, id: &str) -> SuperagentResult<Option<Source>> {
        let stmt = format!("SELECT * FROM superagent_source:`{}` LIMIT 1;", id);
        let mut resp = self
            .engine
            .db()
            .query(&stmt)
            .await
            .map_err(|e| e.to_string())?;
        let rows: Vec<surrealdb::types::Value> = resp.take(0).map_err(|e| e.to_string())?;
        let sources: Vec<Source> = parse_rows(rows)?;
        Ok(sources.into_iter().next())
    }

    pub async fn list_sources(&self) -> SuperagentResult<Vec<Source>> {
        let stmt = "SELECT * FROM superagent_source ORDER BY name ASC;";
        let mut resp = self
            .engine
            .db()
            .query(stmt)
            .await
            .map_err(|e| e.to_string())?;
        let rows: Vec<surrealdb::types::Value> = resp.take(0).map_err(|e| e.to_string())?;
        parse_rows(rows)
    }

    // ------------------------------------------------------------------------
    // Threads
    // ------------------------------------------------------------------------

    pub async fn get_or_create_thread(
        &self,
        source_id: &str,
        external_id: &str,
        title: Option<String>,
    ) -> SuperagentResult<Thread> {
        let check_stmt = format!(
            "SELECT * FROM superagent_thread WHERE source_id = '{}' AND external_id = '{}' LIMIT 1;",
            source_id, external_id
        );
        let mut resp = self
            .engine
            .db()
            .query(&check_stmt)
            .await
            .map_err(|e| e.to_string())?;
        let rows: Vec<surrealdb::types::Value> = resp.take(0).map_err(|e| e.to_string())?;
        let existing: Vec<Thread> = parse_rows(rows)?;
        if let Some(th) = existing.into_iter().next() {
            return Ok(th);
        }

        let new_id = uuid::Uuid::new_v4().to_string();
        let thread = Thread {
            id: new_id.clone(),
            source_id: source_id.to_string(),
            external_id: external_id.to_string(),
            title,
            eval_in_progress: false,
            last_trigger_at: Utc::now(),
        };

        let insert_stmt = format!(
            "UPSERT superagent_thread:`{}` CONTENT {};",
            new_id,
            serde_json::to_string(&thread).map_err(|e| e.to_string())?
        );
        self.engine
            .execute(&insert_stmt)
            .await
            .map_err(|e| e.to_string())?;
        Ok(thread)
    }

    pub async fn update_thread_eval_flag(
        &self,
        thread_id: &str,
        eval_in_progress: bool,
    ) -> SuperagentResult<()> {
        // `last_trigger_at` is an RFC 3339 string column (the JSON writers
        // cannot produce SurrealDB datetimes), and SurrealDB only coerces a
        // `time::now()` datetime into a string column on CREATE — an UPDATE
        // of an existing row rejects it — so the timestamp is rendered here.
        let now = Utc::now().to_rfc3339();
        let stmt = format!(
            "UPDATE superagent_thread:`{}` SET eval_in_progress = {}, last_trigger_at = '{}';",
            thread_id, eval_in_progress, now
        );
        self.engine.execute(&stmt).await.map_err(|e| e.to_string())
    }

    // ------------------------------------------------------------------------
    // Triggers
    // ------------------------------------------------------------------------

    pub async fn insert_trigger(&self, trigger: &Trigger) -> SuperagentResult<()> {
        let stmt = format!(
            "UPSERT superagent_trigger:`{}` CONTENT {};",
            trigger.id,
            serde_json::to_string(trigger).map_err(|e| e.to_string())?
        );
        self.engine.execute(&stmt).await.map_err(|e| e.to_string())
    }

    pub async fn trigger_exists(
        &self,
        thread_id: &str,
        external_event_id: &str,
    ) -> SuperagentResult<bool> {
        let stmt = format!(
            "SELECT count() FROM superagent_trigger WHERE thread_id = '{}' AND external_event_id = '{}' GROUP ALL;",
            thread_id, external_event_id
        );
        let mut resp = self
            .engine
            .db()
            .query(&stmt)
            .await
            .map_err(|e| e.to_string())?;
        let rows: Vec<surrealdb::types::Value> = resp.take(0).unwrap_or_default();
        #[derive(serde::Deserialize)]
        struct CountRow {
            count: usize,
        }
        let parsed: Vec<CountRow> = parse_rows(rows).unwrap_or_default();
        Ok(parsed.first().map(|r| r.count > 0).unwrap_or(false))
    }

    // ------------------------------------------------------------------------
    // Subscriptions
    // ------------------------------------------------------------------------

    pub async fn add_subscription(
        &self,
        ticket_id: &str,
        thread_id: &str,
        context_only: bool,
    ) -> SuperagentResult<()> {
        let sub_id = format!("{}_{}", ticket_id, thread_id);
        let stmt = format!(
            "UPSERT superagent_subscription:`{}` CONTENT {{ ticket_id: '{}', thread_id: '{}', context_only: {}, created_at: time::now() }};",
            sub_id, ticket_id, thread_id, context_only
        );
        self.engine.execute(&stmt).await.map_err(|e| e.to_string())
    }

    pub async fn get_subscribed_tickets_for_thread(
        &self,
        thread_id: &str,
    ) -> SuperagentResult<Vec<String>> {
        let stmt = format!(
            "SELECT ticket_id FROM superagent_subscription WHERE thread_id = '{}';",
            thread_id
        );
        let mut resp = self
            .engine
            .db()
            .query(&stmt)
            .await
            .map_err(|e| e.to_string())?;
        let rows: Vec<surrealdb::types::Value> = resp.take(0).map_err(|e| e.to_string())?;
        #[derive(serde::Deserialize)]
        struct SubRow {
            ticket_id: String,
        }
        let parsed: Vec<SubRow> = parse_rows(rows).map_err(|e| e.to_string())?;
        Ok(parsed.into_iter().map(|r| r.ticket_id).collect())
    }

    // ------------------------------------------------------------------------
    // Tickets
    // ------------------------------------------------------------------------

    pub async fn create_ticket(&self, ticket: &Ticket) -> SuperagentResult<()> {
        let stmt = format!(
            "UPSERT superagent_ticket:`{}` CONTENT {};",
            ticket.id,
            serde_json::to_string(ticket).map_err(|e| e.to_string())?
        );
        self.engine.execute(&stmt).await.map_err(|e| e.to_string())
    }

    pub async fn get_ticket(&self, id: &str) -> SuperagentResult<Option<Ticket>> {
        let stmt = format!("SELECT * FROM superagent_ticket:`{}` LIMIT 1;", id);
        let mut resp = self
            .engine
            .db()
            .query(&stmt)
            .await
            .map_err(|e| e.to_string())?;
        let rows: Vec<surrealdb::types::Value> = resp.take(0).map_err(|e| e.to_string())?;
        let tickets: Vec<Ticket> = parse_rows(rows)?;
        Ok(tickets.into_iter().next())
    }

    pub async fn get_ticket_by_slug(&self, slug: &str) -> SuperagentResult<Option<Ticket>> {
        let stmt = format!(
            "SELECT * FROM superagent_ticket WHERE short_slug = '{}' LIMIT 1;",
            slug
        );
        let mut resp = self
            .engine
            .db()
            .query(&stmt)
            .await
            .map_err(|e| e.to_string())?;
        let rows: Vec<surrealdb::types::Value> = resp.take(0).map_err(|e| e.to_string())?;
        let tickets: Vec<Ticket> = parse_rows(rows)?;
        Ok(tickets.into_iter().next())
    }

    pub async fn update_ticket_stage(
        &self,
        ticket_id: &str,
        stage: TicketStage,
    ) -> SuperagentResult<()> {
        let stage_str = serde_json::to_string(&stage).unwrap_or_else(|_| "\"queued\"".into());
        let now = Utc::now().to_rfc3339();
        let stmt = format!(
            "UPDATE superagent_ticket:`{}` SET stage = {}, updated_at = '{}';",
            ticket_id, stage_str, now
        );
        self.engine.execute(&stmt).await.map_err(|e| e.to_string())
    }

    pub async fn update_ticket_report(
        &self,
        ticket_id: &str,
        report: AssignmentReport,
    ) -> SuperagentResult<()> {
        let report_json = serde_json::to_string(&report).map_err(|e| e.to_string())?;
        let now = Utc::now().to_rfc3339();
        let stmt = format!(
            "UPDATE superagent_ticket:`{}` SET latest_report = {}, updated_at = '{}';",
            ticket_id, report_json, now
        );
        self.engine.execute(&stmt).await.map_err(|e| e.to_string())
    }

    pub async fn end_ticket(&self, ticket_id: &str, reason: &str) -> SuperagentResult<()> {
        // `ended_at`/`updated_at` are RFC 3339 string columns; datetimes are
        // only coerced into string columns on CREATE, not on UPDATE.
        let now = Utc::now().to_rfc3339();
        let stmt = format!(
            "UPDATE superagent_ticket:`{}` SET ended_at = '{}', end_reason = '{}', updated_at = '{}';",
            ticket_id,
            now,
            reason.replace('\'', "''"),
            now
        );
        self.engine.execute(&stmt).await.map_err(|e| e.to_string())
    }

    pub async fn list_open_tickets(&self) -> SuperagentResult<Vec<Ticket>> {
        let stmt =
            "SELECT * FROM superagent_ticket WHERE ended_at IS NONE ORDER BY created_at DESC;";
        let mut resp = self
            .engine
            .db()
            .query(stmt)
            .await
            .map_err(|e| e.to_string())?;
        let rows: Vec<surrealdb::types::Value> = resp.take(0).map_err(|e| e.to_string())?;
        parse_rows(rows)
    }

    // ------------------------------------------------------------------------
    // Assignments
    // ------------------------------------------------------------------------

    pub async fn create_assignment(&self, assignment: &Assignment) -> SuperagentResult<()> {
        let stmt = format!(
            "UPSERT superagent_assignment:`{}` CONTENT {};",
            assignment.id,
            serde_json::to_string(assignment).map_err(|e| e.to_string())?
        );
        self.engine.execute(&stmt).await.map_err(|e| e.to_string())
    }

    pub async fn get_active_assignment_for_ticket(
        &self,
        ticket_id: &str,
    ) -> SuperagentResult<Option<Assignment>> {
        let stmt = format!(
            "SELECT * FROM superagent_assignment WHERE ticket_id = '{}' AND status != 'ended' LIMIT 1;",
            ticket_id
        );
        let mut resp = self
            .engine
            .db()
            .query(&stmt)
            .await
            .map_err(|e| e.to_string())?;
        let rows: Vec<surrealdb::types::Value> = resp.take(0).map_err(|e| e.to_string())?;
        let assignments: Vec<Assignment> = parse_rows(rows)?;
        Ok(assignments.into_iter().next())
    }

    pub async fn end_assignment(
        &self,
        assignment_id: &str,
        report: Option<AssignmentReport>,
    ) -> SuperagentResult<()> {
        let report_clause = if let Some(rep) = report {
            format!(
                ", latest_report = {}",
                serde_json::to_string(&rep).unwrap_or_default()
            )
        } else {
            String::new()
        };

        // `completed_at` is an RFC 3339 string column; datetimes are only
        // coerced into string columns on CREATE, not on UPDATE.
        let now = Utc::now().to_rfc3339();
        let stmt = format!(
            "UPDATE superagent_assignment:`{}` SET status = 'ended', completed_at = '{}' {};",
            assignment_id, now, report_clause
        );
        self.engine.execute(&stmt).await.map_err(|e| e.to_string())
    }

    // ------------------------------------------------------------------------
    // Outbox
    // ------------------------------------------------------------------------

    pub async fn enqueue_outbox(&self, item: &OutboxItem) -> SuperagentResult<()> {
        let stmt = format!(
            "UPSERT superagent_outbox:`{}` CONTENT {};",
            item.id,
            serde_json::to_string(item).map_err(|e| e.to_string())?
        );
        self.engine.execute(&stmt).await.map_err(|e| e.to_string())
    }

    pub async fn fetch_due_outbox(&self, limit: usize) -> SuperagentResult<Vec<OutboxItem>> {
        // `next_attempt_at` is stored as an RFC 3339 string (the writer sends
        // chrono JSON), so it is cast back to a datetime for the due
        // comparison. Receipt rows (which always set `status`) are not legacy
        // outbox items and are excluded so the decode below stays total.
        let stmt = format!(
            "SELECT * FROM superagent_outbox WHERE delivered_at IS NONE AND status IS NONE \
             AND <datetime>next_attempt_at <= time::now() LIMIT {};",
            limit
        );
        let mut resp = self
            .engine
            .db()
            .query(&stmt)
            .await
            .map_err(|e| e.to_string())?;
        let rows: Vec<surrealdb::types::Value> = resp.take(0).map_err(|e| e.to_string())?;
        parse_rows(rows)
    }

    pub async fn mark_outbox_delivered(
        &self,
        id: &str,
        receipt: Option<Value>,
    ) -> SuperagentResult<()> {
        let receipt_clause = if let Some(r) = receipt {
            format!(
                ", receipt = {}",
                serde_json::to_string(&r).unwrap_or_default()
            )
        } else {
            String::new()
        };
        // `delivered_at` is an RFC 3339 string column; datetimes are only
        // coerced into string columns on CREATE, not on UPDATE.
        let now = Utc::now().to_rfc3339();
        let stmt = format!(
            "UPDATE superagent_outbox:`{}` SET delivered_at = '{}' {};",
            id, now, receipt_clause
        );
        self.engine.execute(&stmt).await.map_err(|e| e.to_string())
    }

    pub async fn mark_outbox_failure(
        &self,
        id: &str,
        attempts: u32,
        next_attempt_seconds: u64,
        error: &str,
    ) -> SuperagentResult<()> {
        // `next_attempt_at` is an RFC 3339 string column; the backoff delay
        // is computed here instead of `time::now() + Ns` (datetimes are only
        // coerced into string columns on CREATE, not on UPDATE).
        let next_attempt = (Utc::now() + chrono::Duration::seconds(next_attempt_seconds as i64))
            .to_rfc3339();
        let stmt = format!(
            "UPDATE superagent_outbox:`{}` SET attempts = {}, next_attempt_at = '{}', last_error = '{}';",
            id,
            attempts,
            next_attempt,
            error.replace('\'', "''")
        );
        self.engine.execute(&stmt).await.map_err(|e| e.to_string())
    }

    // ------------------------------------------------------------------------
    // Policy
    // ------------------------------------------------------------------------

    pub async fn get_active_policy(&self) -> SuperagentResult<Option<Policy>> {
        let stmt = "SELECT * FROM superagent_policy WHERE is_active = true ORDER BY created_at DESC LIMIT 1;";
        let mut resp = self
            .engine
            .db()
            .query(stmt)
            .await
            .map_err(|e| e.to_string())?;
        let rows: Vec<surrealdb::types::Value> = resp.take(0).map_err(|e| e.to_string())?;
        let policies: Vec<Policy> = parse_rows(rows)?;
        Ok(policies.into_iter().next())
    }

    pub async fn save_policy(&self, policy: &Policy) -> SuperagentResult<()> {
        let deactivate_stmt = "UPDATE superagent_policy SET is_active = false;";
        let _ = self.engine.execute(deactivate_stmt).await;

        let insert_stmt = format!(
            "CREATE superagent_policy CONTENT {};",
            serde_json::to_string(policy).map_err(|e| e.to_string())?
        );
        self.engine
            .execute(&insert_stmt)
            .await
            .map_err(|e| e.to_string())
    }

    // ------------------------------------------------------------------------
    // Triggers (read side for the E3 replay harness)
    // ------------------------------------------------------------------------

    /// List stored triggers, newest first (`received_at` DESC), capped at
    /// `limit`. The write side lives in [`Self::insert_trigger`]; this read
    /// feeds the E3 shadow replay harness, which re-scores the recorded
    /// trigger stream against a candidate rule set.
    ///
    /// Fidelity note: the trigger row carries the event but not the source
    /// snapshot (membership, cells, visibility) or the gate disposition it was
    /// admitted under — replay reconstructs those inputs from the row and the
    /// caller's settings (see `crate::replay`).
    pub async fn list_triggers(&self, limit: usize) -> SuperagentResult<Vec<Trigger>> {
        let stmt = format!(
            "SELECT * FROM superagent_trigger ORDER BY received_at DESC LIMIT {limit};"
        );
        let mut resp = self
            .engine
            .db()
            .query(&stmt)
            .await
            .map_err(|e| e.to_string())?;
        let rows: Vec<surrealdb::types::Value> = resp.take(0).map_err(|e| e.to_string())?;
        parse_rows(rows)
    }

    // ------------------------------------------------------------------------
    // Retrospectives (E2)
    // ------------------------------------------------------------------------

    /// Save one retrospective record (E2). The record id is a deterministic
    /// content hash of the ticket id (`ids::key(["retrospective", ticket_id])`,
    /// stamped by `crate::retrospective::build_from_ticket`), so re-recording
    /// a ticket's close UPSERTs onto the same row — idempotent by construction
    /// (C3). The UNIQUE `ticket_id` index backs the same invariant against
    /// hand-built records.
    pub async fn save_retrospective(&self, record: &RetrospectiveRecord) -> SuperagentResult<()> {
        // `actors` is a non-nullable `TYPE object FLEXIBLE` column: an
        // explicit JSON null (a hand-built record older than the field, or
        // `serde_json::Value::Null` from a caller) is rejected on CONTENT
        // writes. Normalize it to the empty object instead of failing the
        // close-time write; the record's own serde/Default already produce {}.
        let mut content = serde_json::to_value(record).map_err(|e| e.to_string())?;
        if content
            .get("actors")
            .map_or(true, serde_json::Value::is_null)
        {
            content["actors"] = serde_json::json!({});
        }
        let content = serde_json::to_string(&content).map_err(|e| e.to_string())?;
        let stmt = format!(
            "UPSERT superagent_retrospective:`{}` CONTENT {content};",
            record.id
        );
        self.engine
            .execute(&stmt)
            .await
            .map_err(|e| format!("failed to save retrospective: {e}"))
    }

    /// Fetch the retrospective recorded for one ticket, if any (the
    /// deterministic-id read of [`Self::save_retrospective`]).
    pub async fn retrospective_for_ticket(
        &self,
        ticket_id: &str,
    ) -> SuperagentResult<Option<RetrospectiveRecord>> {
        let id = crate::ids::key(&["retrospective", ticket_id]);
        let stmt = format!("SELECT * FROM superagent_retrospective:`{id}` LIMIT 1;");
        let mut resp = self
            .engine
            .db()
            .query(&stmt)
            .await
            .map_err(|e| e.to_string())?;
        let rows: Vec<surrealdb::types::Value> = resp.take(0).map_err(|e| e.to_string())?;
        let records: Vec<RetrospectiveRecord> = parse_rows(rows)?;
        Ok(records.into_iter().next())
    }

    /// List retrospectives, newest first (`at` DESC), capped at `limit`.
    ///
    /// `after` is a cursor for pagination: the RFC 3339 `at` value of the last
    /// row of the previous page; only strictly older rows are returned (the
    /// writer sends RFC 3339 strings in a uniform UTC offset, so the string
    /// comparison is a timestamp comparison). Pass `None` for the first page.
    pub async fn list_retrospectives(
        &self,
        limit: usize,
        after: Option<&str>,
    ) -> SuperagentResult<Vec<RetrospectiveRecord>> {
        // Escaped the same way as every interpolated string in this file
        // (`end_ticket`, `mark_outbox_failure`): double the single quotes.
        let cursor = match after {
            Some(after) => format!("WHERE at < '{}' ", after.replace('\'', "''")),
            None => String::new(),
        };
        let stmt = format!(
            "SELECT * FROM superagent_retrospective {cursor}ORDER BY at DESC LIMIT {limit};"
        );
        let mut resp = self
            .engine
            .db()
            .query(&stmt)
            .await
            .map_err(|e| e.to_string())?;
        let rows: Vec<surrealdb::types::Value> = resp.take(0).map_err(|e| e.to_string())?;
        parse_rows(rows)
    }

    // ------------------------------------------------------------------------
    // Shadow audits (A5 would-have-done feed + promotion cards)
    // ------------------------------------------------------------------------

    /// Save one would-accept observation (A5). The record id is deterministic
    /// from `(decision_id, rule_id)` (`crate::ids::key`, stamped by the
    /// coordinator's observe path), so re-persisting the same observation
    /// UPSERTs onto the same row — idempotent by construction (C3).
    pub async fn save_shadow_audit(&self, audit: &ShadowAuditRecord) -> SuperagentResult<()> {
        let stmt = format!(
            "UPSERT superagent_shadow_audit:`{}` CONTENT {};",
            audit.id,
            serde_json::to_string(audit).map_err(|e| e.to_string())?
        );
        self.engine
            .execute(&stmt)
            .await
            .map_err(|e| format!("failed to save shadow audit: {e}"))
    }

    /// List would-accept observations, newest first (`evaluated_at` DESC),
    /// capped at `limit`.
    ///
    /// `after` is a cursor for pagination: the RFC 3339 `evaluated_at` value
    /// of the last row of the previous page; only strictly older rows are
    /// returned (the writer sends RFC 3339 strings in a uniform UTC offset,
    /// so the string comparison is a timestamp comparison). Pass `None` for
    /// the first page.
    pub async fn list_shadow_audits(
        &self,
        after: Option<&str>,
        limit: usize,
    ) -> SuperagentResult<Vec<ShadowAuditRecord>> {
        // Escaped the same way as every interpolated string in this file
        // (`end_ticket`, `mark_outbox_failure`): double the single quotes.
        let cursor = match after {
            Some(after) => format!("WHERE evaluated_at < '{}' ", after.replace('\'', "''")),
            None => String::new(),
        };
        let stmt = format!(
            "SELECT * FROM superagent_shadow_audit {cursor}ORDER BY evaluated_at DESC LIMIT {limit};"
        );
        let mut resp = self
            .engine
            .db()
            .query(&stmt)
            .await
            .map_err(|e| e.to_string())?;
        let rows: Vec<surrealdb::types::Value> = resp.take(0).map_err(|e| e.to_string())?;
        parse_rows(rows)
    }

    // ------------------------------------------------------------------------
    // Ticket approvals (A7 person/approval stage)
    // ------------------------------------------------------------------------

    /// Save a ticket's approval state (A7). The record id is deterministic
    /// from the ticket id (`crate::ids::key`), so re-requesting an approval
    /// UPSERTs onto the same row; resolving writes the decision through
    /// [`Self::resolve_ticket_approval`].
    pub async fn save_ticket_approval(&self, approval: &TicketApproval) -> SuperagentResult<()> {
        let stmt = format!(
            "UPSERT superagent_ticket_approval:`{}` CONTENT {};",
            approval.id,
            serde_json::to_string(approval).map_err(|e| e.to_string())?
        );
        self.engine
            .execute(&stmt)
            .await
            .map_err(|e| format!("failed to save ticket approval: {e}"))
    }

    /// The ticket's pending (unresolved) approval request, if any — the
    /// durable `person/approval` stage marker.
    pub async fn get_pending_ticket_approval(
        &self,
        ticket_id: &str,
    ) -> SuperagentResult<Option<TicketApproval>> {
        let stmt = format!(
            "SELECT * FROM superagent_ticket_approval WHERE ticket_id = '{}' AND resolved = false LIMIT 1;",
            ticket_id.replace('\'', "''")
        );
        let mut resp = self
            .engine
            .db()
            .query(&stmt)
            .await
            .map_err(|e| e.to_string())?;
        let rows: Vec<surrealdb::types::Value> = resp.take(0).map_err(|e| e.to_string())?;
        let approvals: Vec<TicketApproval> = parse_rows(rows)?;
        Ok(approvals.into_iter().next())
    }

    /// Every pending (unresolved) approval request — the `person/approval`
    /// rows of the panel's needs-human feed.
    pub async fn list_pending_ticket_approvals(&self) -> SuperagentResult<Vec<TicketApproval>> {
        let stmt =
            "SELECT * FROM superagent_ticket_approval WHERE resolved = false ORDER BY requested_at ASC;";
        let mut resp = self
            .engine
            .db()
            .query(stmt)
            .await
            .map_err(|e| e.to_string())?;
        let rows: Vec<surrealdb::types::Value> = resp.take(0).map_err(|e| e.to_string())?;
        parse_rows(rows)
    }

    /// The ticket's approval row in any state (pending or resolved) — the
    /// durable record of the A7 decision for the panel and tests.
    pub async fn get_ticket_approval(
        &self,
        ticket_id: &str,
    ) -> SuperagentResult<Option<TicketApproval>> {
        let stmt = format!(
            "SELECT * FROM superagent_ticket_approval WHERE ticket_id = '{}' ORDER BY requested_at DESC LIMIT 1;",
            ticket_id.replace('\'', "''")
        );
        let mut resp = self
            .engine
            .db()
            .query(&stmt)
            .await
            .map_err(|e| e.to_string())?;
        let rows: Vec<surrealdb::types::Value> = resp.take(0).map_err(|e| e.to_string())?;
        let approvals: Vec<TicketApproval> = parse_rows(rows)?;
        Ok(approvals.into_iter().next())
    }

    /// Record a person's decision on the ticket's pending approval (A7):
    /// stores the [`ApprovalRecord`] and flips the row to `resolved`. The
    /// decision is a durable fact on the approval row, not a chat message.
    pub async fn resolve_ticket_approval(
        &self,
        ticket_id: &str,
        approval: &ApprovalRecord,
    ) -> SuperagentResult<()> {
        let approval_json = serde_json::to_string(approval).map_err(|e| e.to_string())?;
        let stmt = format!(
            "UPDATE superagent_ticket_approval SET resolved = true, approval = {} WHERE ticket_id = '{}' AND resolved = false;",
            approval_json,
            ticket_id.replace('\'', "''")
        );
        self.engine
            .execute(&stmt)
            .await
            .map_err(|e| format!("failed to resolve ticket approval: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_storage_surrealdb::SurrealEngine;

    async fn test_repo() -> SuperagentRepository {
        let engine = Arc::new(
            SurrealEngine::open_in_memory()
                .await
                .expect("in-memory surreal open failed"),
        );
        let repo = SuperagentRepository::new(engine);
        repo.initialize_schema().await.expect("superagent schema");
        repo
    }

    fn audit(decision: &str, rule: &str, at: &str) -> ShadowAuditRecord {
        ShadowAuditRecord {
            id: crate::ids::key(&["shadow-audit", decision, rule]),
            decision_id: decision.into(),
            rule_id: rule.into(),
            would_accept: true,
            evaluated_at: at.into(),
            ticket_title: Some(format!("would-be ticket for {decision}")),
            scope_summary: Some(format!("rule:{rule}")),
            precision_signals: crate::shadow::PrecisionSignals::default(),
        }
    }

    /// The A5 audit feed: deterministic ids, newest-first pages, an exclusive
    /// `after` cursor, and idempotent re-persistence.
    #[tokio::test]
    async fn shadow_audit_roundtrip_is_deterministic_and_paged() {
        let repo = test_repo().await;
        repo.save_shadow_audit(&audit("dec-1", "triage", "2026-01-01T00:00:01+00:00"))
            .await
            .expect("save 1");
        repo.save_shadow_audit(&audit("dec-2", "triage", "2026-01-02T00:00:00+00:00"))
            .await
            .expect("save 2");
        repo.save_shadow_audit(&audit("dec-3", "triage", "2026-01-03T00:00:00+00:00"))
            .await
            .expect("save 3");

        let page = repo.list_shadow_audits(None, 2).await.expect("page 1");
        assert_eq!(page.len(), 2, "the page is capped at the limit");
        assert_eq!(page[0].decision_id, "dec-3", "newest first");
        assert_eq!(page[1].decision_id, "dec-2");
        assert_eq!(
            page[0].id,
            crate::ids::key(&["shadow-audit", "dec-3", "triage"]),
            "deterministic record id"
        );
        assert_eq!(
            page[0].ticket_title.as_deref(),
            Some("would-be ticket for dec-3")
        );
        assert_eq!(page[0].scope_summary.as_deref(), Some("rule:triage"));

        // The cursor is exclusive: strictly older rows only.
        let cursor = page[1].evaluated_at.clone();
        let page = repo
            .list_shadow_audits(Some(&cursor), 10)
            .await
            .expect("page 2");
        assert_eq!(page.len(), 1);
        assert_eq!(page[0].decision_id, "dec-1");

        // Re-persisting the same observation lands on the same row.
        repo.save_shadow_audit(&audit("dec-3", "triage", "2026-01-03T00:00:00+00:00"))
            .await
            .expect("re-save");
        let all = repo.list_shadow_audits(None, 10).await.expect("all");
        assert_eq!(all.len(), 3, "no duplicate rows for a re-persisted audit");
    }

    /// The A7 approval row: pending request, pending-list membership, and
    /// the resolved decision record.
    #[tokio::test]
    async fn ticket_approval_lifecycle_roundtrips() {
        let repo = test_repo().await;
        assert!(
            repo.get_pending_ticket_approval("t1")
                .await
                .expect("pending")
                .is_none()
        );

        let approval = TicketApproval {
            id: crate::ids::key(&["ticket-approval", "t1"]),
            ticket_id: "t1".into(),
            capability: "scm.merge".into(),
            requested_by: "worker".into(),
            reason: "merge rights".into(),
            requested_at: "2026-01-01T00:00:00+00:00".into(),
            resolved: false,
            approval: None,
        };
        repo.save_ticket_approval(&approval).await.expect("save");

        let pending = repo
            .get_pending_ticket_approval("t1")
            .await
            .expect("pending")
            .expect("pending row");
        assert_eq!(pending.capability, "scm.merge");
        assert_eq!(pending.id, crate::ids::key(&["ticket-approval", "t1"]));
        assert_eq!(
            repo.list_pending_ticket_approvals()
                .await
                .expect("list")
                .len(),
            1
        );

        repo.resolve_ticket_approval(
            "t1",
            &ApprovalRecord {
                approved: true,
                by: "person".into(),
                at: Some("2026-01-01T01:00:00+00:00".into()),
                note: Some("lgtm".into()),
            },
        )
        .await
        .expect("resolve");

        assert!(
            repo.get_pending_ticket_approval("t1")
                .await
                .expect("pending")
                .is_none(),
            "the resolved row is no longer pending"
        );
        assert!(
            repo.list_pending_ticket_approvals()
                .await
                .expect("list")
                .is_empty()
        );
        let resolved = repo
            .get_ticket_approval("t1")
            .await
            .expect("read")
            .expect("row kept");
        assert!(resolved.resolved, "the decision is durable");
        let decision = resolved.approval.expect("decision recorded");
        assert!(decision.approved);
        assert_eq!(decision.by, "person");
        assert_eq!(decision.note.as_deref(), Some("lgtm"));
    }
}
