//! Durable-Effect and Outbox-Receipt Queries for Phoenix Superagent (C1 + C2).
//!
//! Every new SurrealQL statement for the durability spine lives in this one
//! file (per the Wave 1b rule that queries are not scattered). The statement
//! style mirrors [`crate::storage::repository`]: string-built SurrealQL run
//! through the shared [`SurrealEngine`], rows parsed with a serde round-trip.
//!
//! The claim idiom mirrors the scheduler's at-most-once lease machinery in
//! `phoenix-storage-surrealdb` (`repositories/automation.rs`): select due rows
//! oldest-first, then win each row with a conditional
//! `UPDATE ... WHERE <still claimable> RETURN AFTER` — the embedded engine
//! serializes writers, so exactly one caller gets the row back.

use chrono::{DateTime, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Arc;

use phoenix_storage_surrealdb::SurrealEngine;

use crate::effects::EffectRow;

pub type DurabilityResult<T> = Result<T, String>;

/// A minimal per-effect sample used to compute kind health.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EffectHealthSample {
    /// Effect kind the row belongs to.
    #[serde(default)]
    pub kind: String,
    /// Queue state of the sampled row.
    #[serde(default)]
    pub state: String,
    /// Consecutive failures recorded on the sampled row.
    #[serde(default)]
    pub consecutive_failures: u32,
    /// Last error message recorded on the sampled row, if any.
    #[serde(default)]
    pub error: Option<String>,
}

/// SurrealQL access layer for the durable effect queue and the outbox receipts.
#[derive(Clone)]
pub struct DurabilityStore {
    engine: Arc<SurrealEngine>,
}

impl DurabilityStore {
    /// Build a store on top of the shared SurrealDB engine.
    pub fn new(engine: Arc<SurrealEngine>) -> Self {
        Self { engine }
    }

    /// The underlying engine handle.
    pub fn engine(&self) -> &Arc<SurrealEngine> {
        &self.engine
    }

    /// Render a timestamp as an RFC 3339 string usable inside a
    /// `<datetime>` cast.
    fn ts(time: DateTime<Utc>) -> String {
        time.to_rfc3339_opts(SecondsFormat::Micros, true)
    }

    /// Escape a string for interpolation into a single-quoted SurrealQL literal.
    fn esc(value: &str) -> String {
        value.replace('\\', "\\\\").replace('\'', "\\'")
    }

    async fn query_json(&self, statement: &str) -> DurabilityResult<Vec<Value>> {
        let mut resp = self
            .engine
            .db()
            .query(statement)
            .await
            .map_err(|e| format!("{e}\n{statement}"))?;
        let rows: Vec<surrealdb::types::Value> = resp
            .take(0)
            .map_err(|e| format!("{e}\n{statement}"))?;
        let mut parsed = Vec::with_capacity(rows.len());
        for row in rows {
            let json = serde_json::to_value(&row)
                .map_err(|e| format!("failed to serialize row: {e}"))?;
            parsed.push(json);
        }
        Ok(parsed)
    }

    async fn query_typed<T: serde::de::DeserializeOwned>(
        &self,
        statement: &str,
    ) -> DurabilityResult<Vec<T>> {
        let rows = self.query_json(statement).await?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            out.push(serde_json::from_value(row).map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    async fn execute(&self, statement: &str) -> DurabilityResult<()> {
        self.engine
            .execute(statement)
            .await
            .map_err(|e| format!("{e}\n{statement}"))
    }

    // ------------------------------------------------------------------------
    // Effects (C1) — table `superagent_effect`
    // ------------------------------------------------------------------------

    /// Fetch one effect row by its deterministic key.
    pub async fn get_effect(&self, key: &str) -> DurabilityResult<Option<EffectRow>> {
        let stmt = format!("SELECT * FROM superagent_effect:`{key}` LIMIT 1;");
        Ok(self.query_typed::<EffectRow>(&stmt).await?.into_iter().next())
    }

    /// Insert a fresh effect row. Fails if the deterministic key already
    /// exists (INSERT never overwrites in SurrealDB) — callers treat that as
    /// "someone coalesced first" and fall back to [`Self::coalesce_effect`].
    pub async fn insert_effect(&self, row: &EffectRow) -> DurabilityResult<()> {
        let content = serde_json::to_string(row).map_err(|e| e.to_string())?;
        let stmt = format!("INSERT INTO superagent_effect:`{}` CONTENT {content};", row.key);
        self.execute(&stmt).await
    }

    /// Coalesce an already-queued effect: replace its payload and make it due
    /// immediately, preserving its queue position (`seq`). Only rows still in
    /// `pending` state are touched — running work keeps its lease, and done
    /// work is never resurrected by a late duplicate write.
    pub async fn coalesce_effect(
        &self,
        key: &str,
        payload: &Value,
        now: DateTime<Utc>,
    ) -> DurabilityResult<bool> {
        let payload = serde_json::to_string(payload).map_err(|e| e.to_string())?;
        let now = Self::ts(now);
        let stmt = format!(
            "UPDATE superagent_effect:`{key}` \
             SET payload = {payload}, due = <datetime>\"{now}\", updated_at = <datetime>\"{now}\" \
             WHERE state = 'pending' RETURN AFTER;"
        );
        let rows: Vec<EffectRow> = self.query_typed(&stmt).await?;
        Ok(!rows.is_empty())
    }

    /// Claim due effects of one kind, oldest-first, atomically.
    ///
    /// Each claimed row transitions `pending -> running` with its generation
    /// bumped, so a slow previous worker holding an older generation cannot
    /// overwrite the row afterwards. For ordered kinds the queue is walked in
    /// strict `seq` order and stops at the first row that is not due (or whose
    /// claim was lost), holding back later rows until the head clears.
    pub async fn claim_effects(
        &self,
        kind: &str,
        limit: usize,
        now: DateTime<Utc>,
        ordered: bool,
    ) -> DurabilityResult<Vec<EffectRow>> {
        let kind = Self::esc(kind);
        let now = Self::ts(now);
        let limit = limit.clamp(1, 1024);
        // Ordered kinds must NOT filter by due in SQL: the head of the line is
        // picked first even while it is backing off, so later rows stay held
        // back. The per-row due check happens below, in order.
        let due_filter = if ordered {
            String::new()
        } else {
            format!("AND due <= <datetime>\"{now}\" ")
        };
        let select = format!(
            "SELECT * FROM superagent_effect \
             WHERE kind = '{kind}' AND state = 'pending' {due_filter}\
             ORDER BY seq ASC, record_id ASC LIMIT {limit};"
        );
        let candidates: Vec<EffectRow> = self.query_typed(&select).await?;

        let mut claimed = Vec::new();
        for row in candidates {
            if ordered && row.due > now {
                // Head of the ordered line is backing off: hold everything.
                break;
            }
            let claim = format!(
                "UPDATE superagent_effect:`{}` \
                 SET state = 'running', generation = generation + 1, updated_at = <datetime>\"{now}\" \
                 WHERE state = 'pending' AND due <= <datetime>\"{now}\" RETURN AFTER;",
                row.key
            );
            let won: Vec<EffectRow> = self.query_typed(&claim).await?;
            match won.into_iter().next() {
                Some(row) => claimed.push(row),
                // Another worker won the race. For ordered kinds the head is
                // being processed elsewhere, so later rows must stay held back.
                None if ordered => break,
                None => continue,
            }
        }
        Ok(claimed)
    }

    /// Mark a claimed effect done. Conditional on the worker's generation so a
    /// slow worker cannot complete work that was re-claimed by someone else.
    /// Returns `true` when this caller owned the row.
    pub async fn complete_effect(
        &self,
        key: &str,
        generation: i64,
        now: DateTime<Utc>,
    ) -> DurabilityResult<bool> {
        let now = Self::ts(now);
        let stmt = format!(
            "UPDATE superagent_effect:`{key}` \
             SET state = 'done', consecutive_failures = 0, error = NONE, updated_at = <datetime>\"{now}\" \
             WHERE state = 'running' AND generation = {generation} RETURN AFTER;"
        );
        let rows: Vec<EffectRow> = self.query_typed(&stmt).await?;
        Ok(!rows.is_empty())
    }

    /// Record a retryable failure: attempts and consecutive-failure counters
    /// advance and the row goes back to `pending` with exponential backoff.
    /// Conditional on the worker's generation. Returns `true` when this caller
    /// owned the row.
    pub async fn fail_effect(
        &self,
        key: &str,
        generation: i64,
        attempts: u32,
        consecutive_failures: u32,
        error: &str,
        due: DateTime<Utc>,
        now: DateTime<Utc>,
    ) -> DurabilityResult<bool> {
        let error = Self::esc(error);
        let due = Self::ts(due);
        let now = Self::ts(now);
        let stmt = format!(
            "UPDATE superagent_effect:`{key}` \
             SET state = 'pending', attempts = {attempts}, consecutive_failures = {consecutive_failures}, \
             error = '{error}', due = <datetime>\"{due}\", updated_at = <datetime>\"{now}\" \
             WHERE state = 'running' AND generation = {generation} RETURN AFTER;"
        );
        let rows: Vec<EffectRow> = self.query_typed(&stmt).await?;
        Ok(!rows.is_empty())
    }

    /// Defer a claimed effect (`Later`): push `due` out without counting a
    /// failure attempt. Conditional on the worker's generation.
    pub async fn defer_effect(
        &self,
        key: &str,
        generation: i64,
        due: DateTime<Utc>,
        now: DateTime<Utc>,
    ) -> DurabilityResult<bool> {
        let due = Self::ts(due);
        let now = Self::ts(now);
        let stmt = format!(
            "UPDATE superagent_effect:`{key}` \
             SET state = 'pending', due = <datetime>\"{due}\", updated_at = <datetime>\"{now}\" \
             WHERE state = 'running' AND generation = {generation} RETURN AFTER;"
        );
        let rows: Vec<EffectRow> = self.query_typed(&stmt).await?;
        Ok(!rows.is_empty())
    }

    /// Sample the non-done effect rows for kind-level health aggregation.
    pub async fn effect_samples(&self) -> DurabilityResult<Vec<EffectHealthSample>> {
        let stmt = "SELECT kind, state, consecutive_failures, error \
                    FROM superagent_effect WHERE state != 'done';";
        self.query_typed(stmt).await
    }

    // ------------------------------------------------------------------------
    // Outbox receipts (C2) — table `superagent_outbox`
    // ------------------------------------------------------------------------

    /// Fetch one receipt by its deterministic key.
    pub async fn receipt(&self, key: &str) -> DurabilityResult<Option<crate::outbox::OutboxReceiptRow>> {
        let stmt = format!("SELECT * FROM superagent_outbox:`{key}` LIMIT 1;");
        Ok(self
            .query_typed::<crate::outbox::OutboxReceiptRow>(&stmt)
            .await?
            .into_iter()
            .next())
    }

    /// Store a fresh receipt and queue its reply effect in ONE transaction.
    ///
    /// Returns `false` when the transaction failed (typically because a
    /// concurrent first writer stored the same deterministic receipt id);
    /// the caller then re-reads the existing row (first-writer-wins).
    pub async fn insert_receipt_with_effect(
        &self,
        receipt_json: &str,
        effect_json: &str,
        receipt_key: &str,
        effect_key: &str,
    ) -> DurabilityResult<bool> {
        let stmt = format!(
            "BEGIN TRANSACTION; \
             INSERT INTO superagent_outbox:`{receipt_key}` CONTENT {receipt_json}; \
             INSERT INTO superagent_effect:`{effect_key}` CONTENT {effect_json}; \
             COMMIT;"
        );
        match self.execute(&stmt).await {
            Ok(()) => Ok(true),
            Err(_) => {
                // Rollback already happened inside the engine. Report the
                // conflict so the caller re-reads the surviving row.
                Ok(false)
            }
        }
    }

    /// Highest conversation sequence number recorded so far (0 if none).
    pub async fn max_conversation_seq(&self, conversation_key: &str) -> DurabilityResult<i64> {
        let ck = Self::esc(conversation_key);
        let stmt =
            format!("SELECT conversation_seq FROM superagent_outbox WHERE conversation_key = '{ck}';");
        let rows = self.query_json(&stmt).await?;
        let mut max = 0i64;
        for row in rows {
            if let Some(seq) = row.get("conversation_seq").and_then(|v| v.as_i64()) {
                max = max.max(seq);
            }
        }
        Ok(max)
    }

    /// Due pending receipts, oldest attempt first. Conversation-order gating
    /// happens on top of this (see `crate::outbox`).
    pub async fn due_receipts(
        &self,
        limit: usize,
        now: DateTime<Utc>,
    ) -> DurabilityResult<Vec<crate::outbox::OutboxReceiptRow>> {
        let now = Self::ts(now);
        let limit = limit.clamp(1, 1024);
        let stmt = format!(
            "SELECT * FROM superagent_outbox \
             WHERE status = 'pending' AND next_attempt_at <= <datetime>\"{now}\" \
             ORDER BY next_attempt_at ASC, record_id ASC LIMIT {limit};"
        );
        self.query_typed(&stmt).await
    }

    /// All pending receipts of the given conversations (for head-of-line checks).
    pub async fn pending_receipts_for_conversations(
        &self,
        conversation_keys: &[String],
    ) -> DurabilityResult<Vec<crate::outbox::OutboxReceiptRow>> {
        if conversation_keys.is_empty() {
            return Ok(Vec::new());
        }
        let keys = conversation_keys
            .iter()
            .map(|k| format!("'{}'", Self::esc(k)))
            .collect::<Vec<_>>()
            .join(", ");
        let stmt = format!(
            "SELECT * FROM superagent_outbox \
             WHERE status = 'pending' AND conversation_key IN [{keys}] \
             ORDER BY conversation_seq ASC, record_id ASC;"
        );
        self.query_typed(&stmt).await
    }

    /// Mark a receipt sent. Only pending rows transition; returns `true` when
    /// this caller won the row.
    pub async fn mark_receipt_sent(
        &self,
        key: &str,
        receipt: Option<&Value>,
        now: DateTime<Utc>,
    ) -> DurabilityResult<bool> {
        let now = Self::ts(now);
        let receipt_clause = match receipt {
            Some(r) => {
                let json = serde_json::to_string(r).map_err(|e| e.to_string())?;
                format!(", receipt = {json}")
            }
            None => String::new(),
        };
        let stmt = format!(
            "UPDATE superagent_outbox:`{key}` \
             SET status = 'sent', delivered_at = <datetime>\"{now}\", sent_at = <datetime>\"{now}\", \
             last_error = NONE{receipt_clause} \
             WHERE status = 'pending' RETURN AFTER;"
        );
        let rows: Vec<crate::outbox::OutboxReceiptRow> = self.query_typed(&stmt).await?;
        Ok(!rows.is_empty())
    }

    /// Record a retryable delivery failure: attempts advance and the next
    /// attempt is scheduled with backoff. Returns `true` when this caller won
    /// the row.
    pub async fn mark_receipt_retry(
        &self,
        key: &str,
        attempts: u32,
        next_attempt_at: DateTime<Utc>,
        error: &str,
    ) -> DurabilityResult<bool> {
        let error = Self::esc(error);
        let next = Self::ts(next_attempt_at);
        let stmt = format!(
            "UPDATE superagent_outbox:`{key}` \
             SET attempts = {attempts}, next_attempt_at = <datetime>\"{next}\", last_error = '{error}' \
             WHERE status = 'pending' RETURN AFTER;"
        );
        let rows: Vec<crate::outbox::OutboxReceiptRow> = self.query_typed(&stmt).await?;
        Ok(!rows.is_empty())
    }

    /// Permanently drop a receipt with a provably-gone reason. The row is also
    /// parked (next attempt pushed far into the future) so the legacy
    /// `delivered_at IS NONE` outbox query can never pick it up again.
    pub async fn drop_receipt(
        &self,
        key: &str,
        reason: &str,
        error: &str,
        now: DateTime<Utc>,
    ) -> DurabilityResult<bool> {
        let reason = Self::esc(reason);
        let error = Self::esc(error);
        let now = Self::ts(now);
        let park = Self::ts(now + chrono::Duration::days(36500));
        let stmt = format!(
            "UPDATE superagent_outbox:`{key}` \
             SET status = 'dropped', drop_reason = '{reason}', last_error = '{error}', \
             next_attempt_at = <datetime>\"{park}\" \
             WHERE status = 'pending' RETURN AFTER;"
        );
        let rows: Vec<crate::outbox::OutboxReceiptRow> = self.query_typed(&stmt).await?;
        Ok(!rows.is_empty())
    }

    /// Withdraw a receipt and cancel its queued effect in ONE transaction.
    /// Withdrawn receipts are terminal and never requeued; only a still-pending
    /// effect is deleted (a running one finishes harmlessly: the receipt is no
    /// longer deliverable).
    pub async fn withdraw_receipt(
        &self,
        key: &str,
        effect_key: &str,
        now: DateTime<Utc>,
    ) -> DurabilityResult<bool> {
        let now = Self::ts(now);
        let park = Self::ts(now + chrono::Duration::days(36500));
        let stmt = format!(
            "BEGIN TRANSACTION; \
             UPDATE superagent_outbox:`{key}` \
             SET status = 'withdrawn', withdrawn_at = <datetime>\"{now}\", \
             next_attempt_at = <datetime>\"{park}\" \
             WHERE status = 'pending' RETURN AFTER; \
             DELETE FROM superagent_effect:`{effect_key}` WHERE state = 'pending'; \
             COMMIT;"
        );
        match self.execute(&stmt).await {
            Ok(()) => Ok(true),
            Err(e) => Err(e),
        }
    }

    /// List receipts (panel/tests): only rows written by the durable outbox.
    pub async fn list_receipts(
        &self,
        limit: usize,
    ) -> DurabilityResult<Vec<crate::outbox::OutboxReceiptRow>> {
        let limit = limit.clamp(1, 1024);
        let stmt = format!(
            "SELECT * FROM superagent_outbox WHERE status != NONE \
             ORDER BY created_at ASC LIMIT {limit};"
        );
        self.query_typed(&stmt).await
    }
}
