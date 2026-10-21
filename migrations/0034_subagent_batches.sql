-- Subagent batches: a durable group of subagent tasks that run as one unit.
--
-- A batch is a task list plus a budget. The tasks are durable, the progress is
-- observable, and a task can be cancelled without losing the rest of the batch.
CREATE TABLE IF NOT EXISTS subagent_batches (
    id TEXT PRIMARY KEY,
    goal_id TEXT,
    worker_id TEXT,
    state TEXT NOT NULL DEFAULT 'planning',
    task_count INTEGER NOT NULL DEFAULT 0,
    completed INTEGER NOT NULL DEFAULT 0,
    failed INTEGER NOT NULL DEFAULT 0,
    budget_json TEXT,
    created_at TEXT NOT NULL,
    started_at TEXT,
    ended_at TEXT
);

CREATE INDEX IF NOT EXISTS idx_subagent_batches_state ON subagent_batches(state, created_at);
CREATE INDEX IF NOT EXISTS idx_subagent_batches_goal ON subagent_batches(goal_id);

CREATE TABLE IF NOT EXISTS subagent_batch_tasks (
    id TEXT PRIMARY KEY,
    batch_id TEXT NOT NULL,
    prompt TEXT NOT NULL,
    state TEXT NOT NULL DEFAULT 'pending',
    result TEXT,
    error TEXT,
    created_at TEXT NOT NULL,
    started_at TEXT,
    ended_at TEXT,
    FOREIGN KEY (batch_id) REFERENCES subagent_batches(id)
);

CREATE INDEX IF NOT EXISTS idx_batch_tasks_batch ON subagent_batch_tasks(batch_id, state);
