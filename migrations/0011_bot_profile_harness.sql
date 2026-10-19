-- Version and review bot prompt changes without making permissions or tool policy editable.
CREATE TABLE IF NOT EXISTS bot_profile_revisions (
    bot_id TEXT NOT NULL REFERENCES bots(id) ON DELETE CASCADE,
    revision INTEGER NOT NULL CHECK (revision > 0),
    soul TEXT,
    source TEXT NOT NULL,
    author TEXT NOT NULL,
    note TEXT,
    created_at TEXT NOT NULL,
    PRIMARY KEY (bot_id, revision)
) WITHOUT ROWID;

-- Existing profiles receive a baseline snapshot before any later edit is recorded.
INSERT OR IGNORE INTO bot_profile_revisions(bot_id, revision, soul, source, author, note, created_at)
SELECT id, 1, soul, 'migration', 'system', 'Baseline snapshot imported from existing bot profile', COALESCE(updated_at, created_at)
FROM bots;

CREATE TABLE IF NOT EXISTS bot_profile_proposals (
    id TEXT PRIMARY KEY,
    bot_id TEXT NOT NULL REFERENCES bots(id) ON DELETE CASCADE,
    base_version INTEGER NOT NULL CHECK (base_version > 0),
    proposed_soul TEXT,
    rationale TEXT NOT NULL,
    evidence TEXT,
    proposer TEXT NOT NULL,
    state TEXT NOT NULL DEFAULT 'pending' CHECK (state IN ('pending', 'approved', 'rejected', 'superseded')),
    reviewer TEXT,
    review_note TEXT,
    created_at TEXT NOT NULL,
    reviewed_at TEXT
);
CREATE INDEX IF NOT EXISTS idx_bot_profile_proposals_bot_state
    ON bot_profile_proposals(bot_id, state, created_at);
