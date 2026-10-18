-- Early Phoenix schemas pointed tasks.goal_id at runs.id even though the domain
-- model uses GoalId. Rebuild the task tables so Rust can validate this relation
-- against goals and task_deps continues to reference the task primary key.
PRAGMA foreign_keys = OFF;
BEGIN IMMEDIATE;

CREATE TABLE tasks_v3 (
    id TEXT PRIMARY KEY,
    goal_id TEXT NOT NULL,
    parent_id TEXT,
    title TEXT NOT NULL,
    description TEXT,
    role TEXT,
    state TEXT NOT NULL DEFAULT 'pending',
    priority INTEGER NOT NULL DEFAULT 0,
    acceptance TEXT,
    result TEXT,
    error TEXT,
    attempts INTEGER NOT NULL DEFAULT 0,
    max_attempts INTEGER NOT NULL DEFAULT 1,
    model TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT,
    started_at TEXT,
    ended_at TEXT,
    tokens_in INTEGER NOT NULL DEFAULT 0,
    tokens_out INTEGER NOT NULL DEFAULT 0,
    cost_micros INTEGER NOT NULL DEFAULT 0,
    owner_agent TEXT
);

INSERT INTO tasks_v3 SELECT * FROM tasks;

CREATE TABLE task_deps_v3 (
    task_id TEXT NOT NULL REFERENCES tasks_v3(id) ON DELETE CASCADE,
    depends_on TEXT NOT NULL REFERENCES tasks_v3(id) ON DELETE CASCADE,
    PRIMARY KEY (task_id, depends_on)
) WITHOUT ROWID;
INSERT INTO task_deps_v3 SELECT * FROM task_deps;

DROP TABLE task_deps;
DROP TABLE tasks;
ALTER TABLE tasks_v3 RENAME TO tasks;
ALTER TABLE task_deps_v3 RENAME TO task_deps;
CREATE INDEX idx_tasks_goal ON tasks(goal_id, created_at);

COMMIT;
PRAGMA foreign_keys = ON;
