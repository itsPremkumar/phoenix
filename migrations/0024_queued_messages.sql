-- Queued thread messages: instructions lined up for a thread that is busy.
--
-- A queued message is delivered with the next turn of its thread. The queue is what lets
-- an operator tell a running session what to do next without interrupting it.
CREATE TABLE IF NOT EXISTS queued_messages (
    id TEXT PRIMARY KEY,
    thread_id TEXT NOT NULL,
    content TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_queued_messages_thread ON queued_messages(thread_id, created_at);
