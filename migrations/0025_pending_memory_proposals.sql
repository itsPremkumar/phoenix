CREATE TABLE IF NOT EXISTS pending_memory_proposals (
    id TEXT PRIMARY KEY,
    proposal_json TEXT NOT NULL,
    reason TEXT NOT NULL,
    created_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS pending_memory_proposals_created
    ON pending_memory_proposals(created_at);
