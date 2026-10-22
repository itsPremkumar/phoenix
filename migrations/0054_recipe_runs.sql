-- The recipe run record: one execution of a recipe's plan, and the progress it made.
--
-- A recipe run is a sequence of steps, each of which may take several attempts. The
-- progress is written down as it happens, so a run that is interrupted — by a crash, a
-- restart or an operator — can be resumed from the step it reached rather than started
-- over. The attempt counter lives here, not in the process, which is what stops a resume
-- from resetting an infinite retry loop.
--
-- The step state is a JSON document, one entry per step:
--   {"step_id": {"attempts": 2, "succeeded": true, "output": "...", "error": null}}

CREATE TABLE IF NOT EXISTS recipe_runs (
    id TEXT PRIMARY KEY,
    -- The recipe's name, as it was loaded.
    recipe_name TEXT NOT NULL,
    -- The thread the run executes in.
    thread_id TEXT NOT NULL,
    -- The compiled plan, as JSON.
    plan TEXT NOT NULL DEFAULT '{}',
    -- The per-step progress, as JSON.
    steps TEXT NOT NULL DEFAULT '{}',
    -- `created`, `running`, `completed`, `failed` or `cancelled`.
    state TEXT NOT NULL DEFAULT 'created',
    -- The final output, when the recipe declared one.
    output TEXT,
    -- Why the run failed, when it did.
    error TEXT,
    -- The attempt budget the run was started with.
    max_attempts INTEGER NOT NULL DEFAULT 1,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT,
    ended_at TEXT
);

CREATE INDEX IF NOT EXISTS idx_recipe_runs_thread ON recipe_runs(thread_id, created_at);
CREATE INDEX IF NOT EXISTS idx_recipe_runs_state ON recipe_runs(state, created_at);
CREATE INDEX IF NOT EXISTS idx_recipe_runs_name ON recipe_runs(recipe_name, created_at);
