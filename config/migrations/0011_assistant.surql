-- Phoenix schema migration: 0011_assistant.surql (source: ASSISTANT_SCHEMA)
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS assistant_compat SCHEMAFULL CHANGEFEED 90d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE assistant_compat TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE assistant_compat TYPE string;
    DEFINE FIELD IF NOT EXISTS id ON TABLE assistant_compat TYPE string;
    DEFINE FIELD IF NOT EXISTS bot_id ON TABLE assistant_compat TYPE string;
    DEFINE FIELD IF NOT EXISTS name ON TABLE assistant_compat TYPE string;
    DEFINE FIELD IF NOT EXISTS model ON TABLE assistant_compat TYPE string;
    DEFINE FIELD IF NOT EXISTS instructions ON TABLE assistant_compat TYPE string;
    DEFINE FIELD IF NOT EXISTS state ON TABLE assistant_compat TYPE string ASSERT $value IN ['active', 'deleted'];
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE assistant_compat TYPE string;
    DEFINE FIELD IF NOT EXISTS deleted_at ON TABLE assistant_compat TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS assistant_compat_record_id ON TABLE assistant_compat FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS assistant_compat_owner_id ON TABLE assistant_compat FIELDS owner_id, id UNIQUE;
    DEFINE INDEX IF NOT EXISTS assistant_compat_owner_state_created ON TABLE assistant_compat FIELDS owner_id, state, created_at;

    DEFINE TABLE IF NOT EXISTS assistant_thread SCHEMAFULL CHANGEFEED 90d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE assistant_thread TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE assistant_thread TYPE string;
    DEFINE FIELD IF NOT EXISTS compat_id ON TABLE assistant_thread TYPE string;
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE assistant_thread TYPE string;
    DEFINE FIELD IF NOT EXISTS assistant_id ON TABLE assistant_thread TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE assistant_thread TYPE string;
    DEFINE INDEX IF NOT EXISTS assistant_thread_record_id ON TABLE assistant_thread FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS assistant_thread_owner_compat ON TABLE assistant_thread FIELDS owner_id, compat_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS assistant_thread_owner_thread ON TABLE assistant_thread FIELDS owner_id, thread_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS assistant_thread_owner_created ON TABLE assistant_thread FIELDS owner_id, created_at;

    DEFINE TABLE IF NOT EXISTS assistant_run SCHEMAFULL CHANGEFEED 90d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE assistant_run TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE assistant_run TYPE string;
    DEFINE FIELD IF NOT EXISTS compat_id ON TABLE assistant_run TYPE string;
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE assistant_run TYPE string;
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE assistant_run TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS assistant_id ON TABLE assistant_run TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE assistant_run TYPE string;
    DEFINE INDEX IF NOT EXISTS assistant_run_record_id ON TABLE assistant_run FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS assistant_run_owner_compat ON TABLE assistant_run FIELDS owner_id, compat_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS assistant_run_owner_native ON TABLE assistant_run FIELDS owner_id, run_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS assistant_run_owner_thread_created ON TABLE assistant_run FIELDS owner_id, thread_id, created_at;
