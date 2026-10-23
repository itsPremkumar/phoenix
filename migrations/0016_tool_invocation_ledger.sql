-- Write-ahead ledger for tool invocations.
--
-- A row is committed *before* the tool runs, so a process crash between the external side
-- effect and the transcript write leaves a durable `pending` row instead of an invisible
-- side effect. Startup recovery marks those rows `indeterminate`, and the agent refuses to
-- replay the exact same non-idempotent call until the operator or the model inspects state.
--
-- `args_digest` is a SHA-256 of the canonicalized arguments. Arguments themselves are never
-- stored here: this table is a crash ledger, not a transcript.
CREATE TABLE IF NOT EXISTS tool_invocations (
    id TEXT PRIMARY KEY,
    run_id TEXT NOT NULL REFERENCES runs(id) ON DELETE CASCADE,
    call_id TEXT NOT NULL,
    tool TEXT NOT NULL,
    args_digest TEXT NOT NULL,
    retry_safe INTEGER NOT NULL CHECK (retry_safe IN (0, 1)),
    status TEXT NOT NULL CHECK (status IN (
        'pending', 'completed', 'failed', 'denied', 'aborted', 'indeterminate'
    )),
    started_at TEXT NOT NULL,
    finished_at TEXT,
    UNIQUE (run_id, call_id)
);
CREATE INDEX IF NOT EXISTS idx_tool_invocations_run_status ON tool_invocations(run_id, status);
CREATE INDEX IF NOT EXISTS idx_tool_invocations_digest
    ON tool_invocations(run_id, tool, args_digest, status);
