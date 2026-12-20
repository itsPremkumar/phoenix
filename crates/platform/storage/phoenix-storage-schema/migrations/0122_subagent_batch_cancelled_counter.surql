-- Phoenix schema migration: 0122_subagent_batch_cancelled_counter.surql
-- Adds the `cancelled` aggregate to subagent_batch. A cancelled task settles
-- neither as a completion nor as a failure, so without this counter
-- completed + failed stayed below task_count for a batch that ended with
-- cancellations (the documented LIF4-5 residual). DEFAULT 0 keeps every new
-- row valid; the UPDATE fills rows written before the field existed, so a
-- read never decodes NONE into the count. Both statements are idempotent.
-- @phoenix-statement

    DEFINE FIELD IF NOT EXISTS cancelled ON subagent_batch TYPE int DEFAULT 0 ASSERT $value >= 0;
    UPDATE subagent_batch SET cancelled = 0 WHERE cancelled = NONE;
