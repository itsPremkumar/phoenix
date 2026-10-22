-- The emergency stop sentinel and the repair queue.
--
-- The emergency stop is a pause, not a cancel. Cancelling a run stops the work that
-- is in flight; the sentinel stops the work that has not started yet. It is a row
-- rather than a flag in memory because a flag would be lost when the process
-- stopped, and the moment a sentinel is most needed is the moment somebody is
-- restarting the process.
--
-- The repair queue is the handoff. A self-healing loop that cannot fix something
-- writes down what it tried and what it could not fix, and a human picks it up. The
-- queue is durable so a handoff survives the restart that follows a crash.
CREATE TABLE IF NOT EXISTS estops (
    id TEXT PRIMARY KEY,
    -- `global` pauses every run; `owner` pauses the runs of one owner.
    scope TEXT NOT NULL,
    -- Why the sentinel was raised. It is shown to every run that is refused.
    reason TEXT NOT NULL,
    -- Who raised it.
    raised_by TEXT NOT NULL,
    -- `active` or `cleared`.
    state TEXT NOT NULL,
    created_at TEXT NOT NULL,
    cleared_at TEXT,
    cleared_by TEXT,
    note TEXT
);

-- At most one active sentinel per scope. A second raise for the same scope is a
-- refusal rather than a second row: two active global sentinels would make the
-- question "what is the reason" have two answers.
CREATE UNIQUE INDEX IF NOT EXISTS idx_estops_active_scope
    ON estops(scope) WHERE state = 'active';
CREATE INDEX IF NOT EXISTS idx_estops_created
    ON estops(created_at DESC);

-- One row per attempt the self-healing loop made.
CREATE TABLE IF NOT EXISTS repair_attempts (
    id TEXT PRIMARY KEY,
    -- The loop the attempt belongs to.
    loop_id TEXT NOT NULL,
    -- The attempt number, starting at one.
    iteration INTEGER NOT NULL,
    -- The command the attempt ran.
    command TEXT NOT NULL,
    -- `passed`, `failed` or `error`.
    outcome TEXT NOT NULL,
    -- The class the failure was given, when the attempt failed.
    failure_class TEXT,
    -- What the attempt saw.
    detail TEXT NOT NULL,
    created_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_repair_attempts_loop
    ON repair_attempts(loop_id, iteration);

-- The queue a human works through.
CREATE TABLE IF NOT EXISTS repair_handoffs (
    id TEXT PRIMARY KEY,
    loop_id TEXT NOT NULL,
    -- Why the loop stopped trying.
    reason TEXT NOT NULL,
    -- What the loop saw, in the operator's terms.
    summary TEXT NOT NULL,
    -- How many attempts were made.
    attempts INTEGER NOT NULL,
    -- `open` or `resolved`.
    state TEXT NOT NULL,
    -- Who took it, once someone does.
    owner_id TEXT,
    created_at TEXT NOT NULL,
    resolved_at TEXT,
    resolution TEXT
);

CREATE INDEX IF NOT EXISTS idx_repair_handoffs_state
    ON repair_handoffs(state, created_at DESC);
