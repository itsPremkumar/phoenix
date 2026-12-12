-- Phoenix schema migration: 0110_schema_typing.surql
-- Schema typing and tenant invariants from the survey (docs/consolidation/audits/).
-- Append-only: no applied migration is edited. Every statement is idempotent
-- (backfills are guarded by their WHERE clause, definitions use OVERWRITE or
-- IF NOT EXISTS).
--
-- Owner invariant: every owner-carrying table in the surveyed files
-- (0008_evolution, 0004_core, 0013_group_graph, 0021_unification) rejects an
-- empty owner. Nullable owner fields stay nullable (global jobs, admin groups,
-- plugin callers passing NONE) but reject the empty string; run/task/goal drop
-- their legacy DEFAULT so a missing owner is rejected too.
--
-- phoenix_group name uniqueness is already (owner_id, name) UNIQUE from 0108 in
-- this branch, so it is not repeated here.
-- @phoenix-statement

    -- Backfill before asserting: legacy rows without an owner become the legacy owner.
    UPDATE agent_message SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE approval SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE audit_event SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE automation SET owner_id = '__legacy__' WHERE owner_id = '';
    UPDATE bot SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE bot_model_config SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE bot_profile_proposal SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE bot_profile_revision SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE bot_routine SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE cron_job SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE cron_job_run SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE evolution_candidate SET owner_id = '__legacy__' WHERE owner_id = '';
    UPDATE evolution_decision SET owner_id = '__legacy__' WHERE owner_id = '';
    UPDATE evolution_evaluation SET owner_id = '__legacy__' WHERE owner_id = '';
    UPDATE evolution_example SET owner_id = '__legacy__' WHERE owner_id = '';
    UPDATE evolution_experiment SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE evolution_trace SET owner_id = '__legacy__' WHERE owner_id = '';
    UPDATE evolution_version SET owner_id = '__legacy__' WHERE owner_id = '';
    UPDATE goal SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE goal_assessment SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE goal_assessment_iteration SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE goal_contract SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE goal_loop SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE goal_loop_turn SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE lane_state SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE learning_entry SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE managed_subagent SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE mcp_task SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE message SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE operator_pref SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE ops_notification SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE ops_notification_preference SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE phoenix_group SET owner_id = '__legacy__' WHERE owner_id = '';
    UPDATE plugin_state SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE project SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE project_checkpoint SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE project_conflict SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE project_crew SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE project_decision SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE project_event SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE project_handoff SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE project_lock SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE project_lock_request SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE project_presence SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE project_trajectory SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE prompt_history SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE prompt_template SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE queued_message SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE read_cursor SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE recipe_doc SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE repair_handoff SET owner_id = '__legacy__' WHERE owner_id = '';
    UPDATE review_scorecard SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE roaming_node SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE routing_decision SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE run SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE run_event SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE scheduled_job SET owner_id = '__legacy__' WHERE owner_id = '';
    UPDATE skill_doc SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE soul_doc SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE swarm SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE swarm_member SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE swarm_plan_revision SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE task SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE task_event SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE task_route SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE task_run SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE task_swarm SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE thread SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE thread_agent_message SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE thread_agent_roster SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE thread_artifact SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE thread_branch SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE thread_feedback SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE thread_history SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE thread_scheduled_task SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE thread_state SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE thread_suggestion SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE thread_upload SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE tool_effect_reconciliation SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE tool_invocation SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE unification_audit SET owner_id = '__legacy__' WHERE owner_id = '';
    UPDATE usage_record SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE war_room SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE war_room_contribution SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE workflow_gate SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';
    UPDATE workforce_event SET owner_id = '__legacy__' WHERE owner_id = NONE OR owner_id = '';

-- @phoenix-statement

    -- Owner invariant (see header).
    DEFINE FIELD OVERWRITE owner_id ON TABLE agent_message TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE approval TYPE string DEFAULT '__legacy__' ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE audit_event TYPE string DEFAULT '__legacy__' ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE automation TYPE option<string> ASSERT $value = NONE OR string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE bot TYPE string DEFAULT '__legacy__' ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE bot_model_config TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE bot_profile_proposal TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE bot_profile_revision TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE bot_routine TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE cron_job TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE cron_job_run TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE evolution_candidate TYPE option<string> ASSERT $value = NONE OR string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE evolution_decision TYPE option<string> ASSERT $value = NONE OR string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE evolution_evaluation TYPE option<string> ASSERT $value = NONE OR string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE evolution_example TYPE option<string> ASSERT $value = NONE OR string::len($value) > 0;
    REMOVE INDEX IF EXISTS evolution_experiment_owner ON evolution_experiment;
    REMOVE INDEX IF EXISTS evolution_experiment_owner_status ON evolution_experiment;
    DEFINE FIELD OVERWRITE owner_id ON TABLE evolution_experiment TYPE string MIGRATE EXISTING ROWS AS owner_id USING $value FALLBACK '__legacy__';
    DEFINE FIELD OVERWRITE owner_id ON TABLE evolution_experiment TYPE string ASSERT string::len($value) > 0;
    DEFINE INDEX IF NOT EXISTS evolution_experiment_owner ON evolution_experiment FIELDS owner_id, created_at;
    DEFINE INDEX IF NOT EXISTS evolution_experiment_owner_status ON evolution_experiment FIELDS owner_id, status, created_at;
    DEFINE FIELD OVERWRITE owner_id ON TABLE evolution_trace TYPE option<string> ASSERT $value = NONE OR string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE evolution_version TYPE option<string> ASSERT $value = NONE OR string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE goal TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE goal_assessment TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE goal_assessment_iteration TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE goal_contract TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE goal_loop TYPE string DEFAULT '__legacy__' ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE goal_loop_turn TYPE string DEFAULT '__legacy__' ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE lane_state TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE learning_entry TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE managed_subagent TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE mcp_task TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE message TYPE string DEFAULT '__legacy__' ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE operator_pref TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE ops_notification TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE ops_notification_preference TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE phoenix_group TYPE option<string> ASSERT $value = NONE OR string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE plugin_state TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE project TYPE string DEFAULT '__legacy__' ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE project_checkpoint TYPE string DEFAULT '__legacy__' ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE project_conflict TYPE string DEFAULT '__legacy__' ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE project_crew TYPE string DEFAULT '__legacy__' ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE project_decision TYPE string DEFAULT '__legacy__' ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE project_event TYPE string DEFAULT '__legacy__' ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE project_handoff TYPE string DEFAULT '__legacy__' ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE project_lock TYPE string DEFAULT '__legacy__' ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE project_lock_request TYPE string DEFAULT '__legacy__' ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE project_presence TYPE string DEFAULT '__legacy__' ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE project_trajectory TYPE string DEFAULT '__legacy__' ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE prompt_history TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE prompt_template TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE queued_message TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE read_cursor TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE recipe_doc TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE repair_handoff TYPE option<string> ASSERT $value = NONE OR string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE review_scorecard TYPE string DEFAULT '__legacy__' ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE roaming_node TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE routing_decision TYPE string DEFAULT '__legacy__' ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE run TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE run_event TYPE string DEFAULT '__legacy__' ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE scheduled_job TYPE option<string> ASSERT $value = NONE OR string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE skill_doc TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE soul_doc TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE swarm TYPE string DEFAULT '__legacy__' ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE swarm_member TYPE string DEFAULT '__legacy__' ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE swarm_plan_revision TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE task TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE task_event TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE task_route TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE task_run TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE task_swarm TYPE string DEFAULT '__legacy__' ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE thread TYPE string DEFAULT '__legacy__' ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE thread_agent_message TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE thread_agent_roster TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE thread_artifact TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE thread_branch TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE thread_feedback TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE thread_history TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE thread_scheduled_task TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE thread_state TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE thread_suggestion TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE thread_upload TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE tool_effect_reconciliation TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE tool_invocation TYPE string DEFAULT '__legacy__' ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE unification_audit TYPE option<string> ASSERT $value = NONE OR string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE usage_record TYPE string DEFAULT '__legacy__' ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE war_room TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE war_room_contribution TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE workflow_gate TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD OVERWRITE owner_id ON TABLE workforce_event TYPE string ASSERT string::len($value) > 0;

-- @phoenix-statement

    -- State enums from the Rust sources: RunState, TaskState and GoalState in
    -- phoenix-core::state, EvolutionStage in phoenix-evolution::engine. The
    -- evolution status is the plugin lifecycle label (running/completed/failed).
    DEFINE FIELD OVERWRITE state ON TABLE run TYPE string ASSERT $value IN ['created', 'planning', 'awaiting_approval', 'ready', 'running', 'waiting_dependency', 'waiting_tool', 'verifying', 'retrying', 'paused', 'completed', 'failed', 'cancelled'];
    DEFINE FIELD OVERWRITE state ON TABLE task TYPE string ASSERT $value IN ['pending', 'ready', 'running', 'waiting_dependency', 'retrying', 'verifying', 'completed', 'failed', 'cancelled', 'skipped', 'blocked'];
    DEFINE FIELD OVERWRITE state ON TABLE goal TYPE string ASSERT $value IN ['draft', 'planning', 'active', 'paused', 'completed', 'failed', 'cancelled'];
    DEFINE FIELD OVERWRITE stage ON TABLE evolution_experiment TYPE string ASSERT $value IN ['starting', 'building_dataset', 'evaluating_baseline', 'reflecting', 'generating', 'evaluating', 'selecting', 'awaiting_approval', 'completed', 'failed'];
    DEFINE FIELD OVERWRITE status ON TABLE evolution_experiment TYPE string ASSERT $value IN ['running', 'completed', 'failed'];

-- @phoenix-statement

    -- The phoenix_project_* family is SCHEMALESS in 0015 while all of its written
    -- fields (record_id, owner_id, project_id, payload, sequence) are already
    -- defined, so it can be made SCHEMAFULL. The owner-scoped grant is restated
    -- exactly as staged 0026 defines it: OVERWRITE would otherwise reset
    -- permissions to the full default if 0026 has been applied.
    DEFINE TABLE OVERWRITE phoenix_project_decision SCHEMAFULL CHANGEFEED 30d PERMISSIONS FOR select, create, update, delete WHERE owner_id = $auth.owner;
    DEFINE TABLE OVERWRITE phoenix_project_lock SCHEMAFULL CHANGEFEED 30d PERMISSIONS FOR select, create, update, delete WHERE owner_id = $auth.owner;
    DEFINE TABLE OVERWRITE phoenix_project_lock_request SCHEMAFULL CHANGEFEED 30d PERMISSIONS FOR select, create, update, delete WHERE owner_id = $auth.owner;
    DEFINE TABLE OVERWRITE phoenix_project_handoff SCHEMAFULL CHANGEFEED 30d PERMISSIONS FOR select, create, update, delete WHERE owner_id = $auth.owner;
    DEFINE TABLE OVERWRITE phoenix_project_conflict SCHEMAFULL CHANGEFEED 30d PERMISSIONS FOR select, create, update, delete WHERE owner_id = $auth.owner;
    DEFINE TABLE OVERWRITE phoenix_project_checkpoint SCHEMAFULL CHANGEFEED 30d PERMISSIONS FOR select, create, update, delete WHERE owner_id = $auth.owner;
    DEFINE TABLE OVERWRITE phoenix_project_claim SCHEMAFULL CHANGEFEED 30d PERMISSIONS FOR select, create, update, delete WHERE owner_id = $auth.owner;
    DEFINE TABLE OVERWRITE phoenix_project_evidence SCHEMAFULL CHANGEFEED 30d PERMISSIONS FOR select, create, update, delete WHERE owner_id = $auth.owner;
    DEFINE TABLE OVERWRITE phoenix_project_approval SCHEMAFULL CHANGEFEED 30d PERMISSIONS FOR select, create, update, delete WHERE owner_id = $auth.owner;
    DEFINE TABLE OVERWRITE phoenix_project_crew SCHEMAFULL CHANGEFEED 30d PERMISSIONS FOR select, create, update, delete WHERE owner_id = $auth.owner;
    DEFINE TABLE OVERWRITE phoenix_project_presence SCHEMAFULL CHANGEFEED 30d PERMISSIONS FOR select, create, update, delete WHERE owner_id = $auth.owner;
    DEFINE TABLE OVERWRITE phoenix_project_event SCHEMAFULL CHANGEFEED 30d PERMISSIONS FOR select, create, update, delete WHERE owner_id = $auth.owner;
    DEFINE TABLE OVERWRITE phoenix_project_goal SCHEMAFULL CHANGEFEED 30d PERMISSIONS FOR select, create, update, delete WHERE owner_id = $auth.owner;
    DEFINE TABLE OVERWRITE phoenix_project_trajectory SCHEMAFULL CHANGEFEED 30d PERMISSIONS FOR select, create, update, delete WHERE owner_id = $auth.owner;
