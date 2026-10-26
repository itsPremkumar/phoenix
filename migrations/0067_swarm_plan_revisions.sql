CREATE TABLE IF NOT EXISTS swarm_plan_revisions (
    id TEXT PRIMARY KEY,
    swarm_id TEXT NOT NULL REFERENCES swarms(id) ON DELETE CASCADE,
    version INTEGER NOT NULL,
    base_version INTEGER NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('pending', 'approved', 'rejected')),
    plan_json TEXT NOT NULL,
    rationale TEXT NOT NULL,
    proposer TEXT NOT NULL,
    reviewer TEXT,
    review_note TEXT,
    created_at TEXT NOT NULL,
    reviewed_at TEXT,
    UNIQUE (swarm_id, version)
);

CREATE INDEX IF NOT EXISTS swarm_plan_revision_history
    ON swarm_plan_revisions(swarm_id, version DESC);

CREATE INDEX IF NOT EXISTS swarm_plan_revision_pending
    ON swarm_plan_revisions(swarm_id, state, base_version);
