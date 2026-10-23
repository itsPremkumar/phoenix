-- Routing decisions taken by the capability-aware router.
--
-- The table records which specialist was selected, which candidates were considered and how the
-- choice was made (deterministic scoring or model arbitration). It stores a digest of the task
-- rather than the task text, so a routing review never becomes a second copy of the transcript.
CREATE TABLE IF NOT EXISTS routing_decisions (
    id TEXT PRIMARY KEY,
    run_id TEXT,
    parent_run_id TEXT,
    task_digest TEXT NOT NULL,
    required_capabilities TEXT NOT NULL,
    candidates_json TEXT NOT NULL,
    selected_bot_id TEXT,
    selected_bot_name TEXT,
    method TEXT NOT NULL CHECK (method IN ('deterministic', 'model', 'ambiguous', 'rejected')),
    reason TEXT,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_routing_decisions_created ON routing_decisions(created_at DESC);
CREATE INDEX IF NOT EXISTS idx_routing_decisions_bot
    ON routing_decisions(selected_bot_id, created_at DESC);
