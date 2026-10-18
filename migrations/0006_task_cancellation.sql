ALTER TABLE tasks ADD COLUMN cancel_requested INTEGER NOT NULL DEFAULT 0;

CREATE INDEX idx_tasks_cancellation ON tasks(state, cancel_requested, lease_expires_at);
