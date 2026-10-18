-- Repair any duplicate sequence values left by older concurrent writers, preserving
-- all events and imposing a deterministic order before enforcing uniqueness.
WITH ordered AS (
    SELECT id, ROW_NUMBER() OVER (
        PARTITION BY run_id ORDER BY seq, created_at, id
    ) AS repaired_seq
    FROM run_events
)
UPDATE run_events
SET seq = (SELECT repaired_seq FROM ordered WHERE ordered.id = run_events.id);

CREATE UNIQUE INDEX IF NOT EXISTS idx_events_run_seq_unique
    ON run_events(run_id, seq);
