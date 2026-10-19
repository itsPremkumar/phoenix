-- The skills surface: tiers, proposals, usage, pins, revisions and the skill graph.
--
-- A skill is a directory containing a `SKILL.md`. The `skills` table (from the base migration)
-- records what is installed; these tables record how the installation is *curated*: which tier a
-- skill occupies, whether it may be loaded, the proposals that would change it, and how often it
-- is used.
--
-- Tiers, in order: observed -> candidate -> loadable -> graduated. A skill may also be
-- quarantined, which hides it from discovery without uninstalling it.

-- The base `skills` table records what is installed but has no human-readable description
-- column; the catalogue needs one.
ALTER TABLE skills ADD COLUMN description TEXT;

CREATE TABLE IF NOT EXISTS skill_tiers (
    skill_name TEXT PRIMARY KEY,
    -- observed | candidate | loadable | graduated | quarantined
    tier TEXT NOT NULL DEFAULT 'observed',
    -- Why the skill was placed in this tier.
    reason TEXT,
    promoted_at TEXT,
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS skill_proposals (
    id TEXT PRIMARY KEY,
    skill_name TEXT NOT NULL,
    -- evolve | distil | publish | retire
    kind TEXT NOT NULL DEFAULT 'evolve',
    title TEXT NOT NULL,
    -- The proposed body, or the proposal's payload for a non-body kind.
    body TEXT NOT NULL DEFAULT '',
    rationale TEXT NOT NULL DEFAULT '',
    -- The evidence that supports the proposal, as JSON.
    evidence TEXT NOT NULL DEFAULT '{}',
    state TEXT NOT NULL DEFAULT 'proposed',
    author TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    reviewed_at TEXT,
    reviewed_by TEXT,
    review_note TEXT
);
CREATE INDEX IF NOT EXISTS idx_skill_proposals_skill
    ON skill_proposals(skill_name, state, created_at);

CREATE TABLE IF NOT EXISTS skill_usage (
    skill_name TEXT PRIMARY KEY,
    count INTEGER NOT NULL DEFAULT 0,
    last_used_at TEXT,
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS skill_pins (
    skill_name TEXT PRIMARY KEY,
    pinned_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS skill_revisions (
    id TEXT PRIMARY KEY,
    skill_name TEXT NOT NULL,
    version INTEGER NOT NULL DEFAULT 1,
    -- The full skill body at this revision.
    body TEXT NOT NULL DEFAULT '',
    checksum TEXT,
    -- The source of the revision: install | edit | rollback | proposal.
    source TEXT NOT NULL DEFAULT 'edit',
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_skill_revisions_version
    ON skill_revisions(skill_name, version);

CREATE TABLE IF NOT EXISTS skill_graph (
    from_skill TEXT NOT NULL,
    to_skill TEXT NOT NULL,
    -- requires | complements | supersedes | conflicts
    relation TEXT NOT NULL DEFAULT 'requires',
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    PRIMARY KEY (from_skill, to_skill, relation)
) WITHOUT ROWID;

-- The curator journal: what the curator did and why.
CREATE TABLE IF NOT EXISTS skill_curator_log (
    id TEXT PRIMARY KEY,
    action TEXT NOT NULL,
    skill_name TEXT,
    detail TEXT NOT NULL DEFAULT '{}',
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);
CREATE INDEX IF NOT EXISTS idx_skill_curator_log_created
    ON skill_curator_log(created_at);
