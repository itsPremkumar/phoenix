//! SurrealDB Schema Definitions and Migrations for Phoenix Superagent.

/// SurrealQL schema migration statements executed on engine startup.
///
/// Type conventions (SurrealDB 3.3.5, verified empirically against the
/// in-memory engine):
///
/// * **JSON `CONTENT` strings are never coerced to `datetime`** ("Couldn't
///   coerce value ... Expected `datetime` but found `'...'`"), and this
///   repository writes `chrono::DateTime` as RFC 3339 strings through
///   `CONTENT {json}`. Every datetime column a serde-struct writer feeds is
///   therefore `option<string>` (RFC 3339), and the writers send RFC 3339
///   strings for it (SurrealDB coerces a `time::now()` datetime into such a
///   column only on CREATE — an UPDATE of an existing row rejects it — so
///   `storage::repository` never sends datetimes to these columns). Columns
///   only written by SurrealQL expressions (`superagent_policy.created_at`)
///   stay `datetime`.
/// * **`DEFAULT time::now()` is rejected on an `option<string>` column** the
///   moment the default is applied ("Expected `none | string` but found
///   `d'...'`"), so these columns carry no default; their writers always
///   send the field.
/// * **Explicit JSON `null` is rejected even for `option<...>` columns**
///   ("Expected `none | int` but found `NULL`"), so Option fields of the
///   record structs are `skip_serializing_if` (see `domain::model`).
/// * **Non-flexible `object` columns strictly validate nested fields** —
///   including inside `array<object>` items (`rules[1].description`) — so
///   every object column that receives free-form JSON is `FLEXIBLE`
///   (declared after TYPE, e.g. `TYPE object FLEXIBLE`).
pub const SUPERAGENT_SURREAL_SCHEMA: &str = r#"
-- 1. Sources Table
DEFINE TABLE IF NOT EXISTS superagent_source SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS kind ON TABLE superagent_source TYPE string;
DEFINE FIELD IF NOT EXISTS name ON TABLE superagent_source TYPE string;
DEFINE FIELD IF NOT EXISTS enabled ON TABLE superagent_source TYPE bool DEFAULT true;
DEFINE FIELD IF NOT EXISTS config ON TABLE superagent_source TYPE object FLEXIBLE;
DEFINE FIELD IF NOT EXISTS bot_identities ON TABLE superagent_source TYPE array<string> DEFAULT [];
DEFINE FIELD IF NOT EXISTS read_cursor ON TABLE superagent_source TYPE option<string>;
DEFINE FIELD IF NOT EXISTS created_at ON TABLE superagent_source TYPE option<string>;
DEFINE FIELD IF NOT EXISTS updated_at ON TABLE superagent_source TYPE option<string>;

-- 2. Threads Table
DEFINE TABLE IF NOT EXISTS superagent_thread SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS source_id ON TABLE superagent_thread TYPE string;
DEFINE FIELD IF NOT EXISTS external_id ON TABLE superagent_thread TYPE string;
DEFINE FIELD IF NOT EXISTS title ON TABLE superagent_thread TYPE option<string>;
DEFINE FIELD IF NOT EXISTS eval_in_progress ON TABLE superagent_thread TYPE bool DEFAULT false;
DEFINE FIELD IF NOT EXISTS last_trigger_at ON TABLE superagent_thread TYPE option<string>;
DEFINE INDEX IF NOT EXISTS idx_thread_source_ext ON TABLE superagent_thread COLUMNS source_id, external_id UNIQUE;

-- 3. Triggers Table (Immutable Audit Stream)
DEFINE TABLE IF NOT EXISTS superagent_trigger SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS thread_id ON TABLE superagent_trigger TYPE string;
DEFINE FIELD IF NOT EXISTS external_event_id ON TABLE superagent_trigger TYPE string;
DEFINE FIELD IF NOT EXISTS sender_id ON TABLE superagent_trigger TYPE string;
DEFINE FIELD IF NOT EXISTS sender_name ON TABLE superagent_trigger TYPE string;
DEFINE FIELD IF NOT EXISTS is_bot ON TABLE superagent_trigger TYPE bool DEFAULT false;
DEFINE FIELD IF NOT EXISTS addresses_agent ON TABLE superagent_trigger TYPE bool DEFAULT false;
DEFINE FIELD IF NOT EXISTS payload ON TABLE superagent_trigger TYPE object FLEXIBLE;
DEFINE FIELD IF NOT EXISTS payload_hash ON TABLE superagent_trigger TYPE string;
DEFINE FIELD IF NOT EXISTS received_at ON TABLE superagent_trigger TYPE option<string>;
DEFINE INDEX IF NOT EXISTS idx_trigger_event ON TABLE superagent_trigger COLUMNS thread_id, external_event_id UNIQUE;

-- 4. Policies Table
DEFINE TABLE IF NOT EXISTS superagent_policy SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS version ON TABLE superagent_policy TYPE string;
DEFINE FIELD IF NOT EXISTS accept_mode ON TABLE superagent_policy TYPE string;
DEFINE FIELD IF NOT EXISTS rules ON TABLE superagent_policy TYPE array<object> FLEXIBLE;
DEFINE FIELD IF NOT EXISTS allowed_members ON TABLE superagent_policy TYPE object FLEXIBLE;
DEFINE FIELD IF NOT EXISTS bot_whitelist ON TABLE superagent_policy TYPE object FLEXIBLE;
DEFINE FIELD IF NOT EXISTS admission_matrix ON TABLE superagent_policy TYPE object FLEXIBLE;
DEFINE FIELD IF NOT EXISTS admission_matrix.table ON TABLE superagent_policy TYPE object FLEXIBLE;
DEFINE FIELD IF NOT EXISTS is_active ON TABLE superagent_policy TYPE bool DEFAULT false;
DEFINE FIELD IF NOT EXISTS created_at ON TABLE superagent_policy TYPE datetime DEFAULT time::now();

-- 5. Tickets Table
DEFINE TABLE IF NOT EXISTS superagent_ticket SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS short_slug ON TABLE superagent_ticket TYPE string;
DEFINE FIELD IF NOT EXISTS title ON TABLE superagent_ticket TYPE string;
DEFINE FIELD IF NOT EXISTS domain_kind ON TABLE superagent_ticket TYPE string;
DEFINE FIELD IF NOT EXISTS stage ON TABLE superagent_ticket TYPE string;
DEFINE FIELD IF NOT EXISTS mandate ON TABLE superagent_ticket TYPE object FLEXIBLE;
DEFINE FIELD IF NOT EXISTS origin_trigger_id ON TABLE superagent_ticket TYPE string;
DEFINE FIELD IF NOT EXISTS work_directory ON TABLE superagent_ticket TYPE string;
DEFINE FIELD IF NOT EXISTS channels ON TABLE superagent_ticket TYPE array<string> DEFAULT [];
DEFINE FIELD IF NOT EXISTS active_attention ON TABLE superagent_ticket TYPE option<object> FLEXIBLE;
DEFINE FIELD IF NOT EXISTS latest_report ON TABLE superagent_ticket TYPE option<object> FLEXIBLE;
DEFINE FIELD IF NOT EXISTS ended_at ON TABLE superagent_ticket TYPE option<string>;
DEFINE FIELD IF NOT EXISTS end_reason ON TABLE superagent_ticket TYPE option<string>;
DEFINE FIELD IF NOT EXISTS created_at ON TABLE superagent_ticket TYPE option<string>;
DEFINE FIELD IF NOT EXISTS updated_at ON TABLE superagent_ticket TYPE option<string>;
DEFINE INDEX IF NOT EXISTS idx_ticket_slug ON TABLE superagent_ticket COLUMNS short_slug UNIQUE;

-- 6. Assignments Table
DEFINE TABLE IF NOT EXISTS superagent_assignment SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS ticket_id ON TABLE superagent_assignment TYPE string;
DEFINE FIELD IF NOT EXISTS worker_session_id ON TABLE superagent_assignment TYPE string;
DEFINE FIELD IF NOT EXISTS worker_role ON TABLE superagent_assignment TYPE string;
DEFINE FIELD IF NOT EXISTS status ON TABLE superagent_assignment TYPE string;
DEFINE FIELD IF NOT EXISTS interrupted ON TABLE superagent_assignment TYPE bool DEFAULT false;
DEFINE FIELD IF NOT EXISTS started_at ON TABLE superagent_assignment TYPE option<string>;
DEFINE FIELD IF NOT EXISTS completed_at ON TABLE superagent_assignment TYPE option<string>;
DEFINE FIELD IF NOT EXISTS latest_report ON TABLE superagent_assignment TYPE option<object> FLEXIBLE;

-- 7. Outbox Table (serves BOTH the legacy delivery outbox rows and the C2
-- receipt rows, which only fill the option<> extension fields below — so the
-- legacy-only columns are option<> here too; see durable_store::schema_statements).
DEFINE TABLE IF NOT EXISTS superagent_outbox SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS ticket_id ON TABLE superagent_outbox TYPE option<string>;
DEFINE FIELD IF NOT EXISTS source_id ON TABLE superagent_outbox TYPE option<string>;
DEFINE FIELD IF NOT EXISTS channel_address ON TABLE superagent_outbox TYPE option<string>;
DEFINE FIELD IF NOT EXISTS content ON TABLE superagent_outbox TYPE option<object> FLEXIBLE;
DEFINE FIELD IF NOT EXISTS attempts ON TABLE superagent_outbox TYPE int DEFAULT 0;
DEFINE FIELD IF NOT EXISTS next_attempt_at ON TABLE superagent_outbox TYPE option<string>;
DEFINE FIELD IF NOT EXISTS delivered_at ON TABLE superagent_outbox TYPE option<string>;
DEFINE FIELD IF NOT EXISTS receipt ON TABLE superagent_outbox TYPE option<object> FLEXIBLE;
DEFINE FIELD IF NOT EXISTS last_error ON TABLE superagent_outbox TYPE option<string>;

-- 8. Subscriptions (Tickets subscribing to Threads for Context Fan-out)
DEFINE TABLE IF NOT EXISTS superagent_subscription SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS ticket_id ON TABLE superagent_subscription TYPE string;
DEFINE FIELD IF NOT EXISTS thread_id ON TABLE superagent_subscription TYPE string;
DEFINE FIELD IF NOT EXISTS context_only ON TABLE superagent_subscription TYPE bool DEFAULT false;
DEFINE FIELD IF NOT EXISTS created_at ON TABLE superagent_subscription TYPE datetime DEFAULT time::now();
DEFINE INDEX IF NOT EXISTS idx_sub_ticket_thread ON TABLE superagent_subscription COLUMNS ticket_id, thread_id UNIQUE;

-- 9. Effects Table (C1 durable effect queue: stored first, executed after commit).
-- Rows are keyed by a deterministic content-hash id (ids::key) so every retriable
-- write is idempotent by construction; (kind, key) coalescing preserves `seq`.
-- Aligned field-for-field with durable_store::schema_statements (whichever
-- definition lands first wins under IF NOT EXISTS): `due` is an epoch-ms int
-- and `payload` is FLEXIBLE (arbitrary JSON objects).
DEFINE TABLE IF NOT EXISTS superagent_effect SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS kind ON TABLE superagent_effect TYPE string;
DEFINE FIELD IF NOT EXISTS key ON TABLE superagent_effect TYPE string;
DEFINE FIELD IF NOT EXISTS payload ON TABLE superagent_effect TYPE object FLEXIBLE;
DEFINE FIELD IF NOT EXISTS seq ON TABLE superagent_effect TYPE int;
DEFINE FIELD IF NOT EXISTS generation ON TABLE superagent_effect TYPE int DEFAULT 0;
DEFINE FIELD IF NOT EXISTS attempts ON TABLE superagent_effect TYPE int DEFAULT 0;
DEFINE FIELD IF NOT EXISTS consecutive_failures ON TABLE superagent_effect TYPE int DEFAULT 0;
DEFINE FIELD IF NOT EXISTS due ON TABLE superagent_effect TYPE int;
DEFINE FIELD IF NOT EXISTS state ON TABLE superagent_effect TYPE string DEFAULT 'pending';
DEFINE FIELD IF NOT EXISTS error ON TABLE superagent_effect TYPE option<string>;
DEFINE FIELD IF NOT EXISTS created_at ON TABLE superagent_effect TYPE datetime DEFAULT time::now();
DEFINE FIELD IF NOT EXISTS updated_at ON TABLE superagent_effect TYPE datetime DEFAULT time::now();
DEFINE INDEX IF NOT EXISTS idx_effect_kind_key ON TABLE superagent_effect COLUMNS kind, key UNIQUE;
DEFINE INDEX IF NOT EXISTS idx_effect_kind_state_seq ON TABLE superagent_effect COLUMNS kind, state, seq;

-- 10. Outbox Receipt Extensions (C2 durable outbox with receipts). All fields are
-- optional so the legacy enqueue path (which predates receipts) keeps writing rows.
-- New rows are keyed by a deterministic content-hash receipt id (first-writer-wins).
DEFINE FIELD IF NOT EXISTS status ON TABLE superagent_outbox TYPE option<string>;
DEFINE FIELD IF NOT EXISTS conversation_key ON TABLE superagent_outbox TYPE option<string>;
DEFINE FIELD IF NOT EXISTS conversation_seq ON TABLE superagent_outbox TYPE option<int>;
DEFINE FIELD IF NOT EXISTS drop_reason ON TABLE superagent_outbox TYPE option<string>;
DEFINE FIELD IF NOT EXISTS effect_key ON TABLE superagent_outbox TYPE option<string>;
DEFINE FIELD IF NOT EXISTS sent_at ON TABLE superagent_outbox TYPE option<datetime>;
DEFINE FIELD IF NOT EXISTS withdrawn_at ON TABLE superagent_outbox TYPE option<datetime>;
DEFINE FIELD IF NOT EXISTS created_at ON TABLE superagent_outbox TYPE option<datetime>;
DEFINE INDEX IF NOT EXISTS idx_outbox_conversation ON TABLE superagent_outbox COLUMNS conversation_key, status;
"#;
