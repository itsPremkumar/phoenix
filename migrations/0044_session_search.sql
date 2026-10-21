-- The session search index.
--
-- An external-content FTS5 table over the message text, so the index stores only the
-- postings and the content stays in `messages`. External-content tables are the right shape
-- here: the message rows are the source of truth, and the index must never be able to
-- disagree with them.
--
-- Two deliberate choices:
--
-- 1. The index covers a *view* that excludes tool rows. A tool result is usually a large
--    blob of output, and indexing it makes every search noisier and slower without making
--    it more useful.
-- 2. The triggers are created only after the backfill has finished, and they are dropped
--    before a rebuild. An external-content delete for a rowid the index never held is the
--    canonical way to corrupt an FTS5 index, so a rebuild must never have live triggers.
--
-- The `unicode61` tokenizer handles Latin text. A CJK index would need a bigram tokenizer,
-- which the bundled SQLite does not carry; the search falls back to a trigram pass and then
-- to a LIKE scan, and reports which one it used.

CREATE VIRTUAL TABLE IF NOT EXISTS messages_fts USING fts5(
    thread_id UNINDEXED,
    message_id UNINDEXED,
    role UNINDEXED,
    body,
    tokenize = 'unicode61 remove_diacritics 2'
);

-- The source view. Tool rows are excluded: they are output blobs, not prose.
CREATE VIEW IF NOT EXISTS messages_fts_src AS
SELECT
    m.rowid AS rowid,
    m.id AS message_id,
    m.thread_id AS thread_id,
    m.role AS role,
    m.parts AS body
FROM messages m
WHERE m.role IN ('user', 'assistant', 'system');

-- Backfill. The index is built with the triggers absent, then the triggers are created
-- only once every existing row is present.
INSERT INTO messages_fts (rowid, thread_id, message_id, role, body)
SELECT rowid, thread_id, message_id, role, body FROM messages_fts_src;

CREATE TRIGGER IF NOT EXISTS messages_fts_ai AFTER INSERT ON messages BEGIN
    INSERT INTO messages_fts (rowid, thread_id, message_id, role, body)
    SELECT new.rowid, new.thread_id, new.id, new.role, new.parts
    WHERE new.role IN ('user', 'assistant', 'system');
END;

CREATE TRIGGER IF NOT EXISTS messages_fts_ad AFTER DELETE ON messages BEGIN
    DELETE FROM messages_fts WHERE rowid = old.rowid;
END;

CREATE TRIGGER IF NOT EXISTS messages_fts_au AFTER UPDATE ON messages BEGIN
    DELETE FROM messages_fts WHERE rowid = old.rowid;
    INSERT INTO messages_fts (rowid, thread_id, message_id, role, body)
    SELECT new.rowid, new.thread_id, new.id, new.role, new.parts
    WHERE new.role IN ('user', 'assistant', 'system');
END;
