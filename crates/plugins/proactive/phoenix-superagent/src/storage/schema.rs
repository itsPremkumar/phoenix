//! SurrealDB Schema Definitions and Migrations for Phoenix Superagent.

/// SurrealQL schema migration statements executed on engine startup.
pub const SUPERAGENT_SURREAL_SCHEMA: &str = r#"
-- 1. Sources Table
DEFINE TABLE IF NOT EXISTS superagent_source SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS kind ON TABLE superagent_source TYPE string;
DEFINE FIELD IF NOT EXISTS name ON TABLE superagent_source TYPE string;
DEFINE FIELD IF NOT EXISTS enabled ON TABLE superagent_source TYPE bool DEFAULT true;
DEFINE FIELD IF NOT EXISTS config ON TABLE superagent_source TYPE object;
DEFINE FIELD IF NOT EXISTS bot_identities ON TABLE superagent_source TYPE array<string> DEFAULT [];
DEFINE FIELD IF NOT EXISTS read_cursor ON TABLE superagent_source TYPE option<string>;
DEFINE FIELD IF NOT EXISTS created_at ON TABLE superagent_source TYPE datetime DEFAULT time::now();
DEFINE FIELD IF NOT EXISTS updated_at ON TABLE superagent_source TYPE datetime DEFAULT time::now();

-- 2. Threads Table
DEFINE TABLE IF NOT EXISTS superagent_thread SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS source_id ON TABLE superagent_thread TYPE string;
DEFINE FIELD IF NOT EXISTS external_id ON TABLE superagent_thread TYPE string;
DEFINE FIELD IF NOT EXISTS title ON TABLE superagent_thread TYPE option<string>;
DEFINE FIELD IF NOT EXISTS eval_in_progress ON TABLE superagent_thread TYPE bool DEFAULT false;
DEFINE FIELD IF NOT EXISTS last_trigger_at ON TABLE superagent_thread TYPE datetime DEFAULT time::now();
DEFINE INDEX IF NOT EXISTS idx_thread_source_ext ON TABLE superagent_thread COLUMNS source_id, external_id UNIQUE;

-- 3. Triggers Table (Immutable Audit Stream)
DEFINE TABLE IF NOT EXISTS superagent_trigger SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS thread_id ON TABLE superagent_trigger TYPE string;
DEFINE FIELD IF NOT EXISTS external_event_id ON TABLE superagent_trigger TYPE string;
DEFINE FIELD IF NOT EXISTS sender_id ON TABLE superagent_trigger TYPE string;
DEFINE FIELD IF NOT EXISTS sender_name ON TABLE superagent_trigger TYPE string;
DEFINE FIELD IF NOT EXISTS is_bot ON TABLE superagent_trigger TYPE bool DEFAULT false;
DEFINE FIELD IF NOT EXISTS addresses_agent ON TABLE superagent_trigger TYPE bool DEFAULT false;
DEFINE FIELD IF NOT EXISTS payload ON TABLE superagent_trigger TYPE object;
DEFINE FIELD IF NOT EXISTS payload_hash ON TABLE superagent_trigger TYPE string;
DEFINE FIELD IF NOT EXISTS received_at ON TABLE superagent_trigger TYPE datetime DEFAULT time::now();
DEFINE INDEX IF NOT EXISTS idx_trigger_event ON TABLE superagent_trigger COLUMNS thread_id, external_event_id UNIQUE;

-- 4. Policies Table
DEFINE TABLE IF NOT EXISTS superagent_policy SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS version ON TABLE superagent_policy TYPE string;
DEFINE FIELD IF NOT EXISTS accept_mode ON TABLE superagent_policy TYPE string;
DEFINE FIELD IF NOT EXISTS rules ON TABLE superagent_policy TYPE array<object>;
DEFINE FIELD IF NOT EXISTS allowed_members ON TABLE superagent_policy TYPE object;
DEFINE FIELD IF NOT EXISTS bot_whitelist ON TABLE superagent_policy TYPE object;
DEFINE FIELD IF NOT EXISTS admission_matrix ON TABLE superagent_policy TYPE object;
DEFINE FIELD IF NOT EXISTS is_active ON TABLE superagent_policy TYPE bool DEFAULT false;
DEFINE FIELD IF NOT EXISTS created_at ON TABLE superagent_policy TYPE datetime DEFAULT time::now();

-- 5. Tickets Table
DEFINE TABLE IF NOT EXISTS superagent_ticket SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS short_slug ON TABLE superagent_ticket TYPE string;
DEFINE FIELD IF NOT EXISTS title ON TABLE superagent_ticket TYPE string;
DEFINE FIELD IF NOT EXISTS domain_kind ON TABLE superagent_ticket TYPE string;
DEFINE FIELD IF NOT EXISTS stage ON TABLE superagent_ticket TYPE string;
DEFINE FIELD IF NOT EXISTS mandate ON TABLE superagent_ticket TYPE object;
DEFINE FIELD IF NOT EXISTS origin_trigger_id ON TABLE superagent_ticket TYPE string;
DEFINE FIELD IF NOT EXISTS work_directory ON TABLE superagent_ticket TYPE string;
DEFINE FIELD IF NOT EXISTS channels ON TABLE superagent_ticket TYPE array<string> DEFAULT [];
DEFINE FIELD IF NOT EXISTS active_attention ON TABLE superagent_ticket TYPE option<object>;
DEFINE FIELD IF NOT EXISTS latest_report ON TABLE superagent_ticket TYPE option<object>;
DEFINE FIELD IF NOT EXISTS ended_at ON TABLE superagent_ticket TYPE option<datetime>;
DEFINE FIELD IF NOT EXISTS end_reason ON TABLE superagent_ticket TYPE option<string>;
DEFINE FIELD IF NOT EXISTS created_at ON TABLE superagent_ticket TYPE datetime DEFAULT time::now();
DEFINE FIELD IF NOT EXISTS updated_at ON TABLE superagent_ticket TYPE datetime DEFAULT time::now();
DEFINE INDEX IF NOT EXISTS idx_ticket_slug ON TABLE superagent_ticket COLUMNS short_slug UNIQUE;

-- 6. Assignments Table
DEFINE TABLE IF NOT EXISTS superagent_assignment SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS ticket_id ON TABLE superagent_assignment TYPE string;
DEFINE FIELD IF NOT EXISTS worker_session_id ON TABLE superagent_assignment TYPE string;
DEFINE FIELD IF NOT EXISTS worker_role ON TABLE superagent_assignment TYPE string;
DEFINE FIELD IF NOT EXISTS status ON TABLE superagent_assignment TYPE string;
DEFINE FIELD IF NOT EXISTS interrupted ON TABLE superagent_assignment TYPE bool DEFAULT false;
DEFINE FIELD IF NOT EXISTS started_at ON TABLE superagent_assignment TYPE datetime DEFAULT time::now();
DEFINE FIELD IF NOT EXISTS completed_at ON TABLE superagent_assignment TYPE option<datetime>;
DEFINE FIELD IF NOT EXISTS latest_report ON TABLE superagent_assignment TYPE option<object>;

-- 7. Outbox Table
DEFINE TABLE IF NOT EXISTS superagent_outbox SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS ticket_id ON TABLE superagent_outbox TYPE option<string>;
DEFINE FIELD IF NOT EXISTS source_id ON TABLE superagent_outbox TYPE string;
DEFINE FIELD IF NOT EXISTS channel_address ON TABLE superagent_outbox TYPE string;
DEFINE FIELD IF NOT EXISTS content ON TABLE superagent_outbox TYPE object;
DEFINE FIELD IF NOT EXISTS attempts ON TABLE superagent_outbox TYPE int DEFAULT 0;
DEFINE FIELD IF NOT EXISTS next_attempt_at ON TABLE superagent_outbox TYPE datetime DEFAULT time::now();
DEFINE FIELD IF NOT EXISTS delivered_at ON TABLE superagent_outbox TYPE option<datetime>;
DEFINE FIELD IF NOT EXISTS receipt ON TABLE superagent_outbox TYPE option<object>;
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
DEFINE TABLE IF NOT EXISTS superagent_effect SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS kind ON TABLE superagent_effect TYPE string;
DEFINE FIELD IF NOT EXISTS key ON TABLE superagent_effect TYPE string;
DEFINE FIELD IF NOT EXISTS payload ON TABLE superagent_effect TYPE object;
DEFINE FIELD IF NOT EXISTS seq ON TABLE superagent_effect TYPE int;
DEFINE FIELD IF NOT EXISTS generation ON TABLE superagent_effect TYPE int DEFAULT 0;
DEFINE FIELD IF NOT EXISTS attempts ON TABLE superagent_effect TYPE int DEFAULT 0;
DEFINE FIELD IF NOT EXISTS consecutive_failures ON TABLE superagent_effect TYPE int DEFAULT 0;
DEFINE FIELD IF NOT EXISTS due ON TABLE superagent_effect TYPE datetime DEFAULT time::now();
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
