-- Automations: the persisted scheduler, its run history and its run receipts.
--
-- An automation is a schedule, a payload and the state of its last run. The job definition is
-- kept as JSON so the schema does not have to change when a payload kind gains a field, and
-- the frequently-queried columns (`enabled`, `next_run_at`, `owner_id`) stay real columns so
-- the due-job query is an index scan rather than a table scan.
--
-- `pacing_json` holds the bounds a job may propose its own next check within, and `silent`
-- records a run whose output was deliberately suppressed: a command that prints only the
-- `NO_REPLY` token produces a result nobody should see, and the run history says so instead
-- of looking like a run that produced nothing.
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
    pacing_json TEXT,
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
    error TEXT,
    silent INTEGER NOT NULL DEFAULT 0
);

CREATE INDEX IF NOT EXISTS idx_automation_runs_job ON automation_runs(job_id, started_at DESC);
CREATE INDEX IF NOT EXISTS idx_automation_runs_started ON automation_runs(started_at DESC);

-- Run receipts: one row per scheduled occurrence.
--
-- A receipt is written *before* the job runs and marked complete *after* it finishes, so if
-- the process dies between the two the receipt is still there and the next scheduler tick can
-- tell that the occurrence was already consumed instead of replaying it. That matters most for
-- a one-shot job: a crash after the work but before the delete must not run the work twice.
CREATE TABLE IF NOT EXISTS automation_receipts (
    id TEXT PRIMARY KEY,
    job_id TEXT NOT NULL REFERENCES automations(id) ON DELETE CASCADE,
    occurrence_at TEXT NOT NULL,
    status TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_automation_receipts_occurrence
    ON automation_receipts(job_id, occurrence_at);
