//! SurrealDB Repository Implementation for Phoenix Superagent.

use chrono::Utc;
use phoenix_storage_surrealdb::engine::{value, Param};
use phoenix_storage_surrealdb::SurrealEngine;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Arc;
use surrealdb::types::RecordId;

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
        let logical_id = json_val
            .get("logical_id")
            .and_then(Value::as_str)
            .map(str::to_string);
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
                        if let Some(unwrapped) =
                            key.strip_prefix(open).and_then(|s| s.strip_suffix(close))
                        {
                            key = unwrapped.to_string();
                        }
                    }
                    *id = key;
                }
            }
        }
        if let Some(logical_id) = logical_id {
            json_val["id"] = Value::String(logical_id);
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

/// Accept-time capability grant; never inferred from a worker's arguments or
/// message text. Immutable once saved, even when current policy changes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TicketAuthorityRecord {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub ticket_id: String,
    #[serde(default)]
    pub mandate: crate::mandate::Mandate,
    #[serde(default)]
    pub rule_instructions: Vec<String>,
    #[serde(default)]
    pub at: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkerInputRecord {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub ticket_id: String,
    #[serde(default)]
    pub event: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub is_human: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trigger_id: Option<String>,
    #[serde(default)]
    pub at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub consumed_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DecisionRecord {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub trigger_id: String,
    #[serde(default)]
    pub source_id: String,
    #[serde(default)]
    pub policy_version: String,
    #[serde(default)]
    pub outcome: String,
    #[serde(default)]
    pub rule_ids: Vec<String>,
    #[serde(default = "empty_object")]
    pub admission: Value,
    #[serde(default)]
    pub at: String,
}

fn empty_object() -> Value {
    serde_json::json!({})
}

/// E1 cost ledger table (`superagent_cost`, plan §5.E E1). Declared here —
/// SurrealQL's allowed home alongside `storage/schema.rs` and
/// `durable_store.rs` — because `storage/schema.rs` is owned by a parallel
/// agent this batch. The statements are additive and idempotent (`IF NOT
/// EXISTS` everywhere); the orchestrator can move this const verbatim into
/// `SUPERAGENT_SURREAL_SCHEMA` (reported in the batch notes). Type
/// conventions follow the schema file's header: RFC 3339 strings (never
/// `datetime`) for serde-fed timestamps, `option<...>` columns with no
/// default for skipped Option fields, `int` for numeric fields.
pub const COST_LEDGER_SURREAL_SCHEMA: &str = r#"
-- E1 Cost Ledger: per-ticket/per-role/per-day model cost. Rows are keyed by a
-- deterministic content-hash id (ids::key(["cost", ticket, role, request])),
-- so a retried write of the same logical call is an idempotent upsert.
DEFINE TABLE IF NOT EXISTS superagent_cost SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS ticket_id ON TABLE superagent_cost TYPE string;
DEFINE FIELD IF NOT EXISTS role ON TABLE superagent_cost TYPE string;
DEFINE FIELD IF NOT EXISTS provider ON TABLE superagent_cost TYPE option<string>;
DEFINE FIELD IF NOT EXISTS model ON TABLE superagent_cost TYPE option<string>;
DEFINE FIELD IF NOT EXISTS input_tokens ON TABLE superagent_cost TYPE int;
DEFINE FIELD IF NOT EXISTS output_tokens ON TABLE superagent_cost TYPE int;
DEFINE FIELD IF NOT EXISTS cost_micros ON TABLE superagent_cost TYPE int;
DEFINE FIELD IF NOT EXISTS request_id ON TABLE superagent_cost TYPE string;
DEFINE FIELD IF NOT EXISTS at ON TABLE superagent_cost TYPE option<string>;
DEFINE INDEX IF NOT EXISTS idx_cost_ticket ON TABLE superagent_cost COLUMNS ticket_id, at;
DEFINE INDEX IF NOT EXISTS idx_cost_at ON TABLE superagent_cost COLUMNS at;
DEFINE FIELD IF NOT EXISTS scope_id ON superagent_cost TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS logical_id ON superagent_cost TYPE option<string>;
DEFINE FIELD IF NOT EXISTS owner_id ON superagent_cost TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS workspace ON superagent_cost TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS project ON superagent_cost TYPE string DEFAULT 'local';
"#;

impl Default for DecisionRecord {
    fn default() -> Self {
        Self {
            id: String::new(),
            trigger_id: String::new(),
            source_id: String::new(),
            policy_version: String::new(),
            outcome: String::new(),
            rule_ids: Vec::new(),
            admission: empty_object(),
            at: String::new(),
        }
    }
}

#[derive(Clone)]
pub struct SuperagentRepository {
    engine: Arc<SurrealEngine>,
    scope: crate::engine::runtime::RuntimeScope,
}

impl SuperagentRepository {
    pub fn new(engine: Arc<SurrealEngine>) -> Self {
        Self {
            engine,
            scope: Default::default(),
        }
    }

    pub fn scope(&self) -> &crate::engine::runtime::RuntimeScope {
        &self.scope
    }

    pub fn for_scope(&self, scope: crate::engine::runtime::RuntimeScope) -> SuperagentResult<Self> {
        scope.validate()?;
        Ok(Self {
            engine: self.engine.clone(),
            scope,
        })
    }

    pub fn scope_id(&self) -> String {
        if self.scope.is_legacy_local() {
            "local".into()
        } else {
            self.scope.key("superagent-scope", "")
        }
    }

    fn id(&self, table: &str, logical_id: &str) -> RecordId {
        RecordId::new(
            table,
            if self.scope.is_legacy_local() {
                logical_id.to_string()
            } else {
                self.scope.key(table, logical_id)
            },
        )
    }

    /// Stamp a record for a `CONTENT` write with its physical identity and
    /// scope keys (plan §5.D D3): the logical id, the derived `scope_id`, and
    /// the `owner_id`/`workspace`/`project` triple of this repository's
    /// [`crate::engine::runtime::RuntimeScope`]. Every repository write path
    /// (`upsert_record`, `save_first_wins`, `save_policy`,
    /// `create_ticket_with_authority`, `try_create_assignment`) funnels
    /// through here, so no writer can forget the keys; the schema columns
    /// themselves default to `local` (`storage::schema`, additive tenant
    /// block). Records written by the unscoped repository land in the
    /// compatibility scope and stay invisible to every project-scoped
    /// repository, whose reads all filter `(scope_id ?? 'local') = $scope`.
    fn scoped_record<T: Serialize>(&self, logical_id: &str, record: &T) -> SuperagentResult<Value> {
        let mut record = serde_json::to_value(record).map_err(|error| error.to_string())?;
        let object = record
            .as_object_mut()
            .ok_or_else(|| "repository records must be objects".to_string())?;
        object.remove("id");
        object.insert("logical_id".into(), value_json(logical_id));
        object.insert("scope_id".into(), value_json(self.scope_id()));
        object.insert("owner_id".into(), value_json(&self.scope.owner_id));
        object.insert("workspace".into(), value_json(&self.scope.workspace));
        object.insert("project".into(), value_json(&self.scope.project));
        Ok(record)
    }

    async fn select<T: serde::de::DeserializeOwned>(
        &self,
        table: &'static str,
        condition: &str,
        params: Vec<Param>,
        tail: &str,
    ) -> SuperagentResult<Vec<T>> {
        self.rows(&format!("SELECT * FROM {table} WHERE (scope_id ?? 'local') = $scope AND ({condition}) {tail};"), params).await
    }

    async fn record<T: serde::de::DeserializeOwned>(
        &self,
        table: &'static str,
        logical_id: &str,
    ) -> SuperagentResult<Option<T>> {
        Ok(self
            .rows(
                "SELECT * FROM $id WHERE (scope_id ?? 'local') = $scope LIMIT 1;",
                vec![("id", value(self.id(table, logical_id)))],
            )
            .await?
            .into_iter()
            .next())
    }

    async fn upsert_record<T: Serialize>(
        &self,
        table: &'static str,
        logical_id: &str,
        record: &T,
    ) -> SuperagentResult<()> {
        let key = self.id(table, logical_id);
        let record = self.scoped_record(logical_id, record)?;
        let scope = self.scope_id();
        self.engine
            .transaction(move |tx| {
                Box::pin(async move {
                    let mut response = tx
                        .query("SELECT * FROM $id LIMIT 1;")
                        .bind(("id", value(key.clone())))
                        .await
                        .map_err(|error| {
                            phoenix_storage_surrealdb::SurrealError::Query(error.to_string())
                        })?
                        .check()
                        .map_err(|error| {
                            phoenix_storage_surrealdb::SurrealError::Query(error.to_string())
                        })?;
                    let existing: Vec<surrealdb::types::Value> =
                        response.take(0).map_err(|error| {
                            phoenix_storage_surrealdb::SurrealError::Query(error.to_string())
                        })?;
                    if existing.first().is_some_and(|record| {
                        record
                            .clone()
                            .into_json_value()
                            .get("scope_id")
                            .and_then(Value::as_str)
                            .unwrap_or("local")
                            != scope
                    }) {
                        return Err(phoenix_storage_surrealdb::SurrealError::Record(
                            "record identity belongs to another owner/project scope".into(),
                        ));
                    }
                    tx.query("UPSERT $id CONTENT $record;")
                        .bind(("id", value(key)))
                        .bind(("record", value(record)))
                        .await
                        .map_err(|error| {
                            phoenix_storage_surrealdb::SurrealError::Query(error.to_string())
                        })?
                        .check()
                        .map_err(|error| {
                            phoenix_storage_surrealdb::SurrealError::Query(error.to_string())
                        })?;
                    Ok(())
                })
            })
            .await
            .map_err(|error| error.to_string())
    }

    async fn update(
        &self,
        table: &'static str,
        logical_id: &str,
        assignments: &str,
        condition: &str,
        mut params: Vec<Param>,
    ) -> SuperagentResult<()> {
        params.push(("id", value(self.id(table, logical_id))));
        params.push(("scope", value(self.scope_id())));
        self.engine.execute_with(&format!("UPDATE $id SET {assignments} WHERE (scope_id ?? 'local') = $scope AND ({condition});"), params).await.map_err(|error| error.to_string())
    }

    pub fn engine(&self) -> &Arc<SurrealEngine> {
        &self.engine
    }

    /// Bound-parameter row reads for new surfaces. Driver values are decoded
    /// through `into_json_value`, including escaped record ids.
    async fn rows<T: serde::de::DeserializeOwned>(
        &self,
        statement: &str,
        mut params: Vec<Param>,
    ) -> SuperagentResult<Vec<T>> {
        params.push(("scope", value(self.scope_id())));
        let rows = self
            .engine
            .query_with(statement, params)
            .await
            .map_err(|e| e.to_string())?;
        parse_rows(rows)
    }

    pub async fn get_trigger(&self, id: &str) -> SuperagentResult<Option<Trigger>> {
        self.record("superagent_trigger", id).await
    }

    pub async fn get_thread(&self, id: &str) -> SuperagentResult<Option<Thread>> {
        self.record("superagent_thread", id).await
    }

    pub async fn set_ticket_attention(
        &self,
        ticket_id: &str,
        attention: &crate::domain::model::Attention,
    ) -> SuperagentResult<()> {
        let attention = serde_json::to_value(attention).map_err(|e| e.to_string())?;
        self.update(
            "superagent_ticket",
            ticket_id,
            "active_attention = $attention, stage = 'awaiting_answer', updated_at = $now",
            "ended_at IS NONE",
            vec![
                ("attention", value(attention)),
                ("now", value(Utc::now().to_rfc3339())),
            ],
        )
        .await
    }

    /// Initializes tables and indexes idempotently.
    pub async fn initialize_schema(&self) -> SuperagentResult<()> {
        self.engine
            .execute(super::schema::SUPERAGENT_SURREAL_SCHEMA)
            .await
            .map_err(|e| format!("failed to initialize superagent schema: {e}"))?;
        // E1 cost ledger: additive, idempotent statements kept beside the
        // repository (see COST_LEDGER_SURREAL_SCHEMA) until the centrally
        // declared schema file can absorb them.
        self.engine
            .execute(COST_LEDGER_SURREAL_SCHEMA)
            .await
            .map_err(|e| format!("failed to initialize the cost ledger schema: {e}"))
    }

    // ------------------------------------------------------------------------
    // Sources
    // ------------------------------------------------------------------------

    pub async fn upsert_source(&self, source: &Source) -> SuperagentResult<()> {
        self.upsert_record("superagent_source", &source.id, source)
            .await
    }

    pub async fn get_source(&self, id: &str) -> SuperagentResult<Option<Source>> {
        self.record("superagent_source", id).await
    }

    pub async fn list_sources(&self) -> SuperagentResult<Vec<Source>> {
        self.select("superagent_source", "true", vec![], "ORDER BY name ASC")
            .await
    }

    pub async fn advance_source_cursor(
        &self,
        source_id: &str,
        expected: Option<&str>,
        next: &str,
    ) -> SuperagentResult<bool> {
        let rows = self.rows::<Source>(
            "UPDATE $id SET read_cursor = $next, updated_at = $now WHERE (scope_id ?? 'local') = $scope AND read_cursor = $expected RETURN AFTER;",
            vec![("id", value(self.id("superagent_source", source_id))),
                ("expected", phoenix_storage_surrealdb::engine::optional(expected.map(str::to_string))),
                ("next", value(next.to_string())), ("now", value(Utc::now().to_rfc3339()))]
        ).await?;
        Ok(!rows.is_empty())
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
        let existing = self
            .select::<Thread>(
                "superagent_thread",
                "source_id = $source AND external_id = $external",
                vec![
                    ("source", value(source_id.to_string())),
                    ("external", value(external_id.to_string())),
                ],
                "LIMIT 1",
            )
            .await?;
        if let Some(th) = existing.into_iter().next() {
            return Ok(th);
        }

        let new_id = crate::ids::key(&["thread", source_id, external_id]);
        let thread = Thread {
            id: new_id.clone(),
            source_id: source_id.to_string(),
            external_id: external_id.to_string(),
            title,
            eval_in_progress: false,
            last_trigger_at: Utc::now(),
        };

        self.save_first_wins("superagent_thread", &new_id, &thread)
            .await?;
        self.get_thread(&new_id)
            .await?
            .ok_or_else(|| "thread insert returned no record".to_string())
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
        self.update(
            "superagent_thread",
            thread_id,
            "eval_in_progress = $active, last_trigger_at = $now",
            "true",
            vec![("active", value(eval_in_progress)), ("now", value(now))],
        )
        .await
    }

    // ------------------------------------------------------------------------
    // Triggers
    // ------------------------------------------------------------------------

    pub async fn insert_trigger(&self, trigger: &Trigger) -> SuperagentResult<()> {
        self.save_first_wins("superagent_trigger", &trigger.id, trigger)
            .await
    }

    pub async fn trigger_exists(
        &self,
        thread_id: &str,
        external_event_id: &str,
    ) -> SuperagentResult<bool> {
        #[derive(serde::Deserialize)]
        struct CountRow {
            #[serde(default)]
            count: usize,
        }
        let parsed = self.rows::<CountRow>("SELECT count() FROM superagent_trigger WHERE (scope_id ?? 'local') = $scope AND thread_id = $thread AND external_event_id = $event GROUP ALL;",
            vec![("thread", value(thread_id.to_string())), ("event", value(external_event_id.to_string()))]).await?;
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
        #[derive(Deserialize)]
        struct SubscriptionId {
            #[serde(default)]
            id: String,
        }
        let existing = self.rows::<SubscriptionId>(
            "SELECT id, logical_id FROM superagent_subscription WHERE (scope_id ?? 'local') = $scope AND ticket_id = $ticket AND thread_id = $thread LIMIT 1;",
            vec![("ticket", value(ticket_id.to_string())), ("thread", value(thread_id.to_string()))]).await?;
        // Preserve old UUID-concatenated record identities on populated
        // upgrades; new pairs use the content-hash identity.
        let sub_id = existing
            .into_iter()
            .next()
            .map(|r| r.id)
            .unwrap_or_else(|| crate::ids::key(&["subscription", ticket_id, thread_id]));
        self.upsert_record("superagent_subscription", &sub_id, &serde_json::json!({"ticket_id":ticket_id,"thread_id":thread_id,"context_only":context_only})).await?;
        self.update(
            "superagent_subscription",
            &sub_id,
            "created_at = time::now()",
            "true",
            vec![],
        )
        .await
    }

    pub async fn get_subscribed_tickets_for_thread(
        &self,
        thread_id: &str,
    ) -> SuperagentResult<Vec<String>> {
        #[derive(serde::Deserialize)]
        struct SubRow {
            #[serde(default)]
            ticket_id: String,
        }
        let parsed = self
            .rows::<SubRow>(
                "SELECT ticket_id FROM superagent_subscription WHERE (scope_id ?? 'local') = $scope AND thread_id = $thread;",
                vec![("thread", value(thread_id.to_string()))],
            )
            .await?;
        Ok(parsed.into_iter().map(|r| r.ticket_id).collect())
    }

    // ------------------------------------------------------------------------
    // Tickets
    // ------------------------------------------------------------------------

    pub async fn create_ticket(&self, ticket: &Ticket) -> SuperagentResult<()> {
        self.upsert_record("superagent_ticket", &ticket.id, ticket)
            .await
    }

    /// Accept creates the ticket and its sealed authority in one transaction.
    /// A retry cannot replace either side with a newly proposed mandate.
    pub async fn create_ticket_with_authority(
        &self,
        ticket: &Ticket,
        authority: &TicketAuthorityRecord,
    ) -> SuperagentResult<bool> {
        let ticket_id = self.id("superagent_ticket", &ticket.id);
        let authority_key = crate::ids::key(&["ticket-authority", &ticket.id]);
        let authority_id = self.id("superagent_ticket_authority", &authority_key);
        let ticket = self.scoped_record(&ticket.id, ticket)?;
        let authority = self.scoped_record(&authority_key, authority)?;
        let scope = self.scope_id();
        self.engine
            .transaction(move |tx| {
                Box::pin(async move {
                    let mut response = tx
                        .query("SELECT * FROM $id LIMIT 1;")
                        .bind(("id", value(ticket_id.clone())))
                        .await
                        .map_err(|e| phoenix_storage_surrealdb::SurrealError::Query(e.to_string()))?
                        .check()
                        .map_err(|e| {
                            phoenix_storage_surrealdb::SurrealError::Query(e.to_string())
                        })?;
                    let existing: Vec<surrealdb::types::Value> = response.take(0).map_err(|e| {
                        phoenix_storage_surrealdb::SurrealError::Query(e.to_string())
                    })?;
                    if !existing.is_empty() {
                        if existing[0]
                            .clone()
                            .into_json_value()
                            .get("scope_id")
                            .and_then(Value::as_str)
                            .unwrap_or("local")
                            != scope
                        {
                            return Err(phoenix_storage_surrealdb::SurrealError::Record(
                                "ticket identity is already owned by another project".into(),
                            ));
                        }
                        return Ok(false);
                    }
                    tx.query("CREATE $id CONTENT $record;")
                        .bind(("id", value(ticket_id)))
                        .bind(("record", value(ticket)))
                        .await
                        .map_err(|e| phoenix_storage_surrealdb::SurrealError::Query(e.to_string()))?
                        .check()
                        .map_err(|e| {
                            phoenix_storage_surrealdb::SurrealError::Query(e.to_string())
                        })?;
                    tx.query("CREATE $id CONTENT $record;")
                        .bind(("id", value(authority_id)))
                        .bind(("record", value(authority)))
                        .await
                        .map_err(|e| phoenix_storage_surrealdb::SurrealError::Query(e.to_string()))?
                        .check()
                        .map_err(|e| {
                            phoenix_storage_surrealdb::SurrealError::Query(e.to_string())
                        })?;
                    Ok(true)
                })
            })
            .await
            .map_err(|e| e.to_string())
    }

    pub async fn get_ticket(&self, id: &str) -> SuperagentResult<Option<Ticket>> {
        self.record("superagent_ticket", id).await
    }

    pub async fn ticket_for_origin(
        &self,
        source_id: &str,
        trigger_id: &str,
    ) -> SuperagentResult<Option<Ticket>> {
        Ok(self
            .select::<Ticket>(
                "superagent_ticket",
                "origin_trigger_id = $trigger AND mandate.source_id = $source",
                vec![
                    ("trigger", value(trigger_id.to_string())),
                    ("source", value(source_id.to_string())),
                ],
                "ORDER BY created_at ASC LIMIT 1",
            )
            .await?
            .into_iter()
            .next())
    }

    pub async fn get_ticket_by_slug(&self, slug: &str) -> SuperagentResult<Option<Ticket>> {
        Ok(self
            .select(
                "superagent_ticket",
                "short_slug = $slug",
                vec![("slug", value(slug.to_string()))],
                "LIMIT 1",
            )
            .await?
            .into_iter()
            .next())
    }

    pub async fn update_ticket_stage(
        &self,
        ticket_id: &str,
        stage: TicketStage,
    ) -> SuperagentResult<()> {
        let stage_str = serde_json::to_string(&stage).unwrap_or_else(|_| "\"queued\"".into());
        let now = Utc::now().to_rfc3339();
        self.update(
            "superagent_ticket",
            ticket_id,
            "stage = $stage, updated_at = $now",
            "ended_at IS NONE",
            vec![
                (
                    "stage",
                    value(serde_json::from_str::<Value>(&stage_str).map_err(|e| e.to_string())?),
                ),
                ("now", value(now)),
            ],
        )
        .await
    }

    pub async fn update_ticket_report(
        &self,
        ticket_id: &str,
        report: AssignmentReport,
    ) -> SuperagentResult<()> {
        let report_json = serde_json::to_string(&report).map_err(|e| e.to_string())?;
        let now = Utc::now().to_rfc3339();
        self.update(
            "superagent_ticket",
            ticket_id,
            "latest_report = $report, updated_at = $now",
            "ended_at IS NONE",
            vec![
                (
                    "report",
                    value(serde_json::from_str::<Value>(&report_json).map_err(|e| e.to_string())?),
                ),
                ("now", value(now)),
            ],
        )
        .await
    }

    pub async fn end_ticket(&self, ticket_id: &str, reason: &str) -> SuperagentResult<()> {
        self.end_ticket_inner(ticket_id, reason, None).await
    }

    pub async fn end_ticket_with_outcome(
        &self,
        ticket_id: &str,
        outcome: crate::stage::Outcome,
        reason: &str,
    ) -> SuperagentResult<()> {
        self.end_ticket_inner(ticket_id, reason, Some(outcome.as_str().to_string()))
            .await
    }

    async fn end_ticket_inner(
        &self,
        ticket_id: &str,
        reason: &str,
        outcome: Option<String>,
    ) -> SuperagentResult<()> {
        // `ended_at`/`updated_at` are RFC 3339 string columns; datetimes are
        // only coerced into string columns on CREATE, not on UPDATE.
        let now = Utc::now().to_rfc3339();
        self.update(
            "superagent_ticket",
            ticket_id,
            "ended_at = $now, end_reason = $reason, end_outcome = $outcome, updated_at = $now",
            "ended_at IS NONE",
            vec![
                ("now", value(now)),
                ("reason", value(reason.to_string())),
                (
                    "outcome",
                    phoenix_storage_surrealdb::engine::optional(outcome),
                ),
            ],
        )
        .await?;
        // Canonical end hook: every caller (panel, router, artifact close)
        // records the retrospective. Retry heals a failed close-time write
        // without changing the original end timestamp or outcome.
        if let Some(ticket) = self.get_ticket(ticket_id).await? {
            if let Err(error) = crate::retrospective::RetrospectiveStore::new(self.clone())
                .record_for_ticket(&ticket, None)
                .await
            {
                tracing::warn!(%ticket_id, %error, "retrospective persistence failed after ticket close");
            }
        }
        Ok(())
    }

    pub async fn get_ticket_outcome(
        &self,
        ticket_id: &str,
    ) -> SuperagentResult<Option<crate::stage::Outcome>> {
        #[derive(Deserialize)]
        struct EndRow {
            #[serde(default)]
            end_outcome: Option<String>,
        }
        let row = self
            .record::<EndRow>("superagent_ticket", ticket_id)
            .await?;
        Ok(row
            .and_then(|r| r.end_outcome)
            .and_then(|s| serde_json::from_value(Value::String(s)).ok()))
    }

    pub async fn list_open_tickets(&self) -> SuperagentResult<Vec<Ticket>> {
        self.select(
            "superagent_ticket",
            "ended_at IS NONE",
            vec![],
            "ORDER BY created_at DESC",
        )
        .await
    }

    // ------------------------------------------------------------------------
    // Assignments
    // ------------------------------------------------------------------------

    pub async fn get_assignment(&self, id: &str) -> SuperagentResult<Option<Assignment>> {
        self.record("superagent_assignment", id).await
    }

    /// Atomic launch fence. Two launchers cannot create two active assignments
    /// for the same ticket, even when their initial read observed an idle row.
    pub async fn try_create_assignment(&self, assignment: &Assignment) -> SuperagentResult<bool> {
        let record = self.scoped_record(&assignment.id, assignment)?;
        let ticket_key = self.id("superagent_ticket", &assignment.ticket_id);
        let assignment_key = self.id("superagent_assignment", &assignment.id);
        let scope_id = self.scope_id();
        for attempt in 0..4 {
            let record = record.clone();
            let ticket = assignment.ticket_id.clone();
            let id = assignment_key.clone();
            let ticket_key = ticket_key.clone();
            let scope = scope_id.clone();
            let result = self.engine.transaction(move |tx| Box::pin(async move {
                let mut response = tx.query("SELECT * FROM $id WHERE (scope_id ?? 'local') = $scope AND ended_at IS NONE LIMIT 1;")
                    .bind(("id", value(ticket_key))).bind(("scope", value(scope.clone())))
                    .await.map_err(|e| phoenix_storage_surrealdb::SurrealError::Query(e.to_string()))?
                    .check().map_err(|e| phoenix_storage_surrealdb::SurrealError::Query(e.to_string()))?;
                let rows: Vec<surrealdb::types::Value> = response.take(0)
                    .map_err(|e| phoenix_storage_surrealdb::SurrealError::Query(e.to_string()))?;
                if rows.is_empty() { return Ok(false); }
                let mut response = tx.query("SELECT * FROM superagent_assignment WHERE (scope_id ?? 'local') = $scope AND ticket_id = $ticket AND status != 'ended' LIMIT 1;")
                    .bind(("ticket", value(ticket.clone()))).bind(("scope", value(scope.clone())))
                    .await.map_err(|e| phoenix_storage_surrealdb::SurrealError::Query(e.to_string()))?
                    .check().map_err(|e| phoenix_storage_surrealdb::SurrealError::Query(e.to_string()))?;
                let rows: Vec<surrealdb::types::Value> = response.take(0)
                    .map_err(|e| phoenix_storage_surrealdb::SurrealError::Query(e.to_string()))?;
                if !rows.is_empty() { return Ok(false); }
                let mut response = tx.query("SELECT * FROM superagent_ticket_approval WHERE (scope_id ?? 'local') = $scope AND ticket_id = $ticket AND resolved = false LIMIT 1;")
                    .bind(("ticket", value(ticket))).bind(("scope", value(scope)))
                    .await.map_err(|e| phoenix_storage_surrealdb::SurrealError::Query(e.to_string()))?
                    .check().map_err(|e| phoenix_storage_surrealdb::SurrealError::Query(e.to_string()))?;
                let rows: Vec<surrealdb::types::Value> = response.take(0)
                    .map_err(|e| phoenix_storage_surrealdb::SurrealError::Query(e.to_string()))?;
                if !rows.is_empty() { return Ok(false); }
                tx.query("CREATE $id CONTENT $record;")
                    .bind(("id", value(id)))
                    .bind(("record", value(record)))
                    .await.map_err(|e| phoenix_storage_surrealdb::SurrealError::Query(e.to_string()))?
                    .check().map_err(|e| phoenix_storage_surrealdb::SurrealError::Query(e.to_string()))?;
                Ok(true)
            })).await;
            match result {
                Ok(created) => return Ok(created),
                Err(error)
                    if attempt < 3 && error.to_string().to_lowercase().contains("conflict") => {}
                Err(error) => return Err(error.to_string()),
            }
        }
        Err("assignment admission kept conflicting".into())
    }

    pub async fn bind_assignment_runtime(
        &self,
        binding: &crate::engine::runtime::AssignmentRuntimeBinding,
    ) -> SuperagentResult<()> {
        binding.validate()?;
        if binding.scope != self.scope {
            return Err("runtime binding belongs to a different owner/project repository".into());
        }
        let assignment = self
            .get_active_assignment_for_ticket(&binding.ticket_id)
            .await?
            .ok_or_else(|| "runtime binding requires an active assignment".to_string())?;
        let authority = self
            .get_ticket_authority(&binding.ticket_id)
            .await?
            .ok_or_else(|| "runtime binding requires a sealed ticket authority".to_string())?;
        if assignment.id != binding.assignment_id
            || authority.mandate.version != binding.policy_version
        {
            return Err(
                "runtime binding does not match the active assignment and sealed mandate".into(),
            );
        }
        let mut binding = binding.clone();
        binding.id = crate::ids::key(&["runtime-binding", &binding.assignment_id]);
        self.save_first_wins("superagent_runtime_binding", &binding.id, &binding)
            .await?;
        if self
            .get_runtime_binding(&binding.assignment_id)
            .await?
            .as_ref()
            != Some(&binding)
        {
            return Err("assignment runtime correlation is immutable".into());
        }
        Ok(())
    }

    pub async fn get_runtime_binding(
        &self,
        assignment_id: &str,
    ) -> SuperagentResult<Option<crate::engine::runtime::AssignmentRuntimeBinding>> {
        let id = crate::ids::key(&["runtime-binding", assignment_id]);
        self.record("superagent_runtime_binding", &id).await
    }

    pub async fn runtime_binding_for_context(
        &self,
        context: &phoenix_plugin_sdk::PhoenixToolContext,
    ) -> SuperagentResult<Option<crate::engine::runtime::AssignmentRuntimeBinding>> {
        let (Some(owner), Some(thread), Some(run)) =
            (&context.owner_id, context.thread_id, context.run_id)
        else {
            return Ok(None);
        };
        let rows = self
            .select(
                "superagent_runtime_binding",
                "scope.owner_id = $owner AND thread_id = $thread AND run_id = $run",
                vec![
                    ("owner", value(owner.clone())),
                    ("thread", value(thread.to_string())),
                    ("run", value(run.to_string())),
                ],
                "LIMIT 2",
            )
            .await?;
        if rows.len() > 1 {
            return Err("runtime caller has ambiguous assignment ownership".into());
        }
        Ok(rows.into_iter().next())
    }

    pub async fn list_ticket_runtime_bindings(
        &self,
        ticket_id: &str,
    ) -> SuperagentResult<Vec<crate::engine::runtime::AssignmentRuntimeBinding>> {
        self.select(
            "superagent_runtime_binding",
            "ticket_id = $ticket",
            vec![("ticket", value(ticket_id.to_string()))],
            "ORDER BY at ASC LIMIT 512",
        )
        .await
    }

    pub async fn interrupted_assignments(&self) -> SuperagentResult<Vec<Assignment>> {
        self.select(
            "superagent_assignment",
            "status != 'ended'",
            vec![],
            "ORDER BY started_at ASC LIMIT 256",
        )
        .await
    }

    pub async fn mark_assignment_interrupted(&self, assignment_id: &str) -> SuperagentResult<()> {
        self.update(
            "superagent_assignment",
            assignment_id,
            "interrupted = true, status = 'ended', completed_at = $now",
            "status != 'ended'",
            vec![("now", value(Utc::now().to_rfc3339()))],
        )
        .await
    }

    pub async fn create_assignment(&self, assignment: &Assignment) -> SuperagentResult<()> {
        self.upsert_record("superagent_assignment", &assignment.id, assignment)
            .await
    }

    pub async fn get_active_assignment_for_ticket(
        &self,
        ticket_id: &str,
    ) -> SuperagentResult<Option<Assignment>> {
        let assignments = self
            .select::<Assignment>(
                "superagent_assignment",
                "ticket_id = $ticket AND status != 'ended'",
                vec![("ticket", value(ticket_id.to_string()))],
                "LIMIT 1",
            )
            .await?;
        Ok(assignments.into_iter().next())
    }

    pub async fn end_assignment(
        &self,
        assignment_id: &str,
        report: Option<AssignmentReport>,
    ) -> SuperagentResult<()> {
        let report = report
            .map(serde_json::to_value)
            .transpose()
            .map_err(|error| error.to_string())?;
        self.update("superagent_assignment", assignment_id,
            "status = 'ended', completed_at = $now, latest_report = IF $report = NONE THEN latest_report ELSE $report END", "status != 'ended'",
            vec![("now", value(Utc::now().to_rfc3339())), ("report", phoenix_storage_surrealdb::engine::optional(report))]).await
    }

    // ------------------------------------------------------------------------
    // Outbox
    // ------------------------------------------------------------------------

    pub async fn enqueue_outbox(&self, item: &OutboxItem) -> SuperagentResult<()> {
        self.upsert_record("superagent_outbox", &item.id, item)
            .await
    }

    pub async fn fetch_due_outbox(&self, limit: usize) -> SuperagentResult<Vec<OutboxItem>> {
        // `next_attempt_at` is stored as an RFC 3339 string (the writer sends
        // chrono JSON), so it is cast back to a datetime for the due
        // comparison. Receipt rows (which always set `status`) are not legacy
        // outbox items and are excluded so the decode below stays total.
        self.select(
            "superagent_outbox",
            "delivered_at IS NONE AND status IS NONE AND <datetime>next_attempt_at <= time::now()",
            vec![("limit", value(limit.clamp(1, 512) as i64))],
            "LIMIT $limit",
        )
        .await
    }

    pub async fn mark_outbox_delivered(
        &self,
        id: &str,
        receipt: Option<Value>,
    ) -> SuperagentResult<()> {
        self.update(
            "superagent_outbox",
            id,
            "delivered_at = $now, receipt = IF $receipt = NONE THEN receipt ELSE $receipt END",
            "true",
            vec![
                ("now", value(Utc::now().to_rfc3339())),
                (
                    "receipt",
                    phoenix_storage_surrealdb::engine::optional(receipt),
                ),
            ],
        )
        .await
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
        let next_attempt =
            (Utc::now() + chrono::Duration::seconds(next_attempt_seconds as i64)).to_rfc3339();
        self.update(
            "superagent_outbox",
            id,
            "attempts = $attempts, next_attempt_at = $next, last_error = $error",
            "true",
            vec![
                ("attempts", value(attempts as i64)),
                ("next", value(next_attempt)),
                ("error", value(error.to_string())),
            ],
        )
        .await
    }

    // ------------------------------------------------------------------------
    // Policy
    // ------------------------------------------------------------------------

    pub async fn get_active_policy(&self) -> SuperagentResult<Option<Policy>> {
        Ok(self
            .select(
                "superagent_policy",
                "is_active = true",
                vec![],
                "ORDER BY created_at DESC LIMIT 1",
            )
            .await?
            .into_iter()
            .next())
    }

    pub async fn save_policy(&self, policy: &Policy) -> SuperagentResult<()> {
        let logical_id = uuid::Uuid::new_v4().to_string();
        let key = self.id("superagent_policy", &logical_id);
        let mut content = self.scoped_record(&logical_id, policy)?;
        let scope = self.scope_id();
        content["is_active"] = Value::Bool(true);
        // Deactivate + create in one transaction: an invalid new policy must
        // never leave the previously active policy switched off.
        self.engine
            .transaction(move |tx| {
                Box::pin(async move {
                    tx.query("UPDATE superagent_policy SET is_active = false WHERE (scope_id ?? 'local') = $scope;")
                        .bind(("scope", value(scope)))
                        .await
                        .map_err(|e| phoenix_storage_surrealdb::SurrealError::Query(e.to_string()))?
                        .check()
                        .map_err(|e| {
                            phoenix_storage_surrealdb::SurrealError::Query(e.to_string())
                        })?;
                    tx.query("CREATE $id CONTENT $record;")
                        .bind(("id", value(key)))
                        .bind(("record", value(content)))
                        .await
                        .map_err(|e| phoenix_storage_surrealdb::SurrealError::Query(e.to_string()))?
                        .check()
                        .map_err(|e| {
                            phoenix_storage_surrealdb::SurrealError::Query(e.to_string())
                        })?;
                    Ok(())
                })
            })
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
        self.select(
            "superagent_trigger",
            "true",
            vec![("limit", value(limit.min(10_000) as i64))],
            "ORDER BY received_at DESC LIMIT $limit",
        )
        .await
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
        if let Some(mut existing) = self
            .record::<RetrospectiveRecord>("superagent_retrospective", &record.id)
            .await?
        {
            let indexed = existing.indexed_at.take();
            let mut incoming: RetrospectiveRecord =
                serde_json::from_value(content.clone()).map_err(|error| error.to_string())?;
            incoming.workspace = self.scope.workspace.clone();
            incoming.project = self.scope.project.clone();
            incoming.indexed_at = None;
            if existing == incoming {
                if let Some(indexed) = indexed {
                    content["indexed_at"] = Value::String(indexed);
                }
            }
        }
        self.upsert_record("superagent_retrospective", &record.id, &content)
            .await
    }

    pub async fn pending_retrospective_projections(
        &self,
    ) -> SuperagentResult<Vec<RetrospectiveRecord>> {
        self.select(
            "superagent_retrospective",
            "indexed_at IS NONE",
            vec![],
            "ORDER BY at ASC LIMIT 8",
        )
        .await
    }

    pub async fn mark_retrospective_projected(&self, id: &str) -> SuperagentResult<()> {
        self.update(
            "superagent_retrospective",
            id,
            "indexed_at = $now",
            "indexed_at IS NONE",
            vec![("now", value(Utc::now().to_rfc3339()))],
        )
        .await
    }

    /// Fetch the retrospective recorded for one ticket, if any (the
    /// deterministic-id read of [`Self::save_retrospective`]).
    pub async fn retrospective_for_ticket(
        &self,
        ticket_id: &str,
    ) -> SuperagentResult<Option<RetrospectiveRecord>> {
        let id = crate::ids::key(&["retrospective", ticket_id]);
        self.record("superagent_retrospective", &id).await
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
        self.select(
            "superagent_retrospective",
            "($after = NONE OR at < $after)",
            vec![
                (
                    "after",
                    phoenix_storage_surrealdb::engine::optional(after.map(str::to_string)),
                ),
                ("limit", value(limit.min(10_000) as i64)),
            ],
            "ORDER BY at DESC LIMIT $limit",
        )
        .await
    }

    // ------------------------------------------------------------------------
    // E1 cost ledger (superagent_cost)
    // ------------------------------------------------------------------------

    /// Save one cost record (E1). The record id is deterministic from
    /// `(ticket, role, request)`
    /// (`crate::cost_ledger::CostLedger::record_id`), so a retried
    /// write of the same logical call UPSERTs onto the same row — first
    /// writer wins (C3).
    pub async fn save_cost_record(
        &self,
        record: &crate::cost_ledger::CostRecord,
    ) -> SuperagentResult<()> {
        self.save_first_wins("superagent_cost", &record.id, record)
            .await
    }

    /// One cost record by id.
    pub async fn get_cost_record(
        &self,
        id: &str,
    ) -> SuperagentResult<Option<crate::cost_ledger::CostRecord>> {
        self.record("superagent_cost", id).await
    }

    /// Every cost row of one ticket, oldest first (`at` ASC), capped at
    /// `limit`.
    pub async fn cost_records_for_ticket(
        &self,
        ticket_id: &str,
        limit: usize,
    ) -> SuperagentResult<Vec<crate::cost_ledger::CostRecord>> {
        self.rows(
            "SELECT * FROM superagent_cost WHERE (scope_id ?? 'local') = $scope AND ticket_id = $ticket ORDER BY at ASC LIMIT $limit;",
            vec![
                ("ticket", value(ticket_id.to_string())),
                ("limit", value(limit.min(10_000) as i64)),
            ],
        )
        .await
    }

    /// Cost rows whose `at` RFC 3339 string falls in `[start, end)` — the
    /// uniform-UTC-offset string range the writers guarantee (the documented
    /// `superagent_shadow_audit` convention), backing the per-day totals.
    pub async fn cost_records_between(
        &self,
        start_inclusive: &str,
        end_exclusive: &str,
        limit: usize,
    ) -> SuperagentResult<Vec<crate::cost_ledger::CostRecord>> {
        self.select(
            "superagent_cost",
            "at >= $start AND at < $end",
            vec![
                ("start", value(start_inclusive.to_string())),
                ("end", value(end_exclusive.to_string())),
                ("limit", value(limit.min(10_000) as i64)),
            ],
            "ORDER BY at ASC LIMIT $limit",
        )
        .await
    }

    // ------------------------------------------------------------------------
    // Shadow audits (A5 would-have-done feed + promotion cards)
    // ------------------------------------------------------------------------

    /// Save one would-accept observation (A5). The record id is deterministic
    /// from `(decision_id, rule_id)` (`crate::ids::key`, stamped by the
    /// coordinator's observe path), so re-persisting the same observation
    /// UPSERTs onto the same row — idempotent by construction (C3).
    pub async fn save_shadow_audit(&self, audit: &ShadowAuditRecord) -> SuperagentResult<()> {
        self.save_first_wins("superagent_shadow_audit", &audit.id, audit)
            .await
    }

    pub async fn get_shadow_audit(&self, id: &str) -> SuperagentResult<Option<ShadowAuditRecord>> {
        self.record("superagent_shadow_audit", id).await
    }
    pub async fn review_shadow_audit(
        &self,
        id: &str,
        signals: &crate::shadow::PrecisionSignals,
    ) -> SuperagentResult<()> {
        self.update(
            "superagent_shadow_audit",
            id,
            "precision_signals = $signals",
            "true",
            vec![(
                "signals",
                value(serde_json::to_value(signals).map_err(|e| e.to_string())?),
            )],
        )
        .await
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
        self.select(
            "superagent_shadow_audit",
            "($after = NONE OR evaluated_at < $after)",
            vec![
                (
                    "after",
                    phoenix_storage_surrealdb::engine::optional(after.map(str::to_string)),
                ),
                ("limit", value(limit.min(10_000) as i64)),
            ],
            "ORDER BY evaluated_at DESC LIMIT $limit",
        )
        .await
    }

    // ------------------------------------------------------------------------
    // Ticket approvals (A7 person/approval stage)
    // ------------------------------------------------------------------------

    /// Save a ticket's approval state (A7). The record id is deterministic
    /// from the ticket id (`crate::ids::key`), so re-requesting an approval
    /// UPSERTs onto the same row; resolving writes the decision through
    /// [`Self::resolve_ticket_approval`].
    pub async fn save_ticket_approval(&self, approval: &TicketApproval) -> SuperagentResult<()> {
        self.upsert_record("superagent_ticket_approval", &approval.id, approval)
            .await
    }

    /// The ticket's pending (unresolved) approval request, if any — the
    /// durable `person/approval` stage marker.
    pub async fn get_pending_ticket_approval(
        &self,
        ticket_id: &str,
    ) -> SuperagentResult<Option<TicketApproval>> {
        Ok(self
            .select(
                "superagent_ticket_approval",
                "ticket_id = $ticket AND resolved = false",
                vec![("ticket", value(ticket_id.to_string()))],
                "LIMIT 1",
            )
            .await?
            .into_iter()
            .next())
    }

    /// Every pending (unresolved) approval request — the `person/approval`
    /// rows of the panel's needs-human feed.
    pub async fn list_pending_ticket_approvals(&self) -> SuperagentResult<Vec<TicketApproval>> {
        self.select(
            "superagent_ticket_approval",
            "resolved = false",
            vec![],
            "ORDER BY requested_at ASC",
        )
        .await
    }

    /// The ticket's approval row in any state (pending or resolved) — the
    /// durable record of the A7 decision for the panel and tests.
    pub async fn get_ticket_approval(
        &self,
        ticket_id: &str,
    ) -> SuperagentResult<Option<TicketApproval>> {
        Ok(self
            .select(
                "superagent_ticket_approval",
                "ticket_id = $ticket",
                vec![("ticket", value(ticket_id.to_string()))],
                "ORDER BY requested_at DESC LIMIT 1",
            )
            .await?
            .into_iter()
            .next())
    }

    /// Record a person's decision on the ticket's pending approval (A7):
    /// stores the [`ApprovalRecord`] and flips the row to `resolved`. The
    /// decision is a durable fact on the approval row, not a chat message.
    pub async fn resolve_ticket_approval(
        &self,
        ticket_id: &str,
        approval: &ApprovalRecord,
    ) -> SuperagentResult<()> {
        if self
            .try_resolve_ticket_approval(ticket_id, approval)
            .await?
        {
            Ok(())
        } else {
            Err("approval was already resolved or is not pending".into())
        }
    }

    pub async fn try_resolve_ticket_approval(
        &self,
        ticket_id: &str,
        approval: &ApprovalRecord,
    ) -> SuperagentResult<bool> {
        let rows = self.rows::<TicketApproval>(
            "UPDATE superagent_ticket_approval SET resolved = true, approval = $approval WHERE (scope_id ?? 'local') = $scope AND ticket_id = $ticket AND resolved = false RETURN AFTER;",
            vec![("ticket", value(ticket_id.to_string())),
                ("approval", value(serde_json::to_value(approval).map_err(|e| e.to_string())?))]
        ).await?;
        Ok(!rows.is_empty())
    }

    /// Immutable first-writer insert for the new records. Bound ids and JSON
    /// CONTENT; no null Option fields and no tagged driver serialization.
    async fn save_first_wins<T: Serialize>(
        &self,
        table: &'static str,
        id: &str,
        record: &T,
    ) -> SuperagentResult<()> {
        let key = self.id(table, id);
        let content = self.scoped_record(id, record)?;
        let scope = self.scope_id();
        for attempt in 0..4 {
            let id = key.clone();
            let content = content.clone();
            let scope = scope.clone();
            let result = self
                .engine
                .transaction(move |tx| {
                    Box::pin(async move {
                        let mut response = tx
                            .query("SELECT * FROM $id LIMIT 1;")
                            .bind(("id", value(id.clone())))
                            .await
                            .map_err(|e| {
                                phoenix_storage_surrealdb::SurrealError::Query(e.to_string())
                            })?
                            .check()
                            .map_err(|e| {
                                phoenix_storage_surrealdb::SurrealError::Query(e.to_string())
                            })?;
                        let rows: Vec<surrealdb::types::Value> = response.take(0).map_err(|e| {
                            phoenix_storage_surrealdb::SurrealError::Query(e.to_string())
                        })?;
                        if rows.first().is_some_and(|row| {
                            row.clone()
                                .into_json_value()
                                .get("scope_id")
                                .and_then(Value::as_str)
                                .unwrap_or("local")
                                != scope
                        }) {
                            return Err(phoenix_storage_surrealdb::SurrealError::Record(
                                "record identity belongs to another owner/project scope".into(),
                            ));
                        }
                        if rows.is_empty() {
                            tx.query("CREATE $id CONTENT $record;")
                                .bind(("id", value(id)))
                                .bind(("record", value(content)))
                                .await
                                .map_err(|e| {
                                    phoenix_storage_surrealdb::SurrealError::Query(e.to_string())
                                })?
                                .check()
                                .map_err(|e| {
                                    phoenix_storage_surrealdb::SurrealError::Query(e.to_string())
                                })?;
                        }
                        Ok(())
                    })
                })
                .await;
            match result {
                Ok(()) => return Ok(()),
                Err(error)
                    if attempt < 3 && error.to_string().to_lowercase().contains("conflict") => {}
                Err(error) => return Err(error.to_string()),
            }
        }
        Err("record insert kept conflicting".into())
    }

    pub async fn save_ticket_authority(
        &self,
        record: &TicketAuthorityRecord,
    ) -> SuperagentResult<()> {
        let mut record = record.clone();
        record.id = crate::ids::key(&["ticket-authority", &record.ticket_id]);
        self.save_first_wins("superagent_ticket_authority", &record.id, &record)
            .await
    }
    pub async fn get_ticket_authority(
        &self,
        ticket_id: &str,
    ) -> SuperagentResult<Option<TicketAuthorityRecord>> {
        let id = crate::ids::key(&["ticket-authority", ticket_id]);
        self.record("superagent_ticket_authority", &id).await
    }
    pub async fn save_worker_input(&self, record: &WorkerInputRecord) -> SuperagentResult<()> {
        self.save_first_wins("superagent_worker_input", &record.id, record)
            .await
    }
    pub async fn pending_worker_inputs(
        &self,
        ticket_id: &str,
        limit: usize,
    ) -> SuperagentResult<Vec<WorkerInputRecord>> {
        self.select(
            "superagent_worker_input",
            "ticket_id = $ticket AND consumed_at IS NONE",
            vec![
                ("ticket", value(ticket_id.to_string())),
                ("limit", value(limit.clamp(1, 50) as i64)),
            ],
            "ORDER BY at ASC, id ASC LIMIT $limit",
        )
        .await
    }
    pub async fn mark_worker_input_consumed(&self, id: &str) -> SuperagentResult<()> {
        self.update(
            "superagent_worker_input",
            id,
            "consumed_at = $now",
            "consumed_at IS NONE",
            vec![("now", value(Utc::now().to_rfc3339()))],
        )
        .await
    }
    pub async fn get_worker_input(&self, id: &str) -> SuperagentResult<Option<WorkerInputRecord>> {
        self.record("superagent_worker_input", id).await
    }
    pub async fn save_decision(&self, record: &DecisionRecord) -> SuperagentResult<()> {
        self.save_first_wins("superagent_decision", &record.id, record)
            .await
    }
    pub async fn latest_decision_for_trigger(
        &self,
        trigger_id: &str,
    ) -> SuperagentResult<Option<DecisionRecord>> {
        Ok(self
            .select::<DecisionRecord>(
                "superagent_decision",
                "trigger_id = $trigger",
                vec![("trigger", value(trigger_id.to_string()))],
                "ORDER BY at DESC LIMIT 1",
            )
            .await?
            .into_iter()
            .next())
    }

    pub async fn shadow_audits_for_decision(
        &self,
        decision_id: &str,
    ) -> SuperagentResult<Vec<ShadowAuditRecord>> {
        self.select(
            "superagent_shadow_audit",
            "decision_id = $decision",
            vec![("decision", value(decision_id.to_string()))],
            "ORDER BY evaluated_at ASC LIMIT 50",
        )
        .await
    }

    /// Metadata-only audit through the canonical storage-owned audit
    /// repository. No prompt, path, command, secret, or model output is logged.
    #[allow(clippy::too_many_arguments)]
    pub async fn record_capability_event(
        &self,
        ticket_id: &str,
        action: &str,
        actor: phoenix_core::AuditActor,
        actor_id: &str,
        event_key: &str,
        outcome: phoenix_core::AuditOutcome,
    ) -> SuperagentResult<()> {
        use phoenix_storage_surrealdb::AuditReadRepository;
        let logical_id = crate::ids::key(&["capability-audit", ticket_id, action, event_key]);
        let id = if self.scope.is_legacy_local() {
            logical_id
        } else {
            self.scope.key("capability-audit", &logical_id)
        };
        let mut event = phoenix_core::AuditEvent::new(
            phoenix_core::AuditKind::ToolAction,
            outcome,
            action,
            format!("phoenix.superagent:{id}"),
            1,
        )
        .with_actor(actor, actor_id)
        .with_summary(format!("{action} for superagent ticket"));
        event.id = id;
        event.run_id = Some(ticket_id.to_string());
        let audit = phoenix_storage_surrealdb::SurrealAuditRepository::new(
            phoenix_storage_surrealdb::SurrealCoreStore::new(self.engine.as_ref().clone()),
        );
        audit
            .append(&self.scope.owner_id, &event)
            .await
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

fn value_json(value: impl Into<String>) -> Value {
    Value::String(value.into())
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

    fn project(repo: &SuperagentRepository, name: &str) -> SuperagentRepository {
        repo.for_scope(crate::engine::runtime::RuntimeScope {
            project: name.into(),
            ..Default::default()
        })
        .unwrap()
    }

    fn source() -> Source {
        Source {
            id: "shared-source".into(),
            kind: crate::domain::model::SourceKind::Webhook,
            name: "Shared source name".into(),
            enabled: true,
            config: serde_json::json!({}),
            bot_identities: Vec::new(),
            read_cursor: None,
            created_at: Utc::now(),
            updated_at: Utc::now(),
        }
    }

    #[tokio::test]
    async fn project_sources_threads_and_cursors_are_isolated_with_compatible_logical_ids() {
        let local = test_repo().await;
        let alpha = project(&local, "alpha");
        let beta = project(&local, "beta");
        alpha.upsert_source(&source()).await.unwrap();
        beta.upsert_source(&source()).await.unwrap();
        assert_eq!(
            alpha.get_source("shared-source").await.unwrap().unwrap().id,
            "shared-source"
        );
        assert!(alpha
            .advance_source_cursor("shared-source", None, "alpha-cursor")
            .await
            .unwrap());
        assert_eq!(
            beta.get_source("shared-source")
                .await
                .unwrap()
                .unwrap()
                .read_cursor,
            None
        );
        let a = alpha
            .get_or_create_thread("shared-source", "same-thread", Some("alpha".into()))
            .await
            .unwrap();
        let b = beta
            .get_or_create_thread("shared-source", "same-thread", Some("beta".into()))
            .await
            .unwrap();
        assert_eq!(
            a.id, b.id,
            "logical thread identity remains source-compatible"
        );
        assert_eq!(
            alpha
                .get_thread(&a.id)
                .await
                .unwrap()
                .unwrap()
                .title
                .as_deref(),
            Some("alpha")
        );
        assert_eq!(
            beta.get_thread(&b.id)
                .await
                .unwrap()
                .unwrap()
                .title
                .as_deref(),
            Some("beta")
        );
        assert!(local.list_sources().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn changing_one_project_policy_does_not_deactivate_another_project() {
        let local = test_repo().await;
        let alpha = project(&local, "alpha");
        let beta = project(&local, "beta");
        let mut policy = Policy::default();
        policy.version = "alpha-policy".into();
        alpha.save_policy(&policy).await.unwrap();
        policy.version = "beta-policy".into();
        beta.save_policy(&policy).await.unwrap();
        assert_eq!(
            alpha.get_active_policy().await.unwrap().unwrap().version,
            "alpha-policy"
        );
        assert_eq!(
            beta.get_active_policy().await.unwrap().unwrap().version,
            "beta-policy"
        );
        assert!(local.get_active_policy().await.unwrap().is_none());
    }

    #[tokio::test]
    async fn project_shadow_reviews_and_worker_inputs_do_not_cross_scopes() {
        let local = test_repo().await;
        let alpha = project(&local, "alpha");
        let beta = project(&local, "beta");
        let row = audit("same-decision", "same-rule", "2026-01-01T00:00:00Z");
        alpha.save_shadow_audit(&row).await.unwrap();
        beta.save_shadow_audit(&row).await.unwrap();
        let mut review = crate::shadow::PrecisionSignals::default();
        review.human_overrode = Some(true);
        alpha.review_shadow_audit(&row.id, &review).await.unwrap();
        assert_eq!(
            alpha
                .get_shadow_audit(&row.id)
                .await
                .unwrap()
                .unwrap()
                .precision_signals
                .human_overrode,
            Some(true)
        );
        assert_eq!(
            beta.get_shadow_audit(&row.id)
                .await
                .unwrap()
                .unwrap()
                .precision_signals
                .human_overrode,
            None
        );
        let input = WorkerInputRecord {
            id: "same-input".into(),
            ticket_id: "same-ticket".into(),
            text: "context".into(),
            event: "context".into(),
            at: Utc::now().to_rfc3339(),
            ..Default::default()
        };
        alpha.save_worker_input(&input).await.unwrap();
        beta.save_worker_input(&input).await.unwrap();
        alpha.mark_worker_input_consumed(&input.id).await.unwrap();
        assert!(alpha
            .pending_worker_inputs("same-ticket", 10)
            .await
            .unwrap()
            .is_empty());
        assert_eq!(
            beta.pending_worker_inputs("same-ticket", 10)
                .await
                .unwrap()
                .len(),
            1
        );
    }

    #[tokio::test]
    async fn project_effect_claims_and_outbound_receipts_have_separate_fences() {
        use crate::{
            durable_store::DurableStore,
            effects::Effects,
            receipts::{Outbox, OutboxReceipt, ReceiptStatus},
        };
        let repo = test_repo().await;
        let alpha_store = DurableStore::new(repo.engine().clone())
            .for_scope(project(&repo, "alpha").scope().clone())
            .unwrap();
        let beta_store = DurableStore::new(repo.engine().clone())
            .for_scope(project(&repo, "beta").scope().clone())
            .unwrap();
        alpha_store.apply_schema().await.unwrap();
        let alpha = Effects::new(alpha_store.clone());
        let beta = Effects::new(beta_store.clone());
        alpha
            .enqueue(
                "launch",
                "same-effect",
                serde_json::json!({"project":"alpha"}),
            )
            .await
            .unwrap();
        beta.enqueue(
            "launch",
            "same-effect",
            serde_json::json!({"project":"beta"}),
        )
        .await
        .unwrap();
        let a = alpha
            .claim("launch", 10, Utc::now().timestamp_millis())
            .await
            .unwrap();
        let b = beta
            .claim("launch", 10, Utc::now().timestamp_millis())
            .await
            .unwrap();
        assert_eq!(a.len(), 1);
        assert_eq!(b.len(), 1);
        assert_eq!(a[0].payload["project"], "alpha");
        assert_eq!(b[0].payload["project"], "beta");
        let a_outbox = Outbox::new(alpha_store, alpha);
        let b_outbox = Outbox::new(beta_store, beta);
        let receipt = OutboxReceipt {
            id: "same-receipt".into(),
            ticket_id: "same-ticket".into(),
            destination: "same-destination".into(),
            purpose: "ack".into(),
            status: ReceiptStatus::Pending,
            seq: 0,
            attempts: 0,
            drop_reason: None,
        };
        a_outbox.send(&receipt).await.unwrap();
        b_outbox.send(&receipt).await.unwrap();
        a_outbox.mark_sent(&receipt.id).await.unwrap();
        assert_eq!(
            b_outbox
                .get_receipt(&receipt.id)
                .await
                .unwrap()
                .unwrap()
                .status,
            ReceiptStatus::Pending
        );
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
        assert!(repo
            .get_pending_ticket_approval("t1")
            .await
            .expect("pending")
            .is_none());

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
        assert!(repo
            .list_pending_ticket_approvals()
            .await
            .expect("list")
            .is_empty());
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
