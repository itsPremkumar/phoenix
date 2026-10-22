-- The context window archive.
--
-- A *context window* is the complete set of messages the model was holding when the window
-- filled up and the conversation had to be compacted. Compaction replaces the older turns
-- with a summary, so from the model's point of view the window is gone. The transcript is
-- still in `messages`, but it is spread across runs and mixed with every turn that came
-- after it, so it cannot be read back *as a window*.
--
-- The archive freezes each window as it was, so a long-running task that spans ten
-- windows can go back and read what the first window actually said. Two tables:
--
-- 1. `context_windows` holds one row per window: its index within the thread, why it was
--    archived, the user prompt that opened it, and the summary that replaced it.
-- 2. `context_window_messages` holds the window's messages verbatim, one row per message.
--
-- The messages are rows rather than one JSON blob so a window can be searched message by
-- message. "The tenth window mentioned the migration name" is the question the archive
-- exists to answer, and a blob cannot answer it.
--
-- The search index covers *every* role, including tool output. This deliberately differs
-- from the session index (`0044_session_search.sql`), which excludes tool rows because it
-- answers "find my conversations". The archive answers "what did the agent actually see",
-- and in an archived window the tool output is the evidence: the file contents, the
-- command output, the failing test.

CREATE TABLE IF NOT EXISTS context_windows (
    id TEXT PRIMARY KEY,
    thread_id TEXT NOT NULL REFERENCES threads (id) ON DELETE CASCADE,
    run_id TEXT,
    -- Which window of this thread this is: 1, 2, 3, ... The index is what makes a
    -- ten-window task navigable.
    seq INTEGER NOT NULL,
    -- Why the window was archived: compaction | overflow | manual.
    reason TEXT NOT NULL,
    -- How many messages the window itself held.
    message_count INTEGER NOT NULL,
    -- How many messages the thread held in total when the window was archived. The window
    -- is bounded by what the agent reads back, but the thread is not, so this is the
    -- counter that says whether the conversation has moved on since the last window.
    thread_message_count INTEGER NOT NULL DEFAULT 0,
    bytes INTEGER NOT NULL,
    tokens INTEGER NOT NULL,
    -- Whether the window was stored in part. A window over the byte budget keeps its
    -- head and its tail and drops the middle, and says so here rather than pretending to
    -- be complete.
    truncated INTEGER NOT NULL DEFAULT 0,
    -- How many messages the window held before the bound was applied. It equals
    -- `message_count` for a whole window.
    original_message_count INTEGER NOT NULL DEFAULT 0,
    -- The user prompt that opened the window. This is the anchor a later turn looks for
    -- when it needs to know what the task actually was.
    prompt TEXT NOT NULL DEFAULT '',
    -- The summary that replaced the window in the model's context.
    summary TEXT NOT NULL DEFAULT '',
    first_message_id TEXT NOT NULL DEFAULT '',
    last_message_id TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_context_windows_thread ON context_windows (thread_id, seq);

CREATE TABLE IF NOT EXISTS context_window_messages (
    id TEXT PRIMARY KEY,
    window_id TEXT NOT NULL REFERENCES context_windows (id) ON DELETE CASCADE,
    window_seq INTEGER NOT NULL,
    thread_id TEXT NOT NULL,
    -- The message's position inside the window, counting from zero.
    position INTEGER NOT NULL,
    message_id TEXT NOT NULL,
    role TEXT NOT NULL,
    name TEXT,
    content TEXT NOT NULL,
    bytes INTEGER NOT NULL,
    created_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_context_window_messages_window
    ON context_window_messages (window_id, position);
CREATE INDEX IF NOT EXISTS idx_context_window_messages_thread
    ON context_window_messages (thread_id);

-- The full-text index over the archived messages. It is an external-content table, so the
-- message rows stay the source of truth and the index can never disagree with them.
CREATE VIRTUAL TABLE IF NOT EXISTS context_window_messages_fts USING fts5(
    window_id UNINDEXED,
    thread_id UNINDEXED,
    message_id UNINDEXED,
    role UNINDEXED,
    body,
    tokenize = 'unicode61 remove_diacritics 2'
);

CREATE TRIGGER IF NOT EXISTS context_window_messages_fts_ai
AFTER INSERT ON context_window_messages BEGIN
    INSERT INTO context_window_messages_fts (rowid, window_id, thread_id, message_id, role, body)
    VALUES (new.rowid, new.window_id, new.thread_id, new.message_id, new.role, new.content);
END;

CREATE TRIGGER IF NOT EXISTS context_window_messages_fts_ad
AFTER DELETE ON context_window_messages BEGIN
    DELETE FROM context_window_messages_fts WHERE rowid = old.rowid;
END;

CREATE TRIGGER IF NOT EXISTS context_window_messages_fts_au
AFTER UPDATE ON context_window_messages BEGIN
    DELETE FROM context_window_messages_fts WHERE rowid = old.rowid;
    INSERT INTO context_window_messages_fts (rowid, window_id, thread_id, message_id, role, body)
    VALUES (new.rowid, new.window_id, new.thread_id, new.message_id, new.role, new.content);
END;
