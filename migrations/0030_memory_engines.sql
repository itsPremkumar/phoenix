-- The memory engines that record how useful a memory is, how a procedure went, and what
-- the user asked to be reminded of.
--
-- The idempotent source of a captured reminder: the same request is recorded once.
ALTER TABLE memory_prospective ADD COLUMN source_id TEXT;

CREATE INDEX IF NOT EXISTS idx_memory_prospective_source ON memory_prospective(source_id);

-- The utility table is a counter per memory: a memory that keeps being marked helpful is
-- retrieved first, and one that is never helpful is not.
CREATE TABLE IF NOT EXISTS memory_utility (
    memory_id TEXT PRIMARY KEY,
    hits INTEGER NOT NULL DEFAULT 0,
    helpful INTEGER NOT NULL DEFAULT 0,
    unhelpful INTEGER NOT NULL DEFAULT 0,
    updated_at TEXT NOT NULL
);

-- The extraction health: the last outcome of the automatic capture, so an operator can
-- tell a healthy memory system from a broken one.
CREATE TABLE IF NOT EXISTS memory_extraction_health (
    id TEXT PRIMARY KEY,
    scope TEXT NOT NULL,
    status TEXT NOT NULL,
    source TEXT,
    model TEXT,
    captured INTEGER NOT NULL DEFAULT 0,
    rejected INTEGER NOT NULL DEFAULT 0,
    last_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_memory_extraction_health_scope
    ON memory_extraction_health(scope, last_at);
