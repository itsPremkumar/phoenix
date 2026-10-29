-- Keep cognitive semantic reconciliation decisions in an append-only audit table.
-- Typed memory conflicts remain in memory_conflicts with their existing resolver.
CREATE TABLE IF NOT EXISTS memory_semantic_conflicts (
    id TEXT PRIMARY KEY,
    scope TEXT NOT NULL,
    subject TEXT NOT NULL,
    predicate TEXT NOT NULL,
    record_a TEXT NOT NULL,
    record_b TEXT NOT NULL,
    detail TEXT NOT NULL,
    outcome TEXT NOT NULL CHECK (outcome IN ('superseded', 'contested')),
    created_at TEXT NOT NULL,
    CHECK (record_a <> record_b)
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_semantic_conflict_scope_evidence
    ON memory_semantic_conflicts(scope, id);
CREATE INDEX IF NOT EXISTS idx_semantic_conflict_scope_created
    ON memory_semantic_conflicts(scope, created_at DESC);
