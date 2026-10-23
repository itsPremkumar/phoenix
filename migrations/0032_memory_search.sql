-- The hybrid retrieval index.
--
-- Phoenix searched its memory with a multi-term keyword scan and an optional cosine
-- rerank of the top few. That is a decent search and a poor one: it misses a document
-- that shares no keyword with the query, and it re-embeds every candidate on every
-- query and throws the vectors away.
--
-- Two lanes fix that:
--
-- * `memory_fts` is an FTS5 index over the memory content. It is maintained by triggers,
--   so it is never stale, and it ranks by BM25 rather than by a term count.
-- * `memory_vectors` holds the persisted embeddings. A vector is computed once, at write
--   time, and reused for every later query.
--
-- The two lanes are fused with Reciprocal Rank Fusion, which needs no score calibration
-- between them: the BM25 scale and the cosine scale are not comparable, but the *ranks*
-- are.
CREATE VIRTUAL TABLE IF NOT EXISTS memory_fts USING fts5(
    content,
    content='memory_items',
    content_rowid='rowid',
    tokenize='unicode61'
);

CREATE TRIGGER IF NOT EXISTS memory_fts_insert AFTER INSERT ON memory_items BEGIN
    INSERT INTO memory_fts(rowid, content) VALUES (new.rowid, new.content);
END;

CREATE TRIGGER IF NOT EXISTS memory_fts_delete AFTER DELETE ON memory_items BEGIN
    INSERT INTO memory_fts(memory_fts, rowid, content) VALUES ('delete', old.rowid, old.content);
END;

CREATE TRIGGER IF NOT EXISTS memory_fts_update AFTER UPDATE ON memory_items BEGIN
    INSERT INTO memory_fts(memory_fts, rowid, content) VALUES ('delete', old.rowid, old.content);
    INSERT INTO memory_fts(rowid, content) VALUES (new.rowid, new.content);
END;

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
