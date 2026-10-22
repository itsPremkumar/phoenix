-- Versioned skill content and proposals. Approved content is activated by adding an immutable
-- revision; a bot proposal never changes the active skill by itself.
CREATE TABLE IF NOT EXISTS skill_revisions (
    name TEXT NOT NULL,
    revision INTEGER NOT NULL CHECK (revision > 0),
    description TEXT NOT NULL,
    instructions TEXT NOT NULL,
    source TEXT NOT NULL,
    author TEXT NOT NULL,
    note TEXT,
    created_at TEXT NOT NULL,
    PRIMARY KEY (name, revision)
) WITHOUT ROWID;

CREATE TABLE IF NOT EXISTS skill_proposals (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    base_revision INTEGER NOT NULL CHECK (base_revision >= 0),
    description TEXT NOT NULL,
    instructions TEXT NOT NULL,
    rationale TEXT NOT NULL,
    evidence TEXT,
    proposer TEXT NOT NULL,
    state TEXT NOT NULL DEFAULT 'pending' CHECK (state IN ('pending', 'approved', 'rejected', 'superseded')),
    reviewer TEXT,
    review_note TEXT,
    created_at TEXT NOT NULL,
    reviewed_at TEXT
);
CREATE INDEX IF NOT EXISTS idx_skill_proposals_state ON skill_proposals(state, created_at);
CREATE INDEX IF NOT EXISTS idx_skill_proposals_name_state ON skill_proposals(name, state, created_at);
