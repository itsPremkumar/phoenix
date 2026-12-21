-- Phoenix schema migration: 0123_run_lease.surql
-- Marks the process that is executing an in-flight run so the supervisor's
-- periodic recovery pass never settles a run whose executor is still alive.
-- Mirrors the task lease (0004_core.surql): the executor claims the lease,
-- renews it while running, and recovery may only settle a run whose lease is
-- absent or expired. Both fields are optional so every existing run row and
-- every run written by an older binary stays valid.
-- @phoenix-statement

    DEFINE FIELD IF NOT EXISTS lease_owner ON TABLE run TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS lease_expires ON TABLE run TYPE option<datetime>;
    DEFINE INDEX IF NOT EXISTS idx_run_lease_expires ON TABLE run FIELDS lease_expires;
