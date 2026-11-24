-- Phoenix schema migration: 0012_learning.surql (source: LEARNING_SCHEMA)
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS learning_feedback SCHEMAFULL CHANGEFEED 365d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE learning_feedback TYPE string;
    DEFINE FIELD IF NOT EXISTS id ON TABLE learning_feedback TYPE string;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE learning_feedback TYPE string;
    DEFINE FIELD IF NOT EXISTS tool ON TABLE learning_feedback TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS success ON TABLE learning_feedback TYPE option<bool>;
    DEFINE FIELD IF NOT EXISTS error_kind ON TABLE learning_feedback TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS message ON TABLE learning_feedback TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS run_id ON TABLE learning_feedback TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS thread_id ON TABLE learning_feedback TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS digest ON TABLE learning_feedback TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE learning_feedback TYPE string;
    DEFINE INDEX IF NOT EXISTS learning_feedback_id ON TABLE learning_feedback FIELDS id UNIQUE;
    DEFINE INDEX IF NOT EXISTS learning_feedback_kind_created ON TABLE learning_feedback FIELDS kind, created_at;

    DEFINE TABLE IF NOT EXISTS learning_decision SCHEMAFULL CHANGEFEED 365d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE learning_decision TYPE string;
    DEFINE FIELD IF NOT EXISTS digest ON TABLE learning_decision TYPE string;
    DEFINE FIELD IF NOT EXISTS tool ON TABLE learning_decision TYPE string;
    DEFINE FIELD IF NOT EXISTS canonical ON TABLE learning_decision TYPE string;
    DEFINE FIELD IF NOT EXISTS output ON TABLE learning_decision TYPE string;
    DEFINE FIELD IF NOT EXISTS is_error ON TABLE learning_decision TYPE bool;
    DEFINE FIELD IF NOT EXISTS saved_tokens ON TABLE learning_decision TYPE int;
    DEFINE FIELD IF NOT EXISTS recorded_at ON TABLE learning_decision TYPE string;
    DEFINE INDEX IF NOT EXISTS learning_decision_digest ON TABLE learning_decision FIELDS digest UNIQUE;
    DEFINE INDEX IF NOT EXISTS learning_decision_recorded ON TABLE learning_decision FIELDS recorded_at;

    DEFINE TABLE IF NOT EXISTS learning_belief SCHEMAFULL CHANGEFEED 365d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE learning_belief TYPE string;
    DEFINE FIELD IF NOT EXISTS key ON TABLE learning_belief TYPE string;
    DEFINE FIELD IF NOT EXISTS value ON TABLE learning_belief TYPE string;
    DEFINE FIELD IF NOT EXISTS confidence ON TABLE learning_belief TYPE string;
    DEFINE FIELD IF NOT EXISTS origin ON TABLE learning_belief TYPE string;
    DEFINE FIELD IF NOT EXISTS recorded_at ON TABLE learning_belief TYPE string;
    DEFINE FIELD IF NOT EXISTS last_verified ON TABLE learning_belief TYPE string;
    DEFINE FIELD IF NOT EXISTS hits ON TABLE learning_belief TYPE int;
    DEFINE FIELD IF NOT EXISTS last_used ON TABLE learning_belief TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS notes ON TABLE learning_belief TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS learning_belief_key ON TABLE learning_belief FIELDS key UNIQUE;
    DEFINE INDEX IF NOT EXISTS learning_belief_confidence_key ON TABLE learning_belief FIELDS confidence, key;
