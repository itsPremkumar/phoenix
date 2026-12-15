-- Phoenix schema migration: 0116_remove_unused_computed_fields.surql
-- Drops the three computed fields 0020 defined on memory_item and
-- project_decision: no query reads them, yet SurrealDB evaluates each one on
-- every write. The pure fn::memory::* helper functions stay: they carry no
-- write cost and have their own tests.
--
-- REMOVE FIELD IF EXISTS is idempotent, so a fresh database that never had the
-- fields and an upgraded one that did converge to the same schema. The stored
-- values go with the fields; nothing reads them, so no backfill is needed.
-- @phoenix-statement

    REMOVE FIELD IF EXISTS is_currently_valid ON memory_item;
    REMOVE FIELD IF EXISTS live_recency ON memory_item;
    REMOVE FIELD IF EXISTS evidence_count ON project_decision;
