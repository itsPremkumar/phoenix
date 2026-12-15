-- Phoenix schema migration: 0117_reapply_deferred_schema_ddl.surql
--
-- A normal boot defers a whole statement group when it is listed in
-- DATA_BACKFILL_GROUPS, because the group also carries a reviewed data UPDATE.
-- That skipped the group's schema DDL too, so a fresh boot recorded version 4/16
-- as applied while leaving thread, mcp_task and the artifact/capability tables
-- incomplete. This migration reissues ONLY the idempotent DDL of those groups:
--   0004_core group 1    - thread table, fields and thread_session_name index
--   0004_core group 35   - mcp_task table, fields and indexes
--   0016_artifact group 0 - the 21 artifact/capability tables, fields and indexes
-- The data UPDATEs stay deferred in schema_backfill and run from `phoenix db
-- migrate`. Every definition is IF NOT EXISTS, never OVERWRITE: the later
-- 0109 permission posture and 0110 typed definitions stay authoritative.
-- The thread owner default is the historical quoted literal rewritten by the
-- owner substitution (as in 0110), not a legacy token, so this file needs no
-- pre-token checksum pin.

-- @phoenix-statement

DEFINE TABLE IF NOT EXISTS thread SCHEMAFULL
        CHANGEFEED 7d
        PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE thread TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE thread TYPE string DEFAULT '__legacy__';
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
    DEFINE INDEX IF NOT EXISTS thread_session_name ON TABLE thread FIELDS session_name UNIQUE;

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
    DEFINE FIELD IF NOT EXISTS notification_capacity_wait_count ON TABLE mcp_task TYPE int DEFAULT 0;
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

DEFINE TABLE IF NOT EXISTS artifact_lineage_guard SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE artifact_lineage_guard TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE artifact_lineage_guard TYPE string;
    DEFINE FIELD IF NOT EXISTS path ON TABLE artifact_lineage_guard TYPE string;
    DEFINE FIELD IF NOT EXISTS sequence ON TABLE artifact_lineage_guard TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE artifact_lineage_guard TYPE datetime;
    DEFINE INDEX IF NOT EXISTS artifact_lineage_guard_owner_path ON TABLE artifact_lineage_guard FIELDS owner_id, path UNIQUE;
    DEFINE TABLE IF NOT EXISTS artifact_lineage SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE artifact_lineage TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE artifact_lineage TYPE string;
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE artifact_lineage TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE artifact_lineage TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS path ON TABLE artifact_lineage TYPE string;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE artifact_lineage TYPE string;
    DEFINE FIELD IF NOT EXISTS digest ON TABLE artifact_lineage TYPE string;
    DEFINE FIELD IF NOT EXISTS previous_digest ON TABLE artifact_lineage TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS sequence ON TABLE artifact_lineage TYPE int DEFAULT 0;
    DEFINE FIELD IF NOT EXISTS tool ON TABLE artifact_lineage TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS bytes ON TABLE artifact_lineage TYPE int;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE artifact_lineage TYPE datetime;
    DEFINE INDEX IF NOT EXISTS artifact_lineage_owner_path ON TABLE artifact_lineage FIELDS owner_id, path, sequence;
    DEFINE INDEX IF NOT EXISTS artifact_lineage_owner_run ON TABLE artifact_lineage FIELDS owner_id, run_id, created_at;
    DEFINE TABLE IF NOT EXISTS file_write_intent SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE file_write_intent TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE file_write_intent TYPE string;
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE file_write_intent TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE file_write_intent TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS path ON TABLE file_write_intent TYPE string;
    DEFINE FIELD IF NOT EXISTS scope_prefix ON TABLE file_write_intent TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS recursive ON TABLE file_write_intent TYPE bool DEFAULT false;
    DEFINE FIELD IF NOT EXISTS operation ON TABLE file_write_intent TYPE string;
    DEFINE FIELD IF NOT EXISTS tool ON TABLE file_write_intent TYPE string;
    DEFINE FIELD IF NOT EXISTS state ON TABLE file_write_intent TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE file_write_intent TYPE datetime;
    DEFINE FIELD IF NOT EXISTS heartbeat_at ON TABLE file_write_intent TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS finished_at ON TABLE file_write_intent TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS reconciled_by ON TABLE file_write_intent TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS resolution_reason ON TABLE file_write_intent TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS file_write_intent_owner_path_state ON TABLE file_write_intent FIELDS owner_id, path, state, created_at;
    DEFINE INDEX IF NOT EXISTS file_write_intent_record ON TABLE file_write_intent FIELDS record_id UNIQUE;

    DEFINE TABLE IF NOT EXISTS file_write_intent_resolution SCHEMAFULL CHANGEFEED 365d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE file_write_intent_resolution TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE file_write_intent_resolution TYPE string;
    DEFINE FIELD IF NOT EXISTS intent_id ON TABLE file_write_intent_resolution TYPE string;
    DEFINE FIELD IF NOT EXISTS actor ON TABLE file_write_intent_resolution TYPE string;
    DEFINE FIELD IF NOT EXISTS outcome ON TABLE file_write_intent_resolution TYPE string;
    DEFINE FIELD IF NOT EXISTS reason ON TABLE file_write_intent_resolution TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE file_write_intent_resolution TYPE datetime;
    DEFINE INDEX IF NOT EXISTS file_write_intent_resolution_record ON TABLE file_write_intent_resolution FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS file_write_intent_resolution_owner_time ON TABLE file_write_intent_resolution FIELDS owner_id, created_at;

    // ----------------------------------------------------- plan evolution
    DEFINE TABLE IF NOT EXISTS plan_revision SCHEMAFULL CHANGEFEED 30d;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE plan_revision TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE plan_revision TYPE string;
    DEFINE FIELD IF NOT EXISTS goal_id ON TABLE plan_revision TYPE string;
    DEFINE FIELD IF NOT EXISTS parent_revision_id ON TABLE plan_revision TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS revision_no ON TABLE plan_revision TYPE int;
    DEFINE FIELD IF NOT EXISTS status ON TABLE plan_revision TYPE string;
    DEFINE FIELD IF NOT EXISTS changes ON TABLE plan_revision TYPE string;
    DEFINE FIELD IF NOT EXISTS dag_valid ON TABLE plan_revision TYPE bool;
    DEFINE FIELD IF NOT EXISTS applied_at ON TABLE plan_revision TYPE option<datetime>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE plan_revision TYPE datetime;
    DEFINE FIELD IF NOT EXISTS note ON TABLE plan_revision TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS plan_revision_record ON TABLE plan_revision FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS plan_revision_goal ON TABLE plan_revision FIELDS owner_id, goal_id, revision_no;

    // ----------------------------------------------------- assessment ledger
    DEFINE TABLE IF NOT EXISTS assessment SCHEMAFULL CHANGEFEED 30d;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE assessment TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE assessment TYPE string;
    DEFINE FIELD IF NOT EXISTS goal_id ON TABLE assessment TYPE string;
    DEFINE FIELD IF NOT EXISTS metric ON TABLE assessment TYPE string;
    DEFINE FIELD IF NOT EXISTS direction ON TABLE assessment TYPE string;
    DEFINE FIELD IF NOT EXISTS baseline ON TABLE assessment TYPE float;
    DEFINE FIELD IF NOT EXISTS target ON TABLE assessment TYPE float;
    DEFINE FIELD IF NOT EXISTS stop_rule ON TABLE assessment TYPE string;
    DEFINE FIELD IF NOT EXISTS iterations ON TABLE assessment TYPE int;
    DEFINE FIELD IF NOT EXISTS converged ON TABLE assessment TYPE bool;
    DEFINE FIELD IF NOT EXISTS last_measured ON TABLE assessment TYPE option<float>;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE assessment TYPE datetime;
    DEFINE INDEX IF NOT EXISTS assessment_record ON TABLE assessment FIELDS record_id UNIQUE;

    DEFINE TABLE IF NOT EXISTS assessment_iteration SCHEMAFULL CHANGEFEED 30d;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE assessment_iteration TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE assessment_iteration TYPE string;
    DEFINE FIELD IF NOT EXISTS goal_id ON TABLE assessment_iteration TYPE string;
    DEFINE FIELD IF NOT EXISTS step ON TABLE assessment_iteration TYPE int;
    DEFINE FIELD IF NOT EXISTS baseline ON TABLE assessment_iteration TYPE float;
    DEFINE FIELD IF NOT EXISTS target ON TABLE assessment_iteration TYPE float;
    DEFINE FIELD IF NOT EXISTS evidence ON TABLE assessment_iteration TYPE string;
    DEFINE FIELD IF NOT EXISTS action ON TABLE assessment_iteration TYPE string;
    DEFINE FIELD IF NOT EXISTS measured ON TABLE assessment_iteration TYPE float;
    DEFINE FIELD IF NOT EXISTS delta ON TABLE assessment_iteration TYPE float;
    DEFINE FIELD IF NOT EXISTS stopped ON TABLE assessment_iteration TYPE bool;
    DEFINE FIELD IF NOT EXISTS reason ON TABLE assessment_iteration TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE assessment_iteration TYPE datetime;
    DEFINE INDEX IF NOT EXISTS assessment_iteration_record ON TABLE assessment_iteration FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS assessment_iteration_goal ON TABLE assessment_iteration FIELDS owner_id, goal_id, step;

    // ----------------------------------------------------- scope registry
    DEFINE TABLE IF NOT EXISTS scope_grant SCHEMAFULL CHANGEFEED 30d;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE scope_grant TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE scope_grant TYPE string;
    DEFINE FIELD IF NOT EXISTS scope_id ON TABLE scope_grant TYPE string;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE scope_grant TYPE string;
    DEFINE FIELD IF NOT EXISTS target ON TABLE scope_grant TYPE string;
    DEFINE FIELD IF NOT EXISTS access ON TABLE scope_grant TYPE string;
    DEFINE FIELD IF NOT EXISTS note ON TABLE scope_grant TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE scope_grant TYPE datetime;
    DEFINE INDEX IF NOT EXISTS scope_grant_record ON TABLE scope_grant FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS scope_grant_scope ON TABLE scope_grant FIELDS owner_id, scope_id;

    // ----------------------------------------------------- worktrees
    DEFINE TABLE IF NOT EXISTS worktree SCHEMAFULL CHANGEFEED 30d;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE worktree TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE worktree TYPE string;
    DEFINE FIELD IF NOT EXISTS scope_id ON TABLE worktree TYPE string;
    DEFINE FIELD IF NOT EXISTS base_branch ON TABLE worktree TYPE string;
    DEFINE FIELD IF NOT EXISTS branch ON TABLE worktree TYPE string;
    DEFINE FIELD IF NOT EXISTS path ON TABLE worktree TYPE string;
    DEFINE FIELD IF NOT EXISTS assignee ON TABLE worktree TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS status ON TABLE worktree TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE worktree TYPE datetime;
    DEFINE INDEX IF NOT EXISTS worktree_record ON TABLE worktree FIELDS record_id UNIQUE;

    DEFINE TABLE IF NOT EXISTS worktree_change SCHEMAFULL CHANGEFEED 30d;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE worktree_change TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE worktree_change TYPE string;
    DEFINE FIELD IF NOT EXISTS worktree_id ON TABLE worktree_change TYPE string;
    DEFINE FIELD IF NOT EXISTS path ON TABLE worktree_change TYPE string;
    DEFINE FIELD IF NOT EXISTS change ON TABLE worktree_change TYPE string;
    DEFINE FIELD IF NOT EXISTS conflicted ON TABLE worktree_change TYPE bool;
    DEFINE INDEX IF NOT EXISTS worktree_change_record ON TABLE worktree_change FIELDS record_id UNIQUE;

    DEFINE TABLE IF NOT EXISTS worktree_integration SCHEMAFULL CHANGEFEED 30d;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE worktree_integration TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE worktree_integration TYPE string;
    DEFINE FIELD IF NOT EXISTS worktree_id ON TABLE worktree_integration TYPE string;
    DEFINE FIELD IF NOT EXISTS outcome ON TABLE worktree_integration TYPE string;
    DEFINE FIELD IF NOT EXISTS files_integrated ON TABLE worktree_integration TYPE int;
    DEFINE FIELD IF NOT EXISTS conflicts ON TABLE worktree_integration TYPE int;
    DEFINE FIELD IF NOT EXISTS summary ON TABLE worktree_integration TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE worktree_integration TYPE datetime;
    DEFINE INDEX IF NOT EXISTS worktree_integration_record ON TABLE worktree_integration FIELDS record_id UNIQUE;

    // ----------------------------------------------------- session snapshots
    DEFINE TABLE IF NOT EXISTS session_snapshot SCHEMAFULL CHANGEFEED 30d;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE session_snapshot TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE session_snapshot TYPE string;
    DEFINE FIELD IF NOT EXISTS session_id ON TABLE session_snapshot TYPE string;
    DEFINE FIELD IF NOT EXISTS goal_id ON TABLE session_snapshot TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS version ON TABLE session_snapshot TYPE int;
    DEFINE FIELD IF NOT EXISTS state ON TABLE session_snapshot TYPE string;
    DEFINE FIELD IF NOT EXISTS checksum ON TABLE session_snapshot TYPE string;
    DEFINE FIELD IF NOT EXISTS current ON TABLE session_snapshot TYPE bool;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE session_snapshot TYPE datetime;
    DEFINE INDEX IF NOT EXISTS session_snapshot_record ON TABLE session_snapshot FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS session_snapshot_session ON TABLE session_snapshot FIELDS owner_id, session_id, current;

    DEFINE TABLE IF NOT EXISTS snapshot_import SCHEMAFULL CHANGEFEED 30d;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE snapshot_import TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE snapshot_import TYPE string;
    DEFINE FIELD IF NOT EXISTS adapter ON TABLE snapshot_import TYPE string;
    DEFINE FIELD IF NOT EXISTS external_id ON TABLE snapshot_import TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS normalized_state ON TABLE snapshot_import TYPE string;
    DEFINE FIELD IF NOT EXISTS findings ON TABLE snapshot_import TYPE array;
    DEFINE FIELD IF NOT EXISTS review ON TABLE snapshot_import TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE snapshot_import TYPE datetime;
    DEFINE INDEX IF NOT EXISTS snapshot_import_record ON TABLE snapshot_import FIELDS record_id UNIQUE;

    // ----------------------------------------------------- provider diagnostics
    DEFINE TABLE IF NOT EXISTS provider_diagnostic SCHEMAFULL CHANGEFEED 90d;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE provider_diagnostic TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE provider_diagnostic TYPE string;
    DEFINE FIELD IF NOT EXISTS provider ON TABLE provider_diagnostic TYPE string;
    DEFINE FIELD IF NOT EXISTS model ON TABLE provider_diagnostic TYPE string;
    DEFINE FIELD IF NOT EXISTS failure_class ON TABLE provider_diagnostic TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS status ON TABLE provider_diagnostic TYPE option<int>;
    DEFINE FIELD IF NOT EXISTS latency_ms ON TABLE provider_diagnostic TYPE int;
    DEFINE FIELD IF NOT EXISTS attempt ON TABLE provider_diagnostic TYPE int;
    DEFINE FIELD IF NOT EXISTS recovered ON TABLE provider_diagnostic TYPE bool;
    DEFINE FIELD IF NOT EXISTS detail ON TABLE provider_diagnostic TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE provider_diagnostic TYPE datetime;
    DEFINE INDEX IF NOT EXISTS provider_diagnostic_record ON TABLE provider_diagnostic FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS provider_diagnostic_provider ON TABLE provider_diagnostic FIELDS owner_id, provider, created_at;

    DEFINE TABLE IF NOT EXISTS provider_route SCHEMAFULL CHANGEFEED 365d;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE provider_route TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE provider_route TYPE string;
    DEFINE FIELD IF NOT EXISTS capability ON TABLE provider_route TYPE string;
    DEFINE FIELD IF NOT EXISTS providers ON TABLE provider_route TYPE array;
    DEFINE FIELD IF NOT EXISTS max_attempts ON TABLE provider_route TYPE int;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE provider_route TYPE datetime;
    DEFINE INDEX IF NOT EXISTS provider_route_record ON TABLE provider_route FIELDS record_id UNIQUE;

    // ----------------------------------------------------- run recovery
    DEFINE TABLE IF NOT EXISTS run_recovery SCHEMAFULL CHANGEFEED 30d;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE run_recovery TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE run_recovery TYPE string;
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE run_recovery TYPE string;
    DEFINE FIELD IF NOT EXISTS checkpoint_id ON TABLE run_recovery TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS status ON TABLE run_recovery TYPE string;
    DEFINE FIELD IF NOT EXISTS ambiguous ON TABLE run_recovery TYPE int;
    DEFINE FIELD IF NOT EXISTS reconciled ON TABLE run_recovery TYPE int;
    DEFINE FIELD IF NOT EXISTS note ON TABLE run_recovery TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE run_recovery TYPE datetime;
    DEFINE INDEX IF NOT EXISTS run_recovery_record ON TABLE run_recovery FIELDS record_id UNIQUE;

    DEFINE TABLE IF NOT EXISTS ambiguous_outcome SCHEMAFULL CHANGEFEED 30d;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE ambiguous_outcome TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE ambiguous_outcome TYPE string;
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE ambiguous_outcome TYPE string;
    DEFINE FIELD IF NOT EXISTS tool ON TABLE ambiguous_outcome TYPE string;
    DEFINE FIELD IF NOT EXISTS call_id ON TABLE ambiguous_outcome TYPE string;
    DEFINE FIELD IF NOT EXISTS observed ON TABLE ambiguous_outcome TYPE string;
    DEFINE FIELD IF NOT EXISTS resolution ON TABLE ambiguous_outcome TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE ambiguous_outcome TYPE datetime;
    DEFINE INDEX IF NOT EXISTS ambiguous_outcome_record ON TABLE ambiguous_outcome FIELDS record_id UNIQUE;

    // ----------------------------------------------------- background runs
    DEFINE TABLE IF NOT EXISTS background_run SCHEMAFULL CHANGEFEED 30d;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE background_run TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE background_run TYPE string;
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE background_run TYPE string;
    DEFINE FIELD IF NOT EXISTS goal_id ON TABLE background_run TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS state ON TABLE background_run TYPE string;
    DEFINE FIELD IF NOT EXISTS budget ON TABLE background_run TYPE string;
    DEFINE FIELD IF NOT EXISTS steps ON TABLE background_run TYPE int;
    DEFINE FIELD IF NOT EXISTS tokens ON TABLE background_run TYPE int;
    DEFINE FIELD IF NOT EXISTS cost_micros ON TABLE background_run TYPE int;
    DEFINE FIELD IF NOT EXISTS progress ON TABLE background_run TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS started_at ON TABLE background_run TYPE int;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE background_run TYPE datetime;
    DEFINE INDEX IF NOT EXISTS background_run_record ON TABLE background_run FIELDS record_id UNIQUE;

    DEFINE TABLE IF NOT EXISTS run_progress SCHEMAFULL CHANGEFEED 30d;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE run_progress TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE run_progress TYPE string;
    DEFINE FIELD IF NOT EXISTS background_run_id ON TABLE run_progress TYPE string;
    DEFINE FIELD IF NOT EXISTS steps ON TABLE run_progress TYPE int;
    DEFINE FIELD IF NOT EXISTS tokens ON TABLE run_progress TYPE int;
    DEFINE FIELD IF NOT EXISTS cost_micros ON TABLE run_progress TYPE int;
    DEFINE FIELD IF NOT EXISTS message ON TABLE run_progress TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE run_progress TYPE datetime;
    DEFINE INDEX IF NOT EXISTS run_progress_record ON TABLE run_progress FIELDS record_id UNIQUE;

    // ----------------------------------------------------- capability ledger
    // The durable home of every capability added for Alpha frontend parity.
    // `body_json` is deliberately opaque: the ledger guarantees durability,
    // ordering and owner isolation, while each capability owns its payload shape.
    DEFINE TABLE IF NOT EXISTS capability_doc SCHEMAFULL CHANGEFEED 30d;
    DEFINE FIELD IF NOT EXISTS collection ON TABLE capability_doc TYPE string;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE capability_doc TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE capability_doc TYPE string;
    DEFINE FIELD IF NOT EXISTS state ON TABLE capability_doc TYPE string;
    DEFINE FIELD IF NOT EXISTS version ON TABLE capability_doc TYPE int;
    DEFINE FIELD IF NOT EXISTS body_json ON TABLE capability_doc TYPE string;
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE capability_doc TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE capability_doc TYPE datetime;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE capability_doc TYPE datetime;
    DEFINE INDEX IF NOT EXISTS capability_doc_owner ON TABLE capability_doc FIELDS owner_id, collection, record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS capability_doc_state ON TABLE capability_doc FIELDS owner_id, collection, state;
    DEFINE INDEX IF NOT EXISTS capability_doc_thread ON TABLE capability_doc FIELDS owner_id, collection, thread_id, updated_at;
    // Internal lifecycle recovery scans across owners but only for a bounded
    // collection/state page. This additive index is reversible with:
    // REMOVE INDEX IF EXISTS capability_doc_recovery ON TABLE capability_doc;
    DEFINE INDEX IF NOT EXISTS capability_doc_recovery ON TABLE capability_doc FIELDS collection, state, updated_at, owner_id, record_id;

    DEFINE TABLE IF NOT EXISTS capability_doc_event SCHEMAFULL CHANGEFEED 30d;
    DEFINE FIELD IF NOT EXISTS event_id ON TABLE capability_doc_event TYPE string;
    DEFINE FIELD IF NOT EXISTS collection ON TABLE capability_doc_event TYPE string;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE capability_doc_event TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE capability_doc_event TYPE string;
    DEFINE FIELD IF NOT EXISTS seq ON TABLE capability_doc_event TYPE int;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE capability_doc_event TYPE string;
    DEFINE FIELD IF NOT EXISTS body_json ON TABLE capability_doc_event TYPE string;
    DEFINE FIELD IF NOT EXISTS at ON TABLE capability_doc_event TYPE datetime;
    DEFINE INDEX IF NOT EXISTS capability_doc_event_event ON TABLE capability_doc_event FIELDS event_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS capability_doc_event_seq ON TABLE capability_doc_event FIELDS owner_id, collection, record_id, seq UNIQUE;
