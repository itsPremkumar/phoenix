-- War rooms: a staged group deliberation with a quorum policy.
--
-- A war room runs several perspectives through one question. Each round adds a
-- contribution; the quorum policy decides when the deliberation has agreed.
CREATE TABLE IF NOT EXISTS war_rooms (
    id TEXT PRIMARY KEY,
    question TEXT NOT NULL,
    policy TEXT NOT NULL DEFAULT 'any',
    state TEXT NOT NULL DEFAULT 'open',
    rounds INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    closed_at TEXT
);

CREATE INDEX IF NOT EXISTS idx_war_rooms_state ON war_rooms(state, created_at);

CREATE TABLE IF NOT EXISTS war_room_contributions (
    id TEXT PRIMARY KEY,
    room_id TEXT NOT NULL,
    round INTEGER NOT NULL,
    author TEXT NOT NULL,
    stance TEXT NOT NULL,
    body TEXT NOT NULL,
    created_at TEXT NOT NULL,
    FOREIGN KEY (room_id) REFERENCES war_rooms(id)
);

CREATE INDEX IF NOT EXISTS idx_war_contributions_room ON war_room_contributions(room_id, round);
