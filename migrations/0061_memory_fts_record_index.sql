-- Reshape the memory full-text index for the typed-record retrieval layer.
--
-- `0032_memory_search.sql` defined `memory_fts` as an *external-content* FTS5 table
-- (single `content` column shadowing `memory_items`, maintained by triggers). The
-- typed-record layer maintains the index itself: it writes `(record_id, body)` rows in
-- the same transaction as the record, deletes by `record_id`, and ranks with BM25.
-- Both designs cannot coexist — the manual insert hits the external-content shape and
-- fails with `table memory_fts has no column named record_id`.
--
-- This migration drops the external-content index, its triggers, and rebuilds a
-- contentless-style index with the columns the code writes. The rebuild repopulates
-- it from `memory_items`, so keyword coverage survives the reshape.

DROP TRIGGER IF EXISTS memory_fts_insert;
DROP TRIGGER IF EXISTS memory_fts_delete;
DROP TRIGGER IF EXISTS memory_fts_update;
DROP TABLE IF EXISTS memory_fts;

CREATE VIRTUAL TABLE memory_fts USING fts5(
    record_id UNINDEXED,
    body,
    tokenize='unicode61'
);

INSERT INTO memory_fts (record_id, body)
SELECT id, COALESCE(summary, '') || ' ' || content || ' ' || COALESCE(tags, '')
FROM memory_items;
