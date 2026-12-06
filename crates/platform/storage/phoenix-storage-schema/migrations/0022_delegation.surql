-- Phoenix schema migration: 0022_delegation.surql (source: DELEGATION_SCHEMA)
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS delegation_route SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE delegation_route TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE delegation_route TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE delegation_route TYPE string;
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE delegation_route TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS child_run_id ON TABLE delegation_route TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS backend ON TABLE delegation_route TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS label ON TABLE delegation_route TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS provider ON TABLE delegation_route TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS model ON TABLE delegation_route TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS reasoning_effort ON TABLE delegation_route TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS service_tier ON TABLE delegation_route TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS fallback_providers ON TABLE delegation_route TYPE option<array<string>>;
    DEFINE FIELD IF NOT EXISTS task ON TABLE delegation_route TYPE string;
    DEFINE FIELD IF NOT EXISTS status ON TABLE delegation_route TYPE string;
    DEFINE FIELD IF NOT EXISTS error ON TABLE delegation_route TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS duration_ms ON TABLE delegation_route TYPE option<int>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE delegation_route TYPE datetime;
    DEFINE INDEX IF NOT EXISTS delegation_route_owner_run ON TABLE delegation_route FIELDS owner_id, run_id;
