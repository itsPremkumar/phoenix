-- The unified typed agent-memory store.
--
-- Phoenix keeps exactly one record table for agent memory: `memory_items`. The cognitive
-- tiers added in migration 0017 stay as the structured *projections* of the five tiers
-- that need extra structure; everything else is expressed by the `kind` column plus the
-- typed-record columns added below. One table, one id space, one lifecycle.
--
-- The columns added here are what a full agent-memory system needs and the flat note
-- store did not have:
--
--   memory_key     a stable key inside the scope, so a keyed memory (a working slot, a
--                  preference, a per-project fact) can be updated in place.
--   provenance     the chain of sources that produced the record, as JSON.
--   state          active | superseded | refuted | expired | deleted.
--   importance     how much the record matters, independent of how relevant it is now.
--   uncertainty    how unsure the system is about the record, in [0, 1].
--   valid_from     when the record started being true.
--   valid_to       when the record stopped being true.
--   observed_at    when the system learned the record.
--   accessed_at    the last time the record was retrieved.
--   access_count   how often the record has been retrieved.
--   embedding*     the vector used by the semantic half of hybrid retrieval.
--
-- The remaining tables are the things that genuinely are not a record:
--
--   memory_fts         the full-text half of hybrid retrieval (FTS5, bm25 ranking).
--   memory_relations   the knowledge graph: typed edges between records.
--   memory_preferences user preferences, with an explicit sensitivity and consent column.
--   memory_summaries   compressed context for a conversation, task or project.
--   memory_conflicts   detected contradictions between records, awaiting resolution.
--   memory_lifecycle   the per-kind retention policy.

ALTER TABLE memory_items ADD COLUMN memory_key TEXT;
ALTER TABLE memory_items ADD COLUMN provenance TEXT NOT NULL DEFAULT '{}';
ALTER TABLE memory_items ADD COLUMN state TEXT NOT NULL DEFAULT 'active';
ALTER TABLE memory_items ADD COLUMN importance REAL NOT NULL DEFAULT 0.5;
ALTER TABLE memory_items ADD COLUMN uncertainty REAL NOT NULL DEFAULT 0.5;
ALTER TABLE memory_items ADD COLUMN valid_from TEXT;
ALTER TABLE memory_items ADD COLUMN valid_to TEXT;
ALTER TABLE memory_items ADD COLUMN observed_at TEXT;
ALTER TABLE memory_items ADD COLUMN accessed_at TEXT;
ALTER TABLE memory_items ADD COLUMN access_count INTEGER NOT NULL DEFAULT 0;
ALTER TABLE memory_items ADD COLUMN embedding BLOB;
ALTER TABLE memory_items ADD COLUMN embedding_dim INTEGER;
ALTER TABLE memory_items ADD COLUMN embedding_model TEXT;

CREATE INDEX IF NOT EXISTS idx_memory_kind_scope ON memory_items(kind, scope, updated_at);
CREATE INDEX IF NOT EXISTS idx_memory_state ON memory_items(state, expires_at);
CREATE INDEX IF NOT EXISTS idx_memory_key ON memory_items(scope, memory_key);
CREATE INDEX IF NOT EXISTS idx_memory_agent ON memory_items(agent_id, updated_at);

-- The lexical half of hybrid retrieval. A standalone FTS5 table (not an external-content
-- table) keeps the index and the record table independent, so a failed write to one
-- cannot corrupt the other.
CREATE VIRTUAL TABLE IF NOT EXISTS memory_fts USING fts5(
    record_id UNINDEXED,
    body,
    tokenize = 'unicode61 remove_diacritics 2'
);

-- The knowledge graph. Edges are typed and weighted so a recall can walk from a fact to
-- the episodes that support it, or to the record that supersedes it.
CREATE TABLE IF NOT EXISTS memory_relations (
    id TEXT PRIMARY KEY,
    from_id TEXT NOT NULL,
    to_id TEXT NOT NULL,
    relation TEXT NOT NULL,
    weight REAL NOT NULL DEFAULT 1.0,
    metadata TEXT NOT NULL DEFAULT '{}',
    created_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_memory_relations_from ON memory_relations(from_id);
CREATE INDEX IF NOT EXISTS idx_memory_relations_to ON memory_relations(to_id);
CREATE INDEX IF NOT EXISTS idx_memory_relations_pair ON memory_relations(from_id, to_id);

-- User preferences, with the privacy controls the specification asks for. `sensitivity`
-- decides what may leave the machine; `consent` decides whether the record may be used
-- at all.
CREATE TABLE IF NOT EXISTS memory_preferences (
    id TEXT PRIMARY KEY,
    scope TEXT NOT NULL DEFAULT 'workspace',
    subject TEXT NOT NULL,
    key TEXT NOT NULL,
    value TEXT NOT NULL,
    category TEXT NOT NULL DEFAULT 'general',
    sensitivity TEXT NOT NULL DEFAULT 'normal',
    consent TEXT NOT NULL DEFAULT 'granted',
    confidence REAL NOT NULL DEFAULT 0.5,
    source_kind TEXT,
    source_ref TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    expires_at TEXT
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_memory_preferences_key
    ON memory_preferences(scope, subject, key);
CREATE INDEX IF NOT EXISTS idx_memory_preferences_sensitivity
    ON memory_preferences(sensitivity, consent);

-- Compressed context. A summary stands in for a range of turns that are no longer kept
-- verbatim, and records which records it covers.
CREATE TABLE IF NOT EXISTS memory_summaries (
    id TEXT PRIMARY KEY,
    scope TEXT NOT NULL DEFAULT 'workspace',
    thread_id TEXT,
    kind TEXT NOT NULL DEFAULT 'conversation',
    content TEXT NOT NULL,
    covers_from TEXT,
    covers_to TEXT,
    message_count INTEGER NOT NULL DEFAULT 0,
    source_ids TEXT NOT NULL DEFAULT '[]',
    created_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_memory_summaries_scope ON memory_summaries(scope, created_at);
CREATE INDEX IF NOT EXISTS idx_memory_summaries_thread ON memory_summaries(thread_id);

-- Detected contradictions. A conflict is never resolved automatically: the operator
-- decides which record survives.
CREATE TABLE IF NOT EXISTS memory_conflicts (
    id TEXT PRIMARY KEY,
    scope TEXT NOT NULL DEFAULT 'workspace',
    subject TEXT NOT NULL,
    predicate TEXT,
    record_a TEXT NOT NULL,
    record_b TEXT NOT NULL,
    detail TEXT NOT NULL DEFAULT '{}',
    status TEXT NOT NULL DEFAULT 'open',
    resolution TEXT,
    created_at TEXT NOT NULL,
    resolved_at TEXT
);

CREATE INDEX IF NOT EXISTS idx_memory_conflicts_scope ON memory_conflicts(scope, status);
CREATE INDEX IF NOT EXISTS idx_memory_conflicts_pair ON memory_conflicts(record_a, record_b);

-- The per-kind retention policy. `retention_days = 0` means "keep until revoked".
CREATE TABLE IF NOT EXISTS memory_lifecycle (
    kind TEXT PRIMARY KEY,
    retention_days INTEGER NOT NULL DEFAULT 0,
    max_items INTEGER NOT NULL DEFAULT 0,
    decay REAL NOT NULL DEFAULT 0.0,
    updated_at TEXT NOT NULL
);
