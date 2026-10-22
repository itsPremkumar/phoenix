-- The OpenAI-compatible assistant surface, backed by real subsystems.
--
-- An assistant IS a bot profile with a model and instructions; a compat thread IS a
-- thread; a compat run IS a run row. The mapping rows carry the external ids the
-- client speaks (`asst_…`, `thread_…`, `run_…`, `msg_…`), and they map onto the
-- native ids the rest of Phoenix already works with. Nothing here duplicates a
-- subsystem: it names one over a second id space.

CREATE TABLE IF NOT EXISTS assistants_compat (
    id TEXT PRIMARY KEY,
    bot_id TEXT NOT NULL,
    -- The display name the client gave the assistant.
    name TEXT NOT NULL DEFAULT '',
    model TEXT NOT NULL DEFAULT '',
    instructions TEXT NOT NULL DEFAULT '',
    -- active | deleted
    state TEXT NOT NULL DEFAULT 'active',
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    deleted_at TEXT
);

CREATE INDEX IF NOT EXISTS idx_assistants_compat_state
    ON assistants_compat(state, created_at);

-- A thread opened through the compat surface, and the assistant it was opened with.
CREATE TABLE IF NOT EXISTS threads_compat (
    compat_id TEXT PRIMARY KEY,
    thread_id TEXT NOT NULL,
    assistant_id TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_threads_compat_thread
    ON threads_compat(thread_id, created_at);

-- A run opened through the compat surface. The run's own row keeps its state; the
-- compat row only says which external id reads it.
CREATE TABLE IF NOT EXISTS runs_compat (
    compat_id TEXT PRIMARY KEY,
    run_id TEXT NOT NULL,
    thread_id TEXT,
    assistant_id TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_runs_compat_thread
    ON runs_compat(thread_id, created_at);
