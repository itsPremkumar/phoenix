-- The goal-driven autopilot's durable runtime state.
--
-- One row per enrolled goal. The row is the engine's bookkeeping — which goals
-- it drives, which pipeline stage each is in, and how much of its bounded
-- repair budget has been spent — not a source of truth about the goal itself:
-- goals, tasks and their states stay in their own tables. This follows the
-- workforce exception family (swarms, bots, kill switch), which the engine
-- drives through the same Store.
CREATE TABLE IF NOT EXISTS autopilot_goals (
    goal_id TEXT PRIMARY KEY,
    owner_id TEXT NOT NULL DEFAULT 'local',
    mode TEXT NOT NULL DEFAULT 'supervised',
    stage TEXT NOT NULL DEFAULT 'enrolled',
    recon_notes TEXT,
    attempts INTEGER NOT NULL DEFAULT 0,
    replans INTEGER NOT NULL DEFAULT 0,
    last_event TEXT,
    last_error TEXT,
    enrolled_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_autopilot_goals_stage ON autopilot_goals(stage);
