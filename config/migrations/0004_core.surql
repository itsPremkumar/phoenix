-- Phoenix schema migration: 0004_core.surql (source: CORE_SCHEMA)
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS expert_catalog SCHEMAFULL CHANGEFEED 90d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE expert_catalog TYPE string;
    DEFINE FIELD IF NOT EXISTS name ON TABLE expert_catalog TYPE string ASSERT string::len(string::trim($value)) > 0;
    DEFINE FIELD IF NOT EXISTS domain ON TABLE expert_catalog TYPE string;
    DEFINE FIELD IF NOT EXISTS strengths ON TABLE expert_catalog TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS priority ON TABLE expert_catalog TYPE int DEFAULT 0 ASSERT $value >= 0 AND $value <= 255;
    DEFINE FIELD IF NOT EXISTS enabled ON TABLE expert_catalog TYPE bool DEFAULT true;
    DEFINE FIELD IF NOT EXISTS ordinal ON TABLE expert_catalog TYPE int DEFAULT 0 ASSERT $value >= 0;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE expert_catalog TYPE datetime DEFAULT time::now();
    DEFINE INDEX IF NOT EXISTS expert_catalog_order ON TABLE expert_catalog FIELDS ordinal, record_id;
    DEFINE TABLE IF NOT EXISTS expert_catalog_state SCHEMAFULL CHANGEFEED 365d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE expert_catalog_state TYPE string;
    DEFINE FIELD IF NOT EXISTS initialized_at ON TABLE expert_catalog_state TYPE datetime;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS thread SCHEMAFULL
        CHANGEFEED 7d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE thread TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE thread TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS title ON TABLE thread TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS workspace ON TABLE thread TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS mode ON TABLE thread TYPE string DEFAULT 'default';
    DEFINE FIELD IF NOT EXISTS session_name ON TABLE thread TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS forked_from ON TABLE thread TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS forked_at_message_id ON TABLE thread TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS bot_id ON TABLE thread TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS chat_scope ON TABLE thread TYPE string DEFAULT 'chat';
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE thread TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE thread TYPE datetime;
    DEFINE FIELD IF NOT EXISTS history_seq ON TABLE thread TYPE int DEFAULT 0;
    UPDATE thread SET history_seq = 0 WHERE history_seq IS NONE;
    UPDATE thread SET mode = 'default' WHERE mode IS NONE;
    DEFINE INDEX IF NOT EXISTS thread_session_name ON TABLE thread FIELDS session_name UNIQUE;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS thread_state SCHEMAFULL CHANGEFEED 7d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE thread_state TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE thread_state TYPE string;
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE thread_state TYPE record<thread> REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS key ON TABLE thread_state TYPE string;
    DEFINE FIELD IF NOT EXISTS value ON TABLE thread_state TYPE string;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE thread_state TYPE datetime;
    DEFINE INDEX IF NOT EXISTS thread_state_owner_key ON TABLE thread_state FIELDS owner_id, thread_id, key UNIQUE;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS thread_history SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE thread_history TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE thread_history TYPE string;
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE thread_history TYPE record<thread> REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS seq ON TABLE thread_history TYPE int;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE thread_history TYPE string;
    DEFINE FIELD IF NOT EXISTS payload ON TABLE thread_history TYPE string;
    DEFINE FIELD IF NOT EXISTS previous_message_id ON TABLE thread_history TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE thread_history TYPE datetime;
    DEFINE INDEX IF NOT EXISTS thread_history_owner_seq ON TABLE thread_history FIELDS owner_id, thread_id, seq UNIQUE;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS thread_branch SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE thread_branch TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE thread_branch TYPE string;
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE thread_branch TYPE record<thread> REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS name ON TABLE thread_branch TYPE string;
    DEFINE FIELD IF NOT EXISTS parent_id ON TABLE thread_branch TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS state ON TABLE thread_branch TYPE string DEFAULT '{}';
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE thread_branch TYPE datetime;
    DEFINE INDEX IF NOT EXISTS thread_branch_owner_thread ON TABLE thread_branch FIELDS owner_id, thread_id, created_at;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS thread_artifact SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE thread_artifact TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE thread_artifact TYPE string;
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE thread_artifact TYPE record<thread> REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE thread_artifact TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS path ON TABLE thread_artifact TYPE string;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE thread_artifact TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS bytes ON TABLE thread_artifact TYPE int;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE thread_artifact TYPE datetime;
    DEFINE INDEX IF NOT EXISTS thread_artifact_owner_thread ON TABLE thread_artifact FIELDS owner_id, thread_id, created_at;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS thread_feedback SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE thread_feedback TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE thread_feedback TYPE string;
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE thread_feedback TYPE record<thread> REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE thread_feedback TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS category ON TABLE thread_feedback TYPE string;
    DEFINE FIELD IF NOT EXISTS rating ON TABLE thread_feedback TYPE int;
    DEFINE FIELD IF NOT EXISTS comment ON TABLE thread_feedback TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE thread_feedback TYPE datetime;
    DEFINE INDEX IF NOT EXISTS thread_feedback_owner_thread ON TABLE thread_feedback FIELDS owner_id, thread_id, created_at;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS thread_upload SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE thread_upload TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE thread_upload TYPE string;
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE thread_upload TYPE record<thread> REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS filename ON TABLE thread_upload TYPE string;
    DEFINE FIELD IF NOT EXISTS path ON TABLE thread_upload TYPE string;
    DEFINE FIELD IF NOT EXISTS bytes ON TABLE thread_upload TYPE int;
    DEFINE FIELD IF NOT EXISTS content_type ON TABLE thread_upload TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE thread_upload TYPE datetime;
    DEFINE INDEX IF NOT EXISTS thread_upload_owner_thread ON TABLE thread_upload FIELDS owner_id, thread_id, created_at;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS thread_agent_message SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE thread_agent_message TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE thread_agent_message TYPE string;
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE thread_agent_message TYPE record<thread> REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS from_agent ON TABLE thread_agent_message TYPE string;
    DEFINE FIELD IF NOT EXISTS to_agent ON TABLE thread_agent_message TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE thread_agent_message TYPE string;
    DEFINE FIELD IF NOT EXISTS content ON TABLE thread_agent_message TYPE string;
    DEFINE FIELD IF NOT EXISTS status ON TABLE thread_agent_message TYPE string;
    DEFINE FIELD IF NOT EXISTS read_at ON TABLE thread_agent_message TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS acked_at ON TABLE thread_agent_message TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE thread_agent_message TYPE datetime;
    DEFINE INDEX IF NOT EXISTS thread_agent_message_owner_thread ON TABLE thread_agent_message FIELDS owner_id, thread_id, created_at;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS thread_suggestion SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE thread_suggestion TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE thread_suggestion TYPE string;
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE thread_suggestion TYPE record<thread> REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE thread_suggestion TYPE string;
    DEFINE FIELD IF NOT EXISTS text ON TABLE thread_suggestion TYPE string;
    DEFINE FIELD IF NOT EXISTS used ON TABLE thread_suggestion TYPE bool DEFAULT false;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE thread_suggestion TYPE datetime;
    DEFINE INDEX IF NOT EXISTS thread_suggestion_owner_thread ON TABLE thread_suggestion FIELDS owner_id, thread_id, created_at;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS thread_scheduled_task SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE thread_scheduled_task TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE thread_scheduled_task TYPE string;
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE thread_scheduled_task TYPE record<thread> REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE thread_scheduled_task TYPE string;
    DEFINE FIELD IF NOT EXISTS spec ON TABLE thread_scheduled_task TYPE string;
    DEFINE FIELD IF NOT EXISTS state ON TABLE thread_scheduled_task TYPE string;
    DEFINE FIELD IF NOT EXISTS due_at ON TABLE thread_scheduled_task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS last_run_at ON TABLE thread_scheduled_task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE thread_scheduled_task TYPE datetime;
    DEFINE INDEX IF NOT EXISTS thread_scheduled_task_owner_thread ON TABLE thread_scheduled_task FIELDS owner_id, thread_id, created_at;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS thread_agent_roster SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE thread_agent_roster TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE thread_agent_roster TYPE string;
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE thread_agent_roster TYPE record<thread> REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS agent_name ON TABLE thread_agent_roster TYPE string;
    DEFINE FIELD IF NOT EXISTS role ON TABLE thread_agent_roster TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS status ON TABLE thread_agent_roster TYPE string;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE thread_agent_roster TYPE datetime;
    DEFINE INDEX IF NOT EXISTS thread_agent_roster_owner_agent ON TABLE thread_agent_roster FIELDS owner_id, thread_id, agent_name UNIQUE;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS automation SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE automation TYPE string;
    DEFINE FIELD IF NOT EXISTS name ON TABLE automation TYPE string;
    DEFINE FIELD IF NOT EXISTS schedule_json ON TABLE automation TYPE string;
    DEFINE FIELD IF NOT EXISTS payload_json ON TABLE automation TYPE string;
    DEFINE FIELD IF NOT EXISTS session_target ON TABLE automation TYPE string;
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE automation TYPE option<record<thread>>
        REFERENCE ON DELETE UNSET;
    DEFINE FIELD IF NOT EXISTS enabled ON TABLE automation TYPE bool DEFAULT true;
    DEFINE FIELD IF NOT EXISTS keep_after_run ON TABLE automation TYPE bool DEFAULT false;
    DEFINE FIELD IF NOT EXISTS tools ON TABLE automation TYPE string DEFAULT '';
    DEFINE FIELD IF NOT EXISTS model ON TABLE automation TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS delivery ON TABLE automation TYPE string DEFAULT 'none';
    DEFINE FIELD IF NOT EXISTS delivery_url ON TABLE automation TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE automation TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS state_json ON TABLE automation TYPE string DEFAULT '{}';
    DEFINE FIELD IF NOT EXISTS pacing_json ON TABLE automation TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS spec_json ON TABLE automation TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS next_run_at ON TABLE automation TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS last_run_at ON TABLE automation TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS last_status ON TABLE automation TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS consecutive_errors ON TABLE automation TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE automation TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE automation TYPE datetime;
    DEFINE INDEX IF NOT EXISTS automation_due ON TABLE automation FIELDS enabled, next_run_at;
    DEFINE INDEX IF NOT EXISTS automation_owner ON TABLE automation FIELDS owner_id;
    DEFINE INDEX IF NOT EXISTS automation_thread ON TABLE automation FIELDS thread_id;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS automation_run SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE automation_run TYPE string;
    DEFINE FIELD IF NOT EXISTS job_id ON TABLE automation_run TYPE record<automation>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS status ON TABLE automation_run TYPE string;
    DEFINE FIELD IF NOT EXISTS trigger ON TABLE automation_run TYPE string;
    DEFINE FIELD IF NOT EXISTS started_at ON TABLE automation_run TYPE datetime;
    DEFINE FIELD IF NOT EXISTS finished_at ON TABLE automation_run TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS duration_ms ON TABLE automation_run TYPE option<number>;
    DEFINE FIELD IF NOT EXISTS output ON TABLE automation_run TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS error ON TABLE automation_run TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS silent ON TABLE automation_run TYPE bool DEFAULT false;
    DEFINE INDEX IF NOT EXISTS automation_run_job ON TABLE automation_run FIELDS job_id, started_at;
    DEFINE INDEX IF NOT EXISTS automation_run_started ON TABLE automation_run FIELDS started_at;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS automation_receipt SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE automation_receipt TYPE string;
    DEFINE FIELD IF NOT EXISTS job_id ON TABLE automation_receipt TYPE record<automation>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS occurrence_at ON TABLE automation_receipt TYPE datetime;
    DEFINE FIELD IF NOT EXISTS status ON TABLE automation_receipt TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE automation_receipt TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE automation_receipt TYPE datetime;
    DEFINE INDEX IF NOT EXISTS automation_receipt_occurrence_unique
        ON TABLE automation_receipt FIELDS job_id, occurrence_at UNIQUE;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS scheduled_job SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE scheduled_job TYPE string;
    DEFINE FIELD IF NOT EXISTS name ON TABLE scheduled_job TYPE string;
    DEFINE FIELD IF NOT EXISTS prompt ON TABLE scheduled_job TYPE string;
    DEFINE FIELD IF NOT EXISTS schedule ON TABLE scheduled_job TYPE string;
    DEFINE FIELD IF NOT EXISTS schedule_kind ON TABLE scheduled_job TYPE string
        ASSERT $value IN ['every', 'cron', 'once'];
    DEFINE FIELD IF NOT EXISTS schedule_interval_seconds ON TABLE scheduled_job TYPE option<number>;
    DEFINE FIELD IF NOT EXISTS schedule_instant ON TABLE scheduled_job TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS schedule_cron ON TABLE scheduled_job TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS next_run_at ON TABLE scheduled_job TYPE datetime;
    DEFINE FIELD IF NOT EXISTS last_run_at ON TABLE scheduled_job TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS last_status ON TABLE scheduled_job TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS state ON TABLE scheduled_job TYPE string DEFAULT 'active'
        ASSERT $value IN ['active', 'paused', 'completed', 'failed'];
    DEFINE FIELD IF NOT EXISTS model ON TABLE scheduled_job TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS provider ON TABLE scheduled_job TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS workdir ON TABLE scheduled_job TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS context_from ON TABLE scheduled_job TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE scheduled_job TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE scheduled_job TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE scheduled_job TYPE datetime;
    DEFINE INDEX IF NOT EXISTS scheduled_job_due ON TABLE scheduled_job FIELDS state, next_run_at;
    DEFINE INDEX IF NOT EXISTS scheduled_job_owner ON TABLE scheduled_job FIELDS owner_id;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS cron_job SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE cron_job TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE cron_job TYPE string;
    DEFINE FIELD IF NOT EXISTS name ON TABLE cron_job TYPE string;
    DEFINE FIELD IF NOT EXISTS expression ON TABLE cron_job TYPE string;
    DEFINE FIELD IF NOT EXISTS timezone ON TABLE cron_job TYPE string;
    DEFINE FIELD IF NOT EXISTS prompt ON TABLE cron_job TYPE string;
    DEFINE FIELD IF NOT EXISTS session_mode ON TABLE cron_job TYPE string DEFAULT 'new';
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE cron_job TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS model_id ON TABLE cron_job TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS deliver_to ON TABLE cron_job TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS enabled ON TABLE cron_job TYPE bool DEFAULT true;
    DEFINE FIELD IF NOT EXISTS next_run_at ON TABLE cron_job TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS last_run_at ON TABLE cron_job TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS last_status ON TABLE cron_job TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS last_error ON TABLE cron_job TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS run_count ON TABLE cron_job TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE cron_job TYPE string;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE cron_job TYPE string;
    DEFINE INDEX IF NOT EXISTS cron_job_owner_record ON TABLE cron_job FIELDS owner_id, record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS cron_job_due ON TABLE cron_job FIELDS owner_id, enabled, next_run_at;
    DEFINE TABLE IF NOT EXISTS cron_job_run SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE cron_job_run TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE cron_job_run TYPE string;
    DEFINE FIELD IF NOT EXISTS job_id ON TABLE cron_job_run TYPE string;
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE cron_job_run TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE cron_job_run TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS status ON TABLE cron_job_run TYPE string;
    DEFINE FIELD IF NOT EXISTS error ON TABLE cron_job_run TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS started_at ON TABLE cron_job_run TYPE string;
    DEFINE FIELD IF NOT EXISTS ended_at ON TABLE cron_job_run TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS cron_job_run_owner_job_started ON TABLE cron_job_run FIELDS owner_id, job_id, started_at;
    DEFINE INDEX IF NOT EXISTS cron_job_run_owner_record ON TABLE cron_job_run FIELDS owner_id, record_id UNIQUE;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS scheduled_run SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE scheduled_run TYPE string;
    DEFINE FIELD IF NOT EXISTS job_id ON TABLE scheduled_run TYPE record<scheduled_job>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS scheduled_instant ON TABLE scheduled_run TYPE datetime;
    DEFINE FIELD IF NOT EXISTS started_at ON TABLE scheduled_run TYPE datetime;
    DEFINE FIELD IF NOT EXISTS finished_at ON TABLE scheduled_run TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS status ON TABLE scheduled_run TYPE string;
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE scheduled_run TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS detail ON TABLE scheduled_run TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS scheduled_run_occurrence_unique
        ON TABLE scheduled_run FIELDS job_id, scheduled_instant UNIQUE;
    DEFINE INDEX IF NOT EXISTS scheduled_run_job_started
        ON TABLE scheduled_run FIELDS job_id, started_at;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS auth_user SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE auth_user TYPE string;
    DEFINE FIELD IF NOT EXISTS email ON TABLE auth_user TYPE string;
    DEFINE FIELD IF NOT EXISTS email_normalized ON TABLE auth_user TYPE string;
    DEFINE FIELD IF NOT EXISTS display_name ON TABLE auth_user TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS password_hash ON TABLE auth_user TYPE string;
    DEFINE FIELD IF NOT EXISTS roles ON TABLE auth_user TYPE string DEFAULT 'viewer';
    DEFINE FIELD IF NOT EXISTS status ON TABLE auth_user TYPE string DEFAULT 'active'
        ASSERT $value IN ['active', 'disabled'];
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE auth_user TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE auth_user TYPE datetime;
    DEFINE FIELD IF NOT EXISTS last_login_at ON TABLE auth_user TYPE option<datetime>;
    DEFINE INDEX IF NOT EXISTS auth_user_email_unique ON TABLE auth_user FIELDS email_normalized UNIQUE;
    DEFINE INDEX IF NOT EXISTS auth_user_status ON TABLE auth_user FIELDS status;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS auth_session SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE auth_session TYPE string;
    DEFINE FIELD IF NOT EXISTS user_id ON TABLE auth_session TYPE record<auth_user>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS token_hash ON TABLE auth_session TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE auth_session TYPE datetime;
    DEFINE FIELD IF NOT EXISTS expires_at ON TABLE auth_session TYPE datetime;
    DEFINE FIELD IF NOT EXISTS revoked_at ON TABLE auth_session TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS user_agent ON TABLE auth_session TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS ip ON TABLE auth_session TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS auth_session_token_hash_unique ON TABLE auth_session FIELDS token_hash UNIQUE;
    DEFINE INDEX IF NOT EXISTS auth_session_user ON TABLE auth_session FIELDS user_id;
    DEFINE INDEX IF NOT EXISTS auth_session_expiry ON TABLE auth_session FIELDS expires_at;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS personal_access_token SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE personal_access_token TYPE string;
    DEFINE FIELD IF NOT EXISTS user_id ON TABLE personal_access_token TYPE record<auth_user>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS name ON TABLE personal_access_token TYPE string;
    DEFINE FIELD IF NOT EXISTS token_hash ON TABLE personal_access_token TYPE string;
    DEFINE FIELD IF NOT EXISTS scopes ON TABLE personal_access_token TYPE string DEFAULT '';
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE personal_access_token TYPE datetime;
    DEFINE FIELD IF NOT EXISTS expires_at ON TABLE personal_access_token TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS last_used_at ON TABLE personal_access_token TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS revoked_at ON TABLE personal_access_token TYPE option<datetime>;
    DEFINE INDEX IF NOT EXISTS personal_access_token_hash_unique ON TABLE personal_access_token FIELDS token_hash UNIQUE;
    DEFINE INDEX IF NOT EXISTS personal_access_token_user ON TABLE personal_access_token FIELDS user_id;
    DEFINE INDEX IF NOT EXISTS personal_access_token_revoked ON TABLE personal_access_token FIELDS revoked_at;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS message SCHEMAFULL
        CHANGEFEED 7d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE message TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE message TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE message TYPE record<thread>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE message TYPE option<record<run>>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS role ON TABLE message TYPE string;
    DEFINE FIELD IF NOT EXISTS parts ON TABLE message TYPE string;
    DEFINE FIELD IF NOT EXISTS search_text ON TABLE message TYPE string VALUE parts;
    DEFINE FIELD IF NOT EXISTS name ON TABLE message TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS tool_call_id ON TABLE message TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS tool_calls ON TABLE message TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE message TYPE datetime;
    
-- @phoenix-statement

    DEFINE INDEX IF NOT EXISTS message_thread ON TABLE message FIELDS thread_id, created_at;
    DEFINE INDEX IF NOT EXISTS message_run ON TABLE message FIELDS run_id;
    DEFINE INDEX IF NOT EXISTS message_search ON TABLE message FIELDS search_text FULLTEXT ANALYZER phoenix_prose BM25;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS queued_message SCHEMAFULL
        CHANGEFEED 7d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE queued_message TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE queued_message TYPE string;
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE queued_message TYPE record<thread>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS content ON TABLE queued_message TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE queued_message TYPE datetime;
    DEFINE INDEX IF NOT EXISTS queued_message_thread_order ON TABLE queued_message FIELDS thread_id, created_at, record_id;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS context_window SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE context_window TYPE string;
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE context_window TYPE record<thread> REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE context_window TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS seq ON TABLE context_window TYPE number;
    DEFINE FIELD IF NOT EXISTS reason ON TABLE context_window TYPE string;
    DEFINE FIELD IF NOT EXISTS message_count ON TABLE context_window TYPE number;
    DEFINE FIELD IF NOT EXISTS truncated ON TABLE context_window TYPE bool;
    DEFINE FIELD IF NOT EXISTS original_message_count ON TABLE context_window TYPE number;
    DEFINE FIELD IF NOT EXISTS thread_message_count ON TABLE context_window TYPE number;
    DEFINE FIELD IF NOT EXISTS bytes ON TABLE context_window TYPE number;
    DEFINE FIELD IF NOT EXISTS tokens ON TABLE context_window TYPE number;
    DEFINE FIELD IF NOT EXISTS prompt ON TABLE context_window TYPE string;
    DEFINE FIELD IF NOT EXISTS summary ON TABLE context_window TYPE string;
    DEFINE FIELD IF NOT EXISTS first_message_id ON TABLE context_window TYPE string;
    DEFINE FIELD IF NOT EXISTS last_message_id ON TABLE context_window TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE context_window TYPE datetime;
    DEFINE INDEX IF NOT EXISTS context_window_thread_seq_unique ON TABLE context_window FIELDS thread_id, seq UNIQUE;
    DEFINE INDEX IF NOT EXISTS context_window_thread_seq ON TABLE context_window FIELDS thread_id, seq;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS context_window_message SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE context_window_message TYPE string;
    DEFINE FIELD IF NOT EXISTS window_id ON TABLE context_window_message TYPE record<context_window> REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS window_seq ON TABLE context_window_message TYPE number;
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE context_window_message TYPE record<thread> REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS position ON TABLE context_window_message TYPE number;
    DEFINE FIELD IF NOT EXISTS message_id ON TABLE context_window_message TYPE string;
    DEFINE FIELD IF NOT EXISTS role ON TABLE context_window_message TYPE string;
    DEFINE FIELD IF NOT EXISTS name ON TABLE context_window_message TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS content ON TABLE context_window_message TYPE string;
    DEFINE FIELD IF NOT EXISTS search_text ON TABLE context_window_message TYPE string VALUE content;
    DEFINE FIELD IF NOT EXISTS bytes ON TABLE context_window_message TYPE number;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE context_window_message TYPE datetime;
    DEFINE INDEX IF NOT EXISTS context_window_message_window_position ON TABLE context_window_message FIELDS window_id, position UNIQUE;
    DEFINE INDEX IF NOT EXISTS context_window_message_thread_seq ON TABLE context_window_message FIELDS thread_id, window_seq, position;
    DEFINE INDEX IF NOT EXISTS context_window_message_search ON TABLE context_window_message FIELDS search_text FULLTEXT ANALYZER phoenix_prose BM25;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS run SCHEMAFULL
        CHANGEFEED 7d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE run TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE run TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE run TYPE option<record<thread>>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS goal_id ON TABLE run TYPE option<record<goal>>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS parent_run_id ON TABLE run TYPE option<record<run>>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS agent_id ON TABLE run TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS state ON TABLE run TYPE string;
    DEFINE FIELD IF NOT EXISTS input ON TABLE run TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS output ON TABLE run TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS error ON TABLE run TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS failure_class ON TABLE run TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS model ON TABLE run TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE run TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE run TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS started_at ON TABLE run TYPE datetime;
    DEFINE FIELD IF NOT EXISTS ended_at ON TABLE run TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS finished_at ON TABLE run TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS steps ON TABLE run TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS tokens_in ON TABLE run TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS tokens_out ON TABLE run TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS cost_micros ON TABLE run TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS cancel_requested ON TABLE run TYPE bool DEFAULT false;
    DEFINE FIELD IF NOT EXISTS checkpoint ON TABLE run TYPE option<string>;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS run_event SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE run_event TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE run_event TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE run_event TYPE record<run>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS seq ON TABLE run_event TYPE number;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE run_event TYPE string;
    DEFINE FIELD IF NOT EXISTS payload ON TABLE run_event TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE run_event TYPE datetime;
    
-- @phoenix-statement

    DEFINE INDEX IF NOT EXISTS run_event_run ON TABLE run_event FIELDS run_id, seq;
    DEFINE INDEX IF NOT EXISTS run_event_run_seq_unique ON TABLE run_event FIELDS run_id, seq UNIQUE;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS goal SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE goal TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE goal TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS title ON TABLE goal TYPE string;
    DEFINE FIELD IF NOT EXISTS description ON TABLE goal TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS state ON TABLE goal TYPE string;
    DEFINE FIELD IF NOT EXISTS plan ON TABLE goal TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS completed_at ON TABLE goal TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS budget ON TABLE goal TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS budget_dispatch_epoch ON TABLE goal TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS result ON TABLE goal TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE goal TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE goal TYPE datetime;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS goal_contract SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE goal_contract TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE goal_contract TYPE string;
    DEFINE FIELD IF NOT EXISTS goal_id ON TABLE goal_contract TYPE record<goal>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS criteria ON TABLE goal_contract TYPE string;
    DEFINE FIELD IF NOT EXISTS verification ON TABLE goal_contract TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS state ON TABLE goal_contract TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE goal_contract TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE goal_contract TYPE option<datetime>;
    DEFINE INDEX IF NOT EXISTS goal_contract_owner_goal ON TABLE goal_contract FIELDS owner_id, goal_id, created_at;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS goal_assessment SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE goal_assessment TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE goal_assessment TYPE string;
    DEFINE FIELD IF NOT EXISTS goal_id ON TABLE goal_assessment TYPE record<goal>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS name ON TABLE goal_assessment TYPE string;
    DEFINE FIELD IF NOT EXISTS metric ON TABLE goal_assessment TYPE string;
    DEFINE FIELD IF NOT EXISTS direction ON TABLE goal_assessment TYPE string;
    DEFINE FIELD IF NOT EXISTS baseline ON TABLE goal_assessment TYPE number;
    DEFINE FIELD IF NOT EXISTS target ON TABLE goal_assessment TYPE number;
    DEFINE FIELD IF NOT EXISTS tolerance ON TABLE goal_assessment TYPE number;
    DEFINE FIELD IF NOT EXISTS min_improvement ON TABLE goal_assessment TYPE number;
    DEFINE FIELD IF NOT EXISTS max_iterations ON TABLE goal_assessment TYPE int;
    DEFINE FIELD IF NOT EXISTS patience ON TABLE goal_assessment TYPE int;
    DEFINE FIELD IF NOT EXISTS iteration_count ON TABLE goal_assessment TYPE int;
    DEFINE FIELD IF NOT EXISTS stale_iterations ON TABLE goal_assessment TYPE int;
    DEFINE FIELD IF NOT EXISTS best_value ON TABLE goal_assessment TYPE number;
    DEFINE FIELD IF NOT EXISTS state ON TABLE goal_assessment TYPE string;
    DEFINE FIELD IF NOT EXISTS stop_reason ON TABLE goal_assessment TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE goal_assessment TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE goal_assessment TYPE option<datetime>;
    DEFINE INDEX IF NOT EXISTS goal_assessment_owner_goal ON TABLE goal_assessment FIELDS owner_id, goal_id, created_at;
    DEFINE INDEX IF NOT EXISTS goal_assessment_owner_record ON TABLE goal_assessment FIELDS owner_id, record_id UNIQUE;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS goal_assessment_iteration SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE goal_assessment_iteration TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE goal_assessment_iteration TYPE string;
    DEFINE FIELD IF NOT EXISTS assessment_id ON TABLE goal_assessment_iteration TYPE string;
    DEFINE FIELD IF NOT EXISTS sequence ON TABLE goal_assessment_iteration TYPE int;
    DEFINE FIELD IF NOT EXISTS value ON TABLE goal_assessment_iteration TYPE number;
    DEFINE FIELD IF NOT EXISTS improved ON TABLE goal_assessment_iteration TYPE bool;
    DEFINE FIELD IF NOT EXISTS best_value ON TABLE goal_assessment_iteration TYPE number;
    DEFINE FIELD IF NOT EXISTS state ON TABLE goal_assessment_iteration TYPE string;
    DEFINE FIELD IF NOT EXISTS stop_reason ON TABLE goal_assessment_iteration TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS evidence_json ON TABLE goal_assessment_iteration TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE goal_assessment_iteration TYPE datetime;
    DEFINE INDEX IF NOT EXISTS goal_assessment_iteration_owner_assessment_sequence ON TABLE goal_assessment_iteration FIELDS owner_id, assessment_id, sequence UNIQUE;
    DEFINE INDEX IF NOT EXISTS goal_assessment_iteration_owner_record ON TABLE goal_assessment_iteration FIELDS owner_id, record_id UNIQUE;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS task SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE task TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE task TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS goal_id ON TABLE task TYPE option<record<goal>>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS parent_id ON TABLE task TYPE option<record<task>>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS title ON TABLE task TYPE string;
    DEFINE FIELD IF NOT EXISTS description ON TABLE task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS state ON TABLE task TYPE string;
    DEFINE FIELD IF NOT EXISTS role ON TABLE task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS priority ON TABLE task TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS acceptance ON TABLE task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS lease_owner ON TABLE task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS lease_expires ON TABLE task TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS attempt ON TABLE task TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS max_attempts ON TABLE task TYPE number DEFAULT 1;
    DEFINE FIELD IF NOT EXISTS model ON TABLE task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS result ON TABLE task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS error ON TABLE task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS started_at ON TABLE task TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS ended_at ON TABLE task TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS tokens_in ON TABLE task TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS tokens_out ON TABLE task TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS cost_micros ON TABLE task TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS assigned_bot ON TABLE task TYPE option<record<bot>>
        REFERENCE ON DELETE UNSET;
    DEFINE FIELD IF NOT EXISTS cancel_requested ON TABLE task TYPE bool DEFAULT false;
    DEFINE FIELD IF NOT EXISTS owner_agent ON TABLE task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE task TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE task TYPE datetime;
    DEFINE FIELD IF NOT EXISTS board_id ON TABLE task TYPE string DEFAULT 'default';
    DEFINE FIELD IF NOT EXISTS column_id ON TABLE task TYPE string DEFAULT 'todo';
    DEFINE FIELD IF NOT EXISTS project_id ON TABLE task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS project_name ON TABLE task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS company_id ON TABLE task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS blocked_reason ON TABLE task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS evidence ON TABLE task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS deadline ON TABLE task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS progress ON TABLE task TYPE option<float>;
    // The card's rich data (dependencies, history, attachments, work
    // sessions) as one JSON document, so a card round-trips without the task
    // table growing a column per presentation concern.
    DEFINE FIELD IF NOT EXISTS payload ON TABLE task TYPE option<string>;
    
-- @phoenix-statement

    DEFINE INDEX IF NOT EXISTS task_state ON TABLE task FIELDS state, created_at;
    DEFINE INDEX IF NOT EXISTS task_proactive_stall_scan_v2 ON TABLE task FIELDS owner_id, state, updated_at;
    DEFINE INDEX IF NOT EXISTS task_goal ON TABLE task FIELDS goal_id;
    DEFINE INDEX IF NOT EXISTS task_board ON TABLE task FIELDS owner_id, board_id;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS mcp_task SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE mcp_task TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE mcp_task TYPE string;
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE mcp_task TYPE string;
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE mcp_task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS tool_call_id ON TABLE mcp_task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS server_id ON TABLE mcp_task TYPE string;
    DEFINE FIELD IF NOT EXISTS driver_name ON TABLE mcp_task TYPE string;
    DEFINE FIELD IF NOT EXISTS remote_task_id ON TABLE mcp_task TYPE string;
    DEFINE FIELD IF NOT EXISTS task_name ON TABLE mcp_task TYPE string;
    DEFINE FIELD IF NOT EXISTS status ON TABLE mcp_task TYPE string;
    DEFINE FIELD IF NOT EXISTS poll_tool ON TABLE mcp_task TYPE string;
    DEFINE FIELD IF NOT EXISTS cancel_tool ON TABLE mcp_task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS result_json ON TABLE mcp_task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS result_preview ON TABLE mcp_task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS result_truncated ON TABLE mcp_task TYPE bool DEFAULT false;
    DEFINE FIELD IF NOT EXISTS result_artifact_json ON TABLE mcp_task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS input_required_json ON TABLE mcp_task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS driver_data_json ON TABLE mcp_task TYPE string DEFAULT '{}';
    DEFINE FIELD IF NOT EXISTS error ON TABLE mcp_task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS cancel_requested ON TABLE mcp_task TYPE bool DEFAULT false;
    DEFINE FIELD IF NOT EXISTS last_polled_at ON TABLE mcp_task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS last_poll_error ON TABLE mcp_task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS poll_attempt_count ON TABLE mcp_task TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS consecutive_poll_error_count ON TABLE mcp_task TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS next_poll_at ON TABLE mcp_task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS cancel_attempt_count ON TABLE mcp_task TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS last_cancel_error ON TABLE mcp_task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS next_cancel_at ON TABLE mcp_task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS notification_status ON TABLE mcp_task TYPE string DEFAULT 'none';
    DEFINE FIELD IF NOT EXISTS notification_error ON TABLE mcp_task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS notification_attempt_count ON TABLE mcp_task TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS notification_run_id ON TABLE mcp_task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS notification_next_at ON TABLE mcp_task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS notification_lease_owner ON TABLE mcp_task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS notification_lease_expires_at ON TABLE mcp_task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS notification_dispatch_attempt ON TABLE mcp_task TYPE int DEFAULT 0;
    UPDATE mcp_task SET notification_dispatch_attempt = 0 WHERE notification_dispatch_attempt = NONE;
    DEFINE FIELD IF NOT EXISTS notification_capacity_wait_count ON TABLE mcp_task TYPE int DEFAULT 0;
    UPDATE mcp_task SET notification_capacity_wait_count = 0 WHERE notification_capacity_wait_count = NONE;
    DEFINE FIELD IF NOT EXISTS lease_owner ON TABLE mcp_task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS lease_expires_at ON TABLE mcp_task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS completed_at ON TABLE mcp_task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE mcp_task TYPE string;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE mcp_task TYPE string;
    DEFINE INDEX IF NOT EXISTS mcp_task_owner_thread ON TABLE mcp_task FIELDS owner_id, thread_id, created_at;
    DEFINE INDEX IF NOT EXISTS mcp_task_owner_record ON TABLE mcp_task FIELDS owner_id, record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS mcp_task_poll_scan ON TABLE mcp_task FIELDS status, updated_at;
    DEFINE INDEX IF NOT EXISTS mcp_task_poll_due ON TABLE mcp_task FIELDS status, next_poll_at;
    DEFINE INDEX IF NOT EXISTS mcp_task_cancel_scan ON TABLE mcp_task FIELDS cancel_requested, next_cancel_at;
    DEFINE INDEX IF NOT EXISTS mcp_task_notification_due ON TABLE mcp_task FIELDS status, notification_status, notification_next_at;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS war_room SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE war_room TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE war_room TYPE string;
    DEFINE FIELD IF NOT EXISTS question ON TABLE war_room TYPE string;
    DEFINE FIELD IF NOT EXISTS policy ON TABLE war_room TYPE string;
    DEFINE FIELD IF NOT EXISTS state ON TABLE war_room TYPE string;
    DEFINE FIELD IF NOT EXISTS rounds ON TABLE war_room TYPE int;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE war_room TYPE string;
    DEFINE FIELD IF NOT EXISTS closed_at ON TABLE war_room TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS war_room_owner_record ON TABLE war_room FIELDS owner_id, record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS war_room_owner_state ON TABLE war_room FIELDS owner_id, state, created_at;

    DEFINE TABLE IF NOT EXISTS war_room_contribution SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE war_room_contribution TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE war_room_contribution TYPE string;
    DEFINE FIELD IF NOT EXISTS room_id ON TABLE war_room_contribution TYPE string;
    DEFINE FIELD IF NOT EXISTS round ON TABLE war_room_contribution TYPE int;
    DEFINE FIELD IF NOT EXISTS author ON TABLE war_room_contribution TYPE string;
    DEFINE FIELD IF NOT EXISTS stance ON TABLE war_room_contribution TYPE string;
    DEFINE FIELD IF NOT EXISTS body ON TABLE war_room_contribution TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE war_room_contribution TYPE string;
    DEFINE INDEX IF NOT EXISTS war_room_contribution_owner_record ON TABLE war_room_contribution FIELDS owner_id, record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS war_room_contribution_room_round ON TABLE war_room_contribution FIELDS owner_id, room_id, round, created_at;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS task_event SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE task_event TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE task_event TYPE string;
    DEFINE FIELD IF NOT EXISTS task_id ON TABLE task_event TYPE record<task> REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS seq ON TABLE task_event TYPE number;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE task_event TYPE string;
    DEFINE FIELD IF NOT EXISTS from_state ON TABLE task_event TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS to_state ON TABLE task_event TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS worker_id ON TABLE task_event TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS detail ON TABLE task_event TYPE string DEFAULT '{}';
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE task_event TYPE datetime;
    DEFINE INDEX IF NOT EXISTS task_event_task_seq ON TABLE task_event FIELDS task_id, seq UNIQUE;
    DEFINE INDEX IF NOT EXISTS task_event_proactive_failure_scan ON TABLE task_event FIELDS kind, to_state, created_at, record_id;
    DEFINE INDEX IF NOT EXISTS task_event_proactive_ready_scan ON TABLE task_event FIELDS kind, created_at, record_id;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS task_dep TYPE RELATION IN task OUT task SCHEMAFULL;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE task_dep TYPE string DEFAULT 'depends_on';
    DEFINE FIELD IF NOT EXISTS weight ON TABLE task_dep TYPE number DEFAULT 1;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE task_dep TYPE datetime;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS task_run TYPE RELATION IN task OUT run SCHEMAFULL;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE task_run TYPE string;
    DEFINE FIELD IF NOT EXISTS attempt ON TABLE task_run TYPE number;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE task_run TYPE datetime;
    DEFINE INDEX IF NOT EXISTS task_run_edge ON TABLE task_run FIELDS in, out UNIQUE;
    DEFINE INDEX IF NOT EXISTS task_run_task ON TABLE task_run FIELDS owner_id, in, attempt;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS task_route SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE task_route TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE task_route TYPE string;
    DEFINE FIELD IF NOT EXISTS goal_id ON TABLE task_route TYPE record<goal> REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS source_task_id ON TABLE task_route TYPE record<task> REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS target_task_id ON TABLE task_route TYPE record<task> REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS condition_json ON TABLE task_route TYPE string;
    DEFINE FIELD IF NOT EXISTS resolved ON TABLE task_route TYPE bool DEFAULT false;
    DEFINE FIELD IF NOT EXISTS taken ON TABLE task_route TYPE option<bool>;
    DEFINE FIELD IF NOT EXISTS evaluated_at ON TABLE task_route TYPE option<datetime>;
    DEFINE INDEX IF NOT EXISTS task_route_edge ON TABLE task_route FIELDS source_task_id, target_task_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS task_route_goal ON TABLE task_route FIELDS owner_id, goal_id;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS bot SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE bot TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE bot TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS name ON TABLE bot TYPE string;
    DEFINE FIELD IF NOT EXISTS display_name ON TABLE bot TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS role ON TABLE bot TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS model ON TABLE bot TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS soul ON TABLE bot TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS department ON TABLE bot TYPE string DEFAULT 'engineering';
    DEFINE FIELD IF NOT EXISTS capabilities ON TABLE bot TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS toolsets ON TABLE bot TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS skills ON TABLE bot TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS budget ON TABLE bot TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS max_concurrency ON TABLE bot TYPE number DEFAULT 1;
    DEFINE FIELD IF NOT EXISTS paused_reason ON TABLE bot TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS paused_at ON TABLE bot TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS state ON TABLE bot TYPE string DEFAULT 'active';
    DEFINE FIELD IF NOT EXISTS heartbeat_at ON TABLE bot TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS heartbeat_task_id ON TABLE bot TYPE option<record<task>>
        REFERENCE ON DELETE UNSET;
    DEFINE FIELD IF NOT EXISTS heartbeat_details ON TABLE bot TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS version ON TABLE bot TYPE number DEFAULT 1;
    DEFINE FIELD IF NOT EXISTS event_seq ON TABLE bot TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS metadata ON TABLE bot TYPE option<object> FLEXIBLE;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE bot TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE bot TYPE datetime;
    DEFINE FIELD IF NOT EXISTS archived_at ON TABLE bot TYPE option<datetime>;
    DEFINE INDEX IF NOT EXISTS bot_owner_name ON TABLE bot FIELDS owner_id, name UNIQUE;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS bot_profile_revision SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE bot_profile_revision TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE bot_profile_revision TYPE string;
    DEFINE FIELD IF NOT EXISTS bot_id ON TABLE bot_profile_revision TYPE record<bot> REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS revision ON TABLE bot_profile_revision TYPE number;
    DEFINE FIELD IF NOT EXISTS soul ON TABLE bot_profile_revision TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS source ON TABLE bot_profile_revision TYPE string;
    DEFINE FIELD IF NOT EXISTS author ON TABLE bot_profile_revision TYPE string;
    DEFINE FIELD IF NOT EXISTS note ON TABLE bot_profile_revision TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE bot_profile_revision TYPE datetime;
    DEFINE INDEX IF NOT EXISTS bot_profile_revision_version ON TABLE bot_profile_revision FIELDS owner_id, bot_id, revision UNIQUE;
    DEFINE INDEX IF NOT EXISTS bot_profile_revision_history ON TABLE bot_profile_revision FIELDS owner_id, bot_id, created_at;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS bot_profile_proposal SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE bot_profile_proposal TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE bot_profile_proposal TYPE string;
    DEFINE FIELD IF NOT EXISTS bot_id ON TABLE bot_profile_proposal TYPE string;
    DEFINE FIELD IF NOT EXISTS base_version ON TABLE bot_profile_proposal TYPE number;
    DEFINE FIELD IF NOT EXISTS proposed_soul ON TABLE bot_profile_proposal TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS rationale ON TABLE bot_profile_proposal TYPE string;
    DEFINE FIELD IF NOT EXISTS evidence ON TABLE bot_profile_proposal TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS proposer ON TABLE bot_profile_proposal TYPE string;
    DEFINE FIELD IF NOT EXISTS state ON TABLE bot_profile_proposal TYPE string DEFAULT 'pending';
    DEFINE FIELD IF NOT EXISTS reviewer ON TABLE bot_profile_proposal TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS review_note ON TABLE bot_profile_proposal TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE bot_profile_proposal TYPE datetime;
    DEFINE FIELD IF NOT EXISTS reviewed_at ON TABLE bot_profile_proposal TYPE option<datetime>;
    DEFINE INDEX IF NOT EXISTS bot_profile_proposal_bot ON TABLE bot_profile_proposal FIELDS owner_id, bot_id, created_at;
    DEFINE INDEX IF NOT EXISTS bot_profile_proposal_state ON TABLE bot_profile_proposal FIELDS owner_id, state;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS workforce_event SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE workforce_event TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE workforce_event TYPE string;
    DEFINE FIELD IF NOT EXISTS entity_kind ON TABLE workforce_event TYPE string;
    DEFINE FIELD IF NOT EXISTS entity_id ON TABLE workforce_event TYPE string;
    DEFINE FIELD IF NOT EXISTS seq ON TABLE workforce_event TYPE number;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE workforce_event TYPE string;
    DEFINE FIELD IF NOT EXISTS from_state ON TABLE workforce_event TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS to_state ON TABLE workforce_event TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS actor ON TABLE workforce_event TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS message ON TABLE workforce_event TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS payload ON TABLE workforce_event TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE workforce_event TYPE datetime;
    DEFINE INDEX IF NOT EXISTS workforce_event_seq ON TABLE workforce_event FIELDS owner_id, entity_kind, entity_id, seq UNIQUE;
    DEFINE INDEX IF NOT EXISTS workforce_event_history ON TABLE workforce_event FIELDS owner_id, entity_kind, entity_id, created_at;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS kill_switch SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE kill_switch TYPE string;
    DEFINE FIELD IF NOT EXISTS active ON TABLE kill_switch TYPE bool DEFAULT false;
    DEFINE FIELD IF NOT EXISTS reason ON TABLE kill_switch TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS actor ON TABLE kill_switch TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS event_seq ON TABLE kill_switch TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS changed_at ON TABLE kill_switch TYPE datetime;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS agent_message SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE agent_message TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE agent_message TYPE string;
    DEFINE FIELD IF NOT EXISTS swarm_id ON TABLE agent_message TYPE option<record<swarm>> REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS topic ON TABLE agent_message TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS from_bot ON TABLE agent_message TYPE record<bot> REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS to_bot ON TABLE agent_message TYPE option<record<bot>> REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE agent_message TYPE string;
    DEFINE FIELD IF NOT EXISTS content ON TABLE agent_message TYPE string;
    DEFINE FIELD IF NOT EXISTS payload ON TABLE agent_message TYPE string DEFAULT '{}';
    DEFINE FIELD IF NOT EXISTS correlation_id ON TABLE agent_message TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS status ON TABLE agent_message TYPE string DEFAULT 'unread';
    DEFINE FIELD IF NOT EXISTS read_at ON TABLE agent_message TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS acked_at ON TABLE agent_message TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE agent_message TYPE datetime;
        DEFINE FIELD IF NOT EXISTS group_id ON TABLE agent_message TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS pinned ON TABLE agent_message TYPE bool DEFAULT false;
    DEFINE FIELD IF NOT EXISTS reply_to ON TABLE agent_message TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS agent_message_inbox ON TABLE agent_message FIELDS owner_id, to_bot, status, created_at;
    DEFINE INDEX IF NOT EXISTS agent_message_group ON TABLE agent_message FIELDS owner_id, group_id, created_at;
    DEFINE INDEX IF NOT EXISTS agent_message_swarm ON TABLE agent_message FIELDS owner_id, swarm_id, status, created_at;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS bot_model_config SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE bot_model_config TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE bot_model_config TYPE string;
    DEFINE FIELD IF NOT EXISTS bot_name ON TABLE bot_model_config TYPE string;
    DEFINE FIELD IF NOT EXISTS model ON TABLE bot_model_config TYPE string;
    DEFINE FIELD IF NOT EXISTS provider ON TABLE bot_model_config TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS params ON TABLE bot_model_config TYPE string DEFAULT '{}';
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE bot_model_config TYPE string;
    DEFINE INDEX IF NOT EXISTS bot_model_config_owner_bot ON TABLE bot_model_config FIELDS owner_id, bot_name UNIQUE;
    DEFINE TABLE IF NOT EXISTS bot_routine SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE bot_routine TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE bot_routine TYPE string;
    DEFINE FIELD IF NOT EXISTS id ON TABLE bot_routine TYPE string;
    DEFINE FIELD IF NOT EXISTS bot_name ON TABLE bot_routine TYPE string;
    DEFINE FIELD IF NOT EXISTS name ON TABLE bot_routine TYPE string;
    DEFINE FIELD IF NOT EXISTS steps ON TABLE bot_routine TYPE string DEFAULT '[]';
    DEFINE FIELD IF NOT EXISTS trigger ON TABLE bot_routine TYPE string DEFAULT '{}';
    DEFINE FIELD IF NOT EXISTS state ON TABLE bot_routine TYPE string DEFAULT 'active';
    DEFINE FIELD IF NOT EXISTS runs ON TABLE bot_routine TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE bot_routine TYPE string;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE bot_routine TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS bot_routine_owner_name ON TABLE bot_routine FIELDS owner_id, bot_name, name UNIQUE;
    DEFINE TABLE IF NOT EXISTS managed_subagent SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE managed_subagent TYPE string;
    // The typed repository upserts the stable msub_* id into this column;
    // without it the SCHEMAFULL table rejects every subagent spawn.
    DEFINE FIELD IF NOT EXISTS subagent_id ON TABLE managed_subagent TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE managed_subagent TYPE string;
    DEFINE FIELD IF NOT EXISTS id ON TABLE managed_subagent TYPE string;
    DEFINE FIELD IF NOT EXISTS name ON TABLE managed_subagent TYPE string;
    DEFINE FIELD IF NOT EXISTS role ON TABLE managed_subagent TYPE string;
    DEFINE FIELD IF NOT EXISTS objective ON TABLE managed_subagent TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS bot_name ON TABLE managed_subagent TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS parent_run_id ON TABLE managed_subagent TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS state ON TABLE managed_subagent TYPE string;
    DEFINE FIELD IF NOT EXISTS checkpoint ON TABLE managed_subagent TYPE string;
    DEFINE FIELD IF NOT EXISTS result ON TABLE managed_subagent TYPE string;
    DEFINE FIELD IF NOT EXISTS last_heartbeat_at ON TABLE managed_subagent TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE managed_subagent TYPE string;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE managed_subagent TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS managed_subagent_owner_name ON TABLE managed_subagent FIELDS owner_id, name UNIQUE;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS swarm SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE swarm TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE swarm TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS goal_id ON TABLE swarm TYPE option<record<goal>>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS name ON TABLE swarm TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS state ON TABLE swarm TYPE string DEFAULT 'planning';
    DEFINE FIELD IF NOT EXISTS strategy ON TABLE swarm TYPE string DEFAULT 'goal_dag';
    DEFINE FIELD IF NOT EXISTS max_concurrency ON TABLE swarm TYPE number DEFAULT 1;
    DEFINE FIELD IF NOT EXISTS budget ON TABLE swarm TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS plan_summary ON TABLE swarm TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS result ON TABLE swarm TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS error ON TABLE swarm TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS terminal_reason ON TABLE swarm TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS event_seq ON TABLE swarm TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE swarm TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE swarm TYPE datetime;
    DEFINE FIELD IF NOT EXISTS started_at ON TABLE swarm TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS ended_at ON TABLE swarm TYPE option<datetime>;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS swarm_plan_revision SCHEMAFULL
        CHANGEFEED 365d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE swarm_plan_revision TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE swarm_plan_revision TYPE string;
    DEFINE FIELD IF NOT EXISTS swarm_id ON TABLE swarm_plan_revision TYPE record<swarm>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS version ON TABLE swarm_plan_revision TYPE number;
    DEFINE FIELD IF NOT EXISTS base_version ON TABLE swarm_plan_revision TYPE number;
    DEFINE FIELD IF NOT EXISTS state ON TABLE swarm_plan_revision TYPE string;
    DEFINE FIELD IF NOT EXISTS plan_json ON TABLE swarm_plan_revision TYPE string;
    DEFINE FIELD IF NOT EXISTS rationale ON TABLE swarm_plan_revision TYPE string;
    DEFINE FIELD IF NOT EXISTS proposer ON TABLE swarm_plan_revision TYPE string;
    DEFINE FIELD IF NOT EXISTS reviewer ON TABLE swarm_plan_revision TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS review_note ON TABLE swarm_plan_revision TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE swarm_plan_revision TYPE datetime;
    DEFINE FIELD IF NOT EXISTS reviewed_at ON TABLE swarm_plan_revision TYPE option<datetime>;
    DEFINE INDEX IF NOT EXISTS swarm_plan_revision_version ON TABLE swarm_plan_revision FIELDS swarm_id, version UNIQUE;
    DEFINE INDEX IF NOT EXISTS swarm_plan_revision_state ON TABLE swarm_plan_revision FIELDS owner_id, swarm_id, state;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS swarm_member TYPE RELATION IN swarm OUT bot SCHEMAFULL;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE swarm_member TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS kind ON TABLE swarm_member TYPE string DEFAULT 'member';
    DEFINE FIELD IF NOT EXISTS weight ON TABLE swarm_member TYPE number DEFAULT 1;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE swarm_member TYPE datetime;
    DEFINE FIELD IF NOT EXISTS role ON TABLE swarm_member TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS state ON TABLE swarm_member TYPE string DEFAULT 'active';
    DEFINE FIELD IF NOT EXISTS joined_at ON TABLE swarm_member TYPE datetime;
    DEFINE INDEX IF NOT EXISTS swarm_member_edge ON TABLE swarm_member FIELDS in, out UNIQUE;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS tool_invocation SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE tool_invocation TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE tool_invocation TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE tool_invocation TYPE record<run>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS call_id ON TABLE tool_invocation TYPE string;
    DEFINE FIELD IF NOT EXISTS tool_name ON TABLE tool_invocation TYPE string;
    DEFINE FIELD IF NOT EXISTS args_digest ON TABLE tool_invocation TYPE string;
    DEFINE FIELD IF NOT EXISTS retry_safe ON TABLE tool_invocation TYPE bool DEFAULT false;
    DEFINE FIELD IF NOT EXISTS status ON TABLE tool_invocation TYPE string DEFAULT 'pending';
    DEFINE FIELD IF NOT EXISTS started_at ON TABLE tool_invocation TYPE datetime;
    DEFINE FIELD IF NOT EXISTS finished_at ON TABLE tool_invocation TYPE option<datetime>;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS tool_effect_reconciliation SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE tool_effect_reconciliation TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE tool_effect_reconciliation TYPE string;
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE tool_effect_reconciliation TYPE record<run>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS call_id ON TABLE tool_effect_reconciliation TYPE string;
    DEFINE FIELD IF NOT EXISTS disposition ON TABLE tool_effect_reconciliation TYPE string ASSERT $value IN ['applied','not_applied','still_uncertain'];
    DEFINE FIELD IF NOT EXISTS reviewer ON TABLE tool_effect_reconciliation TYPE string;
    DEFINE FIELD IF NOT EXISTS reason ON TABLE tool_effect_reconciliation TYPE string;
    DEFINE FIELD IF NOT EXISTS evidence_json ON TABLE tool_effect_reconciliation TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE tool_effect_reconciliation TYPE datetime;
    DEFINE INDEX IF NOT EXISTS tool_effect_reconciliation_lookup ON TABLE tool_effect_reconciliation FIELDS owner_id, run_id, call_id, created_at;
    
-- @phoenix-statement

    DEFINE INDEX IF NOT EXISTS tool_invocation_call ON TABLE tool_invocation
        FIELDS run_id, call_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS tool_invocation_lookup ON TABLE tool_invocation
        FIELDS owner_id, run_id, tool_name, args_digest, started_at;
    DEFINE INDEX IF NOT EXISTS tool_invocation_pending ON TABLE tool_invocation
        FIELDS owner_id, status;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS approval SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE approval TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE approval TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE approval TYPE option<record<run>>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE approval TYPE option<record<thread>>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS call_id ON TABLE approval TYPE string;
    DEFINE FIELD IF NOT EXISTS tool_name ON TABLE approval TYPE string;
    DEFINE FIELD IF NOT EXISTS arguments ON TABLE approval TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS args_redacted ON TABLE approval TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS argument_digest ON TABLE approval TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS risk ON TABLE approval TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS state ON TABLE approval TYPE string DEFAULT 'pending';
    DEFINE FIELD IF NOT EXISTS decided_by ON TABLE approval TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS decided_at ON TABLE approval TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS expires_at ON TABLE approval TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS consumed_at ON TABLE approval TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS decision_scope ON TABLE approval TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS note ON TABLE approval TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS reason ON TABLE approval TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE approval TYPE datetime;
    
-- @phoenix-statement

    DEFINE INDEX IF NOT EXISTS approval_pending ON TABLE approval FIELDS state, created_at;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS audit_event SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE audit_event TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE audit_event TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS outcome ON TABLE audit_event TYPE string;
    DEFINE FIELD IF NOT EXISTS subject ON TABLE audit_event TYPE string;
    DEFINE FIELD IF NOT EXISTS detail ON TABLE audit_event TYPE option<object>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE audit_event TYPE datetime;
    DEFINE FIELD IF NOT EXISTS seq ON TABLE audit_event TYPE int;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE audit_event TYPE string;
    DEFINE FIELD IF NOT EXISTS action ON TABLE audit_event TYPE string;
    DEFINE FIELD IF NOT EXISTS actor ON TABLE audit_event TYPE string;
    DEFINE FIELD IF NOT EXISTS actor_id ON TABLE audit_event TYPE string;
    DEFINE FIELD IF NOT EXISTS agent_id ON TABLE audit_event TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS session_id ON TABLE audit_event TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE audit_event TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS tool_name ON TABLE audit_event TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS tool_call_id ON TABLE audit_event TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS summary ON TABLE audit_event TYPE string;
    DEFINE FIELD IF NOT EXISTS source_id ON TABLE audit_event TYPE string;
    DEFINE FIELD IF NOT EXISTS source_sequence ON TABLE audit_event TYPE int;
    
-- @phoenix-statement

    DEFINE INDEX IF NOT EXISTS audit_event_created ON TABLE audit_event FIELDS created_at;
    DEFINE INDEX IF NOT EXISTS audit_event_seq ON TABLE audit_event FIELDS seq UNIQUE;
    DEFINE INDEX IF NOT EXISTS audit_event_source ON TABLE audit_event FIELDS source_id, source_sequence UNIQUE;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS audit_cursor SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS key ON TABLE audit_cursor TYPE string;
    DEFINE FIELD IF NOT EXISTS seq ON TABLE audit_cursor TYPE int;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS kv SCHEMAFULL
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS key ON TABLE kv TYPE string;
    DEFINE FIELD IF NOT EXISTS value ON TABLE kv TYPE string;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE kv TYPE datetime;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS usage_record SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE usage_record TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE usage_record TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE usage_record TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS provider ON TABLE usage_record TYPE string;
    DEFINE FIELD IF NOT EXISTS model ON TABLE usage_record TYPE string;
    DEFINE FIELD IF NOT EXISTS tokens_in ON TABLE usage_record TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS tokens_out ON TABLE usage_record TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS cached ON TABLE usage_record TYPE option<number>;
    DEFINE FIELD IF NOT EXISTS reasoning ON TABLE usage_record TYPE option<number>;
    DEFINE FIELD IF NOT EXISTS cost_micros ON TABLE usage_record TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS latency_ms ON TABLE usage_record TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS ok ON TABLE usage_record TYPE bool DEFAULT true;
    DEFINE FIELD IF NOT EXISTS error_kind ON TABLE usage_record TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE usage_record TYPE datetime;
    DEFINE INDEX IF NOT EXISTS usage_record_owner_record ON TABLE usage_record
        FIELDS owner_id, record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS usage_record_owner_run ON TABLE usage_record
        FIELDS owner_id, run_id;
    DEFINE INDEX IF NOT EXISTS usage_record_owner_created ON TABLE usage_record
        FIELDS owner_id, created_at;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS routing_decision SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE routing_decision TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE routing_decision TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE routing_decision TYPE option<record<run>>
        REFERENCE ON DELETE UNSET;
    DEFINE FIELD IF NOT EXISTS parent_run_id ON TABLE routing_decision TYPE option<record<run>>
        REFERENCE ON DELETE UNSET;
    DEFINE FIELD IF NOT EXISTS task_digest ON TABLE routing_decision TYPE string;
    DEFINE FIELD IF NOT EXISTS required_capabilities ON TABLE routing_decision TYPE string DEFAULT '[]';
    DEFINE FIELD IF NOT EXISTS candidates_json ON TABLE routing_decision TYPE string DEFAULT '[]';
    DEFINE FIELD IF NOT EXISTS selected_bot_id ON TABLE routing_decision TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS selected_bot_name ON TABLE routing_decision TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS method ON TABLE routing_decision TYPE string;
    DEFINE FIELD IF NOT EXISTS reason ON TABLE routing_decision TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE routing_decision TYPE datetime;
    
-- @phoenix-statement

    DEFINE INDEX IF NOT EXISTS routing_decision_owner ON TABLE routing_decision FIELDS owner_id, created_at;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS goal_loop SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE goal_loop TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE goal_loop TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE goal_loop TYPE record<thread>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS objective ON TABLE goal_loop TYPE string;
    DEFINE FIELD IF NOT EXISTS acceptance ON TABLE goal_loop TYPE string DEFAULT '[]';
    DEFINE FIELD IF NOT EXISTS state ON TABLE goal_loop TYPE string;
    DEFINE FIELD IF NOT EXISTS max_turns ON TABLE goal_loop TYPE int DEFAULT 4;
    DEFINE FIELD IF NOT EXISTS turns_used ON TABLE goal_loop TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS last_verdict ON TABLE goal_loop TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS last_reason ON TABLE goal_loop TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE goal_loop TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE goal_loop TYPE datetime;
    
-- @phoenix-statement

    DEFINE INDEX IF NOT EXISTS goal_loop_owner_thread ON TABLE goal_loop FIELDS owner_id, thread_id, created_at;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS goal_loop_turn SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE goal_loop_turn TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE goal_loop_turn TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS goal_loop_id ON TABLE goal_loop_turn TYPE record<goal_loop>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS turn ON TABLE goal_loop_turn TYPE int;
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE goal_loop_turn TYPE option<record<run>>
        REFERENCE ON DELETE UNSET;
    DEFINE FIELD IF NOT EXISTS verdict ON TABLE goal_loop_turn TYPE string;
    DEFINE FIELD IF NOT EXISTS reason ON TABLE goal_loop_turn TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS raw_verdict ON TABLE goal_loop_turn TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE goal_loop_turn TYPE datetime;
    
-- @phoenix-statement

    DEFINE INDEX IF NOT EXISTS goal_loop_turn_goal ON TABLE goal_loop_turn FIELDS goal_loop_id, turn;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS project SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE project TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE project TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS name ON TABLE project TYPE string;
    DEFINE FIELD IF NOT EXISTS description ON TABLE project TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS constitution ON TABLE project TYPE string;
    DEFINE FIELD IF NOT EXISTS phase ON TABLE project TYPE string DEFAULT 'discovery';
    DEFINE FIELD IF NOT EXISTS state ON TABLE project TYPE string DEFAULT 'active';
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE project TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE project TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS archived_at ON TABLE project TYPE option<datetime>;
    
-- @phoenix-statement

    DEFINE INDEX IF NOT EXISTS project_name ON TABLE project FIELDS owner_id, name UNIQUE;
    DEFINE INDEX IF NOT EXISTS project_state ON TABLE project FIELDS owner_id, state;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS project_decision SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE project_decision TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE project_decision TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS project_id ON TABLE project_decision TYPE record<project>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS title ON TABLE project_decision TYPE string;
    DEFINE FIELD IF NOT EXISTS detail ON TABLE project_decision TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS options ON TABLE project_decision TYPE string DEFAULT '[]';
    DEFINE FIELD IF NOT EXISTS state ON TABLE project_decision TYPE string DEFAULT 'open';
    DEFINE FIELD IF NOT EXISTS author ON TABLE project_decision TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE project_decision TYPE datetime;
    DEFINE FIELD IF NOT EXISTS decided_at ON TABLE project_decision TYPE option<datetime>;
    
-- @phoenix-statement

    DEFINE INDEX IF NOT EXISTS project_decision_project
        ON TABLE project_decision FIELDS project_id, created_at;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS project_lock SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE project_lock TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE project_lock TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS project_id ON TABLE project_lock TYPE record<project>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS resource ON TABLE project_lock TYPE string;
    DEFINE FIELD IF NOT EXISTS holder ON TABLE project_lock TYPE string;
    DEFINE FIELD IF NOT EXISTS state ON TABLE project_lock TYPE string DEFAULT 'held';
    DEFINE FIELD IF NOT EXISTS detail ON TABLE project_lock TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE project_lock TYPE datetime;
    DEFINE FIELD IF NOT EXISTS released_at ON TABLE project_lock TYPE option<datetime>;
    
-- @phoenix-statement

    DEFINE INDEX IF NOT EXISTS project_lock_resource
        ON TABLE project_lock FIELDS project_id, resource, state;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS project_lock_request SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE project_lock_request TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE project_lock_request TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS project_id ON TABLE project_lock_request TYPE record<project>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS resource ON TABLE project_lock_request TYPE string;
    DEFINE FIELD IF NOT EXISTS requester ON TABLE project_lock_request TYPE string;
    DEFINE FIELD IF NOT EXISTS state ON TABLE project_lock_request TYPE string DEFAULT 'pending';
    DEFINE FIELD IF NOT EXISTS reason ON TABLE project_lock_request TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE project_lock_request TYPE datetime;
    DEFINE FIELD IF NOT EXISTS resolved_at ON TABLE project_lock_request TYPE option<datetime>;
    
-- @phoenix-statement

    DEFINE INDEX IF NOT EXISTS project_lock_request_project
        ON TABLE project_lock_request FIELDS project_id, created_at;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS project_handoff SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE project_handoff TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE project_handoff TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS project_id ON TABLE project_handoff TYPE record<project>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS from_agent ON TABLE project_handoff TYPE string;
    DEFINE FIELD IF NOT EXISTS to_agent ON TABLE project_handoff TYPE string;
    DEFINE FIELD IF NOT EXISTS summary ON TABLE project_handoff TYPE string;
    DEFINE FIELD IF NOT EXISTS context ON TABLE project_handoff TYPE string DEFAULT '{}';
    DEFINE FIELD IF NOT EXISTS state ON TABLE project_handoff TYPE string DEFAULT 'offered';
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE project_handoff TYPE datetime;
    DEFINE FIELD IF NOT EXISTS accepted_at ON TABLE project_handoff TYPE option<datetime>;
    
-- @phoenix-statement

    DEFINE INDEX IF NOT EXISTS project_handoff_project
        ON TABLE project_handoff FIELDS project_id, created_at;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS project_conflict SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE project_conflict TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE project_conflict TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS project_id ON TABLE project_conflict TYPE record<project>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE project_conflict TYPE string;
    DEFINE FIELD IF NOT EXISTS subject ON TABLE project_conflict TYPE string;
    DEFINE FIELD IF NOT EXISTS resource ON TABLE project_conflict TYPE string;
    DEFINE FIELD IF NOT EXISTS agents ON TABLE project_conflict TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS detail ON TABLE project_conflict TYPE string DEFAULT '{}';
    DEFINE FIELD IF NOT EXISTS state ON TABLE project_conflict TYPE string DEFAULT 'open';
    DEFINE FIELD IF NOT EXISTS resolution ON TABLE project_conflict TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE project_conflict TYPE datetime;
    DEFINE FIELD IF NOT EXISTS resolved_at ON TABLE project_conflict TYPE option<datetime>;
    
-- @phoenix-statement

    DEFINE INDEX IF NOT EXISTS project_conflict_project
        ON TABLE project_conflict FIELDS project_id, created_at;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS project_checkpoint SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE project_checkpoint TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE project_checkpoint TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS project_id ON TABLE project_checkpoint TYPE record<project>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS label ON TABLE project_checkpoint TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS state ON TABLE project_checkpoint TYPE string DEFAULT 'active';
    DEFINE FIELD IF NOT EXISTS diff ON TABLE project_checkpoint TYPE string DEFAULT '{}';
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE project_checkpoint TYPE datetime;
    
-- @phoenix-statement

    DEFINE INDEX IF NOT EXISTS project_checkpoint_project
        ON TABLE project_checkpoint FIELDS project_id, created_at;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS project_crew SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE project_crew TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE project_crew TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS project_id ON TABLE project_crew TYPE record<project>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS agent ON TABLE project_crew TYPE string;
    DEFINE FIELD IF NOT EXISTS role ON TABLE project_crew TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS state ON TABLE project_crew TYPE string DEFAULT 'active';
    DEFINE FIELD IF NOT EXISTS joined_at ON TABLE project_crew TYPE datetime;
    
-- @phoenix-statement

    DEFINE INDEX IF NOT EXISTS project_crew_member
        ON TABLE project_crew FIELDS project_id, agent UNIQUE;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS project_presence SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE project_presence TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE project_presence TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS project_id ON TABLE project_presence TYPE record<project>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS agent ON TABLE project_presence TYPE string;
    DEFINE FIELD IF NOT EXISTS status ON TABLE project_presence TYPE string DEFAULT 'online';
    DEFINE FIELD IF NOT EXISTS last_seen_at ON TABLE project_presence TYPE datetime;
    
-- @phoenix-statement

    DEFINE INDEX IF NOT EXISTS project_presence_member
        ON TABLE project_presence FIELDS project_id, agent UNIQUE;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS project_event SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE project_event TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE project_event TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS project_id ON TABLE project_event TYPE record<project>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS seq ON TABLE project_event TYPE number;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE project_event TYPE string;
    DEFINE FIELD IF NOT EXISTS actor ON TABLE project_event TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS message ON TABLE project_event TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS payload ON TABLE project_event TYPE string DEFAULT '{}';
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE project_event TYPE datetime;
    
-- @phoenix-statement

    DEFINE INDEX IF NOT EXISTS project_event_seq
        ON TABLE project_event FIELDS project_id, seq UNIQUE;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS project_trajectory SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE project_trajectory TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE project_trajectory TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS project_id ON TABLE project_trajectory TYPE record<project>
        REFERENCE ON DELETE CASCADE;
    DEFINE FIELD IF NOT EXISTS goal_id ON TABLE project_trajectory TYPE string;
    DEFINE FIELD IF NOT EXISTS step ON TABLE project_trajectory TYPE number;
    DEFINE FIELD IF NOT EXISTS state ON TABLE project_trajectory TYPE string DEFAULT 'pending';
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE project_trajectory TYPE datetime;
    
-- @phoenix-statement

    DEFINE INDEX IF NOT EXISTS project_trajectory_goal
        ON TABLE project_trajectory FIELDS project_id, goal_id, step;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS task_swarm TYPE RELATION IN swarm OUT task SCHEMAFULL;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE task_swarm TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS kind ON TABLE task_swarm TYPE string DEFAULT 'assigned';
    DEFINE FIELD IF NOT EXISTS assigned_at ON TABLE task_swarm TYPE datetime;
    DEFINE FIELD IF NOT EXISTS assigned_bot ON TABLE task_swarm TYPE option<record<bot>>
        REFERENCE ON DELETE UNSET;
    
-- @phoenix-statement

    DEFINE INDEX IF NOT EXISTS task_swarm_edge ON TABLE task_swarm FIELDS in, out UNIQUE;
    -- A composite (in, out) index can only be used when `in` is constrained.
    -- Phoenix also queries by `out` alone (e.g. "which swarms own this task"),
    -- so those queries need a standalone index on `out`. Verified with EXPLAIN:
    -- this changes them from TableScan to IndexScan.
    DEFINE INDEX IF NOT EXISTS task_swarm_out ON TABLE task_swarm FIELDS out;
    DEFINE INDEX IF NOT EXISTS swarm_owner ON TABLE swarm FIELDS owner_id;
    DEFINE INDEX IF NOT EXISTS task_dep_out ON TABLE task_dep FIELDS out;
    DEFINE INDEX IF NOT EXISTS task_dep_in ON TABLE task_dep FIELDS in;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS review_scorecard SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE review_scorecard TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE review_scorecard TYPE string DEFAULT '__PHOENIX_LEGACY_OWNER__';
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE review_scorecard TYPE string;
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE review_scorecard TYPE string;
    DEFINE FIELD IF NOT EXISTS turn ON TABLE review_scorecard TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS verdict ON TABLE review_scorecard TYPE string;
    DEFINE FIELD IF NOT EXISTS goal_adherence ON TABLE review_scorecard TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS tool_efficiency ON TABLE review_scorecard TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS verification_evidence ON TABLE review_scorecard TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS what_worked ON TABLE review_scorecard TYPE string DEFAULT '';
    DEFINE FIELD IF NOT EXISTS what_failed ON TABLE review_scorecard TYPE string DEFAULT '';
    DEFINE FIELD IF NOT EXISTS next_turn_improvement ON TABLE review_scorecard TYPE string DEFAULT '';
    DEFINE FIELD IF NOT EXISTS proposals ON TABLE review_scorecard TYPE array<string> DEFAULT [];
    DEFINE FIELD IF NOT EXISTS model ON TABLE review_scorecard TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS duration_ms ON TABLE review_scorecard TYPE number DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE review_scorecard TYPE datetime;
    
-- @phoenix-statement

    DEFINE INDEX IF NOT EXISTS review_scorecard_owner_thread ON TABLE review_scorecard FIELDS owner_id, thread_id, created_at;
    DEFINE INDEX IF NOT EXISTS review_scorecard_owner_recent ON TABLE review_scorecard FIELDS owner_id, created_at;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS ops_notification SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE ops_notification TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE ops_notification TYPE string;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE ops_notification TYPE string;
    DEFINE FIELD IF NOT EXISTS title ON TABLE ops_notification TYPE string;
    DEFINE FIELD IF NOT EXISTS body ON TABLE ops_notification TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS subject ON TABLE ops_notification TYPE string DEFAULT '{}';
    DEFINE FIELD IF NOT EXISTS state ON TABLE ops_notification TYPE string
        ASSERT $value IN ['unread', 'read'];
    DEFINE FIELD IF NOT EXISTS read_at ON TABLE ops_notification TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE ops_notification TYPE string;
    DEFINE INDEX IF NOT EXISTS ops_notification_owner_record ON TABLE ops_notification
        FIELDS owner_id, record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS ops_notification_owner_state_created ON TABLE ops_notification
        FIELDS owner_id, state, created_at;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS ops_notification_preference SCHEMAFULL
        CHANGEFEED 30d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE ops_notification_preference TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE ops_notification_preference TYPE string;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE ops_notification_preference TYPE string;
    DEFINE FIELD IF NOT EXISTS enabled ON TABLE ops_notification_preference TYPE bool DEFAULT true;
    DEFINE FIELD IF NOT EXISTS channel ON TABLE ops_notification_preference TYPE string DEFAULT 'inapp';
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE ops_notification_preference TYPE string;
    DEFINE INDEX IF NOT EXISTS ops_notification_preference_owner_kind ON TABLE ops_notification_preference
        FIELDS owner_id, kind UNIQUE;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS benchmark_result SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE benchmark_result TYPE string;
    DEFINE FIELD IF NOT EXISTS suite ON TABLE benchmark_result TYPE string;
    DEFINE FIELD IF NOT EXISTS score ON TABLE benchmark_result TYPE float ASSERT $value >= 0 AND $value <= 1;
    DEFINE FIELD IF NOT EXISTS cases ON TABLE benchmark_result TYPE string;
    DEFINE FIELD IF NOT EXISTS passed ON TABLE benchmark_result TYPE int;
    DEFINE FIELD IF NOT EXISTS failed ON TABLE benchmark_result TYPE int;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE benchmark_result TYPE string;
    DEFINE INDEX IF NOT EXISTS benchmark_result_record_id ON TABLE benchmark_result FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS benchmark_result_suite_created ON TABLE benchmark_result FIELDS suite, created_at;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS credential_request SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE credential_request TYPE string;
    DEFINE FIELD IF NOT EXISTS provider ON TABLE credential_request TYPE string;
    DEFINE FIELD IF NOT EXISTS name ON TABLE credential_request TYPE string;
    DEFINE FIELD IF NOT EXISTS reason ON TABLE credential_request TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS state ON TABLE credential_request TYPE string ASSERT $value IN ['pending', 'supplied', 'cleared'];
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE credential_request TYPE string;
    DEFINE FIELD IF NOT EXISTS resolved_at ON TABLE credential_request TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS credential_request_record_id ON TABLE credential_request FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS credential_request_state_created ON TABLE credential_request FIELDS state, created_at;
    
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS rsi_prediction SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE rsi_prediction TYPE string;
    DEFINE FIELD IF NOT EXISTS predicted ON TABLE rsi_prediction TYPE float ASSERT $value >= 0 AND $value <= 1;
    DEFINE FIELD IF NOT EXISTS outcome ON TABLE rsi_prediction TYPE option<bool>;
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE rsi_prediction TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE rsi_prediction TYPE string;
    DEFINE FIELD IF NOT EXISTS resolved_at ON TABLE rsi_prediction TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS rsi_prediction_record_id ON TABLE rsi_prediction FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS rsi_prediction_created ON TABLE rsi_prediction FIELDS created_at;
    DEFINE TABLE IF NOT EXISTS repair_attempt SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE repair_attempt TYPE string;
    DEFINE FIELD IF NOT EXISTS loop_id ON TABLE repair_attempt TYPE string;
    DEFINE FIELD IF NOT EXISTS iteration ON TABLE repair_attempt TYPE int ASSERT $value >= 1;
    DEFINE FIELD IF NOT EXISTS command ON TABLE repair_attempt TYPE string;
    DEFINE FIELD IF NOT EXISTS outcome ON TABLE repair_attempt TYPE string ASSERT $value IN ['passed', 'failed', 'error'];
    DEFINE FIELD IF NOT EXISTS failure_class ON TABLE repair_attempt TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS detail ON TABLE repair_attempt TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE repair_attempt TYPE string;
    DEFINE INDEX IF NOT EXISTS repair_attempt_record_id ON TABLE repair_attempt FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS repair_attempt_loop_iteration ON TABLE repair_attempt FIELDS loop_id, iteration;
    DEFINE TABLE IF NOT EXISTS repair_handoff SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE repair_handoff TYPE string;
    DEFINE FIELD IF NOT EXISTS loop_id ON TABLE repair_handoff TYPE string;
    DEFINE FIELD IF NOT EXISTS reason ON TABLE repair_handoff TYPE string;
    DEFINE FIELD IF NOT EXISTS summary ON TABLE repair_handoff TYPE string;
    DEFINE FIELD IF NOT EXISTS attempts ON TABLE repair_handoff TYPE int;
    DEFINE FIELD IF NOT EXISTS state ON TABLE repair_handoff TYPE string ASSERT $value IN ['open', 'resolved'];
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE repair_handoff TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE repair_handoff TYPE string;
    DEFINE FIELD IF NOT EXISTS resolved_at ON TABLE repair_handoff TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS resolution ON TABLE repair_handoff TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS repair_handoff_record_id ON TABLE repair_handoff FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS repair_handoff_state_created ON TABLE repair_handoff FIELDS state, created_at;
    DEFINE TABLE IF NOT EXISTS phoenix_estop SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE phoenix_estop TYPE string;
    DEFINE FIELD IF NOT EXISTS scope ON TABLE phoenix_estop TYPE string ASSERT $value IN ['global', 'owner'];
    DEFINE FIELD IF NOT EXISTS reason ON TABLE phoenix_estop TYPE string ASSERT string::len($value) > 0 AND string::len($value) <= 2000;
    DEFINE FIELD IF NOT EXISTS raised_by ON TABLE phoenix_estop TYPE string;
    DEFINE FIELD IF NOT EXISTS state ON TABLE phoenix_estop TYPE string ASSERT $value IN ['active', 'cleared'];
    DEFINE FIELD IF NOT EXISTS active_scope ON TABLE phoenix_estop TYPE option<string> VALUE IF state = 'active' { scope } ELSE { NONE };
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE phoenix_estop TYPE string;
    DEFINE FIELD IF NOT EXISTS cleared_at ON TABLE phoenix_estop TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS cleared_by ON TABLE phoenix_estop TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS note ON TABLE phoenix_estop TYPE option<string> ASSERT $value = NONE OR string::len($value) <= 2000;
    DEFINE INDEX IF NOT EXISTS phoenix_estop_record_id ON TABLE phoenix_estop FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS phoenix_estop_active_scope ON TABLE phoenix_estop FIELDS active_scope UNIQUE;
    DEFINE INDEX IF NOT EXISTS phoenix_estop_created ON TABLE phoenix_estop FIELDS created_at;
    