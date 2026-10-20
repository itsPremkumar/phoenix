-- Scheduled jobs.
--
-- The at-most-once guarantee has two parts:
--
-- 1. The `next_run_at` advance and the occurrence stamp happen in the SAME write, before
--    the job is dispatched. A crash after the dispatch but before the advance would
--    otherwise fire the job twice.
-- 2. The `(job_id, scheduled_instant)` uniqueness constraint on `scheduled_runs` is the
--    backstop. Even if the scheduler ticks twice for the same occurrence, the second
--    insert fails and the job does not run again.

CREATE TABLE IF NOT EXISTS scheduled_jobs (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    prompt TEXT NOT NULL,
    -- The schedule as the operator wrote it.
    schedule TEXT NOT NULL,
    -- The parsed schedule kind: every | cron | once.
    schedule_kind TEXT NOT NULL,
    -- The interval in seconds, for an `every` schedule.
    schedule_interval_seconds INTEGER,
    -- The fixed instant, for a `once` schedule.
    schedule_instant TEXT,
    -- The cron fields, JSON encoded.
    schedule_cron TEXT,
    -- When the job next fires.
    next_run_at TEXT NOT NULL,
    -- When it last fired.
    last_run_at TEXT,
    -- The outcome of the last run.
    last_status TEXT,
    -- active | paused | completed | failed
    state TEXT NOT NULL DEFAULT 'active',
    -- The model and provider to use, when the job overrides the defaults.
    model TEXT,
    provider TEXT,
    -- The working directory the job runs in.
    workdir TEXT,
    -- The id of another job whose last output is chained into this job's prompt.
    context_from TEXT,
    -- The owner of the job.
    owner_id TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS scheduled_jobs_next_run
    ON scheduled_jobs (state, next_run_at);

CREATE TABLE IF NOT EXISTS scheduled_runs (
    id TEXT PRIMARY KEY,
    job_id TEXT NOT NULL,
    -- The exact instant the job fired for. The uniqueness constraint on
    -- (job_id, scheduled_instant) is what makes a job fire at most once per occurrence.
    scheduled_instant TEXT NOT NULL,
    started_at TEXT NOT NULL,
    finished_at TEXT,
    -- running | completed | failed | skipped
    status TEXT NOT NULL,
    -- The run id of the agent run that executed the job.
    run_id TEXT,
    -- A bounded note about the outcome.
    detail TEXT,
    UNIQUE (job_id, scheduled_instant)
);

CREATE INDEX IF NOT EXISTS scheduled_runs_job
    ON scheduled_runs (job_id, started_at DESC);
