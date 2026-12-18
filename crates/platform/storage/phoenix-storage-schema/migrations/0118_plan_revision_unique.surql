-- Phoenix schema migration: 0118_plan_revision_unique.surql
-- One revision number per (owner, goal), and a per-goal apply guard.
--
-- plan_revision.revision_no is allocated as max+1, so two concurrent
-- proposals could previously persist the same number. The UNIQUE index makes
-- the loser fail instead, and the repository retries with the number the
-- winner made visible. The non-unique index on the same fields is dropped
-- because the unique index serves every query it served.
--
-- plan_revision_guard gives apply_revision one record per goal to upsert
-- inside its transaction: two concurrent applies then write the same record
-- and SurrealDB aborts one of them, so a goal can never keep two applied
-- revisions (the same pattern as artifact_lineage_guard).
--
-- Append-only: this file is never edited after release. The index build fails
-- closed if legacy rows already contain a duplicate (owner, goal,
-- revision_no); an operator resolves those rows before booting this version
-- rather than the migration silently renumbering plan history.
-- @phoenix-statement

    REMOVE INDEX IF EXISTS plan_revision_goal ON plan_revision;
    DEFINE INDEX IF NOT EXISTS plan_revision_goal_unique ON TABLE plan_revision FIELDS owner_id, goal_id, revision_no UNIQUE;
    DEFINE TABLE IF NOT EXISTS plan_revision_guard SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE plan_revision_guard TYPE string;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE plan_revision_guard TYPE datetime;
