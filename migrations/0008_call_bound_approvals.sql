-- Exact-call approval requests. Raw validated arguments are retained only while pending so a
-- reviewed request can resume that exact invocation; resolved rows discard the argument payload.
ALTER TABLE approvals ADD COLUMN thread_id TEXT REFERENCES threads(id);
ALTER TABLE approvals ADD COLUMN call_id TEXT;
ALTER TABLE approvals ADD COLUMN args_json TEXT;
ALTER TABLE approvals ADD COLUMN argument_digest TEXT;
ALTER TABLE approvals ADD COLUMN reason TEXT;
ALTER TABLE approvals ADD COLUMN expires_at TEXT;
ALTER TABLE approvals ADD COLUMN actor TEXT;
ALTER TABLE approvals ADD COLUMN created_at_rfc3339 TEXT;
ALTER TABLE approvals ADD COLUMN decided_at_rfc3339 TEXT;
ALTER TABLE approvals ADD COLUMN consumed_at TEXT;

CREATE UNIQUE INDEX IF NOT EXISTS idx_approvals_pending_call
    ON approvals(run_id, call_id)
    WHERE state IN ('pending', 'approved');
CREATE INDEX IF NOT EXISTS idx_approvals_pending_expiry
    ON approvals(state, expires_at);
