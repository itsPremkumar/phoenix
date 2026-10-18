-- Workforce: durable bot profiles, swarms, membership, message passing and audit.
--
-- Bots are operator-owned agent profiles (state: active|sleeping|suspended|archived). A swarm
-- binds a bounded set of bots to one goal's task DAG. Tasks may be assigned to a bot for
-- execution-time model/budget selection; the assignment never grants tools or permissions
-- beyond the host tool policy. Declared capabilities/toolsets/skills are advisory metadata,
-- not grants.
--
-- `kill_switch` is a single durable row (per-bot pause lives on `bots.paused_at`). Freezing
-- dispatch is recorded as a fleet event in `workforce_events` (entity_kind = 'fleet').

CREATE TABLE IF NOT EXISTS bots (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    display_name TEXT,
    role TEXT NOT NULL DEFAULT 'general',
    state TEXT NOT NULL DEFAULT 'active',
    model TEXT,
    soul TEXT,
    department TEXT NOT NULL DEFAULT 'engineering',
    capabilities TEXT NOT NULL DEFAULT '[]',
    toolsets TEXT NOT NULL DEFAULT '[]',
    skills TEXT NOT NULL DEFAULT '[]',
    budget TEXT,
    max_concurrency INTEGER NOT NULL DEFAULT 1,
    paused_reason TEXT,
    paused_at TEXT,
    last_heartbeat_at TEXT,
    heartbeat_task_id TEXT,
    heartbeat_details TEXT,
    version INTEGER NOT NULL DEFAULT 1,
    metadata TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT,
    archived_at TEXT
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_bots_name ON bots(name);
CREATE INDEX IF NOT EXISTS idx_bots_state ON bots(state);

CREATE TABLE IF NOT EXISTS kill_switch (
    id TEXT PRIMARY KEY CHECK (id = 'global'),
    active INTEGER NOT NULL DEFAULT 0,
    reason TEXT,
    changed_at TEXT
);

CREATE TABLE IF NOT EXISTS swarms (
    id TEXT PRIMARY KEY,
    goal_id TEXT NOT NULL REFERENCES goals(id),
    name TEXT,
    state TEXT NOT NULL DEFAULT 'planning',
    strategy TEXT NOT NULL DEFAULT 'goal_dag',
    max_concurrency INTEGER NOT NULL DEFAULT 1,
    budget TEXT,
    plan_summary TEXT,
    result TEXT,
    error TEXT,
    terminal_reason TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT,
    started_at TEXT,
    ended_at TEXT
);
CREATE INDEX IF NOT EXISTS idx_swarms_goal ON swarms(goal_id);
CREATE INDEX IF NOT EXISTS idx_swarms_state ON swarms(state);

CREATE TABLE IF NOT EXISTS swarm_members (
    swarm_id TEXT NOT NULL REFERENCES swarms(id) ON DELETE CASCADE,
    bot_id TEXT NOT NULL REFERENCES bots(id),
    role TEXT,
    state TEXT NOT NULL DEFAULT 'active',
    joined_at TEXT NOT NULL DEFAULT (datetime('now')),
    PRIMARY KEY (swarm_id, bot_id)
) WITHOUT ROWID;

CREATE TABLE IF NOT EXISTS workforce_events (
    id TEXT PRIMARY KEY,
    entity_kind TEXT NOT NULL,
    entity_id TEXT NOT NULL,
    seq INTEGER NOT NULL,
    kind TEXT NOT NULL,
    from_state TEXT,
    to_state TEXT,
    actor TEXT,
    message TEXT,
    payload TEXT NOT NULL DEFAULT '{}',
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_workforce_events_seq
    ON workforce_events(entity_kind, entity_id, seq);

CREATE TABLE IF NOT EXISTS agent_messages (
    id TEXT PRIMARY KEY,
    swarm_id TEXT REFERENCES swarms(id),
    topic TEXT,
    from_bot TEXT NOT NULL,
    to_bot TEXT,
    kind TEXT NOT NULL DEFAULT 'note',
    content TEXT NOT NULL,
    payload TEXT NOT NULL DEFAULT '{}',
    correlation_id TEXT,
    status TEXT NOT NULL DEFAULT 'unread',
    read_at TEXT,
    acked_at TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);
CREATE INDEX IF NOT EXISTS idx_agent_messages_swarm ON agent_messages(swarm_id, created_at);
CREATE INDEX IF NOT EXISTS idx_agent_messages_recipient ON agent_messages(to_bot, created_at);

ALTER TABLE tasks ADD COLUMN assigned_bot TEXT;
CREATE INDEX IF NOT EXISTS idx_tasks_assigned_bot ON tasks(assigned_bot);
