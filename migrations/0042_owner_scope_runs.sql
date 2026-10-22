-- Ownership scope for the run and approval families.
--
-- Threads, goals, tasks, bots, swarms and memories already carry an owner
-- (migration 0014). A run and an approval did not, which meant that any
-- authenticated account could read another account's runs, cancel them, approve
-- their tool calls and see their provider usage.
--
-- A run inherits the owner of the thread it belongs to, and an approval inherits
-- the owner of the run it belongs to. Nothing is orphaned: rows that predate
-- this migration are marked `__legacy__` and are claimed by the first owner
-- account, exactly like the other families.

ALTER TABLE runs ADD COLUMN owner_id TEXT NOT NULL DEFAULT '__legacy__';
ALTER TABLE approvals ADD COLUMN owner_id TEXT NOT NULL DEFAULT '__legacy__';

-- A run that belongs to a thread belongs to whoever owns the thread.
UPDATE runs
SET owner_id = COALESCE(
    (SELECT owner_id FROM threads WHERE threads.id = runs.thread_id),
    '__legacy__'
);

-- An approval belongs to whoever owns the run it was raised against.
UPDATE approvals
SET owner_id = COALESCE(
    (SELECT owner_id FROM runs WHERE runs.id = approvals.run_id),
    '__legacy__'
);

CREATE INDEX IF NOT EXISTS idx_runs_owner ON runs(owner_id, created_at);
CREATE INDEX IF NOT EXISTS idx_approvals_owner ON approvals(owner_id, created_at);
