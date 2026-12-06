-- Phoenix schema migration: 0023_facade_operations.surql
-- Tables for facade operations that were previously unavailable() placeholders.
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS brain_file SCHEMALESS PERMISSIONS FULL;
    DEFINE INDEX IF NOT EXISTS brain_file_owner_name ON TABLE brain_file FIELDS owner_id, name;
    DEFINE TABLE IF NOT EXISTS brain_proposal SCHEMALESS PERMISSIONS FULL;
    DEFINE INDEX IF NOT EXISTS brain_proposal_owner_status ON TABLE brain_proposal FIELDS owner_id, status;
    DEFINE TABLE IF NOT EXISTS recipe_runs SCHEMALESS PERMISSIONS FULL;
    DEFINE INDEX IF NOT EXISTS recipe_runs_owner ON TABLE recipe_runs FIELDS owner_id;
    DEFINE INDEX IF NOT EXISTS recipe_runs_owner_state ON TABLE recipe_runs FIELDS owner_id, state;
