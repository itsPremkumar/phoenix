-- The hybrid retrieval index.
--
-- Phoenix searched its memory with a multi-term keyword scan and an optional cosine
-- rerank of the top few. That is a decent search and a poor one: it misses a document
-- that shares no keyword with the query, and it re-embeds every candidate on every
-- query and throws the vectors away.
--
-- Two lanes fix that:
--
-- * `memory_fts` is an FTS5 index over the memory bodies, keyed by the memory id.
--   It is maintained by the store's own write paths (insert, keyed update, delete
--   and rebuild), which index the same `record_id`/`body` pair on every operation,
--   so the index follows the records without triggers.
-- * `memory_vectors` holds the persisted embeddings. A vector is computed once, at
--   write time, and reused for every later query.
--
-- The two lanes are fused with Reciprocal Rank Fusion, which needs no score calibration
-- between them: the BM25 scale and the cosine scale are not comparable, but the
-- ranks are.
CREATE VIRTUAL TABLE IF NOT EXISTS memory_fts USING fts5(
    record_id UNINDEXED,
    body,
    tokenize='unicode61'
);

-- The persisted embeddings. A vector is a blob of f32 values, with the dimension
-- recorded so a change of model is visible rather than silently wrong.
CREATE TABLE IF NOT EXISTS memory_vectors (
    -- The memory the vector belongs to.
    memory_id TEXT PRIMARY KEY,
    -- The number of dimensions.
    dim INTEGER NOT NULL,
    -- The vector, little-endian f32 values.
    vector BLOB NOT NULL,
    -- The model that produced it.
    model TEXT,
    updated_at TEXT NOT NULL
);

-- The daily logs: a human-readable trace of every turn, one file per day.
CREATE TABLE IF NOT EXISTS memory_daily_logs (
    -- The day, as `YYYY-MM-DD`.
    day TEXT PRIMARY KEY,
    -- The path of the log file.
    path TEXT NOT NULL,
    -- The number of turns recorded.
    turns INTEGER NOT NULL DEFAULT 0,
    updated_at TEXT NOT NULL
);
