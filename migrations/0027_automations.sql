-- Automations: the persisted scheduler.
--
-- An automation is a schedule, a payload, and the runtime state of the last run. The job
-- definition is kept as JSON so a payload kind can gain a field without a schema migration,
-- while the columns the scheduler queries on every tick (`enabled`, `next_run_at`) stay real
-- so the due-job query is an index scan rather than a table scan.
--
-- Every run is recorded. A run row is the audit trail: what fired, when, how long it took,
-- what it produced and what went wrong.
CREATE TABLE IF NOT EXISTS automations (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    schedule_json TEXT NOT NULL,
    payload_json TEXT NOT NULL,
    session_target TEXT NOT NULL,
    thread_id TEXT,
    enabled INTEGER NOT NULL DEFAULT 1,
    keep_after_run INTEGER NOT NULL DEFAULT 0,
    tools TEXT NOT NULL DEFAULT '',
    model TEXT,
    delivery TEXT NOT NULL DEFAULT 'none',
    delivery_url TEXT,
    owner_id TEXT,
    state_json TEXT NOT NULL DEFAULT '{}',
    next_run_at TEXT,
    last_run_at TEXT,
    last_status TEXT,
    consecutive_errors INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_automations_due ON automations(enabled, next_run_at);
CREATE INDEX IF NOT EXISTS idx_automations_owner ON automations(owner_id);
CREATE INDEX IF NOT EXISTS idx_automations_thread ON automations(thread_id);

CREATE TABLE IF NOT EXISTS automation_runs (
    id TEXT PRIMARY KEY,
    job_id TEXT NOT NULL REFERENCES automations(id) ON DELETE CASCADE,
    status TEXT NOT NULL,
    trigger TEXT NOT NULL,
    started_at TEXT NOT NULL,
    finished_at TEXT,
    duration_ms INTEGER,
    output TEXT,
    error TEXT
);

CREATE INDEX IF NOT EXISTS idx_automation_runs_job ON automation_runs(job_id, started_at DESC);
CREATE INDEX IF NOT EXISTS idx_automation_runs_started ON automation_runs(started_at DESC);
