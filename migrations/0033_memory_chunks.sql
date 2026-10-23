-- The chunked index and the daily logs.
--
-- A long memory is a poor search unit. A document of ten thousand characters has one
-- vector, and a question about one paragraph of it matches the whole thing weakly. The
-- chunks are the unit instead: each memory is split into overlapping pieces, each piece
-- is indexed and embedded on its own, and a search returns the memory that owns the
-- matching piece.
--
-- The daily logs are a different thing: a human-readable trace of every turn, one file
-- per day, so the history of a workspace can be read without a database.
CREATE TABLE IF NOT EXISTS memory_chunks (
    id TEXT PRIMARY KEY,
    -- The memory the chunk belongs to.
    memory_id TEXT NOT NULL,
    -- The chunk's position in the memory, from zero.
    position INTEGER NOT NULL,
    -- The chunk's text.
    content TEXT NOT NULL,
    -- The SHA-256 of the chunk's text, so a rewritten chunk is recognised.
    digest TEXT NOT NULL,
    created_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_memory_chunks_memory ON memory_chunks(memory_id, position);
CREATE UNIQUE INDEX IF NOT EXISTS idx_memory_chunks_digest ON memory_chunks(digest);

-- The FTS index over the chunks. It is a *separate* index from the document one: the
-- document index is the fallback for a short memory, and the chunk index is what a long
-- one is found through.
CREATE VIRTUAL TABLE IF NOT EXISTS memory_chunks_fts USING fts5(
    content,
    content='memory_chunks',
    content_rowid='rowid',
    tokenize='unicode61'
);

CREATE TRIGGER IF NOT EXISTS memory_chunks_fts_insert AFTER INSERT ON memory_chunks BEGIN
    INSERT INTO memory_chunks_fts(rowid, content) VALUES (new.rowid, new.content);
END;

CREATE TRIGGER IF NOT EXISTS memory_chunks_fts_delete AFTER DELETE ON memory_chunks BEGIN
    INSERT INTO memory_chunks_fts(memory_chunks_fts, rowid, content)
        VALUES ('delete', old.rowid, old.content);
END;

CREATE TRIGGER IF NOT EXISTS memory_chunks_fts_update AFTER UPDATE ON memory_chunks BEGIN
    INSERT INTO memory_chunks_fts(memory_chunks_fts, rowid, content)
        VALUES ('delete', old.rowid, old.content);
    INSERT INTO memory_chunks_fts(rowid, content) VALUES (new.rowid, new.content);
END;

-- The daily logs: one row per day, pointing at the file that holds the trace.
CREATE TABLE IF NOT EXISTS memory_daily_logs (
    -- The day, as `YYYY-MM-DD`.
    day TEXT PRIMARY KEY,
    -- The path of the log file.
    path TEXT NOT NULL,
    -- The number of turns recorded.
    turns INTEGER NOT NULL DEFAULT 0,
    updated_at TEXT NOT NULL
);
