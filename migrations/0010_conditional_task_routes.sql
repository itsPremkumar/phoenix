-- Persist declarative branch decisions between goal tasks. Conditions are evaluated by Phoenix
-- against a completed task's bounded result; they never execute code or grant capabilities.
CREATE TABLE IF NOT EXISTS task_routes (
    source_task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
    target_task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
    condition_json TEXT NOT NULL,
    resolved INTEGER NOT NULL DEFAULT 0 CHECK (resolved IN (0, 1)),
    taken INTEGER CHECK (taken IS NULL OR taken IN (0, 1)),
    evaluated_at TEXT,
    PRIMARY KEY (source_task_id, target_task_id),
    CHECK (source_task_id <> target_task_id),
    CHECK ((resolved = 0 AND taken IS NULL AND evaluated_at IS NULL) OR
           (resolved = 1 AND taken IS NOT NULL AND evaluated_at IS NOT NULL))
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS idx_task_routes_target ON task_routes(target_task_id, resolved, taken);
