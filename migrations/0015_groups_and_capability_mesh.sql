-- Groups: the multi-agent organisation tree.
--
-- A group is a durable chat organisation. It has a parent (so groups form a tree), a roster of
-- member bots, a message transcript with reactions and read receipts, presence, activity,
-- resource claims, routing rules, links to sibling groups and group-scoped goals.
--
-- Groups are separate from swarms: a swarm binds bots to one goal's task DAG, while a group
-- binds bots to each other for conversation and coordination. A bot may be in both.
--
-- Ownership follows the user-owned resource rule: `owner_id` holds a `users.id`, and rows that
-- predate identity are marked `__legacy__` until the first owner claims them.

CREATE TABLE IF NOT EXISTS groups (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    parent_id TEXT REFERENCES groups(id),
    project_id TEXT,
    description TEXT,
    -- active | paused | archived
    state TEXT NOT NULL DEFAULT 'active',
    -- The routing policy applied to this group, as JSON.
    policy TEXT NOT NULL DEFAULT '{}',
    owner_id TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT,
    archived_at TEXT
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_groups_name ON groups(name);
CREATE INDEX IF NOT EXISTS idx_groups_parent ON groups(parent_id);
CREATE INDEX IF NOT EXISTS idx_groups_owner ON groups(owner_id, created_at);

CREATE TABLE IF NOT EXISTS group_members (
    group_id TEXT NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
    bot_name TEXT NOT NULL,
    role TEXT,
    -- active | excluded
    state TEXT NOT NULL DEFAULT 'active',
    joined_at TEXT NOT NULL DEFAULT (datetime('now')),
    PRIMARY KEY (group_id, bot_name)
) WITHOUT ROWID;

CREATE TABLE IF NOT EXISTS group_messages (
    id TEXT PRIMARY KEY,
    group_id TEXT NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
    from_bot TEXT NOT NULL,
    to_bot TEXT,
    -- note | question | answer | handoff | report | decision
    kind TEXT NOT NULL DEFAULT 'note',
    content TEXT NOT NULL,
    payload TEXT NOT NULL DEFAULT '{}',
    correlation_id TEXT,
    -- The message this one replies to, for a threaded transcript.
    reply_to TEXT REFERENCES group_messages(id),
    -- unread | read | acked
    status TEXT NOT NULL DEFAULT 'unread',
    pinned INTEGER NOT NULL DEFAULT 0,
    read_at TEXT,
    acked_at TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);
CREATE INDEX IF NOT EXISTS idx_group_messages_group ON group_messages(group_id, created_at);
CREATE INDEX IF NOT EXISTS idx_group_messages_recipient ON group_messages(to_bot, created_at);

CREATE TABLE IF NOT EXISTS group_message_reactions (
    message_id TEXT NOT NULL REFERENCES group_messages(id) ON DELETE CASCADE,
    bot_name TEXT NOT NULL,
    reaction TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    PRIMARY KEY (message_id, bot_name, reaction)
) WITHOUT ROWID;

CREATE TABLE IF NOT EXISTS group_message_reads (
    message_id TEXT NOT NULL REFERENCES group_messages(id) ON DELETE CASCADE,
    bot_name TEXT NOT NULL,
    read_at TEXT NOT NULL DEFAULT (datetime('now')),
    PRIMARY KEY (message_id, bot_name)
) WITHOUT ROWID;

CREATE TABLE IF NOT EXISTS group_presence (
    group_id TEXT NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
    bot_name TEXT NOT NULL,
    -- online | away | busy | offline
    status TEXT NOT NULL DEFAULT 'offline',
    note TEXT,
    last_seen_at TEXT NOT NULL DEFAULT (datetime('now')),
    PRIMARY KEY (group_id, bot_name)
) WITHOUT ROWID;

CREATE TABLE IF NOT EXISTS group_activity (
    id TEXT PRIMARY KEY,
    group_id TEXT NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
    bot_name TEXT NOT NULL,
    kind TEXT NOT NULL,
    message TEXT,
    payload TEXT NOT NULL DEFAULT '{}',
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);
CREATE INDEX IF NOT EXISTS idx_group_activity_group ON group_activity(group_id, created_at);

CREATE TABLE IF NOT EXISTS group_claims (
    id TEXT PRIMARY KEY,
    group_id TEXT NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
    bot_name TEXT NOT NULL,
    resource TEXT NOT NULL,
    detail TEXT,
    -- held | released
    state TEXT NOT NULL DEFAULT 'held',
    claimed_at TEXT NOT NULL DEFAULT (datetime('now')),
    released_at TEXT
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_group_claims_resource
    ON group_claims(group_id, resource);
CREATE INDEX IF NOT EXISTS idx_group_claims_bot ON group_claims(bot_name, state);

CREATE TABLE IF NOT EXISTS group_rules (
    id TEXT PRIMARY KEY,
    group_id TEXT NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
    kind TEXT NOT NULL,
    pattern TEXT NOT NULL,
    action TEXT NOT NULL,
    enabled INTEGER NOT NULL DEFAULT 1,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);
CREATE INDEX IF NOT EXISTS idx_group_rules_group ON group_rules(group_id, created_at);

CREATE TABLE IF NOT EXISTS group_links (
    id TEXT PRIMARY KEY,
    group_id TEXT NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
    target_group_id TEXT NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
    kind TEXT NOT NULL DEFAULT 'peer',
    position INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_group_links_pair ON group_links(group_id, target_group_id);

CREATE TABLE IF NOT EXISTS group_goals (
    id TEXT PRIMARY KEY,
    group_id TEXT NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
    title TEXT NOT NULL,
    description TEXT,
    -- draft | active | completed | cancelled
    state TEXT NOT NULL DEFAULT 'draft',
    owner_bot TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT
);
CREATE INDEX IF NOT EXISTS idx_group_goals_group ON group_goals(group_id, created_at);

CREATE TABLE IF NOT EXISTS group_events (
    id TEXT PRIMARY KEY,
    group_id TEXT NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
    seq INTEGER NOT NULL,
    kind TEXT NOT NULL,
    actor TEXT,
    message TEXT,
    payload TEXT NOT NULL DEFAULT '{}',
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_group_events_seq ON group_events(group_id, seq);

-- The capability mesh: which capability each bot has, how it was calibrated, and whether it
-- drifted. Capabilities are declared, never granted: a declared capability may only narrow the
-- host's permissions.
CREATE TABLE IF NOT EXISTS capability_profiles (
    bot_name TEXT PRIMARY KEY,
    capabilities TEXT NOT NULL DEFAULT '[]',
    -- The measured fitness of each capability, as JSON.
    calibration TEXT NOT NULL DEFAULT '{}',
    version INTEGER NOT NULL DEFAULT 1,
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS capability_records (
    id TEXT PRIMARY KEY,
    bot_name TEXT NOT NULL,
    capability TEXT NOT NULL,
    -- observed | assigned | shadowed | retired
    status TEXT NOT NULL DEFAULT 'observed',
    score REAL NOT NULL DEFAULT 0.0,
    samples INTEGER NOT NULL DEFAULT 0,
    detail TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT
);
CREATE INDEX IF NOT EXISTS idx_capability_records_bot ON capability_records(bot_name, capability);
-- One record per bot and capability, so a record can be upserted.
CREATE UNIQUE INDEX IF NOT EXISTS idx_capability_records_pair
    ON capability_records(bot_name, capability);

CREATE TABLE IF NOT EXISTS capability_compositions (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    members TEXT NOT NULL DEFAULT '[]',
    -- The routing hint the composition advertises.
    intent TEXT,
    state TEXT NOT NULL DEFAULT 'active',
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_capability_compositions_name ON capability_compositions(name);
