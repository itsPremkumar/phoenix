-- Persisted vectors used by the legacy cosine retrieval lane.
--
-- The earlier 0032_memory_search migration predates the unified typed-memory schema.
-- Its external-content FTS definition conflicts with 0040_typed_agent_memory.sql,
-- which owns the current standalone `memory_fts(record_id, body)` index. Keep only
-- the still-needed derived vector table here; lexical indexing is maintained through
-- the current typed-memory interface.
CREATE TABLE IF NOT EXISTS memory_vectors (
    memory_id TEXT PRIMARY KEY,
    dim INTEGER NOT NULL,
    vector BLOB NOT NULL,
    model TEXT,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS memory_daily_logs (
    day TEXT PRIMARY KEY,
    path TEXT NOT NULL,
    turns INTEGER NOT NULL DEFAULT 0,
    updated_at TEXT NOT NULL
);

-- The current FTS table was introduced independently by 0040. Populate it for any
-- rows that predate that standalone index without duplicating already indexed rows.
INSERT INTO memory_fts(record_id, body)
SELECT item.id, item.content
FROM memory_items AS item
WHERE NOT EXISTS (
    SELECT 1 FROM memory_fts AS indexed WHERE indexed.record_id = item.id
);
