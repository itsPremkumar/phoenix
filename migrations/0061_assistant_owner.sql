-- Scope OpenAI-compatible mappings to the authenticated local Phoenix owner.
-- Rows created before owner scoping retain the original single-workspace behavior.
ALTER TABLE assistants_compat ADD COLUMN owner_id TEXT NOT NULL DEFAULT 'local-user';
ALTER TABLE threads_compat ADD COLUMN owner_id TEXT NOT NULL DEFAULT 'local-user';
ALTER TABLE runs_compat ADD COLUMN owner_id TEXT NOT NULL DEFAULT 'local-user';

CREATE INDEX IF NOT EXISTS idx_assistants_compat_owner_state
    ON assistants_compat(owner_id, state, created_at);
CREATE INDEX IF NOT EXISTS idx_threads_compat_owner_thread
    ON threads_compat(owner_id, thread_id, created_at);
CREATE INDEX IF NOT EXISTS idx_runs_compat_owner_thread
    ON runs_compat(owner_id, thread_id, created_at);
