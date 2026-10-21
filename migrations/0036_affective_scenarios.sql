-- Affective memory: the mood a scope was in when something happened.
--
-- A mood is a small, bounded observation: how positive or negative the exchange was, how
-- strongly, and why. It is recorded with its provenance so a mood can be traced to the
-- exchange that produced it.
CREATE TABLE IF NOT EXISTS memory_affective (
    id TEXT PRIMARY KEY,
    scope TEXT NOT NULL,
    mood TEXT NOT NULL,
    intensity REAL NOT NULL,
    reason TEXT,
    source_kind TEXT,
    created_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_memory_affective_scope ON memory_affective(scope, created_at);

-- Scenario memory: a situation the system has seen before, with what it did about it.
--
-- A scenario is a bounded description of a situation and the response that worked. It is
-- recalled by the words of the situation, never by a model's guess.
CREATE TABLE IF NOT EXISTS memory_scenarios (
    id TEXT PRIMARY KEY,
    scope TEXT NOT NULL,
    situation TEXT NOT NULL,
    response TEXT NOT NULL,
    outcome TEXT,
    hits INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    updated_at TEXT
);

CREATE INDEX IF NOT EXISTS idx_memory_scenarios_scope ON memory_scenarios(scope, created_at);
