-- Goal contracts: what a goal promises and how that promise is checked.
--
-- A contract names the criteria the goal must meet and how each one is verified. The
-- integrity check reads the contract and the task results and says which criteria are
-- backed by evidence and which are not.
CREATE TABLE IF NOT EXISTS goal_contracts (
    id TEXT PRIMARY KEY,
    goal_id TEXT NOT NULL,
    criteria TEXT NOT NULL,
    verification TEXT,
    state TEXT NOT NULL DEFAULT 'open',
    created_at TEXT NOT NULL,
    updated_at TEXT
);

CREATE INDEX IF NOT EXISTS idx_goal_contracts_goal ON goal_contracts(goal_id, created_at);

-- Jobs: the long-running work a run hands off, tracked independently of the run.
CREATE TABLE IF NOT EXISTS jobs (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL,
    state TEXT NOT NULL,
    run_id TEXT,
    thread_id TEXT,
    detail TEXT,
    error TEXT,
    created_at TEXT NOT NULL,
    started_at TEXT,
    ended_at TEXT
);

CREATE INDEX IF NOT EXISTS idx_jobs_state ON jobs(state, created_at);
CREATE INDEX IF NOT EXISTS idx_jobs_run ON jobs(run_id);

-- Deliveries: the receipts of what a run handed over.
--
-- The pair of the run and the delivery kind is unique, so recording the same delivery
-- twice is idempotent: the receipt is written once and the second write says so.
CREATE TABLE IF NOT EXISTS deliveries (
    id TEXT PRIMARY KEY,
    run_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    target TEXT,
    detail TEXT,
    created_at TEXT NOT NULL,
    UNIQUE (run_id, kind)
);

CREATE INDEX IF NOT EXISTS idx_deliveries_run ON deliveries(run_id, created_at);
