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

-- 11. Retrospectives (E2: on ticket close, what was asked, done, blocked, and
-- what the human changed — recalled as read-only context for future
-- assessments, never authority). Rows are keyed by a deterministic
-- content-hash id (`ids::key(["retrospective", ticket_id])`), so re-recording
-- a ticket's close is an idempotent UPSERT onto the same row. The other
-- historical definitions below are followed by the Wave-3 CHANGEFEED ALTER,
-- which enables the journal on fresh and already-populated tables. A derived
-- memory/vector indexer is a separate provider integration, not declared here.
-- `at` is an RFC 3339 string column: the writer is a serde struct (see the
-- type conventions at the top of this file).
DEFINE TABLE IF NOT EXISTS superagent_retrospective SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS ticket_id ON TABLE superagent_retrospective TYPE string;
DEFINE FIELD IF NOT EXISTS thread_id ON TABLE superagent_retrospective TYPE option<string>;
DEFINE FIELD IF NOT EXISTS trigger_id ON TABLE superagent_retrospective TYPE option<string>;
DEFINE FIELD IF NOT EXISTS workspace ON TABLE superagent_retrospective TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS project ON TABLE superagent_retrospective TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS requested_summary ON TABLE superagent_retrospective TYPE string;
DEFINE FIELD IF NOT EXISTS done_summary ON TABLE superagent_retrospective TYPE string;
DEFINE FIELD IF NOT EXISTS blocked_summary ON TABLE superagent_retrospective TYPE string;
DEFINE FIELD IF NOT EXISTS human_changes_summary ON TABLE superagent_retrospective TYPE string;
DEFINE FIELD IF NOT EXISTS outcome ON TABLE superagent_retrospective TYPE string;
DEFINE FIELD IF NOT EXISTS duration_ms ON TABLE superagent_retrospective TYPE int;
DEFINE FIELD IF NOT EXISTS actors ON TABLE superagent_retrospective TYPE object FLEXIBLE;
DEFINE FIELD IF NOT EXISTS at ON TABLE superagent_retrospective TYPE option<string>;
DEFINE INDEX IF NOT EXISTS idx_retrospective_ticket ON TABLE superagent_retrospective COLUMNS ticket_id UNIQUE;
DEFINE INDEX IF NOT EXISTS idx_retrospective_at ON TABLE superagent_retrospective COLUMNS at;

-- 12. Shadow Audits (A5 would-accept feed). One row per (decision, rule)
-- observation of the observe-mode loop; the record id is a deterministic
-- content hash of (decision_id, rule_id) (`ids::key`), so re-persisting the
-- same observation is an idempotent UPSERT. Rows feed the panel's
-- would-have-done feed and the per-rule promotion card (GET /shadow-audits,
-- GET /promotion). `evaluated_at` is an RFC 3339 string column: the writer is
-- a serde struct (see the type conventions at the top of this file).
DEFINE TABLE IF NOT EXISTS superagent_shadow_audit SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS decision_id ON TABLE superagent_shadow_audit TYPE string;
DEFINE FIELD IF NOT EXISTS rule_id ON TABLE superagent_shadow_audit TYPE string;
DEFINE FIELD IF NOT EXISTS would_accept ON TABLE superagent_shadow_audit TYPE bool DEFAULT false;
DEFINE FIELD IF NOT EXISTS evaluated_at ON TABLE superagent_shadow_audit TYPE option<string>;
DEFINE FIELD IF NOT EXISTS ticket_title ON TABLE superagent_shadow_audit TYPE option<string>;
DEFINE FIELD IF NOT EXISTS scope_summary ON TABLE superagent_shadow_audit TYPE option<string>;
DEFINE FIELD IF NOT EXISTS precision_signals ON TABLE superagent_shadow_audit TYPE object FLEXIBLE;
DEFINE INDEX IF NOT EXISTS idx_shadow_audit_rule_time ON TABLE superagent_shadow_audit COLUMNS rule_id, evaluated_at;

-- 13. Ticket Approvals (A7 person/approval stage). One row per ticket's
-- approval lifecycle: a pending request (`resolved = false`) puts the ticket
-- in the panel's person/approval stage; the person's durable decision lands
-- in `approval` and flips `resolved`. The record id is a deterministic
-- content hash of the ticket id (`ids::key`), so re-requesting coalesces.
-- `approval` is a free-form object (the `ApprovalRecord` serde struct), hence
-- FLEXIBLE.
DEFINE TABLE IF NOT EXISTS superagent_ticket_approval SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS ticket_id ON TABLE superagent_ticket_approval TYPE string;
DEFINE FIELD IF NOT EXISTS capability ON TABLE superagent_ticket_approval TYPE string;
DEFINE FIELD IF NOT EXISTS requested_by ON TABLE superagent_ticket_approval TYPE option<string>;
DEFINE FIELD IF NOT EXISTS reason ON TABLE superagent_ticket_approval TYPE option<string>;
DEFINE FIELD IF NOT EXISTS requested_at ON TABLE superagent_ticket_approval TYPE option<string>;
DEFINE FIELD IF NOT EXISTS resolved ON TABLE superagent_ticket_approval TYPE bool DEFAULT false;
DEFINE FIELD IF NOT EXISTS approval ON TABLE superagent_ticket_approval TYPE option<object> FLEXIBLE;
DEFINE INDEX IF NOT EXISTS idx_ticket_approval_ticket ON TABLE superagent_ticket_approval COLUMNS ticket_id, resolved;

-- Wave 3 additive migrations: enable journals on already-populated tables,
-- without overwriting their field/index definitions.
ALTER TABLE superagent_shadow_audit CHANGEFEED 30d;
ALTER TABLE superagent_retrospective CHANGEFEED 30d;
ALTER TABLE superagent_ticket_approval CHANGEFEED 30d;
DEFINE FIELD IF NOT EXISTS rule_modes ON TABLE superagent_policy TYPE object FLEXIBLE DEFAULT {};
DEFINE FIELD IF NOT EXISTS outcome_is_known ON TABLE superagent_retrospective TYPE bool DEFAULT false;
DEFINE FIELD IF NOT EXISTS end_outcome ON TABLE superagent_ticket TYPE option<string>;

-- Immutable accept-time authority. Kept separately so the existing public
-- Ticket/Mandate struct literals and host adapters remain source-compatible.
DEFINE TABLE IF NOT EXISTS superagent_ticket_authority SCHEMAFULL CHANGEFEED 30d;
DEFINE FIELD IF NOT EXISTS ticket_id ON TABLE superagent_ticket_authority TYPE string;
DEFINE FIELD IF NOT EXISTS mandate ON TABLE superagent_ticket_authority TYPE object FLEXIBLE;
DEFINE FIELD IF NOT EXISTS rule_instructions ON TABLE superagent_ticket_authority TYPE array<string> DEFAULT [];
DEFINE FIELD IF NOT EXISTS at ON TABLE superagent_ticket_authority TYPE option<string>;
DEFINE INDEX IF NOT EXISTS idx_ticket_authority_ticket ON TABLE superagent_ticket_authority COLUMNS ticket_id UNIQUE;

-- Durable worker input, distinct from authority. Bot/CI input stays context;
-- only consumed inputs are removed from the pending view (never deleted).
DEFINE TABLE IF NOT EXISTS superagent_worker_input SCHEMAFULL CHANGEFEED 30d;
DEFINE FIELD IF NOT EXISTS ticket_id ON TABLE superagent_worker_input TYPE string;
DEFINE FIELD IF NOT EXISTS event ON TABLE superagent_worker_input TYPE string;
DEFINE FIELD IF NOT EXISTS text ON TABLE superagent_worker_input TYPE string;
DEFINE FIELD IF NOT EXISTS is_human ON TABLE superagent_worker_input TYPE bool DEFAULT false;
DEFINE FIELD IF NOT EXISTS trigger_id ON TABLE superagent_worker_input TYPE option<string>;
DEFINE FIELD IF NOT EXISTS at ON TABLE superagent_worker_input TYPE option<string>;
DEFINE FIELD IF NOT EXISTS consumed_at ON TABLE superagent_worker_input TYPE option<string>;
DEFINE INDEX IF NOT EXISTS idx_worker_input_pending ON TABLE superagent_worker_input COLUMNS ticket_id, consumed_at, at;

-- Recorded dispositions for E3. The gate snapshot is historical evidence,
-- not a claim that source settings at replay time were the original settings.
DEFINE TABLE IF NOT EXISTS superagent_decision SCHEMAFULL CHANGEFEED 30d;
DEFINE FIELD IF NOT EXISTS trigger_id ON TABLE superagent_decision TYPE string;
DEFINE FIELD IF NOT EXISTS source_id ON TABLE superagent_decision TYPE string;
DEFINE FIELD IF NOT EXISTS policy_version ON TABLE superagent_decision TYPE string;
DEFINE FIELD IF NOT EXISTS outcome ON TABLE superagent_decision TYPE string;
DEFINE FIELD IF NOT EXISTS rule_ids ON TABLE superagent_decision TYPE array<string> DEFAULT [];
DEFINE FIELD IF NOT EXISTS admission ON TABLE superagent_decision TYPE object FLEXIBLE;
DEFINE FIELD IF NOT EXISTS at ON TABLE superagent_decision TYPE option<string>;
DEFINE INDEX IF NOT EXISTS idx_decision_trigger_time ON TABLE superagent_decision COLUMNS trigger_id, at;

-- Host-written correlation to canonical sessions/runs. It is not execution
-- proof or a second usage ledger, and it cannot replace a sealed authority.
DEFINE TABLE IF NOT EXISTS superagent_runtime_binding SCHEMAFULL CHANGEFEED 30d;
DEFINE FIELD IF NOT EXISTS ticket_id ON TABLE superagent_runtime_binding TYPE string;
DEFINE FIELD IF NOT EXISTS assignment_id ON TABLE superagent_runtime_binding TYPE string;
DEFINE FIELD IF NOT EXISTS thread_id ON TABLE superagent_runtime_binding TYPE string;
DEFINE FIELD IF NOT EXISTS run_id ON TABLE superagent_runtime_binding TYPE string;
DEFINE FIELD IF NOT EXISTS scope ON TABLE superagent_runtime_binding TYPE object FLEXIBLE;
DEFINE FIELD IF NOT EXISTS policy_version ON TABLE superagent_runtime_binding TYPE string;
DEFINE FIELD IF NOT EXISTS bot_id ON TABLE superagent_runtime_binding TYPE option<string>;
DEFINE FIELD IF NOT EXISTS model ON TABLE superagent_runtime_binding TYPE option<string>;
DEFINE FIELD IF NOT EXISTS at ON TABLE superagent_runtime_binding TYPE string;
DEFINE INDEX IF NOT EXISTS idx_runtime_assignment ON TABLE superagent_runtime_binding COLUMNS assignment_id UNIQUE;
DEFINE INDEX IF NOT EXISTS idx_runtime_run ON TABLE superagent_runtime_binding COLUMNS run_id UNIQUE;
DEFINE INDEX IF NOT EXISTS idx_runtime_ticket ON TABLE superagent_runtime_binding COLUMNS ticket_id, at;

-- Additive tenant/project metadata. Legacy rows lacking a scope remain visible
-- only to the installation-local compatibility scope. Public domain IDs stay
-- logical IDs; physical record keys are scope-qualified by the repository.
DEFINE FIELD IF NOT EXISTS scope_id ON superagent_source TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS logical_id ON superagent_source TYPE option<string>;
DEFINE FIELD IF NOT EXISTS owner_id ON superagent_source TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS workspace ON superagent_source TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS project ON superagent_source TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS scope_id ON superagent_thread TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS logical_id ON superagent_thread TYPE option<string>;
DEFINE FIELD IF NOT EXISTS owner_id ON superagent_thread TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS workspace ON superagent_thread TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS project ON superagent_thread TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS scope_id ON superagent_trigger TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS logical_id ON superagent_trigger TYPE option<string>;
DEFINE FIELD IF NOT EXISTS owner_id ON superagent_trigger TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS workspace ON superagent_trigger TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS project ON superagent_trigger TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS scope_id ON superagent_policy TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS logical_id ON superagent_policy TYPE option<string>;
DEFINE FIELD IF NOT EXISTS owner_id ON superagent_policy TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS workspace ON superagent_policy TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS project ON superagent_policy TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS scope_id ON superagent_ticket TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS logical_id ON superagent_ticket TYPE option<string>;
DEFINE FIELD IF NOT EXISTS owner_id ON superagent_ticket TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS workspace ON superagent_ticket TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS project ON superagent_ticket TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS scope_id ON superagent_assignment TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS logical_id ON superagent_assignment TYPE option<string>;
DEFINE FIELD IF NOT EXISTS owner_id ON superagent_assignment TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS workspace ON superagent_assignment TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS project ON superagent_assignment TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS scope_id ON superagent_subscription TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS logical_id ON superagent_subscription TYPE option<string>;
DEFINE FIELD IF NOT EXISTS owner_id ON superagent_subscription TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS workspace ON superagent_subscription TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS project ON superagent_subscription TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS scope_id ON superagent_effect TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS logical_id ON superagent_effect TYPE option<string>;
DEFINE FIELD IF NOT EXISTS owner_id ON superagent_effect TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS workspace ON superagent_effect TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS project ON superagent_effect TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS scope_id ON superagent_outbox TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS logical_id ON superagent_outbox TYPE option<string>;
DEFINE FIELD IF NOT EXISTS owner_id ON superagent_outbox TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS workspace ON superagent_outbox TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS project ON superagent_outbox TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS scope_id ON superagent_retrospective TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS logical_id ON superagent_retrospective TYPE option<string>;
DEFINE FIELD IF NOT EXISTS owner_id ON superagent_retrospective TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS scope_id ON superagent_shadow_audit TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS logical_id ON superagent_shadow_audit TYPE option<string>;
DEFINE FIELD IF NOT EXISTS owner_id ON superagent_shadow_audit TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS workspace ON superagent_shadow_audit TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS project ON superagent_shadow_audit TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS scope_id ON superagent_ticket_approval TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS logical_id ON superagent_ticket_approval TYPE option<string>;
DEFINE FIELD IF NOT EXISTS owner_id ON superagent_ticket_approval TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS workspace ON superagent_ticket_approval TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS project ON superagent_ticket_approval TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS scope_id ON superagent_ticket_authority TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS logical_id ON superagent_ticket_authority TYPE option<string>;
DEFINE FIELD IF NOT EXISTS owner_id ON superagent_ticket_authority TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS workspace ON superagent_ticket_authority TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS project ON superagent_ticket_authority TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS scope_id ON superagent_worker_input TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS logical_id ON superagent_worker_input TYPE option<string>;
DEFINE FIELD IF NOT EXISTS owner_id ON superagent_worker_input TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS workspace ON superagent_worker_input TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS project ON superagent_worker_input TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS scope_id ON superagent_decision TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS logical_id ON superagent_decision TYPE option<string>;
DEFINE FIELD IF NOT EXISTS owner_id ON superagent_decision TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS workspace ON superagent_decision TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS project ON superagent_decision TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS scope_id ON superagent_runtime_binding TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS logical_id ON superagent_runtime_binding TYPE option<string>;
DEFINE FIELD IF NOT EXISTS owner_id ON superagent_runtime_binding TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS workspace ON superagent_runtime_binding TYPE string DEFAULT 'local';
DEFINE FIELD IF NOT EXISTS project ON superagent_runtime_binding TYPE string DEFAULT 'local';
DEFINE INDEX OVERWRITE idx_thread_source_ext ON superagent_thread COLUMNS scope_id, source_id, external_id UNIQUE;
DEFINE INDEX OVERWRITE idx_trigger_event ON superagent_trigger COLUMNS scope_id, thread_id, external_event_id UNIQUE;
DEFINE INDEX OVERWRITE idx_ticket_slug ON superagent_ticket COLUMNS scope_id, short_slug UNIQUE;
DEFINE INDEX OVERWRITE idx_sub_ticket_thread ON superagent_subscription COLUMNS scope_id, ticket_id, thread_id UNIQUE;
DEFINE INDEX OVERWRITE idx_retrospective_ticket ON superagent_retrospective COLUMNS scope_id, ticket_id UNIQUE;
DEFINE INDEX OVERWRITE idx_ticket_authority_ticket ON superagent_ticket_authority COLUMNS scope_id, ticket_id UNIQUE;
DEFINE INDEX OVERWRITE idx_runtime_assignment ON superagent_runtime_binding COLUMNS scope_id, assignment_id UNIQUE;
DEFINE INDEX OVERWRITE idx_runtime_run ON superagent_runtime_binding COLUMNS scope_id, run_id UNIQUE;
DEFINE FIELD IF NOT EXISTS indexed_at ON superagent_retrospective TYPE option<string>;
"#;
