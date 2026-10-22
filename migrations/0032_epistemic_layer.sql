-- The epistemic layer, the experience library and failure classification.
--
-- Memory says what the agent has seen. It does not say what the agent *believes*,
-- what it has *learned*, or *why* things keep failing. Those are three different
-- questions, and this migration gives them three different places to live.
--
--   memory_beliefs      a proposition the agent holds, with a confidence, the
--                       evidence that supports it, the evidence that contradicts
--                       it, and the reason it was last revised. A belief that
--                       new evidence contradicts becomes *contested* rather than
--                       silently overwritten.
--
--   memory_experiences  a situation, an action and an outcome, with the runs that
--                       are the evidence. An experience is *gated*: it may only be
--                       applied once it has enough supporting evidence, so a
--                       single lucky run does not become a rule.
--
--   runs.failure_kind   the classification of a failed run, so the operator can
--                       ask what keeps going wrong instead of reading every
--                       transcript.

CREATE TABLE IF NOT EXISTS memory_beliefs (
    id TEXT PRIMARY KEY,
    scope TEXT NOT NULL DEFAULT 'workspace',
    agent_id TEXT,
    -- The proposition the belief is about.
    proposition TEXT NOT NULL,
    -- The subject of the proposition, so beliefs can be grouped and contested.
    subject TEXT,
    -- How sure the agent is, in [0, 1].
    confidence REAL NOT NULL DEFAULT 0.5,
    -- held | contested | retracted
    status TEXT NOT NULL DEFAULT 'held',
    -- The records that support the belief, as JSON.
    evidence TEXT NOT NULL DEFAULT '[]',
    -- The records that contradict it, as JSON.
    contra_evidence TEXT NOT NULL DEFAULT '[]',
    -- Why the belief was last revised.
    reason TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    revised_at TEXT
);

CREATE INDEX IF NOT EXISTS idx_memory_beliefs_scope ON memory_beliefs(scope, status);
CREATE INDEX IF NOT EXISTS idx_memory_beliefs_subject ON memory_beliefs(scope, subject);

CREATE TABLE IF NOT EXISTS memory_experiences (
    id TEXT PRIMARY KEY,
    scope TEXT NOT NULL DEFAULT 'workspace',
    -- The situation the experience applies to.
    situation TEXT NOT NULL,
    -- What was done.
    action TEXT NOT NULL,
    -- What happened.
    outcome TEXT NOT NULL,
    -- The runs that are the evidence, as JSON.
    evidence TEXT NOT NULL DEFAULT '[]',
    success_count INTEGER NOT NULL DEFAULT 0,
    failure_count INTEGER NOT NULL DEFAULT 0,
    -- The evidence an experience needs before it may be applied.
    min_evidence INTEGER NOT NULL DEFAULT 2,
    -- Whether the experience may be applied.
    enabled INTEGER NOT NULL DEFAULT 1,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    last_used_at TEXT
);

CREATE INDEX IF NOT EXISTS idx_memory_experiences_scope
    ON memory_experiences(scope, enabled);
CREATE INDEX IF NOT EXISTS idx_memory_experiences_situation
    ON memory_experiences(scope, situation);

-- The classification of a failed run.
ALTER TABLE runs ADD COLUMN failure_kind TEXT;
ALTER TABLE runs ADD COLUMN failure_detail TEXT;

CREATE INDEX IF NOT EXISTS idx_runs_failure_kind ON runs(failure_kind);
