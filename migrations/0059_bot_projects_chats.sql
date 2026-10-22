-- Bot-led multi-bot projects and bot-scoped chats.
--
-- A project may be created *by* a bot profile, with that bot as its lead, and the other
-- bots are hired onto it with a role to play. A chat may be scoped to one specialist:
-- the thread metadata carries the bot, so selecting a specialist before the first turn
-- selects it for the first turn, and an active chat restores its bot from that.

-- Who leads and who works on a project. The lead is exactly one row per project.
CREATE TABLE IF NOT EXISTS project_members (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    bot_id TEXT NOT NULL REFERENCES bots(id) ON DELETE CASCADE,
    -- lead | engineer | reviewer | analyst | observer
    role TEXT NOT NULL DEFAULT 'engineer',
    -- active | removed
    state TEXT NOT NULL DEFAULT 'active',
    assigned_by TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    UNIQUE (project_id, bot_id)
);

CREATE INDEX IF NOT EXISTS idx_project_members_project
    ON project_members(project_id, state);

-- A project has at most one lead member.
CREATE UNIQUE INDEX IF NOT EXISTS idx_project_members_lead
    ON project_members(project_id)
    WHERE role = 'lead';

-- The chat scope: which specialist a thread is with, and the scope it was opened under.
ALTER TABLE threads ADD COLUMN bot_id TEXT REFERENCES bots(id);
ALTER TABLE threads ADD COLUMN chat_scope TEXT NOT NULL DEFAULT 'personal';
CREATE INDEX IF NOT EXISTS idx_threads_bot ON threads(bot_id, updated_at);
