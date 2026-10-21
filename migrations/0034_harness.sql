-- Recursive agent harnessing: the runs, the selections they committed to, and the lessons
-- they distilled.
--
-- The harness tree itself lives on disk, under the run directory: it is a tree of files, and
-- the database holds the record of *which* tree was adopted and *why*, not the tree.

CREATE TABLE IF NOT EXISTS harness_runs (
    id TEXT PRIMARY KEY,
    task_id TEXT NOT NULL,
    domain TEXT NOT NULL,
    mode TEXT NOT NULL,
    k INTEGER NOT NULL,
    namespace TEXT NOT NULL,
    status TEXT NOT NULL,
    ledger_json TEXT,
    record_json TEXT,
    created_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_harness_runs_task ON harness_runs (task_id, mode);
CREATE INDEX IF NOT EXISTS idx_harness_runs_domain ON harness_runs (domain, mode);

CREATE TABLE IF NOT EXISTS harness_selections (
    id TEXT PRIMARY KEY,
    run_id TEXT NOT NULL REFERENCES harness_runs (id) ON DELETE CASCADE,
    task_id TEXT NOT NULL,
    mode TEXT NOT NULL,
    chosen_label TEXT NOT NULL,
    chosen_run_id TEXT NOT NULL DEFAULT '',
    chosen_is_base INTEGER NOT NULL DEFAULT 0,
    why TEXT NOT NULL DEFAULT '',
    experience_json TEXT,
    record_json TEXT,
    created_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_harness_selections_run ON harness_selections (run_id);
CREATE INDEX IF NOT EXISTS idx_harness_selections_task ON harness_selections (task_id, mode);

CREATE TABLE IF NOT EXISTS harness_lessons (
    id TEXT PRIMARY KEY,
    domain TEXT NOT NULL,
    mode TEXT NOT NULL,
    task_id TEXT NOT NULL,
    cue TEXT NOT NULL,
    lesson TEXT NOT NULL,
    evidence TEXT NOT NULL,
    confidence TEXT NOT NULL DEFAULT '',
    harness_json TEXT,
    created_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_harness_lessons_domain ON harness_lessons (domain, mode);
CREATE UNIQUE INDEX IF NOT EXISTS idx_harness_lessons_unique
    ON harness_lessons (domain, mode, task_id);
