-- The persistent project instructions and the threads a project is attached to.
--
-- A project's instructions are read for every turn of every thread the project is
-- attached to. They are owner-scoped: an instruction with an owner is read only for
-- that owner's threads, and an instruction with no owner is read for every thread of
-- the project.
--
-- The instructions are guidance, not policy. They are carried on the request and are
-- never a source of tools or permissions, so nothing here can widen what the agent is
-- allowed to do.
CREATE TABLE IF NOT EXISTS project_instructions (
    id TEXT PRIMARY KEY,
    -- The project the instruction belongs to.
    project_id TEXT NOT NULL,
    -- The owner the instruction is scoped to, when it is scoped to one.
    owner_id TEXT,
    -- The instruction itself.
    body TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT
);

CREATE INDEX IF NOT EXISTS idx_project_instructions_project
    ON project_instructions(project_id, created_at);

-- The threads a project is attached to.
CREATE TABLE IF NOT EXISTS project_threads (
    project_id TEXT NOT NULL,
    thread_id TEXT NOT NULL,
    -- The owner of the thread, recorded when it was attached.
    owner_id TEXT,
    created_at TEXT NOT NULL,
    PRIMARY KEY (project_id, thread_id)
);

CREATE INDEX IF NOT EXISTS idx_project_threads_thread
    ON project_threads(thread_id);
