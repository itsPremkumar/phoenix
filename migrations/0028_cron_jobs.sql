-- The wall-clock scheduler: the jobs Phoenix runs without an operator present.
--
-- A job names a schedule, a prompt, and where the result goes. The scheduler evaluates the
-- schedule, creates a thread, and runs the prompt through the same agent loop an operator
-- would drive. There is no privileged path: a scheduled job has exactly the tools and the
-- budget an interactive turn has.
--
-- `next_run_at` is written before the job is dispatched, so a crash mid-run cannot make
-- the job fire twice. A row whose `next_run_at` is far in the past is a row whose
-- scheduler died; `phoenix doctor --fix` repairs it.
CREATE TABLE IF NOT EXISTS cron_jobs (
    id TEXT PRIMARY KEY,
    -- The owning principal, when the installation has identity enabled.
    owner_id TEXT,
    name TEXT NOT NULL,
    -- The five-field cron expression: `minute hour day-of-month month day-of-week`.
    expression TEXT NOT NULL,
    -- The IANA timezone the expression is evaluated in.
    timezone TEXT NOT NULL DEFAULT 'UTC',
    -- The prompt the scheduled run sends to the agent.
    prompt TEXT NOT NULL,
    -- `new` creates a thread per run; `reuse` reuses the bound thread.
    session_mode TEXT NOT NULL DEFAULT 'new',
    -- The thread a `reuse` job writes into.
    thread_id TEXT,
    -- The model this job uses, overriding the session default.
    model_id TEXT,
    -- Where the result is delivered, as `channel:target`. Null keeps it in Phoenix.
    deliver_to TEXT,
    enabled INTEGER NOT NULL DEFAULT 1,
    -- The next fire time, in UTC.
    next_run_at TEXT,
    last_run_at TEXT,
    -- The outcome of the last run: ok, error or skipped.
    last_status TEXT,
    last_error TEXT,
    run_count INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_cron_jobs_due ON cron_jobs(enabled, next_run_at);
CREATE INDEX IF NOT EXISTS idx_cron_jobs_owner ON cron_jobs(owner_id);

-- One row per scheduled run.
CREATE TABLE IF NOT EXISTS cron_job_runs (
    id TEXT PRIMARY KEY,
    job_id TEXT NOT NULL,
    thread_id TEXT,
    run_id TEXT,
    -- started, completed, failed or skipped.
    status TEXT NOT NULL,
    error TEXT,
    started_at TEXT NOT NULL,
    ended_at TEXT
);

CREATE INDEX IF NOT EXISTS idx_cron_job_runs_job ON cron_job_runs(job_id, started_at);
