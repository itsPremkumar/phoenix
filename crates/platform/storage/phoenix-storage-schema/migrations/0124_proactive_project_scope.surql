-- Phoenix schema migration: 0124_proactive_project_scope.surql
-- @phoenix-statement

DEFINE FIELD IF NOT EXISTS project_id ON TABLE proactive_candidate TYPE option<string>;
DEFINE INDEX IF NOT EXISTS proactive_candidate_owner_project ON TABLE proactive_candidate FIELDS owner_id, project_id, status;
