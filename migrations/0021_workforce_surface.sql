-- The remaining workforce surface: bot routines, bot model configuration, swarm incidents and
-- the subagent control plane.
--
-- A routine is a demonstrated procedure a bot follows. A model configuration is the operator's
-- override of the model a bot uses, with the parameters it runs under. A swarm incident records
-- something that went wrong during an execution. A managed subagent is a subagent an operator
-- has adopted, with the checkpoints and heartbeats that keep it alive.

CREATE TABLE IF NOT EXISTS bot_routines (
    id TEXT PRIMARY KEY,
    bot_name TEXT NOT NULL,
    name TEXT NOT NULL,
    -- The steps of the routine, as JSON.
    steps TEXT NOT NULL DEFAULT '[]',
    -- The trigger that runs the routine, as JSON.
    trigger TEXT NOT NULL DEFAULT '{}',
    state TEXT NOT NULL DEFAULT 'active',
    -- How many times the routine has run.
    runs INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_bot_routines_name ON bot_routines(bot_name, name);

CREATE TABLE IF NOT EXISTS bot_model_configs (
    bot_name TEXT PRIMARY KEY,
    -- The model override.
    model TEXT NOT NULL,
    -- The provider override.
    provider TEXT,
    -- The parameters the model runs under, as JSON.
    params TEXT NOT NULL DEFAULT '{}',
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS swarm_incidents (
    id TEXT PRIMARY KEY,
    swarm_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    message TEXT NOT NULL,
    detail TEXT NOT NULL DEFAULT '{}',
    -- open | resolved
    state TEXT NOT NULL DEFAULT 'open',
    resolution TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    resolved_at TEXT
);
CREATE INDEX IF NOT EXISTS idx_swarm_incidents_swarm ON swarm_incidents(swarm_id, state);

CREATE TABLE IF NOT EXISTS managed_subagents (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    -- The specialist role the subagent plays.
    role TEXT NOT NULL DEFAULT 'general',
    -- The bot profile the subagent runs as.
    bot_name TEXT,
    -- The parent run that spawned it.
    parent_run_id TEXT,
    -- active | paused | completed | cancelled | failed
    state TEXT NOT NULL DEFAULT 'active',
    -- The last checkpoint the subagent recorded, as JSON.
    checkpoint TEXT NOT NULL DEFAULT '{}',
    -- The subagent's result, as JSON.
    result TEXT NOT NULL DEFAULT '{}',
    last_heartbeat_at TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_managed_subagents_name ON managed_subagents(name);
CREATE INDEX IF NOT EXISTS idx_managed_subagents_parent ON managed_subagents(parent_run_id, state);
