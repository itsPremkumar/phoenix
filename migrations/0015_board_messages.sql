-- Board messages: a small inter-agent board scoped to a thread (or a task).
--
-- The swarm-scoped `agent_messages` table serves the workforce runtime; this table is the
-- simpler, thread-scoped board an operator and an agent can read from the CLI.
CREATE TABLE IF NOT EXISTS board_messages (
    id TEXT PRIMARY KEY,
    thread_id TEXT,
    task_id TEXT,
    topic TEXT NOT NULL DEFAULT 'general',
    from_agent TEXT,
    content TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'unread',
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_board_messages_thread ON board_messages(thread_id, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_board_messages_task ON board_messages(task_id, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_board_messages_status ON board_messages(status, created_at DESC);
