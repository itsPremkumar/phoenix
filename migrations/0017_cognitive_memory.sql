-- The cognitive memory tiers.
--
-- Phoenix's local memory store holds one flat kind column. Alpha separates memory into
-- cognitive tiers, and the separation is behavioural rather than cosmetic: consolidation moves
-- records between tiers, and recall composes across them.
--
--   episodic   — a specific event, with the trace that produced it
--   semantic   — a fact distilled from one or more episodes
--   procedural — a learned procedure, keyed by the skill it belongs to
--   working    — short-lived working state for the current task
--   prospective — an intention the system has not carried out yet
--
-- The existing `memory_items` table keeps serving the flat local store; these tables add the
-- tiered view on top of it.

CREATE TABLE IF NOT EXISTS memory_episodic (
    id TEXT PRIMARY KEY,
    scope TEXT NOT NULL DEFAULT 'workspace',
    -- The trace that produced the episode, as JSON.
    trace TEXT NOT NULL DEFAULT '{}',
    content TEXT NOT NULL,
    outcome TEXT,
    -- The strength of the episode, 0..1.
    strength REAL NOT NULL DEFAULT 0.5,
    -- The episodes this one consolidates from, as JSON.
    sources TEXT NOT NULL DEFAULT '[]',
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    expires_at TEXT
);
CREATE INDEX IF NOT EXISTS idx_memory_episodic_scope ON memory_episodic(scope, created_at);

CREATE TABLE IF NOT EXISTS memory_semantic (
    id TEXT PRIMARY KEY,
    scope TEXT NOT NULL DEFAULT 'workspace',
    -- The fact this node states.
    subject TEXT NOT NULL,
    predicate TEXT,
    object TEXT,
    content TEXT NOT NULL,
    -- asserted | supported | refuted
    state TEXT NOT NULL DEFAULT 'asserted',
    confidence REAL NOT NULL DEFAULT 0.5,
    -- The episodes this fact was distilled from, as JSON.
    sources TEXT NOT NULL DEFAULT '[]',
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT
);
CREATE INDEX IF NOT EXISTS idx_memory_semantic_scope ON memory_semantic(scope, created_at);

CREATE TABLE IF NOT EXISTS memory_procedural (
    id TEXT PRIMARY KEY,
    scope TEXT NOT NULL DEFAULT 'workspace',
    -- The skill this procedure belongs to.
    skill_id TEXT NOT NULL,
    title TEXT NOT NULL,
    -- The steps of the procedure, as JSON.
    steps TEXT NOT NULL DEFAULT '[]',
    -- How many times the procedure has been followed successfully.
    success_count INTEGER NOT NULL DEFAULT 0,
    failure_count INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_memory_procedural_skill
    ON memory_procedural(scope, skill_id);

CREATE TABLE IF NOT EXISTS memory_working (
    id TEXT PRIMARY KEY,
    scope TEXT NOT NULL DEFAULT 'workspace',
    -- The task the working memory belongs to.
    task_id TEXT NOT NULL,
    key TEXT NOT NULL,
    value TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    expires_at TEXT
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_memory_working_key ON memory_working(scope, task_id, key);
CREATE INDEX IF NOT EXISTS idx_memory_working_expiry ON memory_working(expires_at);

CREATE TABLE IF NOT EXISTS memory_prospective (
    id TEXT PRIMARY KEY,
    scope TEXT NOT NULL DEFAULT 'workspace',
    -- The intention the system has not carried out yet.
    intent TEXT NOT NULL,
    -- pending | completed | cancelled
    state TEXT NOT NULL DEFAULT 'pending',
    -- Why the intention exists, as JSON.
    trigger TEXT NOT NULL DEFAULT '{}',
    due_at TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    completed_at TEXT
);
CREATE INDEX IF NOT EXISTS idx_memory_prospective_state ON memory_prospective(state, created_at);

-- The recall journal: what a recall composed and from which sources.
CREATE TABLE IF NOT EXISTS memory_recall_log (
    id TEXT PRIMARY KEY,
    scope TEXT NOT NULL DEFAULT 'workspace',
    query TEXT NOT NULL,
    -- The tiers the recall searched, as JSON.
    tiers TEXT NOT NULL DEFAULT '[]',
    -- The identifiers the recall returned, as JSON.
    hits TEXT NOT NULL DEFAULT '[]',
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);
CREATE INDEX IF NOT EXISTS idx_memory_recall_log_scope ON memory_recall_log(scope, created_at);

-- The consolidation journal: what moved between tiers.
CREATE TABLE IF NOT EXISTS memory_consolidation_log (
    id TEXT PRIMARY KEY,
    scope TEXT NOT NULL DEFAULT 'workspace',
    from_tier TEXT NOT NULL,
    to_tier TEXT NOT NULL,
    moved INTEGER NOT NULL DEFAULT 0,
    detail TEXT NOT NULL DEFAULT '{}',
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);
CREATE INDEX IF NOT EXISTS idx_memory_consolidation_log_scope
    ON memory_consolidation_log(scope, created_at);
