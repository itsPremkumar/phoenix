use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::Value as JsonValue;
use std::collections::HashMap;

use crate::durable_store::{DurableResult, DurableStore, EffectHealthSample};

pub const EFFECT_UNHEALTHY_FAILURES: u32 = 3;

/// After this many consecutive retry failures an effect is dead-lettered
/// instead of being retried on every pass forever.
pub const EFFECT_DEAD_LETTER_FAILURES: u32 = 10;

pub const ORDERED_KINDS: &[&str] = &["relay", "notice", "reply"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EffectState {
    Pending,
    Running,
    Done,
    /// Terminal failure: retained for diagnosis but never claimed again.
    Dead,
}

impl Default for EffectState {
    fn default() -> Self {
        Self::Pending
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EffectError {
    Retry(String),
    Later(i64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Backoff {
    pub base_ms: i64,
    pub cap_ms: i64,
}

pub const DEFAULT_BACKOFF: Backoff = Backoff {
    base_ms: 2_000,
    cap_ms: 60_000,
};

impl Backoff {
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EffectRow {
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub payload: JsonValue,
    #[serde(default)]
    pub seq: i64,
    #[serde(default)]
    pub generation: i64,
    #[serde(default)]
    pub attempts: u32,
    #[serde(default)]
    pub consecutive_failures: u32,
    #[serde(default)]
    pub due: i64,
    #[serde(default)]
    pub state: EffectState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EnqueueOutcome {
    pub coalesced: bool,
    pub seq: i64,
}

pub fn coalesce_decision(state: EffectState) -> bool {
    state == EffectState::Pending
}

pub fn kind_is_unhealthy(max_consecutive_failures: u32) -> bool {
    max_consecutive_failures >= EFFECT_UNHEALTHY_FAILURES
}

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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EffectKindHealth {
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub pending: u64,
    #[serde(default)]
    pub running: u64,
    #[serde(default)]
    pub overdue: u64,
    #[serde(default)]
    pub max_consecutive_failures: u32,
    #[serde(default)]
    pub unhealthy: bool,
}

#[derive(Clone)]
pub struct Effects {
    store: DurableStore,
}

impl Effects {
    pub fn new(store: DurableStore) -> Self {
        Self { store }
    }

    pub fn store(&self) -> &DurableStore {
        &self.store
    }

    pub fn is_ordered(&self, kind: &str) -> bool {
        ORDERED_KINDS.contains(&kind)
    }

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
                match self.store.get_effect(key).await {
                    Ok(Some(existing)) => {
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

    pub async fn claim(&self, kind: &str, limit: usize, now: i64) -> DurableResult<Vec<EffectRow>> {
        if self.is_ordered(kind) {
            let candidates = match self.store.select_oldest_open_effect(kind).await? {
                Some(row) if row.state == EffectState::Pending => vec![row],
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

    pub async fn complete(&self, key: &str, generation: i64) -> DurableResult<bool> {
        self.store.complete_effect(key, generation).await
    }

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
                if consecutive_failures >= EFFECT_DEAD_LETTER_FAILURES {
                    tracing::warn!(
                        key,
                        generation,
                        consecutive_failures,
                        error = %message,
                        "effect dead-lettered after repeated failures"
                    );
                    return self
                        .store
                        .dead_effect(key, generation, message)
                        .await;
                }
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

    pub async fn health(&self, now: i64) -> DurableResult<Vec<EffectKindHealth>> {
        let samples: Vec<EffectHealthSample> = self.store.select_effect_health_samples().await?;
        let mut by_kind: HashMap<String, EffectKindHealth> = HashMap::new();
        for sample in samples {
            // Dead/done rows are terminal and retained for diagnosis. Their
            // failure streak is historical, not a live problem; counting it
            // marked a kind unhealthy forever after a single dead-letter.
            if sample.state != "pending" && sample.state != "running" {
                continue;
            }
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
            seq: 100 + due,
            generation: 0,
            attempts: 0,
            consecutive_failures: 0,
            due,
            state: EffectState::Pending,
            error: None,
        };
        let candidates = [row("head", 500), row("follower", 600)];

        assert_eq!(
            ordered_claim_head(&candidates, 500).map(|r| r.key.as_str()),
            Some("head")
        );

        assert!(ordered_claim_head(&candidates, 499).is_none());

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
        let now = now_ms();

        let claimed = effects.claim("poll", 10, now).await.unwrap();
        assert_eq!(claimed.len(), 2);
        assert!(claimed.iter().all(|row| row.state == EffectState::Running));
        assert!(
            claimed.iter().all(|row| row.generation == 1),
            "claim bumps generation"
        );

        let again = effects.claim("poll", 10, now_ms()).await.unwrap();
        assert!(again.is_empty(), "claims must be at-most-once");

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
    async fn a_bounded_failure_streak_dead_letters_an_effect() {
        let effects = test_effects().await;
        effects
            .enqueue("delivery", "msg:dead", json!({}))
            .await
            .unwrap();
        let mut now = now_ms();
        let mut key = String::new();
        for _ in 0..EFFECT_DEAD_LETTER_FAILURES {
            let row = effects
                .claim("delivery", 1, now)
                .await
                .unwrap()
                .remove(0);
            key = row.key.clone();
            now = now.saturating_add(DEFAULT_BACKOFF.delay_ms(row.attempts + 1));
            assert!(effects
                .fail(
                    &row.key,
                    row.generation,
                    &EffectError::Retry("permanent failure".into()),
                    now,
                    DEFAULT_BACKOFF
                )
                .await
                .unwrap());
        }
        let stored = effects.store().get_effect(&key).await.unwrap().unwrap();
        assert_eq!(stored.state, EffectState::Dead);
        assert_eq!(stored.consecutive_failures, EFFECT_DEAD_LETTER_FAILURES);
        assert!(effects
            .claim("delivery", 1, now + 86_400_000)
            .await
            .unwrap()
            .is_empty());
    }

    #[tokio::test]
    async fn ordered_kind_holds_back_later_rows_until_head_clears() {
        let effects = test_effects().await;
        effects.enqueue("reply", "a", json!({})).await.unwrap();
        effects.enqueue("reply", "b", json!({})).await.unwrap();
        let now = now_ms();

        let head = effects.claim("reply", 10, now).await.unwrap();
        assert_eq!(head.len(), 1, "ordered kinds are single-flight");
        assert_eq!(head[0].key, "a", "oldest seq first");

        assert!(effects.claim("reply", 10, now).await.unwrap().is_empty());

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

    #[tokio::test]
    async fn a_dead_lettered_effect_does_not_poison_live_health() {
        let effects = test_effects().await;
        effects
            .enqueue("delivery", "msg:dead", json!({}))
            .await
            .unwrap();
        let mut now = now_ms();
        for _ in 0..EFFECT_DEAD_LETTER_FAILURES {
            let row = effects
                .claim("delivery", 1, now)
                .await
                .unwrap()
                .remove(0);
            now = now.saturating_add(DEFAULT_BACKOFF.delay_ms(row.attempts + 1));
            effects
                .fail(
                    &row.key,
                    row.generation,
                    &EffectError::Retry("permanent".into()),
                    now,
                    DEFAULT_BACKOFF,
                )
                .await
                .unwrap();
        }
        let stored = effects
            .store()
            .get_effect("msg:dead")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(stored.state, EffectState::Dead);
        let health = effects.health(now).await.unwrap();
        assert!(
            health.iter().all(|kind| !kind.unhealthy),
            "a terminal dead-letter row is not a live health failure"
        );
    }
}
