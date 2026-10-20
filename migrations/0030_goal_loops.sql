-- The persistent goal loop.
--
-- A goal stays active across turns. After each turn an auxiliary-model judge decides
-- whether the goal is satisfied; if it is not, the agent continues with another turn.
--
-- The loop is bounded by `max_turns`, and the judge is *fail-open*: a judge that cannot
-- be reached, or whose answer cannot be parsed, continues the loop rather than ending it.
-- A goal loop that stopped on a broken judge would look exactly like a goal that was
-- satisfied, and the difference matters.

CREATE TABLE IF NOT EXISTS goal_loops (
    id TEXT PRIMARY KEY,
    thread_id TEXT NOT NULL,
    objective TEXT NOT NULL,
    -- The acceptance criteria, as a JSON array of strings.
    acceptance TEXT NOT NULL,
    -- active | satisfied | failed | exhausted
    state TEXT NOT NULL DEFAULT 'active',
    -- How many turns the loop may take.
    max_turns INTEGER NOT NULL,
    -- How many turns it has taken.
    turns_used INTEGER NOT NULL DEFAULT 0,
    -- The judge's verdict on the last turn: done | continue | failed.
    last_verdict TEXT,
    -- Why the judge decided that.
    last_reason TEXT,
    -- The owner's id.
    owner_id TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS goal_loops_thread
    ON goal_loops (thread_id, state);

CREATE TABLE IF NOT EXISTS goal_loop_turns (
    id TEXT PRIMARY KEY,
    goal_loop_id TEXT NOT NULL,
    -- The turn's number, starting at 1.
    turn INTEGER NOT NULL,
    -- The run that executed the turn.
    run_id TEXT,
    -- done | continue | failed | error
    verdict TEXT NOT NULL,
    -- Why the judge decided that.
    reason TEXT,
    -- The judge's raw answer.
    raw_verdict TEXT,
    created_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS goal_loop_turns_loop
    ON goal_loop_turns (goal_loop_id, turn);
