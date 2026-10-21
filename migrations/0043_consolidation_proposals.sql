-- The consolidation proposals.
--
-- Consolidation is the only operation in the memory subsystem that *removes* and
-- *rewrites* records. Applying it directly means the operator finds out what the
-- system decided by looking at what is gone.
--
-- A proposal records what a consolidation pass *would* do, in one place, so the
-- operator can read it, agree with it or refuse it. The plan is a snapshot: the
-- application re-checks every action against the live store, so a plan that has
-- gone stale is applied partially rather than wrongly.

CREATE TABLE IF NOT EXISTS memory_consolidation_proposals (
    id TEXT PRIMARY KEY,
    scope TEXT NOT NULL DEFAULT 'workspace',
    -- The plan, as JSON.
    plan TEXT NOT NULL DEFAULT '{}',
    -- pending | applied | rejected
    status TEXT NOT NULL DEFAULT 'pending',
    -- Why the operator accepted or refused it.
    note TEXT,
    created_at TEXT NOT NULL,
    applied_at TEXT
);

CREATE INDEX IF NOT EXISTS idx_memory_consolidation_proposals_scope
    ON memory_consolidation_proposals(scope, created_at);
