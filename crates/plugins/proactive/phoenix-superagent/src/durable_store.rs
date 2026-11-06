//! Durable query runner for the superagent durability spine (plan §5.C C1/C2).
//!
//! This is the **only** module in `phoenix-superagent` that contains SurrealQL:
//! every statement the durable effect queue ([`crate::effects`]) and the
//! durable outbox ([`crate::receipts`]) run lives here, mirroring how
//! [`crate::storage`] keeps its DDL in `storage/schema.rs`. The two tables
//! served here are `superagent_effect` (C1 queue) and `superagent_outbox`
//! (C2 receipts, cohabiting with the legacy delivery outbox rows).
//!
//! Idioms mirrored from the crate's existing storage layer
//! ([`crate::storage::repository`]):
//!
//! * the Surreal client is held as [`Arc`](std::sync::Arc)`<SurrealEngine>`
//!   (the shared handle from `phoenix-storage-surrealdb`);
//! * records are plain serde structs and rows are decoded from the response
//!   values into those structs, with [`Result`]`<_, `[`String`]`>` as the
//!   error type (the crate has no dedicated error enum);
//! * explicit owner/workspace/project scope, shared with the coordinator's
//!   repository; installation-local legacy records keep their original IDs.
//!
//! One deliberate refinement over the crate's oldest queries: every value —
//! including record ids — is bound with [`Param`]s
//! (`phoenix_storage_surrealdb::engine::{value, Param}`, the idiom used by
//! `phoenix-storage-surrealdb`'s job/batch/automation repositories) instead of
//! being interpolated into the statement text. The engine layer's rule #1 is
//! that a record id is never written into a query string; deterministic ids
//! are safe to interpolate, but bound parameters keep that rule true for
//! caller-supplied ids as well.
//!
//! Time convention: durations and deadlines are epoch **milliseconds** in
//! `i64` (the queue's `seq` is also epoch ms, assigned at first insert), so
//! `due <= $now` claims are plain integer comparisons and the pass-cycle
//! driver never converts through SurrealDB datetimes.

use std::sync::Arc;

use phoenix_storage_surrealdb::engine::{value, Param};
use phoenix_storage_surrealdb::{SurrealEngine, SurrealError, SurrealResult};
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::Value as JsonValue;
use surrealdb::types::{RecordId, Value as SurrealDbValue};

use crate::effects::EffectRow;
use crate::receipts::{OutboxReceipt, ReceiptStatus};

/// Result type of the durable spine. The crate's storage layer uses
/// `Result<T, String>` ([`crate::storage::repository::SuperagentResult`]);
/// this mirrors it so callers get one error convention.
pub type DurableResult<T> = Result<T, String>;

/// Table holding the durable effect queue rows (C1).
pub const EFFECT_TABLE: &str = "superagent_effect";

/// Table holding the durable outbox receipt rows (C2). The legacy delivery
/// outbox ([`crate::storage::schema`]) writes to the same table; receipt rows
/// are distinguished by `status`/`receipt_id`, which legacy rows never set.
pub const OUTBOX_TABLE: &str = "superagent_outbox";

/// Record-id text prefix SurrealDB renders when a receipt row is decoded to
/// JSON (`table:id`). Used to strip the table prefix back off the id.
pub const OUTBOX_RECORD_PREFIX: &str = "superagent_outbox:";

/// The idempotent DDL for the durability spine, applied via
/// [`DurableStore::apply_schema`] (and appendable by the orchestrator wherever
/// `crate::storage::schema::SUPERAGENT_SURREAL_SCHEMA` is applied).
///
/// Every statement uses `IF NOT EXISTS`, so applying it repeatedly — or after
/// the legacy outbox DDL — is a no-op. New `superagent_outbox` fields are
/// declared `option<...>` so the legacy enqueue path (which predates receipts)
/// keeps writing rows into the same table. Uniqueness:
///
/// * `idx_effect_kind_key` enforces the `(kind, key)` coalescing invariant;
/// * `idx_outbox_receipt_id` enforces the deterministic receipt id (the
///   record id is the receipt id as well; the column carries it so the unique
///   index exists explicitly and protects non-transactional writers);
/// * the claim/ordering indexes back the queries below.
///
/// A unique index over an `option<...>` column does not collide on `NONE`
/// (SurrealDB stores NONE/NULL tuples in the non-unique key format), so the
/// legacy rows — which never set `receipt_id` — coexist with the index.
pub fn schema_statements() -> Vec<&'static str> {
    vec![
        // ---- superagent_effect: C1 durable effect queue ----
        "DEFINE TABLE IF NOT EXISTS superagent_effect SCHEMAFULL;",
        "DEFINE FIELD IF NOT EXISTS kind ON TABLE superagent_effect TYPE string;",
        "DEFINE FIELD IF NOT EXISTS key ON TABLE superagent_effect TYPE string;",
        "DEFINE FIELD IF NOT EXISTS payload ON TABLE superagent_effect TYPE object FLEXIBLE;",
        // Queue position: epoch ms at first insert; preserved by coalescing.
        "DEFINE FIELD IF NOT EXISTS seq ON TABLE superagent_effect TYPE int;",
        // Claim lease generation; bumped on every claim.
        "DEFINE FIELD IF NOT EXISTS generation ON TABLE superagent_effect TYPE int DEFAULT 0;",
        "DEFINE FIELD IF NOT EXISTS attempts ON TABLE superagent_effect TYPE int DEFAULT 0;",
        "DEFINE FIELD IF NOT EXISTS consecutive_failures ON TABLE superagent_effect TYPE int DEFAULT 0;",
        // Earliest claim time, epoch ms (not a SurrealDB datetime).
        "DEFINE FIELD IF NOT EXISTS due ON TABLE superagent_effect TYPE int;",
        "DEFINE FIELD IF NOT EXISTS state ON TABLE superagent_effect TYPE string DEFAULT 'pending';",
        "DEFINE FIELD IF NOT EXISTS error ON TABLE superagent_effect TYPE option<string>;",
        "DEFINE INDEX IF NOT EXISTS idx_effect_kind_key ON TABLE superagent_effect COLUMNS kind, key UNIQUE;",
        "DEFINE INDEX IF NOT EXISTS idx_effect_kind_state_due ON TABLE superagent_effect COLUMNS kind, state, due;",
        "DEFINE INDEX IF NOT EXISTS idx_effect_kind_seq ON TABLE superagent_effect COLUMNS kind, seq;",
        // ---- superagent_outbox: C2 durable receipt extensions ----
        "DEFINE FIELD IF NOT EXISTS receipt_id ON TABLE superagent_outbox TYPE option<string>;",
        "DEFINE FIELD IF NOT EXISTS status ON TABLE superagent_outbox TYPE option<string>;",
        "DEFINE FIELD IF NOT EXISTS destination ON TABLE superagent_outbox TYPE option<string>;",
        "DEFINE FIELD IF NOT EXISTS purpose ON TABLE superagent_outbox TYPE option<string>;",
        "DEFINE FIELD IF NOT EXISTS seq ON TABLE superagent_outbox TYPE option<int>;",
        "DEFINE FIELD IF NOT EXISTS drop_reason ON TABLE superagent_outbox TYPE option<string>;",
        // `ticket_id` and `attempts` already exist on the legacy outbox table;
        // restating them with identical types keeps this DDL self-sufficient
        // on a fresh database and a no-op on an existing one.
        "DEFINE FIELD IF NOT EXISTS ticket_id ON TABLE superagent_outbox TYPE option<string>;",
        "DEFINE FIELD IF NOT EXISTS attempts ON TABLE superagent_outbox TYPE int DEFAULT 0;",
        "DEFINE INDEX IF NOT EXISTS idx_outbox_receipt_id ON TABLE superagent_outbox COLUMNS receipt_id UNIQUE;",
        "DEFINE INDEX IF NOT EXISTS idx_outbox_conversation_order ON TABLE superagent_outbox COLUMNS ticket_id, destination, seq;",
        "DEFINE INDEX IF NOT EXISTS idx_outbox_status ON TABLE superagent_outbox COLUMNS status;",
        "DEFINE FIELD IF NOT EXISTS scope_id ON superagent_effect TYPE string DEFAULT 'local';",
        "DEFINE FIELD IF NOT EXISTS logical_id ON superagent_effect TYPE option<string>;",
        "DEFINE FIELD IF NOT EXISTS owner_id ON superagent_effect TYPE string DEFAULT 'local';",
        "DEFINE FIELD IF NOT EXISTS workspace ON superagent_effect TYPE string DEFAULT 'local';",
        "DEFINE FIELD IF NOT EXISTS project ON superagent_effect TYPE string DEFAULT 'local';",
        "DEFINE FIELD IF NOT EXISTS scope_id ON superagent_outbox TYPE string DEFAULT 'local';",
        "DEFINE FIELD IF NOT EXISTS logical_id ON superagent_outbox TYPE option<string>;",
        "DEFINE FIELD IF NOT EXISTS owner_id ON superagent_outbox TYPE string DEFAULT 'local';",
        "DEFINE FIELD IF NOT EXISTS workspace ON superagent_outbox TYPE string DEFAULT 'local';",
        "DEFINE FIELD IF NOT EXISTS project ON superagent_outbox TYPE string DEFAULT 'local';",
        "DEFINE INDEX OVERWRITE idx_effect_kind_key ON superagent_effect COLUMNS scope_id, kind, key UNIQUE;",
        "DEFINE INDEX OVERWRITE idx_outbox_receipt_id ON superagent_outbox COLUMNS scope_id, receipt_id UNIQUE;",
    ]
}

/// One projected row of the effect-health scan ([`DurableStore::select_effect_health_samples`]).
#[derive(Debug, Clone, Deserialize)]
pub struct EffectHealthSample {
    /// Effect kind.
    #[serde(default)]
    pub kind: String,
    /// Queue state ("pending" / "running" / "done").
    #[serde(default)]
    pub state: String,
    /// Consecutive failures without an intervening success.
    #[serde(default)]
    pub consecutive_failures: u32,
    /// Earliest claim time, epoch ms.
    #[serde(default)]
    pub due: i64,
}

/// Decode one response record into a typed row through the SDK's total
/// `Value -> JSON` conversion (record ids and datetimes become strings,
/// integers stay numbers), mirroring the crate's `parse_rows` shape.
fn parse_one<T: DeserializeOwned>(row: SurrealDbValue) -> DurableResult<T> {
    let mut json = row.into_json_value();
    if let Some(id) = json
        .get("logical_id")
        .and_then(JsonValue::as_str)
        .map(str::to_string)
    {
        json["id"] = JsonValue::String(id);
    }
    serde_json::from_value::<T>(json)
        .map_err(|error| format!("failed to decode superagent row: {error}"))
}

/// Decode a full statement result. See [`parse_one`].
fn parse_rows<T: DeserializeOwned>(rows: Vec<SurrealDbValue>) -> DurableResult<Vec<T>> {
    let mut parsed = Vec::with_capacity(rows.len());
    for row in rows {
        parsed.push(parse_one::<T>(row)?);
    }
    Ok(parsed)
}

/// Whether a first-writer-wins insert lost a race with a concurrent writer
/// creating the same deterministic id (the `phoenix-storage-surrealdb`
/// delivery-receipt retry matches the same two error texts).
fn is_conflict(error: &SurrealError) -> bool {
    let text = error.to_string().to_ascii_lowercase();
    text.contains("conflict") || text.contains("already exists")
}

/// Serialize a record for a `CONTENT` binding. The `id` key is removed: the
/// record id is bound separately as `CREATE $id CONTENT $record`, and a
/// stale `id` key inside the content would make SurrealDB treat the value as
/// the record id.
fn content_value<T: serde::Serialize>(record: &T) -> DurableResult<JsonValue> {
    let mut json = serde_json::to_value(record)
        .map_err(|error| format!("failed to encode superagent record: {error}"))?;
    if let Some(object) = json.as_object_mut() {
        object.remove("id");
    }
    Ok(json)
}

/// The shared query runner for the durability spine. Cheap to clone: the
/// Surreal client lives behind an [`Arc`](std::sync::Arc).
///
/// All SurrealQL executed by the spine lives in this module — the effect
/// queue and the outbox call these methods and contain no query text.
#[derive(Clone)]
pub struct DurableStore {
    engine: Arc<SurrealEngine>,
    scope: crate::engine::runtime::RuntimeScope,
}

impl DurableStore {
    /// Build a store on the crate's shared Surreal client.
    pub fn new(engine: Arc<SurrealEngine>) -> Self {
        Self {
            engine,
            scope: Default::default(),
        }
    }

    pub fn scope(&self) -> &crate::engine::runtime::RuntimeScope {
        &self.scope
    }

    pub fn for_scope(&self, scope: crate::engine::runtime::RuntimeScope) -> DurableResult<Self> {
        scope.validate()?;
        Ok(Self {
            engine: self.engine.clone(),
            scope,
        })
    }

    fn scope_id(&self) -> String {
        if self.scope.is_legacy_local() {
            "local".into()
        } else {
            self.scope.key("superagent-scope", "")
        }
    }

    fn id(&self, table: &str, key: &str) -> RecordId {
        RecordId::new(
            table,
            if self.scope.is_legacy_local() {
                key.to_string()
            } else {
                self.scope.key(table, key)
            },
        )
    }

    fn content<T: serde::Serialize>(&self, key: &str, record: &T) -> DurableResult<JsonValue> {
        let mut value = content_value(record)?;
        let object = value
            .as_object_mut()
            .ok_or_else(|| "durable records must be objects".to_string())?;
        for (name, value) in [
            ("logical_id", key.to_string()),
            ("scope_id", self.scope_id()),
            ("owner_id", self.scope.owner_id.clone()),
            ("workspace", self.scope.workspace.clone()),
            ("project", self.scope.project.clone()),
        ] {
            object.insert(name.into(), JsonValue::String(value));
        }
        Ok(value)
    }

    /// The underlying engine (for schema wiring and composition).
    pub fn engine(&self) -> &Arc<SurrealEngine> {
        &self.engine
    }

    /// Apply the spine's DDL idempotently. Mirrors
    /// `SuperagentRepository::initialize_schema`: every statement runs and a
    /// failing statement is an error — a half-applied schema is worse than
    /// none, because the next write would fail against a missing table.
    pub async fn apply_schema(&self) -> DurableResult<()> {
        for statement in schema_statements() {
            self.engine
                .execute(statement)
                .await
                .map_err(|error| format!("failed to apply superagent durable schema: {error}"))?;
        }
        Ok(())
    }

    /// Run a statement and decode its rows.
    async fn rows<T: DeserializeOwned>(
        &self,
        statement: &str,
        mut params: Vec<Param>,
    ) -> DurableResult<Vec<T>> {
        params.push(("scope", value(self.scope_id())));
        let rows: Vec<SurrealDbValue> = self
            .engine
            .query_with(statement, params)
            .await
            .map_err(|error| format!("{error}\n{statement}"))?;
        parse_rows(rows)
    }

    // ------------------------------------------------------------------------
    // Effects (C1)
    // ------------------------------------------------------------------------

    /// Read one effect row by its deterministic key (the record id).
    pub async fn get_effect(&self, key: &str) -> DurableResult<Option<EffectRow>> {
        let rows = self
            .rows::<EffectRow>(
                "SELECT * FROM $id WHERE (scope_id ?? 'local') = $scope LIMIT 1;",
                vec![("id", value(self.id(EFFECT_TABLE, key)))],
            )
            .await?;
        Ok(rows.into_iter().next())
    }

    /// Insert a fresh effect row. The record id is the deterministic key, so a
    /// concurrent insert of the same logical work fails here and the caller
    /// coalesces onto the winner instead.
    pub async fn insert_effect(&self, row: &EffectRow) -> DurableResult<()> {
        let content = self.content(&row.key, row)?;
        self.engine
            .execute_with(
                "CREATE $id CONTENT $record;",
                vec![
                    ("id", value(self.id(EFFECT_TABLE, &row.key))),
                    ("record", value(content)),
                ],
            )
            .await
            .map_err(|error| format!("failed to insert effect {}: {error}", row.key))
    }

    /// Coalesce onto a pending row: replace the payload and make the row due
    /// immediately **without** changing its queue position (`seq`). The
    /// `WHERE state = 'pending'` guard is the at-most-once protection — a row
    /// that left the queue (claimed or completed) between the caller's read
    /// and this write is not mutated. Returns whether the coalesce landed.
    pub async fn coalesce_effect(
        &self,
        key: &str,
        payload: &JsonValue,
        now: i64,
    ) -> DurableResult<bool> {
        let rows = self
            .rows::<EffectRow>(
                "UPDATE $id SET payload = $payload, due = $due WHERE (scope_id ?? 'local') = $scope AND state = 'pending' RETURN AFTER;",
                vec![
                    ("id", value(self.id(EFFECT_TABLE, key))),
                    ("payload", value(payload.clone())),
                    ("due", value(now)),
                ],
            )
            .await?;
        Ok(!rows.is_empty())
    }

    /// Read a kind's pending rows, oldest queue position first.
    ///
    /// With `now = Some(t)` only due rows (`due <= t`) are returned — the
    /// unordered claim scan. With `now = None` every pending row is returned,
    /// due or not — the ordered-claim head scan, where a not-yet-due head must
    /// be visible so it can hold its kind back.
    pub async fn select_pending_effects(
        &self,
        kind: &str,
        limit: usize,
        now: Option<i64>,
    ) -> DurableResult<Vec<EffectRow>> {
        let limit = limit.clamp(1, 500) as i64;
        match now {
            Some(now) => {
                self.rows::<EffectRow>(
                    "SELECT * FROM superagent_effect WHERE (scope_id ?? 'local') = $scope AND kind = $kind AND state = 'pending' AND due <= $now \
                     ORDER BY seq ASC, key ASC LIMIT $limit;",
                    vec![
                        ("kind", value(kind.to_string())),
                        ("now", value(now)),
                        ("limit", value(limit)),
                    ],
                )
                .await
            }
            None => {
                self.rows::<EffectRow>(
                    "SELECT * FROM superagent_effect WHERE (scope_id ?? 'local') = $scope AND kind = $kind AND state = 'pending' \
                     ORDER BY seq ASC, key ASC LIMIT $limit;",
                    vec![("kind", value(kind.to_string())), ("limit", value(limit))],
                )
                .await
            }
        }
    }

    /// Read a kind's oldest non-done row (pending **or** running), oldest
    /// queue position first — the ordered-claim head scan.
    ///
    /// Unlike [`Self::select_pending_effects`], a `running` row is returned
    /// too: an ordered kind processes strictly in `seq` order, so a head that
    /// is still running (its worker has not completed or failed it yet) must
    /// hold its kind back exactly like a backing-off head does — otherwise a
    /// follower claimed while the head is in flight could run before a head
    /// that later fails back into the queue.
    pub async fn select_oldest_open_effect(&self, kind: &str) -> DurableResult<Option<EffectRow>> {
        let rows = self
            .rows::<EffectRow>(
                "SELECT * FROM superagent_effect WHERE (scope_id ?? 'local') = $scope AND kind = $kind AND state != 'done' \
                 ORDER BY seq ASC, key ASC LIMIT 1;",
                vec![("kind", value(kind.to_string()))],
            )
            .await?;
        Ok(rows.into_iter().next())
    }

    /// Atomically claim one effect row, mirroring the scheduler's at-most-once
    /// lease idiom (`phoenix-storage-surrealdb` automation repository): a
    /// conditional `UPDATE ... RETURN AFTER` whose WHERE clause re-validates
    /// `state = 'pending'`, the caller's observed `generation`, and
    /// `due <= $now`. The embedded engine serializes writers, so of two
    /// workers racing on the same row exactly one matches the guard and gets
    /// the post-claim row (`state = running`, `generation + 1`); the loser
    /// gets no rows and never runs the work.
    pub async fn claim_effect(
        &self,
        key: &str,
        expected_generation: i64,
        now: i64,
    ) -> DurableResult<Option<EffectRow>> {
        let rows = self
            .rows::<EffectRow>(
                "UPDATE $id SET state = 'running', generation = $next_generation \
                 WHERE (scope_id ?? 'local') = $scope AND state = 'pending' AND generation = $generation AND due <= $now RETURN AFTER;",
                vec![
                    ("id", value(self.id(EFFECT_TABLE, key))),
                    ("next_generation", value(expected_generation + 1)),
                    ("generation", value(expected_generation)),
                    ("now", value(now)),
                ],
            )
            .await?;
        Ok(rows.into_iter().next())
    }

    /// Mark a claimed effect done under its lease generation. Also resets the
    /// consecutive-failure counter (a success is the intervening success the
    /// counter measures) and clears the stored error. Returns `false` when the
    /// generation no longer owns the row (a slow worker after a re-claim).
    pub async fn complete_effect(&self, key: &str, generation: i64) -> DurableResult<bool> {
        let rows = self
            .rows::<EffectRow>(
                "UPDATE $id SET state = 'done', consecutive_failures = 0, error = NONE \
                 WHERE (scope_id ?? 'local') = $scope AND state = 'running' AND generation = $generation RETURN AFTER;",
                vec![
                    ("id", value(self.id(EFFECT_TABLE, key))),
                    ("generation", value(generation)),
                ],
            )
            .await?;
        Ok(!rows.is_empty())
    }

    /// Record a failed attempt: schedule the row for retry at `due` with the
    /// new attempt/consecutive-failure counters and the error message. The
    /// WHERE guard rejects a stale lease. Returns whether the write landed.
    pub async fn fail_effect(
        &self,
        key: &str,
        generation: i64,
        attempts: u32,
        consecutive_failures: u32,
        error: &str,
        due: i64,
    ) -> DurableResult<bool> {
        let rows = self
            .rows::<EffectRow>(
                "UPDATE $id SET state = 'pending', attempts = $attempts, consecutive_failures = $failures, \
                 error = $error, due = $due WHERE (scope_id ?? 'local') = $scope AND state = 'running' AND generation = $generation RETURN AFTER;",
                vec![
                    ("id", value(self.id(EFFECT_TABLE, key))),
                    ("attempts", value(i64::from(attempts))),
                    ("failures", value(i64::from(consecutive_failures))),
                    ("error", value(error.to_string())),
                    ("due", value(due)),
                    ("generation", value(generation)),
                ],
            )
            .await?;
        Ok(!rows.is_empty())
    }

    /// Defer a claimed row (the `Later` marker): reschedule it at `due`
    /// without touching the attempt counters — a deferral is not a failure.
    pub async fn defer_effect(&self, key: &str, generation: i64, due: i64) -> DurableResult<bool> {
        let rows = self
            .rows::<EffectRow>(
                "UPDATE $id SET state = 'pending', due = $due \
                 WHERE (scope_id ?? 'local') = $scope AND state = 'running' AND generation = $generation RETURN AFTER;",
                vec![
                    ("id", value(self.id(EFFECT_TABLE, key))),
                    ("due", value(due)),
                    ("generation", value(generation)),
                ],
            )
            .await?;
        Ok(!rows.is_empty())
    }

    /// Project the non-done rows for health aggregation. Bounded in practice:
    /// terminal rows are excluded and open rows are the queue depth.
    pub async fn select_effect_health_samples(&self) -> DurableResult<Vec<EffectHealthSample>> {
        self.rows::<EffectHealthSample>(
            "SELECT kind, state, consecutive_failures, due FROM superagent_effect WHERE (scope_id ?? 'local') = $scope AND state != 'done';",
            Vec::new(),
        )
        .await
    }

    // ------------------------------------------------------------------------
    // Outbox receipts (C2)
    // ------------------------------------------------------------------------

    /// Read one receipt row by its deterministic id.
    pub async fn select_receipt(&self, id: &str) -> DurableResult<Option<OutboxReceipt>> {
        let rows = self
            .rows::<OutboxReceipt>(
                "SELECT * FROM $id WHERE (scope_id ?? 'local') = $scope LIMIT 1;",
                vec![("id", value(self.id(OUTBOX_TABLE, id)))],
            )
            .await?;
        Ok(rows.into_iter().next())
    }

    /// First-writer-wins receipt insert, mirroring the platform
    /// delivery-receipt idiom: a transaction first reads the record id and
    /// returns the stored row when it exists; otherwise it creates the row.
    /// The receipt id is deterministic (derived by the caller from the message
    /// content), so concurrent sends of the same logical message all land on
    /// one row: the winner inserts, the losers read the winner. A create that
    /// still conflicts at commit time (concurrent writers interleaving) is
    /// retried on the same bounded backoff the job repository uses.
    ///
    /// Returns the row now stored under the id and whether this caller
    /// created it.
    pub async fn insert_receipt_first_wins(
        &self,
        row: &OutboxReceipt,
    ) -> DurableResult<(OutboxReceipt, bool)> {
        let content = self.content(&row.id, row)?;
        // The receipt id is also carried as a regular column so the "receipt
        // id unique" index exists explicitly for non-transactional writers.
        let mut content = content;
        if let Some(object) = content.as_object_mut() {
            object.insert("receipt_id".to_string(), JsonValue::String(row.id.clone()));
        }
        let id = self.id(OUTBOX_TABLE, &row.id);
        let scope_id = self.scope_id();
        let draft = row.clone();

        for attempt in 0..4u32 {
            let content = content.clone();
            let id = id.clone();
            let draft = draft.clone();
            let scope_id = scope_id.clone();
            let outcome: SurrealResult<(OutboxReceipt, bool)> = self
                .engine
                .transaction(move |tx| {
                    Box::pin(async move {
                        let mut response = tx
                            .query("SELECT * FROM $id LIMIT 1;")
                            .bind(("id", value(id.clone())))
                            .await
                            .map_err(|error| {
                                SurrealError::Query(format!("receipt read failed: {error}"))
                            })?
                            .check()
                            .map_err(|error| {
                                SurrealError::Query(format!("receipt read failed: {error}"))
                            })?;
                        let rows: Vec<SurrealDbValue> = response.take(0).map_err(|error| {
                            SurrealError::Query(format!("receipt read failed: {error}"))
                        })?;
                        if let Some(existing) = rows.into_iter().next() {
                            if existing
                                .clone()
                                .into_json_value()
                                .get("scope_id")
                                .and_then(JsonValue::as_str)
                                .unwrap_or("local")
                                != scope_id
                            {
                                return Err(SurrealError::Record(
                                    "receipt identity belongs to another owner/project scope"
                                        .into(),
                                ));
                            }
                            let existing: OutboxReceipt =
                                parse_one(existing).map_err(SurrealError::Query)?;
                            return Ok((existing, false));
                        }
                        let mut response = tx
                            .query("CREATE $id CONTENT $record;")
                            .bind(("id", value(id)))
                            .bind(("record", value(content)))
                            .await
                            .map_err(|error| {
                                SurrealError::Query(format!("receipt create failed: {error}"))
                            })?
                            .check()
                            .map_err(|error| {
                                SurrealError::Query(format!("receipt create failed: {error}"))
                            })?;
                        let rows: Vec<SurrealDbValue> = response.take(0).map_err(|error| {
                            SurrealError::Query(format!("receipt create failed: {error}"))
                        })?;
                        // CREATE returns the stored record; decode it so the
                        // caller sees exactly what the database holds. A
                        // create that somehow reports no record still stored
                        // the draft (the transaction commits below), so the
                        // caller's draft is the honest answer.
                        let created = match rows.into_iter().next() {
                            Some(created) => parse_one(created).map_err(SurrealError::Query)?,
                            None => draft,
                        };
                        Ok((created, true))
                    })
                })
                .await;
            match outcome {
                Ok(pair) => return Ok(pair),
                Err(error) if attempt < 3 && is_conflict(&error) => {
                    tokio::time::sleep(std::time::Duration::from_millis(10 << attempt)).await;
                }
                Err(error) => return Err(error.to_string()),
            }
        }
        Err("receipt insert kept conflicting with a concurrent writer".to_string())
    }

    /// A conversation's pending receipt rows (legacy rows never set `status`
    /// and are excluded), oldest queue position first.
    pub async fn select_pending_receipts(
        &self,
        ticket_id: &str,
        destination: &str,
        limit: usize,
    ) -> DurableResult<Vec<OutboxReceipt>> {
        self.rows::<OutboxReceipt>(
            "SELECT * FROM superagent_outbox WHERE (scope_id ?? 'local') = $scope AND ticket_id = $ticket AND destination = $destination \
             AND status = 'pending' ORDER BY seq ASC, receipt_id ASC LIMIT $limit;",
            vec![
                ("ticket", value(ticket_id.to_string())),
                ("destination", value(destination.to_string())),
                ("limit", value(limit.clamp(1, 500) as i64)),
            ],
        )
        .await
    }

    /// A conversation's stuck receipts: pending rows whose send attempts hit
    /// the give-up threshold. These surface as a health problem and no longer
    /// block the conversation's later receipts.
    pub async fn select_stuck_receipts(
        &self,
        ticket_id: &str,
        destination: &str,
        stuck_at: u32,
    ) -> DurableResult<Vec<OutboxReceipt>> {
        self.rows::<OutboxReceipt>(
            "SELECT * FROM superagent_outbox WHERE (scope_id ?? 'local') = $scope AND ticket_id = $ticket AND destination = $destination \
             AND status = 'pending' AND attempts >= $stuck ORDER BY seq ASC, receipt_id ASC LIMIT 500;",
            vec![
                ("ticket", value(ticket_id.to_string())),
                ("destination", value(destination.to_string())),
                ("stuck", value(i64::from(stuck_at))),
            ],
        )
        .await
    }

    /// Mark a pending receipt sent. Returns `false` when the row is not
    /// pending (a withdrawn receipt is never resurrected into "sent").
    pub async fn mark_receipt_sent(&self, id: &str) -> DurableResult<bool> {
        let rows = self
            .rows::<OutboxReceipt>(
                "UPDATE $id SET status = $status WHERE (scope_id ?? 'local') = $scope AND status = 'pending' RETURN AFTER;",
                vec![
                    ("id", value(self.id(OUTBOX_TABLE, id))),
                    ("status", value(ReceiptStatus::Sent.as_str())),
                ],
            )
            .await?;
        Ok(!rows.is_empty())
    }

    /// Permanently drop a pending receipt with a validated reason. Returns
    /// `false` when the row is not pending.
    pub async fn drop_receipt(&self, id: &str, reason: &str) -> DurableResult<bool> {
        let rows = self
            .rows::<OutboxReceipt>(
                "UPDATE $id SET status = $status, drop_reason = $reason WHERE (scope_id ?? 'local') = $scope AND status = 'pending' RETURN AFTER;",
                vec![
                    ("id", value(self.id(OUTBOX_TABLE, id))),
                    ("status", value(ReceiptStatus::Dropped.as_str())),
                    ("reason", value(reason.to_string())),
                ],
            )
            .await?;
        Ok(!rows.is_empty())
    }

    /// Mark a pending receipt withdrawn (question replacement). Returns
    /// `false` when the row is not pending.
    pub async fn withdraw_receipt(&self, id: &str) -> DurableResult<bool> {
        let rows = self
            .rows::<OutboxReceipt>(
                "UPDATE $id SET status = $status WHERE (scope_id ?? 'local') = $scope AND status = 'pending' RETURN AFTER;",
                vec![
                    ("id", value(self.id(OUTBOX_TABLE, id))),
                    ("status", value(ReceiptStatus::Withdrawn.as_str())),
                ],
            )
            .await?;
        Ok(!rows.is_empty())
    }

    /// Count one failed send attempt against a pending receipt. Returns the
    /// new attempt count, or `None` when the row is not pending.
    pub async fn record_receipt_failure(&self, id: &str) -> DurableResult<Option<u32>> {
        let rows = self
            .rows::<OutboxReceipt>(
                "UPDATE $id SET attempts = attempts + 1 WHERE (scope_id ?? 'local') = $scope AND status = 'pending' RETURN AFTER;",
                vec![("id", value(self.id(OUTBOX_TABLE, id)))],
            )
            .await?;
        Ok(rows.into_iter().next().map(|row| row.attempts))
    }
}
