-- The workspace directive surface: the brain files and the changes proposed to them.
--
-- A brain file is a markdown document on disk. The `brain_files` table records what
-- Phoenix knows about it — its role, its ownership line and its digest — so the HTTP API
-- and the CLI can report the same view the agent sees.
--
-- `brain_proposals` is the review queue for changes to a directive file. A proposal is
-- never applied without an explicit decision: Phoenix's governance model keeps the
-- approval gate that the self-evolution subsystem already enforces for skills.
CREATE TABLE IF NOT EXISTS brain_files (
    id TEXT PRIMARY KEY,
    -- The file name, for example `AGENTS.md`.
    name TEXT NOT NULL,
    -- `core` (loaded on every turn) or `contextual` (loaded on demand).
    role TEXT NOT NULL,
    -- The `> **Owns:**` declaration.
    owns TEXT,
    -- The SHA-256 of the contents at the time the row was written.
    digest TEXT NOT NULL,
    bytes INTEGER NOT NULL DEFAULT 0,
    -- The last backup taken before a write.
    last_backup_path TEXT,
    updated_at TEXT NOT NULL
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_brain_files_name ON brain_files(name);

CREATE TABLE IF NOT EXISTS brain_proposals (
    id TEXT PRIMARY KEY,
    owner_id TEXT,
    -- `brain_file`, `skill`, `command` or `tool`.
    target_kind TEXT NOT NULL,
    target_name TEXT NOT NULL,
    -- The proposed contents, for a brain-file proposal.
    content TEXT,
    -- The proposed change, for a skill, command or tool proposal.
    diff TEXT,
    rationale TEXT NOT NULL,
    -- The feedback evidence the proposal is based on, as a JSON array of event ids.
    evidence_refs TEXT NOT NULL DEFAULT '[]',
    -- How strongly the evidence supports the change, between 0 and 1.
    confidence REAL NOT NULL DEFAULT 0,
    -- pending, approved, rejected or applied.
    status TEXT NOT NULL DEFAULT 'pending',
    created_at TEXT NOT NULL,
    decided_at TEXT,
    decided_by TEXT
);

CREATE INDEX IF NOT EXISTS idx_brain_proposals_status ON brain_proposals(status, created_at);
