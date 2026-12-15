use std::sync::Arc;

use phoenix_storage_surrealdb::engine::{value, Param};
use phoenix_storage_surrealdb::{SurrealEngine, SurrealError, SurrealResult};
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::Value as JsonValue;
use surrealdb::types::{RecordId, Value as SurrealDbValue};

use crate::effects::EffectRow;
use crate::receipts::{OutboxReceipt, ReceiptStatus};

pub type DurableResult<T> = Result<T, String>;

pub const EFFECT_TABLE: &str = "superagent_effect";

pub const OUTBOX_TABLE: &str = "superagent_outbox";

pub const OUTBOX_RECORD_PREFIX: &str = "superagent_outbox:";

pub fn schema_statements() -> Vec<&'static str> {
    vec![
        "DEFINE TABLE IF NOT EXISTS superagent_effect SCHEMAFULL;",
        "DEFINE FIELD IF NOT EXISTS kind ON TABLE superagent_effect TYPE string;",
        "DEFINE FIELD IF NOT EXISTS key ON TABLE superagent_effect TYPE string;",
        "DEFINE FIELD IF NOT EXISTS payload ON TABLE superagent_effect TYPE object FLEXIBLE;",
        "DEFINE FIELD IF NOT EXISTS seq ON TABLE superagent_effect TYPE int;",
        "DEFINE FIELD IF NOT EXISTS generation ON TABLE superagent_effect TYPE int DEFAULT 0;",
        "DEFINE FIELD IF NOT EXISTS attempts ON TABLE superagent_effect TYPE int DEFAULT 0;",
        "DEFINE FIELD IF NOT EXISTS consecutive_failures ON TABLE superagent_effect TYPE int DEFAULT 0;",
        "DEFINE FIELD IF NOT EXISTS due ON TABLE superagent_effect TYPE int;",
        "DEFINE FIELD IF NOT EXISTS state ON TABLE superagent_effect TYPE string DEFAULT 'pending';",
        "DEFINE FIELD IF NOT EXISTS error ON TABLE superagent_effect TYPE option<string>;",
        "DEFINE INDEX IF NOT EXISTS idx_effect_kind_key ON TABLE superagent_effect COLUMNS kind, key UNIQUE;",
        "DEFINE INDEX IF NOT EXISTS idx_effect_kind_state_due ON TABLE superagent_effect COLUMNS kind, state, due;",
        "DEFINE INDEX IF NOT EXISTS idx_effect_kind_seq ON TABLE superagent_effect COLUMNS kind, seq;",
        "DEFINE FIELD IF NOT EXISTS receipt_id ON TABLE superagent_outbox TYPE option<string>;",
        "DEFINE FIELD IF NOT EXISTS status ON TABLE superagent_outbox TYPE option<string>;",
        "DEFINE FIELD IF NOT EXISTS destination ON TABLE superagent_outbox TYPE option<string>;",
        "DEFINE FIELD IF NOT EXISTS purpose ON TABLE superagent_outbox TYPE option<string>;",
        "DEFINE FIELD IF NOT EXISTS seq ON TABLE superagent_outbox TYPE option<int>;",
        "DEFINE FIELD IF NOT EXISTS drop_reason ON TABLE superagent_outbox TYPE option<string>;",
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

#[derive(Debug, Clone, Deserialize)]
pub struct EffectHealthSample {
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub consecutive_failures: u32,
    #[serde(default)]
    pub due: i64,
}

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

fn parse_rows<T: DeserializeOwned>(rows: Vec<SurrealDbValue>) -> DurableResult<Vec<T>> {
    let mut parsed = Vec::with_capacity(rows.len());
    for row in rows {
        parsed.push(parse_one::<T>(row)?);
    }
    Ok(parsed)
}

fn is_conflict(error: &SurrealError) -> bool {
    // `is_conflict` is the engine's retryable write-conflict classification;
    // a uniqueness violation is not retryable but is still a conflict for the
    // create-or-reuse paths, so the existing "already exists" heuristic stays.
    error.is_conflict()
        || error
            .to_string()
            .to_ascii_lowercase()
            .contains("already exists")
}

fn content_value<T: serde::Serialize>(record: &T) -> DurableResult<JsonValue> {
    let mut json = serde_json::to_value(record)
        .map_err(|error| format!("failed to encode superagent record: {error}"))?;
    if let Some(object) = json.as_object_mut() {
        object.remove("id");
    }
    Ok(json)
}

#[derive(Clone)]
pub struct DurableStore {
    engine: Arc<SurrealEngine>,
    scope: crate::engine::runtime::RuntimeScope,
}

impl DurableStore {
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

    pub fn engine(&self) -> &Arc<SurrealEngine> {
        &self.engine
    }

    pub async fn apply_schema(&self) -> DurableResult<()> {
        for statement in schema_statements() {
            self.engine
                .execute(statement)
                .await
                .map_err(|error| format!("failed to apply superagent durable schema: {error}"))?;
        }
        Ok(())
    }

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

    pub async fn get_effect(&self, key: &str) -> DurableResult<Option<EffectRow>> {
        let rows = self
            .rows::<EffectRow>(
                "SELECT * FROM $id WHERE (scope_id ?? 'local') = $scope LIMIT 1;",
                vec![("id", value(self.id(EFFECT_TABLE, key)))],
            )
            .await?;
        Ok(rows.into_iter().next())
    }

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

    /// Move a repeatedly failing effect to a terminal dead-letter state so it
    /// is retained for diagnosis but never claimed again.
    pub async fn dead_effect(
        &self,
        key: &str,
        generation: i64,
        error: &str,
    ) -> DurableResult<bool> {
        let rows = self
            .rows::<EffectRow>(
                "UPDATE $id SET state = 'dead', error = $error \
                 WHERE (scope_id ?? 'local') = $scope AND state = 'running' AND generation = $generation RETURN AFTER;",
                vec![
                    ("id", value(self.id(EFFECT_TABLE, key))),
                    ("error", value(error.to_string())),
                    ("generation", value(generation)),
                ],
            )
            .await?;
        Ok(!rows.is_empty())
    }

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

    pub async fn select_effect_health_samples(&self) -> DurableResult<Vec<EffectHealthSample>> {
        self.rows::<EffectHealthSample>(
            "SELECT kind, state, consecutive_failures, due FROM superagent_effect WHERE (scope_id ?? 'local') = $scope AND state != 'done';",
            Vec::new(),
        )
        .await
    }

    pub async fn select_receipt(&self, id: &str) -> DurableResult<Option<OutboxReceipt>> {
        let rows = self
            .rows::<OutboxReceipt>(
                "SELECT * FROM $id WHERE (scope_id ?? 'local') = $scope LIMIT 1;",
                vec![("id", value(self.id(OUTBOX_TABLE, id)))],
            )
            .await?;
        Ok(rows.into_iter().next())
    }

    pub async fn insert_receipt_first_wins(
        &self,
        row: &OutboxReceipt,
    ) -> DurableResult<(OutboxReceipt, bool)> {
        let content = self.content(&row.id, row)?;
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
