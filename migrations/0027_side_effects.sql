-- The side-effect journal: what the runtime did that it cannot take back.
--
-- A side effect is a call that may have changed something outside the process. The journal
-- records the call before it runs, accounts for it when it returns, and marks it `unknown`
-- when the process died in between. An unknown effect is never silently retried: a human
-- reconciles it with a verdict.
CREATE TABLE IF NOT EXISTS side_effects (
    id TEXT PRIMARY KEY,
    run_id TEXT,
    thread_id TEXT,
    call_id TEXT,
    tool TEXT NOT NULL,
    -- The level of the effect: mutating, destructive or external.
    level TEXT NOT NULL,
    -- The state of the effect: pending, accounted, unknown or reconciled.
    status TEXT NOT NULL DEFAULT 'pending',
    -- The verdict a human recorded: ok, failed or unknown.
    verdict TEXT,
    verdict_note TEXT,
    -- A digest of the arguments, never the arguments themselves.
    payload_digest TEXT NOT NULL,
    created_at TEXT NOT NULL,
    accounted_at TEXT,
    reconciled_at TEXT
);

CREATE INDEX IF NOT EXISTS idx_side_effects_status ON side_effects(status, created_at);
CREATE INDEX IF NOT EXISTS idx_side_effects_run ON side_effects(run_id);
CREATE INDEX IF NOT EXISTS idx_side_effects_tool ON side_effects(tool, created_at);
