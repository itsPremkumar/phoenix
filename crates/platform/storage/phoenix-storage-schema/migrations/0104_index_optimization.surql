-- Phoenix schema migration: 0104_index_optimization.surql
-- Append-only index additions from docs/consolidation/audits/surrealdb-index-audit.md
-- (commit f9ef06c0). Every statement is additive (`DEFINE INDEX IF NOT EXISTS`):
-- no applied migration is edited and no index is removed.
--
-- Duplicate-index flags (append-only rule: nothing is dropped here). A future
-- reviewed cleanup migration may remove the redundant copies:
--   * run_event_run ON run_event FIELDS run_id, seq is a strict prefix of
--     run_event_run_seq_unique ON run_event FIELDS run_id, seq UNIQUE (both in
--     0004_core.surql). The UNIQUE index serves every lookup the non-unique
--     copy could, so run_event_run is the redundant one.
--   * usage_record_owner_created (0004_core.surql) and
--     usage_record_owner_created_v2 (0024_durability.surql) are identical:
--     FIELDS owner_id, created_at on usage_record. The _v2 copy is redundant.
-- @phoenix-statement

    -- Phase 1: hot-path lookups that currently full-scan (audit #14-#17).
    DEFINE INDEX IF NOT EXISTS thread_owner_record ON TABLE thread FIELDS owner_id, record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS thread_owner_created ON TABLE thread FIELDS owner_id, created_at;
    DEFINE INDEX IF NOT EXISTS run_owner_record ON TABLE run FIELDS owner_id, record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS run_owner_created ON TABLE run FIELDS owner_id, created_at;

    -- Phase 2: growing tables with post-filter/sort (audit #11, #12, #7).
    DEFINE INDEX IF NOT EXISTS message_thread_owner_created ON TABLE message FIELDS thread_id, owner_id, created_at;
    DEFINE INDEX IF NOT EXISTS message_run_created ON TABLE message FIELDS run_id, created_at;
    DEFINE INDEX IF NOT EXISTS task_owner_record ON TABLE task FIELDS owner_id, record_id UNIQUE;

    -- Phase 3: low-severity / bounded (audit #18, #8, #22, #23).
    DEFINE INDEX IF NOT EXISTS usage_record_owner_run_created ON TABLE usage_record FIELDS owner_id, run_id, created_at;
    DEFINE INDEX IF NOT EXISTS task_assignee ON TABLE task FIELDS owner_id, assigned_bot, state;
    DEFINE INDEX IF NOT EXISTS memory_item_workspace ON TABLE memory_item FIELDS owner_id, workspace, state, created_at;
    DEFINE INDEX IF NOT EXISTS schema_version_version ON TABLE schema_version FIELDS version UNIQUE;
