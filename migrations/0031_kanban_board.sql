-- The kanban board's coordination surface.
--
-- A card *is* a task row: the board adds no second task model. What the board adds is
-- the conversation around a card — a comment thread, the attachments a worker hands over,
-- and the record of why a card was blocked and released again.
--
-- Nothing here changes how a task completes. A card still completes only through the
-- verified worker path; the board records what happened, it never grants completion.

CREATE TABLE IF NOT EXISTS task_comments (
    id TEXT PRIMARY KEY,
    task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
    -- Who wrote it: an agent id, a bot name, or an operator label.
    author TEXT NOT NULL,
    -- comment | heartbeat | review | change_request | unblock
    kind TEXT NOT NULL DEFAULT 'comment',
    body TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS task_comments_task
    ON task_comments (task_id, created_at);

CREATE TABLE IF NOT EXISTS task_attachments (
    id TEXT PRIMARY KEY,
    task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
    -- file | url
    kind TEXT NOT NULL,
    -- The workspace-relative path or the URL.
    reference TEXT NOT NULL,
    -- An optional note about the attachment.
    note TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS task_attachments_task
    ON task_attachments (task_id, created_at);
