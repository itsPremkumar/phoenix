-- Nested groups: a group may be visible in many places, and the authority stays with one.
--
-- A parent link is either `visibility` (the group is seen here) or `authority` (the
-- parent decides what happens to the group). A group has at most one authority parent:
-- two would mean two answers to the same question.

CREATE TABLE IF NOT EXISTS group_parents (
    group_id TEXT NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
    parent_id TEXT NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
    -- visibility | authority
    kind TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    PRIMARY KEY (group_id, parent_id, kind)
);

CREATE INDEX IF NOT EXISTS idx_group_parents_group
    ON group_parents(group_id, kind);

CREATE INDEX IF NOT EXISTS idx_group_parents_parent
    ON group_parents(parent_id, kind);

-- The relay of a group message: where it went, where it came from, and how many hops
-- it has made. The hop count is what the relay guard reads.
CREATE TABLE IF NOT EXISTS group_relays (
    id TEXT PRIMARY KEY,
    message_id TEXT NOT NULL REFERENCES group_messages(id) ON DELETE CASCADE,
    from_group_id TEXT NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
    to_group_id TEXT NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
    -- The group the message was relayed from onwards, when this is not the first hop.
    forwarded_from TEXT,
    hops INTEGER NOT NULL DEFAULT 1,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_group_relays_message
    ON group_relays(message_id, created_at);

CREATE INDEX IF NOT EXISTS idx_group_relays_to_group
    ON group_relays(to_group_id, created_at);
