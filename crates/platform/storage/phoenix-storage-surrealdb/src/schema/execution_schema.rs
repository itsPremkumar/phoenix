//! Native schemas for operation families ported from the deletion reference.

pub const EXECUTION_SCHEMA: &[&str] = &[
    r#"
    DEFINE TABLE IF NOT EXISTS autopilot_goal SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS goal_id ON autopilot_goal TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON autopilot_goal TYPE string;
    DEFINE FIELD IF NOT EXISTS mode ON autopilot_goal TYPE string ASSERT $value IN ['supervised','autonomous'];
    DEFINE FIELD IF NOT EXISTS stage ON autopilot_goal TYPE string ASSERT $value IN ['enrolled','recon','planning','planned','awaiting_activation','staffing','running','stalled','done','failed','cancelled'];
    DEFINE FIELD IF NOT EXISTS recon_notes ON autopilot_goal TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS attempts ON autopilot_goal TYPE int DEFAULT 0 ASSERT $value >= 0;
    DEFINE FIELD IF NOT EXISTS replans ON autopilot_goal TYPE int DEFAULT 0 ASSERT $value >= 0;
    DEFINE FIELD IF NOT EXISTS last_event ON autopilot_goal TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS last_error ON autopilot_goal TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS enrolled_at ON autopilot_goal TYPE string;
    DEFINE FIELD IF NOT EXISTS updated_at ON autopilot_goal TYPE string;
    DEFINE INDEX IF NOT EXISTS autopilot_goal_owner_goal ON autopilot_goal FIELDS owner_id, goal_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS autopilot_goal_active ON autopilot_goal FIELDS owner_id, stage, enrolled_at;

    DEFINE TABLE IF NOT EXISTS subagent_batch SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON subagent_batch TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON subagent_batch TYPE string;
    DEFINE FIELD IF NOT EXISTS goal_id ON subagent_batch TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS worker_id ON subagent_batch TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS state ON subagent_batch TYPE string ASSERT $value IN ['planning','running','completed','failed','cancelled'];
    DEFINE FIELD IF NOT EXISTS task_count ON subagent_batch TYPE int ASSERT $value >= 1 AND $value <= 100;
    DEFINE FIELD IF NOT EXISTS completed ON subagent_batch TYPE int DEFAULT 0 ASSERT $value >= 0;
    DEFINE FIELD IF NOT EXISTS failed ON subagent_batch TYPE int DEFAULT 0 ASSERT $value >= 0;
    DEFINE FIELD IF NOT EXISTS budget_json ON subagent_batch TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON subagent_batch TYPE string;
    DEFINE FIELD IF NOT EXISTS started_at ON subagent_batch TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS ended_at ON subagent_batch TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS subagent_batch_owner_state ON subagent_batch FIELDS owner_id, state, created_at;

    DEFINE TABLE IF NOT EXISTS subagent_batch_task SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON subagent_batch_task TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON subagent_batch_task TYPE string;
    DEFINE FIELD IF NOT EXISTS batch_id ON subagent_batch_task TYPE string;
    DEFINE FIELD IF NOT EXISTS position ON subagent_batch_task TYPE int;
    DEFINE FIELD IF NOT EXISTS prompt ON subagent_batch_task TYPE string;
    DEFINE FIELD IF NOT EXISTS state ON subagent_batch_task TYPE string ASSERT $value IN ['pending','running','completed','failed','cancelled'];
    DEFINE FIELD IF NOT EXISTS result ON subagent_batch_task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS error ON subagent_batch_task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON subagent_batch_task TYPE string;
    DEFINE FIELD IF NOT EXISTS started_at ON subagent_batch_task TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS ended_at ON subagent_batch_task TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS subagent_batch_task_position ON subagent_batch_task FIELDS owner_id, batch_id, position UNIQUE;
    DEFINE INDEX IF NOT EXISTS subagent_batch_task_state ON subagent_batch_task FIELDS owner_id, batch_id, state;
"#,
    r#"
    DEFINE TABLE IF NOT EXISTS side_effect SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON side_effect TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON side_effect TYPE string;
    DEFINE FIELD IF NOT EXISTS run_id ON side_effect TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS thread_id ON side_effect TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS call_id ON side_effect TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS tool ON side_effect TYPE string;
    DEFINE FIELD IF NOT EXISTS level ON side_effect TYPE string;
    DEFINE FIELD IF NOT EXISTS status ON side_effect TYPE string ASSERT $value IN ['pending','accounted','unknown','reconciled'];
    DEFINE FIELD IF NOT EXISTS verdict ON side_effect TYPE option<string> ASSERT $value = NONE OR $value IN ['ok','failed','unknown'];
    DEFINE FIELD IF NOT EXISTS verdict_note ON side_effect TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS payload_digest ON side_effect TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON side_effect TYPE string;
    DEFINE FIELD IF NOT EXISTS accounted_at ON side_effect TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS reconciled_at ON side_effect TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS side_effect_owner_run ON side_effect FIELDS owner_id, run_id, created_at;
    DEFINE INDEX IF NOT EXISTS side_effect_owner_status ON side_effect FIELDS owner_id, status, created_at;

    DEFINE TABLE IF NOT EXISTS execution_job SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON execution_job TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON execution_job TYPE string;
    DEFINE FIELD IF NOT EXISTS kind ON execution_job TYPE string;
    DEFINE FIELD IF NOT EXISTS state ON execution_job TYPE string ASSERT $value IN ['pending','running','completed','failed','cancelled'];
    DEFINE FIELD IF NOT EXISTS run_id ON execution_job TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS thread_id ON execution_job TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS detail ON execution_job TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS error ON execution_job TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON execution_job TYPE string;
    DEFINE FIELD IF NOT EXISTS started_at ON execution_job TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS ended_at ON execution_job TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS execution_job_owner_state ON execution_job FIELDS owner_id, state, created_at;

    DEFINE TABLE IF NOT EXISTS execution_delivery SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON execution_delivery TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON execution_delivery TYPE string;
    DEFINE FIELD IF NOT EXISTS run_id ON execution_delivery TYPE string;
    DEFINE FIELD IF NOT EXISTS kind ON execution_delivery TYPE string;
    DEFINE FIELD IF NOT EXISTS target ON execution_delivery TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS detail ON execution_delivery TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON execution_delivery TYPE string;
    DEFINE INDEX IF NOT EXISTS execution_delivery_identity ON execution_delivery FIELDS owner_id, run_id, kind UNIQUE;
"#,
];
