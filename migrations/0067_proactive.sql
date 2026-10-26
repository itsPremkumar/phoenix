-- The proactive agent's tables.
--
-- proactive_items is the durable card the engine writes and the user answers;
-- proactive_feedback records every decision so the sensitivity model can learn
-- from it; proactive_watches holds the standing conditions; proactive_state is
-- the engine's key/value scratchpad — the dedup ledger, the daily counters, the
-- learned sensitivity and the harvest cursor all live there as JSON, because
-- none of them are worth a schema of their own and all of them must survive a
-- restart.

CREATE TABLE IF NOT EXISTS proactive_items (
    id TEXT PRIMARY KEY,
    owner_id TEXT,
    kind TEXT NOT NULL,
    severity TEXT NOT NULL,
    tier TEXT NOT NULL DEFAULT 'safe',
    signature TEXT NOT NULL,
    title TEXT NOT NULL,
    body TEXT NOT NULL DEFAULT '',
    rationale TEXT NOT NULL DEFAULT '',
    judged_by TEXT NOT NULL DEFAULT 'policy',
    proposals_json TEXT NOT NULL DEFAULT '[]',
    status TEXT NOT NULL DEFAULT 'pending',
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    decided_at TEXT,
    decided_by TEXT,
    decision_note TEXT,
    snooze_until TEXT,
    expires_at TEXT
);
CREATE INDEX IF NOT EXISTS idx_proactive_items_status
    ON proactive_items(status, created_at);
CREATE INDEX IF NOT EXISTS idx_proactive_items_signature
    ON proactive_items(signature, created_at);

CREATE TABLE IF NOT EXISTS proactive_feedback (
    id TEXT PRIMARY KEY,
    item_id TEXT NOT NULL REFERENCES proactive_items(id),
    owner_id TEXT,
    decision TEXT NOT NULL,
    note TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);
CREATE INDEX IF NOT EXISTS idx_proactive_feedback_item
    ON proactive_feedback(item_id);

CREATE TABLE IF NOT EXISTS proactive_watches (
    id TEXT PRIMARY KEY,
    owner_id TEXT,
    name TEXT NOT NULL,
    metric TEXT NOT NULL,
    op TEXT NOT NULL,
    threshold REAL NOT NULL,
    cooldown_minutes INTEGER NOT NULL DEFAULT 60,
    severity TEXT NOT NULL DEFAULT 'notable',
    enabled INTEGER NOT NULL DEFAULT 1,
    description TEXT NOT NULL DEFAULT '',
    system INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    last_triggered_at TEXT
);

CREATE TABLE IF NOT EXISTS proactive_state (
    key TEXT PRIMARY KEY,
    value_json TEXT NOT NULL,
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);
