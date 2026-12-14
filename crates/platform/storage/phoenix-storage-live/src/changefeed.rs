use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use serde_json::Value as Json;
use surrealdb::types::{Datetime, SurrealValue, Value};

use crate::engine::{record_id, value, SurrealEngine};
use crate::error::{SurrealError, SurrealResult};

/// Consecutive handler failures after which one versionstamp is quarantined and
/// the cursor moves past it. Small on purpose: a deterministic handler failure
/// must not block every later change, and three attempts still give a
/// transient-looking failure room to recover. Transient failures (connection,
/// health, write conflict) never count towards it.
pub const DEFAULT_POISON_ATTEMPTS: u32 = 3;

/// Upper bound of quarantined payloads kept in memory by one pipeline. The
/// payload of a quarantined versionstamp is kept for inspection, not replayed;
/// evicting the oldest is reported in the error event rather than silently
/// growing without bound.
pub const MAX_QUARANTINED_BATCHES: usize = 32;

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct ChangefeedCursor {
    pub consumer_id: String,
    pub table_name: String,
    pub last_versionstamp: u64,
    pub updated_at: Datetime,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChangefeedBatch {
    pub versionstamp: u64,
    pub changes: Vec<Json>,
}

/// One versionstamp whose handler kept failing, kept for inspection with the
/// exact payload that could not be applied. It is in-memory only: a durable
/// quarantine needs a migration-ledger table (see the F04 report).
#[derive(Debug, Clone)]
pub struct PoisonedBatch {
    pub consumer_id: String,
    pub table_name: String,
    pub versionstamp: u64,
    pub attempts: u32,
    pub batches: Vec<ChangefeedBatch>,
}

/// What one [`ChangefeedPipeline::poll_and_advance`] did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PollOutcome {
    /// Changefeed entries consumed: handled, or skipped after quarantine.
    pub processed: usize,
    /// The versionstamp skipped in this poll because its handler failed
    /// repeatedly. Its payload is retained in the pipeline quarantine.
    pub quarantined: Option<u64>,
}

#[derive(Default)]
struct PoisonState {
    attempts: BTreeMap<(String, String, u64), u32>,
    quarantine: VecDeque<PoisonedBatch>,
    evicted: u64,
}

#[derive(Clone)]
pub struct ChangefeedPipeline {
    engine: SurrealEngine,
    poison_attempts: u32,
    poison: Arc<Mutex<PoisonState>>,
}

impl ChangefeedPipeline {
    pub fn new(engine: SurrealEngine) -> Self {
        Self {
            engine,
            poison_attempts: DEFAULT_POISON_ATTEMPTS,
            poison: Arc::new(Mutex::new(PoisonState::default())),
        }
    }

    /// Override how many consecutive deterministic handler failures quarantine
    /// one versionstamp. Zero is clamped to one: a poison entry is always
    /// attempted at least once.
    pub fn with_poison_attempts(mut self, attempts: u32) -> Self {
        self.poison_attempts = attempts.max(1);
        self
    }

    pub async fn get_cursor(&self, consumer_id: &str, table_name: &str) -> SurrealResult<u64> {
        let rows: Vec<ChangefeedCursor> = self
            .engine
            .query_with(
                "SELECT consumer_id, table_name, last_versionstamp, updated_at \
                 FROM changefeed_cursor \
                 WHERE consumer_id = $consumer AND table_name = $table LIMIT 1;",
                vec![
                    ("consumer", value(consumer_id.to_string())),
                    ("table", value(table_name.to_string())),
                ],
            )
            .await?;
        Ok(rows.first().map(|r| r.last_versionstamp).unwrap_or(0))
    }

    /// Move the cursor forward, never backward.
    ///
    /// The write is a single guarded `UPSERT`: the `WHERE last_versionstamp <
    /// $vs` predicate makes a late writer holding an older versionstamp a
    /// no-op instead of a regression (two consumers, or a restarted consumer
    /// racing the old one). A missing row is created with the new value, so
    /// the first advance of a consumer needs no separate insert.
    pub async fn advance_cursor(
        &self,
        consumer_id: &str,
        table_name: &str,
        versionstamp: u64,
    ) -> SurrealResult<()> {
        if versionstamp == 0 {
            // 0 is the implicit "nothing consumed" cursor; writing it cannot
            // advance anything and a fresh row would read back as 0 anyway.
            return Ok(());
        }
        let vs = i64::try_from(versionstamp).map_err(|_| {
            SurrealError::Query(format!(
                "versionstamp {versionstamp} does not fit the integer cursor column"
            ))
        })?;
        let key = format!("{consumer_id}::{table_name}");
        let id = record_id("changefeed_cursor", key);
        self.engine
            .execute_with(
                "UPSERT $id SET \
                    consumer_id = $consumer, \
                    table_name = $table, \
                    last_versionstamp = $vs, \
                    updated_at = time::now() \
                 WHERE last_versionstamp < $vs;",
                vec![
                    ("id", value(id)),
                    ("consumer", value(consumer_id.to_string())),
                    ("table", value(table_name.to_string())),
                    ("vs", value(vs)),
                ],
            )
            .await
    }

    /// Read the changefeed entries at or after `since_versionstamp`.
    ///
    /// `SINCE` is inclusive (pinned by `sinces_are_inclusive_...`), so callers
    /// that already processed entry `V` must pass `V + 1`. A malformed entry is
    /// a typed error: falling back to the cursor would silently re-read (or
    /// worse, skip) entries under a wrong versionstamp.
    pub async fn read_changes_since(
        &self,
        table_name: &str,
        since_versionstamp: u64,
        limit: usize,
    ) -> SurrealResult<Vec<ChangefeedBatch>> {
        let table_name = changefeed_table_identifier(table_name)?;
        let capped = limit.clamp(1, 500);
        let sql = format!(
            "SHOW CHANGES FOR TABLE {table_name} SINCE {since_versionstamp} LIMIT {capped};"
        );
        let raw: Vec<Value> = self.engine.query_with(&sql, vec![]).await?;
        raw.iter()
            .map(|entry| parse_batch(entry, table_name))
            .collect()
    }

    /// The oldest versionstamp still retained for `table_name`, or `None` when
    /// the changefeed holds no entry at all.
    pub async fn oldest_retained(&self, table_name: &str) -> SurrealResult<Option<u64>> {
        let table_name = changefeed_table_identifier(table_name)?;
        let sql = format!("SHOW CHANGES FOR TABLE {table_name} SINCE 0 LIMIT 1;");
        let raw: Vec<Value> = self.engine.query_with(&sql, vec![]).await?;
        match raw.first() {
            Some(entry) => Ok(Some(versionstamp_of(entry, table_name)?)),
            None => Ok(None),
        }
    }

    /// Fail with a typed gap error when the cursor predates the retained
    /// changefeed window. Retention has silently dropped the entries between
    /// the cursor and the oldest retained one; returning "no changes" here
    /// would make a lagging consumer look caught up forever.
    pub async fn ensure_cursor_retained(
        &self,
        table_name: &str,
        cursor: u64,
    ) -> SurrealResult<()> {
        if cursor == 0 {
            return Ok(());
        }
        match self.oldest_retained(table_name).await? {
            Some(oldest) if cursor >= oldest => Ok(()),
            Some(oldest) => Err(SurrealError::RetentionGap {
                table: table_name.to_string(),
                cursor,
                oldest_retained: Some(oldest),
            }),
            None => Err(SurrealError::RetentionGap {
                table: table_name.to_string(),
                cursor,
                oldest_retained: None,
            }),
        }
    }

    /// Read one bounded batch, run the handler, then advance the cursor.
    ///
    /// A handler failure leaves the cursor untouched so the batch is replayed;
    /// after [`DEFAULT_POISON_ATTEMPTS`] consecutive deterministic failures the
    /// versionstamp is quarantined (payload kept in memory, error-level event)
    /// and the cursor skips it, so one poison batch cannot block every later
    /// change forever. Connection, health and write-conflict failures are
    /// transient and never count towards quarantine.
    pub async fn poll_and_advance<F, Fut>(
        &self,
        consumer_id: &str,
        table_name: &str,
        limit: usize,
        handler: F,
    ) -> SurrealResult<PollOutcome>
    where
        F: FnOnce(Vec<ChangefeedBatch>) -> Fut,
        Fut: std::future::Future<Output = SurrealResult<()>>,
    {
        let cursor = self.get_cursor(consumer_id, table_name).await?;
        self.ensure_cursor_retained(table_name, cursor).await?;
        let batches = self.read_changes_since(table_name, cursor, limit).await?;
        if batches.is_empty() {
            return Ok(PollOutcome::default());
        }
        let max_vs = batches
            .iter()
            .map(|b| b.versionstamp)
            .max()
            .ok_or_else(|| SurrealError::Query("a non-empty batch has no versionstamp".into()))?;
        let next = max_vs.checked_add(1).ok_or_else(|| {
            SurrealError::Query("the changefeed versionstamp is at its maximum".into())
        })?;
        let count = batches.len();
        let key = (consumer_id.to_string(), table_name.to_string(), max_vs);
        match handler(batches.clone()).await {
            Ok(()) => {
                self.advance_cursor(consumer_id, table_name, next).await?;
                self.clear_attempt(&key);
                Ok(PollOutcome {
                    processed: count,
                    quarantined: None,
                })
            }
            Err(error) => {
                if is_transient(&error) {
                    return Err(error);
                }
                let attempts = self.record_attempt(&key);
                if attempts < self.poison_attempts {
                    return Err(error);
                }
                self.quarantine(&key, attempts, batches);
                tracing::error!(
                    consumer = %consumer_id,
                    table = %table_name,
                    versionstamp = max_vs,
                    attempts,
                    error_kind = error.kind(),
                    "changefeed batch quarantined after repeated handler failures; \
                     advancing the cursor past it (payload kept in memory)"
                );
                self.advance_cursor(consumer_id, table_name, next).await?;
                self.clear_attempt(&key);
                Ok(PollOutcome {
                    processed: count,
                    quarantined: Some(max_vs),
                })
            }
        }
    }

    /// Snapshot of the in-memory quarantine (oldest first).
    pub fn quarantined(&self) -> Vec<PoisonedBatch> {
        self.poison
            .lock()
            .map(|state| state.quarantine.iter().cloned().collect())
            .unwrap_or_default()
    }

    /// Whether a batch has been quarantined and not yet inspected: the
    /// pipeline is delivering with a hole in its history.
    pub fn is_degraded(&self) -> bool {
        self.poison
            .lock()
            .map(|state| !state.quarantine.is_empty())
            .unwrap_or(false)
    }

    /// Quarantined payloads evicted because the in-memory bound was reached.
    /// A non-zero value means the kept evidence is incomplete.
    pub fn evicted_quarantined(&self) -> u64 {
        self.poison
            .lock()
            .map(|state| state.evicted)
            .unwrap_or_default()
    }

    fn record_attempt(&self, key: &(String, String, u64)) -> u32 {
        let mut state = self
            .poison
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let attempts = state.attempts.entry(key.clone()).or_insert(0);
        *attempts = attempts.saturating_add(1);
        *attempts
    }

    fn clear_attempt(&self, key: &(String, String, u64)) {
        let mut state = self
            .poison
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.attempts.remove(key);
    }

    fn quarantine(
        &self,
        key: &(String, String, u64),
        attempts: u32,
        batches: Vec<ChangefeedBatch>,
    ) {
        let mut state = self
            .poison
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.quarantine.len() >= MAX_QUARANTINED_BATCHES {
            state.quarantine.pop_front();
            state.evicted = state.evicted.saturating_add(1);
            tracing::warn!(
                evicted = state.evicted,
                bound = MAX_QUARANTINED_BATCHES,
                "changefeed quarantine is full; the oldest kept payload was evicted"
            );
        }
        state.quarantine.push_back(PoisonedBatch {
            consumer_id: key.0.clone(),
            table_name: key.1.clone(),
            versionstamp: key.2,
            attempts,
            batches,
        });
    }
}

/// Transient failures preserve the batch and never count towards quarantine:
/// a datastore outage is not a poison payload.
fn is_transient(error: &SurrealError) -> bool {
    error.is_conflict() || matches!(error, SurrealError::Connect(_) | SurrealError::Health(_))
}

/// Tables are interpolated into `SHOW CHANGES FOR TABLE <table>`, so only a
/// plain identifier is accepted; anything else is refused instead of escaped.
fn changefeed_table_identifier(table: &str) -> SurrealResult<&str> {
    if table.is_empty()
        || table.len() > 128
        || !table
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
    {
        return Err(SurrealError::Query(format!(
            "invalid table name for SHOW CHANGES: `{table}`"
        )));
    }
    Ok(table)
}

/// One `SHOW CHANGES` entry, with the versionstamp required to be a real
/// number. A missing or malformed versionstamp is a typed error: defaulting it
/// to the cursor would replay the same entries forever under a false position.
fn parse_batch(entry: &Value, table_name: &str) -> SurrealResult<ChangefeedBatch> {
    let json = entry.clone().into_json_value();
    let versionstamp = versionstamp_of_json(&json, table_name)?;
    let changes = json
        .get("changes")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    Ok(ChangefeedBatch {
        versionstamp,
        changes,
    })
}

fn versionstamp_of(entry: &Value, table_name: &str) -> SurrealResult<u64> {
    versionstamp_of_json(&entry.clone().into_json_value(), table_name)
}

fn versionstamp_of_json(entry: &Json, table_name: &str) -> SurrealResult<u64> {
    let raw = entry.get("versionstamp").ok_or_else(|| {
        SurrealError::Query(format!(
            "changefeed entry for `{table_name}` has no versionstamp"
        ))
    })?;
    match raw {
        Json::Number(number) => number
            .as_u64()
            .or_else(|| number.as_i64().and_then(|v| u64::try_from(v).ok()))
            .ok_or_else(|| {
                SurrealError::Query(format!(
                    "changefeed entry for `{table_name}` has an invalid versionstamp: {raw}"
                ))
            }),
        Json::String(text) => text.parse::<u64>().map_err(|_| {
            SurrealError::Query(format!(
                "changefeed entry for `{table_name}` has an invalid versionstamp: `{text}`"
            ))
        }),
        other => Err(SurrealError::Query(format!(
            "changefeed entry for `{table_name}` has an invalid versionstamp: {other}"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn changefeed_cursor_and_show_changes_advance_incrementally() {
        let engine = SurrealEngine::open_isolated().await.unwrap();
        let pipeline = ChangefeedPipeline::new(engine.clone());

        engine
            .execute_with(
                "CREATE memory_item:cf1 CONTENT { record_id: 'cf1', owner_id: 'alice', scope: 'global', memory_type: 'semantic', content: 'changefeed test', created_at: time::now(), updated_at: time::now() };",
                vec![],
            )
            .await
            .unwrap();

        let outcome = pipeline
            .poll_and_advance("dreamer_v1", "memory_item", 50, |batches| async move {
                assert!(!batches.is_empty());
                Ok(())
            })
            .await
            .unwrap();
        assert!(outcome.processed >= 1);
        assert_eq!(outcome.quarantined, None);

        let cursor_after = pipeline
            .get_cursor("dreamer_v1", "memory_item")
            .await
            .unwrap();
        assert!(cursor_after >= 1);

        let processed_again = pipeline
            .poll_and_advance("dreamer_v1", "memory_item", 50, |_| async move { Ok(()) })
            .await
            .unwrap();
        assert_eq!(processed_again.processed, 0);
    }

    #[tokio::test]
    async fn sinces_are_inclusive_so_the_cursor_advances_past_the_last_processed_entry() {
        let engine = SurrealEngine::open_isolated().await.unwrap();
        let pipeline = ChangefeedPipeline::new(engine.clone());

        engine
            .execute_with(
                "CREATE memory_item:since1 CONTENT { record_id: 'since1', owner_id: 'alice', scope: 'global', memory_type: 'semantic', content: 'since test', created_at: time::now(), updated_at: time::now() };",
                vec![],
            )
            .await
            .unwrap();

        let first = pipeline
            .read_changes_since("memory_item", 0, 500)
            .await
            .unwrap();
        let versionstamp = first.last().expect("a change was written").versionstamp;

        // SINCE is inclusive: re-reading from the consumed versionstamp
        // returns that same entry again, which is exactly why the cursor
        // stores max + 1.
        let inclusive = pipeline
            .read_changes_since("memory_item", versionstamp, 500)
            .await
            .unwrap();
        assert!(
            inclusive.iter().any(|b| b.versionstamp == versionstamp),
            "SINCE must be inclusive; the cursor contract relies on it"
        );

        let past = pipeline
            .read_changes_since("memory_item", versionstamp + 1, 500)
            .await
            .unwrap();
        assert!(
            past.iter().all(|b| b.versionstamp > versionstamp),
            "SINCE max + 1 must not replay the processed entry"
        );
    }

    #[tokio::test]
    async fn a_late_lower_cursor_write_never_regresses_the_cursor() {
        let engine = SurrealEngine::open_isolated().await.unwrap();
        let pipeline = ChangefeedPipeline::new(engine);

        pipeline
            .advance_cursor("consumer", "memory_item", 10)
            .await
            .unwrap();
        // A restarted or overlapping consumer still holding an older
        // versionstamp must not move the shared cursor backward.
        pipeline
            .advance_cursor("consumer", "memory_item", 5)
            .await
            .unwrap();

        assert_eq!(
            pipeline.get_cursor("consumer", "memory_item").await.unwrap(),
            10
        );
        pipeline
            .advance_cursor("consumer", "memory_item", 11)
            .await
            .unwrap();
        assert_eq!(
            pipeline.get_cursor("consumer", "memory_item").await.unwrap(),
            11
        );
    }

    #[tokio::test]
    async fn a_poison_batch_is_quarantined_after_bounded_attempts_and_the_cursor_moves_on() {
        let engine = SurrealEngine::open_isolated().await.unwrap();
        let pipeline = ChangefeedPipeline::new(engine.clone()).with_poison_attempts(2);

        engine
            .execute_with(
                "CREATE memory_item:poison CONTENT { record_id: 'poison', owner_id: 'alice', scope: 'global', memory_type: 'semantic', content: 'poison test', created_at: time::now(), updated_at: time::now() };",
                vec![],
            )
            .await
            .unwrap();

        let failing = |_batches: Vec<ChangefeedBatch>| async {
            Err::<(), _>(SurrealError::Record("deterministic handler failure".into()))
        };

        let first = pipeline
            .poll_and_advance("poison_consumer", "memory_item", 50, failing)
            .await;
        assert!(first.is_err(), "the first attempt is reported, not hidden");
        assert_eq!(
            pipeline
                .get_cursor("poison_consumer", "memory_item")
                .await
                .unwrap(),
            0,
            "a failed handler must not advance the cursor"
        );
        assert!(!pipeline.is_degraded());

        let second = pipeline
            .poll_and_advance("poison_consumer", "memory_item", 50, failing)
            .await
            .unwrap();
        assert!(second.quarantined.is_some());
        assert!(pipeline.is_degraded());
        let quarantined = pipeline.quarantined();
        assert_eq!(quarantined.len(), 1);
        assert_eq!(quarantined[0].attempts, 2);
        assert!(
            !quarantined[0].batches.is_empty(),
            "the payload is kept with the quarantine record"
        );
        assert!(
            pipeline
                .get_cursor("poison_consumer", "memory_item")
                .await
                .unwrap()
                > 0,
            "the cursor must skip the quarantined versionstamp"
        );

        // Later entries are no longer blocked behind the poison one.
        let after = pipeline
            .poll_and_advance("poison_consumer", "memory_item", 50, |_| async { Ok(()) })
            .await
            .unwrap();
        assert_eq!(after.processed, 0);
    }

    #[tokio::test]
    async fn a_replayed_batch_is_safe_when_the_consumer_upserts_by_source_id() {
        let engine = SurrealEngine::open_isolated().await.unwrap();
        let pipeline = ChangefeedPipeline::new(engine.clone());

        engine
            .execute_with(
                "CREATE memory_item:replay CONTENT { record_id: 'replay', owner_id: 'alice', scope: 'global', memory_type: 'semantic', content: 'replay test', created_at: time::now(), updated_at: time::now() };",
                vec![],
            )
            .await
            .unwrap();

        // The effect is idempotent by source id, then the poll "crashes"
        // before the cursor write: the batch is replayed on the next poll.
        let replay = |batches: Vec<ChangefeedBatch>| {
            let engine = engine.clone();
            async move {
                for batch in &batches {
                    engine
                        .execute_with(
                            "UPSERT effect:replay SET source_versionstamp = $vs, applied = true;",
                            vec![("vs", value(batch.versionstamp as i64))],
                        )
                        .await?;
                }
                Err::<(), _>(SurrealError::Record("crash before the cursor write".into()))
            }
        };
        assert!(pipeline
            .poll_and_advance("replay_consumer", "memory_item", 50, replay)
            .await
            .is_err());
        let replay_again = |batches: Vec<ChangefeedBatch>| {
            let engine = engine.clone();
            async move {
                for batch in &batches {
                    engine
                        .execute_with(
                            "UPSERT effect:replay SET source_versionstamp = $vs, applied = true;",
                            vec![("vs", value(batch.versionstamp as i64))],
                        )
                        .await?;
                }
                Ok(())
            }
        };
        pipeline
            .poll_and_advance("replay_consumer", "memory_item", 50, replay_again)
            .await
            .unwrap();

        let effects: Vec<Json> = engine
            .query("SELECT * FROM effect;")
            .await
            .unwrap();
        assert_eq!(
            effects.len(),
            1,
            "an idempotent source-id upsert must not duplicate the effect on replay"
        );
    }

    #[tokio::test]
    async fn a_cursor_older_than_retention_is_a_typed_gap_error() {
        let engine = SurrealEngine::open_isolated().await.unwrap();
        let pipeline = ChangefeedPipeline::new(engine.clone());

        engine
            .execute_with(
                "CREATE memory_item:gap CONTENT { record_id: 'gap', owner_id: 'alice', scope: 'global', memory_type: 'semantic', content: 'gap test', created_at: time::now(), updated_at: time::now() };",
                vec![],
            )
            .await
            .unwrap();

        // A cursor below the oldest retained entry is exactly the state
        // retention leaves behind; it must never read as "caught up".
        pipeline
            .advance_cursor("gap_consumer", "memory_item", 1)
            .await
            .unwrap();
        let error = pipeline
            .poll_and_advance("gap_consumer", "memory_item", 50, |_| async { Ok(()) })
            .await
            .expect_err("a cursor older than retention must fail");
        match error {
            SurrealError::RetentionGap {
                table,
                cursor,
                oldest_retained,
            } => {
                assert_eq!(table, "memory_item");
                assert_eq!(cursor, 1);
                assert!(oldest_retained.is_some_and(|oldest| oldest > 1));
            }
            other => panic!("expected a retention-gap error, got: {other}"),
        }
    }

    #[test]
    fn malformed_versionstamps_are_errors_never_a_cursor_fallback() {
        let entry = |json: Json| versionstamp_of_json(&json, "memory_item");

        assert_eq!(
            entry(serde_json::json!({"versionstamp": 42})).unwrap(),
            42
        );
        assert_eq!(
            entry(serde_json::json!({"versionstamp": "42"})).unwrap(),
            42
        );
        for malformed in [
            serde_json::json!({}),
            serde_json::json!({"versionstamp": -1}),
            serde_json::json!({"versionstamp": "not-a-number"}),
            serde_json::json!({"versionstamp": null}),
            serde_json::json!({"versionstamp": [1]}),
        ] {
            assert!(
                entry(malformed.clone()).is_err(),
                "must reject {malformed}"
            );
        }
    }

    #[test]
    fn table_identifiers_are_validated_before_interpolation() {
        assert!(changefeed_table_identifier("memory_item").is_ok());
        for invalid in ["", "memory item", "memory; DROP TABLE x", "a-b"] {
            assert!(changefeed_table_identifier(invalid).is_err());
        }
    }
}
