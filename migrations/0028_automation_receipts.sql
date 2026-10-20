-- Run receipts and paced automations.
--
-- A receipt is one scheduled occurrence. It is written *before* the job runs and marked
-- complete *after* it finishes, so if the process dies between the two the receipt is still
-- there and the next scheduler tick can tell that the occurrence was already consumed
-- instead of replaying it. That matters most for a one-shot job: a crash after the work but
-- before the delete must not run the work twice.
--
-- `pacing_json` holds the bounds a job may propose its own next check within.
ALTER TABLE automations ADD COLUMN pacing_json TEXT;

-- `silent` records a run whose output was deliberately suppressed. A command that prints
-- only the `NO_REPLY` token produces a result nobody should see, and the run history says so
-- instead of looking like a run that produced nothing.
ALTER TABLE automation_runs ADD COLUMN silent INTEGER NOT NULL DEFAULT 0;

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
