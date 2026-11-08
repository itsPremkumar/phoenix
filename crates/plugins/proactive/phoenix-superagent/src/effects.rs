//! Durable effect queue for the Phoenix superagent (plan §5.C C1).
//!
//! All post-decision work (relays, launches, deliveries, notices, replies,
//! polls) is **stored first, executed after commit**: a decision writes an
//! effect row into `superagent_effect` and a worker executes it later by
//! claiming due rows. Because every retriable write lands on a deterministic
//! id (the caller derives `key` from the work's content — see
//! `crate::ids::key`/`crate::ids::effect_key`), re-enqueueing the same logical
//! work coalesces onto the existing queue row instead of duplicating it, and
//! the queue survives restarts untouched.
//!
//! Semantics (ported from the dsh paradigm per the plan):
//!
//! * **upsert coalescing** per `(kind, key)` — re-enqueueing a pending row
//!   replaces its payload and makes it due immediately *without* changing its
//!   queue position (`seq` is assigned at first insert and preserved). Rows
//!   that are `running` keep their worker's lease; `done` rows are never
//!   resurrected by a late duplicate write — that is what makes retried
//!   writes idempotent by construction;
//! * **atomic at-most-once claims** — claiming flips `state` to `running` and
//!   bumps the row's `generation` under a WHERE guard, so two workers can
//!   never both claim one row and a slow worker cannot write over work that
//!   was re-claimed (its stale generation is rejected);
//! * **exponential backoff** `2 s * 2^attempts`, capped at 60 s, with the
//!   [`EffectError::Later`] marker deferring work that is not possible *yet*
//!   without counting a failure;
//! * **ordered kinds** — the kinds in [`ORDERED_KINDS`] process strictly in
//!   `seq` order: only the head row of the kind is claimable, so a backing-off
//!   head holds back every later row of its kind;
//! * **health** — a kind reports unhealthy once any of its rows reached
//!   [`EFFECT_UNHEALTHY_FAILURES`] consecutive failures.
//!
//! Time convention: `due`, `now`, and `seq` are epoch **milliseconds** in
//! `i64` (see [`crate::durable_store`]).

use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::Value as JsonValue;
use std::collections::HashMap;

use crate::durable_store::{DurableResult, DurableStore, EffectHealthSample};

/// Consecutive failures after which a kind reports as unhealthy (plan C1:
/// "health error after 3 consecutive failures").
pub const EFFECT_UNHEALTHY_FAILURES: u32 = 3;

/// The kinds whose rows process strictly in `seq` order. A row of an ordered
/// kind is claimable only while it is the kind's oldest pending row, so a
/// failed (backing-off) head holds back its kind until it completes.
pub const ORDERED_KINDS: &[&str] = &["relay", "notice", "reply"];

/// Queue states of a durable effect row, stored as lowercase strings
/// (`"pending"`, `"running"`, `"done"`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EffectState {
    /// Waiting for a worker to claim it.
    Pending,
    /// Claimed by a worker holding the generation lease.
    Running,
    /// Completed successfully. Terminal: a late duplicate write never
    /// resurrects it.
    Done,
}

impl Default for EffectState {
    fn default() -> Self {
        Self::Pending
    }
}

/// The error a worker reports for a failed effect attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EffectError {
    /// A retryable failure: the attempt counts toward `attempts` /
    /// `consecutive_failures`, and the row comes back with exponential
    /// backoff.
    Retry(String),
    /// The `Later` marker: the work is not possible *yet* (rate limit,
    /// dependency not ready). The row is deferred by `retry_ms` milliseconds
    /// without counting a failure.
    Later(i64),
}

/// The retry schedule for failed attempts: `base_ms * 2^attempts`, capped at
/// `cap_ms`. The plan's C1 schedule is [`DEFAULT_BACKOFF`] (`2 s -> 60 s`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Backoff {
    /// Delay for the first failed attempt.
    pub base_ms: i64,
    /// Ceiling on any delay.
    pub cap_ms: i64,
}

/// The plan C1 schedule: `min(60_000, 2_000 * 2^attempts) ms`.
pub const DEFAULT_BACKOFF: Backoff = Backoff {
    base_ms: 2_000,
    cap_ms: 60_000,
};

impl Backoff {
    /// Delay in milliseconds after the Nth failed attempt (N counted *after*
    /// the increment), i.e. `min(cap_ms, base_ms * 2^attempts)`.
    pub fn delay_ms(&self, attempts_after_increment: u32) -> i64 {
        let shift = attempts_after_increment.min(31);
        (self.base_ms << shift).min(self.cap_ms).max(1)
    }
}

impl Default for Backoff {
    fn default() -> Self {
        DEFAULT_BACKOFF
    }
}

/// One row of the durable effect queue (`superagent_effect`). The record id
/// is the deterministic `key`, so `(kind, key)` coalescing is an id-level
/// upsert and retried writes are idempotent by construction.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EffectRow {
    /// Effect kind (e.g. `reply`, `launch`, `notice`, `poll`, `relay`).
    #[serde(default)]
    pub kind: String,
    /// Deterministic content-hash key for the logical work. Callers derive it
    /// from the content (e.g. `crate::ids::effect_key(kind, native_key)`), so
    /// the same work always maps to the same row.
    #[serde(default)]
    pub key: String,
    /// Opaque JSON payload the worker executes. Must be a JSON object
    /// (`TYPE object` in the schema).
    #[serde(default)]
    pub payload: JsonValue,
    /// Queue position: epoch milliseconds at first insert, preserved by
    /// coalescing, so queue order never changes.
    #[serde(default)]
    pub seq: i64,
    /// Claim lease generation; bumped on every claim, so a slow previous
    /// worker cannot overwrite the row after a re-claim.
    #[serde(default)]
    pub generation: i64,
    /// Completed execution attempts (failure counter; `Later` never advances
    /// it and a success never resets it).
    #[serde(default)]
    pub attempts: u32,
    /// Consecutive failures without an intervening success (health signal;
    /// reset by a successful completion).
    #[serde(default)]
    pub consecutive_failures: u32,
    /// Earliest time the row may be claimed again, in epoch milliseconds.
    #[serde(default)]
    pub due: i64,
    /// Current queue state.
    #[serde(default)]
    pub state: EffectState,
    /// Last failure message, if any. Skipped when absent: the SCHEMAFULL
    /// column is `option<string>`, and SurrealDB rejects an explicit JSON
    /// `null` for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// What an [`Effects::enqueue`] call did to the queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EnqueueOutcome {
    /// `true` when an existing pending row was coalesced (payload replaced,
    /// due reset) instead of inserted.
    pub coalesced: bool,
    /// The queue position of the row (preserved on coalescing).
    pub seq: i64,
}

/// Whether a row in `state` may be coalesced onto by a re-enqueue: only
/// `pending` rows. A `running` row keeps its worker's lease (the payload it
/// already read must not change under it), and a `done` row stays done — a
/// late duplicate write of already-completed work must not resurrect it.
pub fn coalesce_decision(state: EffectState) -> bool {
    state == EffectState::Pending
}

/// Whether a kind with this highest consecutive-failure count reports as
/// unhealthy on the overview.
pub fn kind_is_unhealthy(max_consecutive_failures: u32) -> bool {
    max_consecutive_failures >= EFFECT_UNHEALTHY_FAILURES
}

/// Pick the claimable head of an ordered kind.
///
/// `pending_rows_seq_order` MUST be the kind's pending rows ordered by `seq`
/// (`DurableStore::select_pending_effects` orders by `seq ASC, key ASC`, and
/// ordered-claim callers limit to 1 row), so the first row — if any — is the
/// kind's minimum pending `seq`. The head is claimable only when
/// `head.due <= now`; otherwise nothing is returned, which is exactly the
/// ordered-claim rule: later rows are never considered, so a not-yet-due
/// (backing-off) head blocks the whole kind and no follower ever skips it.
///
/// Between this read and the store's guarded claim the head may change (a
/// concurrent worker claims it, or it coalesces/completes); the conditional
/// claim re-validates `state`/`generation`/`due` and reports no row then,
/// which the caller surfaces as an empty claim for this pass cycle.
pub fn ordered_claim_head<'a>(
    pending_rows_seq_order: &'a [EffectRow],
    now: i64,
) -> Option<&'a EffectRow> {
    let head = pending_rows_seq_order.first()?;
    if head.due <= now {
        Some(head)
    } else {
        None
    }
}

/// Per-kind health snapshot for the overview surface.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EffectKindHealth {
    /// The effect kind.
    #[serde(default)]
    pub kind: String,
    /// Rows waiting to be claimed.
    #[serde(default)]
    pub pending: u64,
    /// Rows currently claimed by workers.
    #[serde(default)]
    pub running: u64,
    /// Pending rows whose `due` has passed `now` (queue is backing off).
    #[serde(default)]
    pub overdue: u64,
    /// Highest consecutive-failure count on any non-done row of the kind.
    #[serde(default)]
    pub max_consecutive_failures: u32,
    /// Set once the kind reached [`EFFECT_UNHEALTHY_FAILURES`] consecutive
    /// failures on some row.
    #[serde(default)]
    pub unhealthy: bool,
}

/// Handle on the durable effect queue. Cheap to clone.
#[derive(Clone)]
pub struct Effects {
    store: DurableStore,
}

impl Effects {
    /// Build an effect queue on the shared durable store.
    pub fn new(store: DurableStore) -> Self {
        Self { store }
    }

    /// The underlying store (for schema wiring and composition, e.g. the
    /// outbox).
    pub fn store(&self) -> &DurableStore {
        &self.store
    }

    /// Whether `kind` processes strictly in queue order (see
    /// [`ORDERED_KINDS`]).
    pub fn is_ordered(&self, kind: &str) -> bool {
        ORDERED_KINDS.contains(&kind)
    }

    /// Enqueue work: insert a fresh row keyed by the deterministic `key`, or
    /// — if one already exists for this kind — coalesce onto it while it is
    /// pending (replace the payload, make it due immediately, preserve the
    /// queue position). A row queued for a *different* kind under the same
    /// key is rejected: keys are content hashes of `(kind, native_key)` and a
    /// collision would silently merge unrelated work.
    ///
    /// `payload` must be a JSON object.
    pub async fn enqueue(
        &self,
        kind: &str,
        key: &str,
        payload: JsonValue,
    ) -> DurableResult<EnqueueOutcome> {
        let now = epoch_ms_now();
        if let Some(existing) = self.store.get_effect(key).await? {
            return self.coalesce(kind, existing, payload, now).await;
        }

        let row = EffectRow {
            kind: kind.to_string(),
            key: key.to_string(),
            payload,
            seq: now,
            generation: 0,
            attempts: 0,
            consecutive_failures: 0,
            due: now,
            state: EffectState::Pending,
            error: None,
        };
        match self.store.insert_effect(&row).await {
            Ok(()) => Ok(EnqueueOutcome {
                coalesced: false,
                seq: row.seq,
            }),
            Err(insert_error) => {
                // A concurrent writer inserted the same deterministic key
                // between our read and our insert; coalesce onto the winner.
                // If the row really is missing, the insert failed for its own
                // reasons (schema rejection, ...) — surface that error instead
                // of reporting the race-path message and hiding the truth.
                match self.store.get_effect(key).await {
                    Ok(Some(existing)) => {
                        // `payload` moved into `row` above; the coalesced
                        // winner keeps the caller's payload either way.
                        self.coalesce(kind, existing, row.payload, now).await
                    }
                    Ok(None) => Err(format!(
                        "effect insert for key {key} failed and the row is missing: {insert_error}"
                    )),
                    Err(read_error) => Err(format!(
                        "effect insert for key {key} failed ({insert_error}) and the read-back failed too: {read_error}"
                    )),
                }
            }
        }
    }

    /// Coalesce onto an existing row (see [`coalesce_decision`]) or report the
    /// row's unchanged position.
    async fn coalesce(
        &self,
        kind: &str,
        existing: EffectRow,
        payload: JsonValue,
        now: i64,
    ) -> DurableResult<EnqueueOutcome> {
        if existing.kind != kind {
            return Err(format!(
                "effect key {} is already queued for kind {}, not {kind}",
                existing.key, existing.kind
            ));
        }
        let seq = existing.seq;
        let coalesced = coalesce_decision(existing.state)
            && self
                .store
                .coalesce_effect(&existing.key, &payload, now)
                .await?;
        Ok(EnqueueOutcome { coalesced, seq })
    }

    /// Atomically claim due effects of one kind, oldest queue position first.
    ///
    /// Claimed rows come back as `running` with a fresh `generation` lease:
    /// the caller must pass that generation to [`Effects::complete`] or
    /// [`Effects::fail`], and a worker that dawdles past a re-claim loses its
    /// write (at-most-once execution, at-least-once delivery of the *work*).
    ///
    /// For ordered kinds ([`ORDERED_KINDS`]) at most one row — the kind's
    /// head — is ever claimed per call, and only while the head is due; see
    /// [`ordered_claim_head`].
    pub async fn claim(&self, kind: &str, limit: usize, now: i64) -> DurableResult<Vec<EffectRow>> {
        if self.is_ordered(kind) {
            // Single-flight: only the kind's head is claimable. The head scan
            // looks at the oldest row that has not cleared (pending **or**
            // running): a running head holds its kind back just like a
            // backing-off one, because a follower claimed while the head is in
            // flight could run before a head that later fails back into the
            // queue — that would break strict `seq` order.
            let candidates = match self.store.select_oldest_open_effect(kind).await? {
                Some(row) if row.state == EffectState::Pending => vec![row],
                // A running head (or, vacuously, no open row) claims nothing.
                _ => Vec::new(),
            };
            let head = match ordered_claim_head(&candidates, now) {
                Some(head) => head.clone(),
                None => return Ok(Vec::new()),
            };
            match self
                .store
                .claim_effect(&head.key, head.generation, now)
                .await?
            {
                Some(row) => Ok(vec![row]),
                None => Ok(Vec::new()),
            }
        } else {
            let candidates = self
                .store
                .select_pending_effects(kind, limit, Some(now))
                .await?;
            let mut claimed = Vec::with_capacity(candidates.len());
            for candidate in candidates {
                if let Some(row) = self
                    .store
                    .claim_effect(&candidate.key, candidate.generation, now)
                    .await?
                {
                    claimed.push(row);
                }
            }
            Ok(claimed)
        }
    }

    /// Mark a claimed effect successfully done under its lease generation.
    /// Returns `true` when this worker still owned the row; `false` means the
    /// generation was stale (the row was re-claimed or finished elsewhere)
    /// and the write was rejected.
    pub async fn complete(&self, key: &str, generation: i64) -> DurableResult<bool> {
        self.store.complete_effect(key, generation).await
    }

    /// Report the outcome of an attempt.
    ///
    /// * [`EffectError::Retry`] counts the failure: `attempts += 1`,
    ///   `consecutive_failures += 1`, and the row comes back due at
    ///   `now + backoff.delay_ms(attempts)`.
    /// * [`EffectError::Later`] defers the row to `now + retry_ms` without
    ///   counting a failure.
    ///
    /// Returns `true` when this worker's generation still owned the row and
    /// the write landed.
    pub async fn fail(
        &self,
        key: &str,
        generation: i64,
        error: &EffectError,
        now: i64,
        backoff: Backoff,
    ) -> DurableResult<bool> {
        match error {
            EffectError::Later(retry_ms) => {
                let due = now.saturating_add((*retry_ms).max(1));
                self.store.defer_effect(key, generation, due).await
            }
            EffectError::Retry(message) => {
                // Read-modify-write is safe under the lease: while the row is
                // `running` under this generation no other writer can move it
                // (claims and coalescing are guarded on `state = 'pending'`),
                // and a stale generation is rejected by the conditional write.
                let current = self
                    .store
                    .get_effect(key)
                    .await?
                    .ok_or_else(|| format!("failed effect {key} is missing"))?;
                if current.generation != generation || current.state != EffectState::Running {
                    return Ok(false);
                }
                let attempts = current.attempts.saturating_add(1);
                let consecutive_failures = current.consecutive_failures.saturating_add(1);
                let due = now.saturating_add(backoff.delay_ms(attempts));
                self.store
                    .fail_effect(
                        key,
                        generation,
                        attempts,
                        consecutive_failures,
                        message,
                        due,
                    )
                    .await
            }
        }
    }

    /// Per-kind health snapshot. A kind reports `unhealthy` once any of its
    /// rows reached [`EFFECT_UNHEALTHY_FAILURES`] consecutive failures;
    /// `overdue` counts pending rows whose backoff window has already passed
    /// `now` (a queue that cannot make progress).
    pub async fn health(&self, now: i64) -> DurableResult<Vec<EffectKindHealth>> {
        let samples: Vec<EffectHealthSample> = self.store.select_effect_health_samples().await?;
        let mut by_kind: HashMap<String, EffectKindHealth> = HashMap::new();
        for sample in samples {
            let entry = by_kind
                .entry(sample.kind.clone())
                .or_insert_with(|| EffectKindHealth {
                    kind: sample.kind.clone(),
                    pending: 0,
                    running: 0,
                    overdue: 0,
                    max_consecutive_failures: 0,
                    unhealthy: false,
                });
            match sample.state.as_str() {
                "pending" => {
                    entry.pending += 1;
                    if sample.due <= now {
                        entry.overdue += 1;
                    }
                }
                "running" => entry.running += 1,
                _ => {}
            }
            entry.max_consecutive_failures = entry
                .max_consecutive_failures
                .max(sample.consecutive_failures);
        }
        let mut health: Vec<EffectKindHealth> = by_kind
            .into_values()
            .map(|mut entry| {
                entry.unhealthy = kind_is_unhealthy(entry.max_consecutive_failures);
                entry
            })
            .collect();
        health.sort_by(|a, b| a.kind.cmp(&b.kind));
        Ok(health)
    }
}

/// The crate's clock, in the spine's epoch-millisecond convention.
fn epoch_ms_now() -> i64 {
    Utc::now().timestamp_millis()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use phoenix_storage_surrealdb::SurrealEngine;
    use serde_json::json;
    use std::sync::Arc;

    fn now_ms() -> i64 {
        Utc::now().timestamp_millis()
    }

    async fn test_effects() -> Effects {
        let engine = Arc::new(
            SurrealEngine::open_in_memory()
                .await
                .expect("in-memory surreal open failed"),
        );
        let store = DurableStore::new(engine);
        store.apply_schema().await.expect("schema apply failed");
        Effects::new(store)
    }

    // ------------------------------------------------------------------
    // Pure logic (no database)
    // ------------------------------------------------------------------

    #[test]
    fn backoff_is_exponential_and_capped() {
        let backoff = DEFAULT_BACKOFF;
        assert_eq!(backoff.delay_ms(1), 4_000, "2_000 * 2^1");
        assert_eq!(backoff.delay_ms(2), 8_000);
        assert_eq!(backoff.delay_ms(3), 16_000);
        assert_eq!(backoff.delay_ms(4), 32_000);
        assert_eq!(
            backoff.delay_ms(5),
            60_000,
            "2_000 * 2^5 = 64_000 caps at 60_000"
        );
        assert_eq!(backoff.delay_ms(31), 60_000);
        assert_eq!(backoff.delay_ms(1_000), 60_000);
    }

    #[test]
    fn coalescing_is_decided_by_state() {
        assert!(coalesce_decision(EffectState::Pending));
        assert!(
            !coalesce_decision(EffectState::Running),
            "a running row keeps its worker's lease"
        );
        assert!(
            !coalesce_decision(EffectState::Done),
            "done work is never resurrected"
        );
    }

    #[test]
    fn health_threshold_is_three_consecutive_failures() {
        assert!(!kind_is_unhealthy(0));
        assert!(!kind_is_unhealthy(1));
        assert!(!kind_is_unhealthy(2));
        assert!(
            kind_is_unhealthy(3),
            "a kind reports unhealthy after 3 consecutive failures"
        );
        assert!(kind_is_unhealthy(4));
    }

    #[test]
    fn ordered_claim_only_takes_a_due_head() {
        let row = |key: &str, due: i64| EffectRow {
            kind: "reply".into(),
            key: key.into(),
            payload: json!({}),
            seq: 100 + due, // distinct seqs; ordering comes from the query
            generation: 0,
            attempts: 0,
            consecutive_failures: 0,
            due,
            state: EffectState::Pending,
            error: None,
        };
        let candidates = [row("head", 500), row("follower", 600)];

        // The head is due: it is claimable, and it is the only candidate ever
        // returned (followers are never considered).
        assert_eq!(
            ordered_claim_head(&candidates, 500).map(|r| r.key.as_str()),
            Some("head")
        );

        // The head is NOT yet due: nothing is claimable, even though the
        // follower is due — a backing-off head holds back its kind.
        assert!(ordered_claim_head(&candidates, 499).is_none());

        // No rows at all: nothing to claim.
        assert!(ordered_claim_head(&[], 500).is_none());
    }

    #[tokio::test]
    async fn ordered_kinds_registry() {
        let effects = Effects::new(DurableStore::new(Arc::new(
            SurrealEngine::open_in_memory().await.expect("open"),
        )));
        for kind in ORDERED_KINDS {
            assert!(effects.is_ordered(kind));
        }
        assert!(!effects.is_ordered("poll"));
    }

    // ------------------------------------------------------------------
    // Database path (in-memory SurrealDB engine)
    // ------------------------------------------------------------------

    #[tokio::test]
    async fn enqueue_coalesces_onto_pending_rows_preserving_seq() {
        let effects = test_effects().await;

        let first = effects
            .enqueue("notice", "issue:42", json!({ "text": "v1" }))
            .await
            .expect("first enqueue");
        assert!(!first.coalesced);

        let second = effects
            .enqueue("notice", "issue:42", json!({ "text": "v2" }))
            .await
            .expect("second enqueue");
        assert!(second.coalesced, "same (kind, key) must coalesce");
        assert_eq!(
            second.seq, first.seq,
            "coalescing must preserve queue position"
        );

        let row = effects
            .store()
            .get_effect("issue:42")
            .await
            .expect("get effect")
            .expect("row must exist");
        assert_eq!(
            row.payload,
            json!({ "text": "v2" }),
            "payload must be replaced"
        );
        assert_eq!(row.state, EffectState::Pending);
        assert_eq!(row.attempts, 0);
    }

    #[tokio::test]
    async fn enqueue_rejects_a_key_owned_by_another_kind() {
        let effects = test_effects().await;
        effects
            .enqueue("notice", "shared", json!({}))
            .await
            .unwrap();
        let error = effects
            .enqueue("reply", "shared", json!({}))
            .await
            .expect_err("a key queued for another kind must be rejected");
        assert!(
            error.contains("kind"),
            "error should name the kind clash: {error}"
        );
    }

    #[tokio::test]
    async fn claim_is_atomic_and_at_most_once() {
        let effects = test_effects().await;
        effects.enqueue("poll", "a", json!({})).await.unwrap();
        effects.enqueue("poll", "b", json!({})).await.unwrap();
        // Claim with a clock at or after the enqueues: `due` is set to the
        // enqueue-time clock, so claiming uses a now captured after them.
        let now = now_ms();

        let claimed = effects.claim("poll", 10, now).await.unwrap();
        assert_eq!(claimed.len(), 2);
        assert!(claimed.iter().all(|row| row.state == EffectState::Running));
        assert!(
            claimed.iter().all(|row| row.generation == 1),
            "claim bumps generation"
        );

        // Nothing is pending anymore: a second claimer gets nothing.
        let again = effects.claim("poll", 10, now_ms()).await.unwrap();
        assert!(again.is_empty(), "claims must be at-most-once");

        // Claims are per kind.
        assert!(effects
            .claim("notice", 10, now_ms())
            .await
            .unwrap()
            .is_empty());
    }

    #[tokio::test]
    async fn stale_generation_cannot_overwrite_a_reclaimed_row() {
        let effects = test_effects().await;
        effects
            .enqueue("launch", "ticket:9", json!({}))
            .await
            .unwrap();
        let first = effects
            .claim("launch", 1, now_ms())
            .await
            .unwrap()
            .remove(0);

        // A stale generation (as a slow worker would hold after a re-claim)
        // must be rejected by complete and fail alike.
        assert!(!effects
            .complete(&first.key, first.generation + 5)
            .await
            .unwrap());
        assert!(!effects
            .fail(
                &first.key,
                first.generation + 5,
                &EffectError::Retry("stale".into()),
                now_ms(),
                DEFAULT_BACKOFF
            )
            .await
            .unwrap());
        let stored = effects
            .store()
            .get_effect(&first.key)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            stored.state,
            EffectState::Running,
            "stale writes must not land"
        );

        // The rightful owner still succeeds.
        assert!(effects
            .complete(&first.key, first.generation)
            .await
            .unwrap());
        let done = effects
            .store()
            .get_effect(&first.key)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(done.state, EffectState::Done);
        assert_eq!(
            done.consecutive_failures, 0,
            "success resets the failure streak"
        );
    }

    #[tokio::test]
    async fn fail_backs_off_and_later_defers_without_attempts() {
        let effects = test_effects().await;
        effects.enqueue("reply", "msg:1", json!({})).await.unwrap();
        let row = effects.claim("reply", 1, now_ms()).await.unwrap().remove(0);

        let now = now_ms();
        assert!(effects
            .fail(
                &row.key,
                row.generation,
                &EffectError::Retry("boom".into()),
                now,
                DEFAULT_BACKOFF
            )
            .await
            .unwrap());
        let failed = effects.store().get_effect(&row.key).await.unwrap().unwrap();
        assert_eq!(failed.attempts, 1);
        assert_eq!(failed.consecutive_failures, 1);
        assert_eq!(failed.state, EffectState::Pending);
        assert_eq!(
            failed.due,
            now + DEFAULT_BACKOFF.delay_ms(1),
            "due follows the backoff schedule"
        );

        // Re-claim after the backoff window and defer with the Later marker.
        let row = effects
            .claim("reply", 1, failed.due)
            .await
            .unwrap()
            .remove(0);
        assert!(effects
            .fail(
                &row.key,
                row.generation,
                &EffectError::Later(120_000),
                now,
                DEFAULT_BACKOFF
            )
            .await
            .unwrap());
        let deferred = effects.store().get_effect(&row.key).await.unwrap().unwrap();
        assert_eq!(deferred.attempts, 1, "Later must not count a failure");
        assert_eq!(deferred.consecutive_failures, 1, "Later is not a failure");
        assert_eq!(
            deferred.due,
            now + 120_000,
            "Later defers by the requested window"
        );
    }

    #[tokio::test]
    async fn ordered_kind_holds_back_later_rows_until_head_clears() {
        let effects = test_effects().await;
        effects.enqueue("reply", "a", json!({})).await.unwrap();
        effects.enqueue("reply", "b", json!({})).await.unwrap();
        let now = now_ms();

        // Only the head of an ordered kind is claimable, even with a large limit.
        let head = effects.claim("reply", 10, now).await.unwrap();
        assert_eq!(head.len(), 1, "ordered kinds are single-flight");
        assert_eq!(head[0].key, "a", "oldest seq first");

        // The running head still blocks the follower.
        assert!(effects.claim("reply", 10, now).await.unwrap().is_empty());

        // A failed (backing-off) head holds the whole kind back.
        effects
            .fail(
                &head[0].key,
                head[0].generation,
                &EffectError::Retry("x".into()),
                now,
                DEFAULT_BACKOFF,
            )
            .await
            .unwrap();
        assert!(
            effects.claim("reply", 10, now).await.unwrap().is_empty(),
            "a not-yet-due head must block its kind: no follower may skip it"
        );

        // Once the head clears, the follower becomes the claimable head.
        let retried = effects
            .claim("reply", 10, now + DEFAULT_BACKOFF.delay_ms(1))
            .await
            .unwrap();
        assert_eq!(retried.len(), 1);
        assert_eq!(retried[0].key, "a");
        effects
            .complete(&retried[0].key, retried[0].generation)
            .await
            .unwrap();
        let follower = effects.claim("reply", 10, now).await.unwrap();
        assert_eq!(follower.len(), 1);
        assert_eq!(follower[0].key, "b");
    }

    #[tokio::test]
    async fn health_reports_unhealthy_after_three_consecutive_failures() {
        let effects = test_effects().await;
        effects.enqueue("notice", "n:1", json!({})).await.unwrap();
        let mut now = now_ms();

        for round in 1..=3u32 {
            let claimed = effects.claim("notice", 10, now).await.unwrap();
            assert_eq!(claimed.len(), 1, "round {round} must re-claim the row");
            effects
                .fail(
                    &claimed[0].key,
                    claimed[0].generation,
                    &EffectError::Retry(format!("failure {round}")),
                    now,
                    DEFAULT_BACKOFF,
                )
                .await
                .unwrap();
            // Advance past the backoff window before the next round.
            now += DEFAULT_BACKOFF.delay_ms(round) + 1;
        }

        let health = effects.health(now).await.unwrap();
        let notice = health
            .iter()
            .find(|h| h.kind == "notice")
            .expect("kind health");
        assert_eq!(notice.max_consecutive_failures, 3);
        assert!(
            notice.unhealthy,
            "a kind reports unhealthy after 3 consecutive failures"
        );
        assert_eq!(notice.pending, 1);
        assert_eq!(notice.running, 0);
        assert_eq!(
            notice.overdue, 1,
            "the test clock sits just past the row's backoff window"
        );
    }

    #[tokio::test]
    async fn two_failures_do_not_report_unhealthy() {
        let effects = test_effects().await;
        effects.enqueue("notice", "n:1", json!({})).await.unwrap();
        let mut now = now_ms();

        for round in 1..=2u32 {
            let claimed = effects.claim("notice", 10, now).await.unwrap();
            effects
                .fail(
                    &claimed[0].key,
                    claimed[0].generation,
                    &EffectError::Retry("transient".into()),
                    now,
                    DEFAULT_BACKOFF,
                )
                .await
                .unwrap();
            now += DEFAULT_BACKOFF.delay_ms(round) + 1;
        }

        let health = effects.health(now).await.unwrap();
        let notice = health
            .iter()
            .find(|h| h.kind == "notice")
            .expect("kind health");
        assert_eq!(notice.max_consecutive_failures, 2);
        assert!(!notice.unhealthy, "unhealthy only after the third failure");
    }
}
