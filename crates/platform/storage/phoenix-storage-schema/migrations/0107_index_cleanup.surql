-- Phoenix schema migration: 0107_index_cleanup.surql
-- Index hygiene: removes duplicate/overlapping indexes that an EXPLAIN pass
-- proved redundant against an isolated SurrealDB 4.0.1 store. Each dropped
-- index was either never chosen by the planner or fully replaced by a longer
-- index with the same leading fields. Evidence:
-- docs/consolidation/audits/surrealdb-index-audit.md ("Cleanup pass 0107") and
-- .superpowers/sdd/surrealdb-indexes/explain/task7-explain.log.
--
-- Deliberately kept:
--   * schema_version_version - the record key is a string while `version` is
--     an int, so version range/order queries still need it.
--   * audit_event_owner_recent (owner_id, created_at, seq) - it replaces the
--     dropped audit_event_owner_created.
--   * memory_blackboard_state and memory_blackboard_updated - queries bind no
--     `topic`, so the owner-leading memory_blackboard_section* indexes cannot
--     serve them.
--   * proactive_owner_cursor_source_owner (0024) - the reversed staged 0028
--     index is not applied.
--
-- Append-only: no applied migration is edited. Every statement is idempotent.
-- @phoenix-statement

    REMOVE INDEX IF EXISTS run_event_run ON run_event;
    REMOVE INDEX IF EXISTS context_window_thread_seq ON context_window;
    REMOVE INDEX IF EXISTS evolution_version_history ON evolution_version;
    REMOVE INDEX IF EXISTS audit_event_owner_created ON audit_event;
    REMOVE INDEX IF EXISTS message_run ON message;
    REMOVE INDEX IF EXISTS usage_record_owner_run ON usage_record;
    REMOVE INDEX IF EXISTS usage_record_owner_created_v2 ON usage_record;
    REMOVE INDEX IF EXISTS memory_item_owner ON memory_item;
    REMOVE INDEX IF EXISTS recipe_runs_owner ON recipe_runs;
    REMOVE INDEX IF EXISTS memory_blackboard_topic ON memory_blackboard;
