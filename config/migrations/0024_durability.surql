-- Phoenix schema migration: 0024_durability.surql
-- Owner-leading retention indexes for high-volume append-only tables,
-- owner-scoped audit reads, and durable tables for checkpoint / journal /
-- idempotency / engine-checkpoint state. All definitions are idempotent.
-- @phoenix-statement

    -- Retention pruning is owner-scoped (see SurrealEngine::prune_expired).
    -- These indexes make "older than cutoff for this owner" a range scan.
    DEFINE INDEX IF NOT EXISTS message_owner_created ON TABLE message FIELDS owner_id, created_at;
    DEFINE INDEX IF NOT EXISTS agent_message_owner_created ON TABLE agent_message FIELDS owner_id, created_at;
    DEFINE INDEX IF NOT EXISTS audit_event_owner_created ON TABLE audit_event FIELDS owner_id, created_at;
    DEFINE INDEX IF NOT EXISTS usage_record_owner_created_v2 ON TABLE usage_record FIELDS owner_id, created_at;
    DEFINE INDEX IF NOT EXISTS run_event_owner_created ON TABLE run_event FIELDS owner_id, created_at;
    DEFINE INDEX IF NOT EXISTS task_event_owner_created ON TABLE task_event FIELDS owner_id, created_at;
    DEFINE INDEX IF NOT EXISTS workforce_event_owner_created ON TABLE workforce_event FIELDS owner_id, created_at;
    DEFINE INDEX IF NOT EXISTS ops_notification_owner_created_v2 ON TABLE ops_notification FIELDS owner_id, created_at;

    -- Owner-scoped audit reads and replay keys. The former owner-less
    -- unique (source_id, source_sequence) index is replaced by the
    -- owner-scoped equivalent so two owners can safely allocate sequence 1
    -- for the same source id.
    REMOVE INDEX IF EXISTS audit_event_source ON TABLE audit_event;
    DEFINE INDEX IF NOT EXISTS audit_event_owner_seq ON TABLE audit_event FIELDS owner_id, seq;
    DEFINE INDEX IF NOT EXISTS audit_event_owner_source ON TABLE audit_event FIELDS owner_id, source_id, source_sequence UNIQUE;
    DEFINE INDEX IF NOT EXISTS audit_event_owner_kind_seq ON TABLE audit_event FIELDS owner_id, kind, seq;
    DEFINE INDEX IF NOT EXISTS audit_event_owner_recent ON TABLE audit_event FIELDS owner_id, created_at, seq;

-- @phoenix-statement

    -- Durable source_sequence counter. One row per (owner, source_id); the
    -- counter is advanced inside the same transaction as the audit row.
    DEFINE TABLE IF NOT EXISTS audit_source_cursor SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS key ON TABLE audit_source_cursor TYPE string;
    DEFINE FIELD IF NOT EXISTS seq ON TABLE audit_source_cursor TYPE int;

    -- Engine checkpoint / durable recovery point. SurrealDB owns its WAL;
    -- this table records a committed barrier that recovery can observe.
    DEFINE TABLE IF NOT EXISTS engine_checkpoint SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS key ON TABLE engine_checkpoint TYPE string;
    DEFINE FIELD IF NOT EXISTS sequence ON TABLE engine_checkpoint TYPE int;
    DEFINE FIELD IF NOT EXISTS checkpointed_at ON TABLE engine_checkpoint TYPE string;

    -- Durable projections of the in-memory persistence stores. The maps in
    -- Rust remain projections; these tables are the source of truth.
    DEFINE TABLE IF NOT EXISTS persistence_checkpoint SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE persistence_checkpoint TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE persistence_checkpoint TYPE string;
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE persistence_checkpoint TYPE string;
    DEFINE FIELD IF NOT EXISTS payload ON TABLE persistence_checkpoint TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE persistence_checkpoint TYPE datetime;
    DEFINE INDEX IF NOT EXISTS persistence_checkpoint_owner_run ON TABLE persistence_checkpoint FIELDS owner_id, run_id UNIQUE;

    DEFINE TABLE IF NOT EXISTS persistence_journal SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE persistence_journal TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE persistence_journal TYPE string;
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE persistence_journal TYPE string;
    DEFINE FIELD IF NOT EXISTS sequence_number ON TABLE persistence_journal TYPE int;
    DEFINE FIELD IF NOT EXISTS payload ON TABLE persistence_journal TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE persistence_journal TYPE datetime;
    DEFINE INDEX IF NOT EXISTS persistence_journal_owner_run_seq ON TABLE persistence_journal FIELDS owner_id, run_id, sequence_number UNIQUE;

    DEFINE TABLE IF NOT EXISTS persistence_idempotency SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE persistence_idempotency TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE persistence_idempotency TYPE string;
    DEFINE FIELD IF NOT EXISTS idempotency_key ON TABLE persistence_idempotency TYPE string;
    DEFINE FIELD IF NOT EXISTS payload ON TABLE persistence_idempotency TYPE string;
    DEFINE FIELD IF NOT EXISTS is_committed ON TABLE persistence_idempotency TYPE bool;
    DEFINE FIELD IF NOT EXISTS recorded_at ON TABLE persistence_idempotency TYPE datetime;
    DEFINE INDEX IF NOT EXISTS persistence_idempotency_owner_key ON TABLE persistence_idempotency FIELDS owner_id, idempotency_key UNIQUE;

    -- Per-owner proactive source cursors. A single global cursor lets one
    -- owner's fresh events skip another owner's older, unconsumed events.
    DEFINE TABLE IF NOT EXISTS proactive_owner_cursor SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE proactive_owner_cursor TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE proactive_owner_cursor TYPE string;
    DEFINE FIELD IF NOT EXISTS source ON TABLE proactive_owner_cursor TYPE string;
    DEFINE FIELD IF NOT EXISTS last_event_at ON TABLE proactive_owner_cursor TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS last_event_id ON TABLE proactive_owner_cursor TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS proactive_owner_cursor_source_owner ON TABLE proactive_owner_cursor FIELDS source, owner_id UNIQUE;
