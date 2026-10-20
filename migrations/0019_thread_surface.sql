-- The thread surface: state, history, branches, feedback, uploads, artifacts and suggestions.
--
-- A thread is the unit of conversation. These tables hold the thread-scoped records Alpha
-- exposes under `/api/threads/{thread_id}`: the resumable state, the edit history, the branch
-- tree, the feedback on a run, the uploaded files, the produced artifacts and the suggested
-- next actions.

CREATE TABLE IF NOT EXISTS thread_state (
    thread_id TEXT NOT NULL REFERENCES threads(id) ON DELETE CASCADE,
    key TEXT NOT NULL,
    value TEXT NOT NULL,
    updated_at TEXT NOT NULL DEFAULT (datetime('now')),
    PRIMARY KEY (thread_id, key)
) WITHOUT ROWID;

CREATE TABLE IF NOT EXISTS thread_history (
    id TEXT PRIMARY KEY,
    thread_id TEXT NOT NULL REFERENCES threads(id) ON DELETE CASCADE,
    seq INTEGER NOT NULL,
    -- The kind of history entry: edit | regenerate | branch | compact | undo.
    kind TEXT NOT NULL,
    -- What the entry changed, as JSON.
    payload TEXT NOT NULL DEFAULT '{}',
    -- The message the entry replaced, if any.
    previous_message_id TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);
CREATE INDEX IF NOT EXISTS idx_thread_history_thread
    ON thread_history(thread_id, seq);

CREATE TABLE IF NOT EXISTS thread_branches (
    id TEXT PRIMARY KEY,
    thread_id TEXT NOT NULL REFERENCES threads(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    parent_id TEXT REFERENCES thread_branches(id),
    -- The state the branch starts from, as JSON.
    state TEXT NOT NULL DEFAULT '{}',
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);
CREATE INDEX IF NOT EXISTS idx_thread_branches_thread
    ON thread_branches(thread_id, created_at);

CREATE TABLE IF NOT EXISTS thread_feedback (
    id TEXT PRIMARY KEY,
    thread_id TEXT NOT NULL REFERENCES threads(id) ON DELETE CASCADE,
    run_id TEXT,
    -- The feedback category: correctness | style | helpful | harmful.
    category TEXT NOT NULL DEFAULT 'general',
    rating INTEGER NOT NULL DEFAULT 0,
    comment TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);
CREATE INDEX IF NOT EXISTS idx_thread_feedback_thread
    ON thread_feedback(thread_id, created_at);
CREATE INDEX IF NOT EXISTS idx_thread_feedback_run ON thread_feedback(run_id);

CREATE TABLE IF NOT EXISTS thread_uploads (
    id TEXT PRIMARY KEY,
    thread_id TEXT NOT NULL REFERENCES threads(id) ON DELETE CASCADE,
    filename TEXT NOT NULL,
    -- Where the upload was stored.
    path TEXT NOT NULL,
    bytes INTEGER NOT NULL DEFAULT 0,
    content_type TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_thread_uploads_name
    ON thread_uploads(thread_id, filename);

CREATE TABLE IF NOT EXISTS thread_artifacts (
    id TEXT PRIMARY KEY,
    thread_id TEXT NOT NULL REFERENCES threads(id) ON DELETE CASCADE,
    run_id TEXT,
    path TEXT NOT NULL,
    kind TEXT,
    bytes INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);
CREATE INDEX IF NOT EXISTS idx_thread_artifacts_thread
    ON thread_artifacts(thread_id, created_at);

CREATE TABLE IF NOT EXISTS thread_suggestions (
    id TEXT PRIMARY KEY,
    thread_id TEXT NOT NULL REFERENCES threads(id) ON DELETE CASCADE,
    kind TEXT NOT NULL DEFAULT 'prompt',
    text TEXT NOT NULL,
    used INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);
CREATE INDEX IF NOT EXISTS idx_thread_suggestions_thread
    ON thread_suggestions(thread_id, created_at);

CREATE TABLE IF NOT EXISTS thread_scheduled_tasks (
    id TEXT PRIMARY KEY,
    thread_id TEXT NOT NULL REFERENCES threads(id) ON DELETE CASCADE,
    kind TEXT NOT NULL DEFAULT 'cron',
    spec TEXT NOT NULL DEFAULT '{}',
    state TEXT NOT NULL DEFAULT 'armed',
    due_at TEXT,
    last_run_at TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);
CREATE INDEX IF NOT EXISTS idx_thread_scheduled_tasks_thread
    ON thread_scheduled_tasks(thread_id, created_at);

-- The agent message plane for one thread: the roster, the inbox and the per-agent status.
CREATE TABLE IF NOT EXISTS thread_agent_messages (
    id TEXT PRIMARY KEY,
    thread_id TEXT NOT NULL REFERENCES threads(id) ON DELETE CASCADE,
    from_agent TEXT NOT NULL,
    to_agent TEXT,
    kind TEXT NOT NULL DEFAULT 'note',
    content TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'unread',
    read_at TEXT,
    acked_at TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);
CREATE INDEX IF NOT EXISTS idx_thread_agent_messages_thread
    ON thread_agent_messages(thread_id, created_at);
CREATE INDEX IF NOT EXISTS idx_thread_agent_messages_inbox
    ON thread_agent_messages(thread_id, to_agent, status);

CREATE TABLE IF NOT EXISTS thread_agent_roster (
    thread_id TEXT NOT NULL REFERENCES threads(id) ON DELETE CASCADE,
    agent_name TEXT NOT NULL,
    role TEXT,
    status TEXT NOT NULL DEFAULT 'idle',
    updated_at TEXT NOT NULL DEFAULT (datetime('now')),
    PRIMARY KEY (thread_id, agent_name)
) WITHOUT ROWID;
