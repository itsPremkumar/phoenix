-- Phoenix schema migration: 0007_skill.surql (source: SKILL_SCHEMA)
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS skill SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE skill TYPE string;
    DEFINE FIELD IF NOT EXISTS name ON TABLE skill TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD IF NOT EXISTS version ON TABLE skill TYPE string;
    DEFINE FIELD IF NOT EXISTS path ON TABLE skill TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS description ON TABLE skill TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS manifest ON TABLE skill TYPE string;
    DEFINE FIELD IF NOT EXISTS enabled ON TABLE skill TYPE bool;
    DEFINE FIELD IF NOT EXISTS installed_at ON TABLE skill TYPE string;
    DEFINE FIELD IF NOT EXISTS checksum ON TABLE skill TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS skill_name ON TABLE skill FIELDS name UNIQUE;

    DEFINE TABLE IF NOT EXISTS skill_tier SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS skill_name ON TABLE skill_tier TYPE string;
    DEFINE FIELD IF NOT EXISTS tier ON TABLE skill_tier TYPE string ASSERT $value IN ['observed', 'candidate', 'loadable', 'graduated', 'quarantined'];
    DEFINE FIELD IF NOT EXISTS reason ON TABLE skill_tier TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS promoted_at ON TABLE skill_tier TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE skill_tier TYPE string;
    DEFINE INDEX IF NOT EXISTS skill_tier_name ON TABLE skill_tier FIELDS skill_name UNIQUE;
    DEFINE INDEX IF NOT EXISTS skill_tier_tier ON TABLE skill_tier FIELDS tier, skill_name;

    DEFINE TABLE IF NOT EXISTS skill_proposal SCHEMAFULL CHANGEFEED 90d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE skill_proposal TYPE string;
    DEFINE FIELD IF NOT EXISTS skill_name ON TABLE skill_proposal TYPE string;
    DEFINE FIELD IF NOT EXISTS kind ON TABLE skill_proposal TYPE string;
    DEFINE FIELD IF NOT EXISTS title ON TABLE skill_proposal TYPE string;
    DEFINE FIELD IF NOT EXISTS body ON TABLE skill_proposal TYPE string;
    DEFINE FIELD IF NOT EXISTS rationale ON TABLE skill_proposal TYPE string;
    DEFINE FIELD IF NOT EXISTS evidence ON TABLE skill_proposal TYPE string;
    DEFINE FIELD IF NOT EXISTS state ON TABLE skill_proposal TYPE string ASSERT $value IN ['proposed', 'evaluated', 'approved', 'rejected'];
    DEFINE FIELD IF NOT EXISTS author ON TABLE skill_proposal TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE skill_proposal TYPE string;
    DEFINE FIELD IF NOT EXISTS reviewed_at ON TABLE skill_proposal TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS reviewed_by ON TABLE skill_proposal TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS review_note ON TABLE skill_proposal TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS skill_proposal_record_id ON TABLE skill_proposal FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS skill_proposal_skill_state_created ON TABLE skill_proposal FIELDS skill_name, state, created_at;

    DEFINE TABLE IF NOT EXISTS skill_usage SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS skill_name ON TABLE skill_usage TYPE string;
    DEFINE FIELD IF NOT EXISTS count ON TABLE skill_usage TYPE int DEFAULT 0 ASSERT $value >= 0;
    DEFINE FIELD IF NOT EXISTS last_used_at ON TABLE skill_usage TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE skill_usage TYPE string;
    DEFINE INDEX IF NOT EXISTS skill_usage_name ON TABLE skill_usage FIELDS skill_name UNIQUE;
    DEFINE INDEX IF NOT EXISTS skill_usage_count ON TABLE skill_usage FIELDS count;

    DEFINE TABLE IF NOT EXISTS skill_pin SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS skill_name ON TABLE skill_pin TYPE string;
    DEFINE FIELD IF NOT EXISTS pinned_at ON TABLE skill_pin TYPE string;
    DEFINE INDEX IF NOT EXISTS skill_pin_name ON TABLE skill_pin FIELDS skill_name UNIQUE;

    DEFINE TABLE IF NOT EXISTS skill_revision SCHEMAFULL CHANGEFEED 365d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE skill_revision TYPE string;
    DEFINE FIELD IF NOT EXISTS skill_name ON TABLE skill_revision TYPE string;
    DEFINE FIELD IF NOT EXISTS version ON TABLE skill_revision TYPE int ASSERT $value > 0;
    DEFINE FIELD IF NOT EXISTS body ON TABLE skill_revision TYPE string;
    DEFINE FIELD IF NOT EXISTS checksum ON TABLE skill_revision TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS source ON TABLE skill_revision TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE skill_revision TYPE string;
    DEFINE INDEX IF NOT EXISTS skill_revision_record_id ON TABLE skill_revision FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS skill_revision_version ON TABLE skill_revision FIELDS skill_name, version UNIQUE;

    DEFINE TABLE IF NOT EXISTS skill_graph SCHEMAFULL CHANGEFEED 90d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS from_skill ON TABLE skill_graph TYPE string;
    DEFINE FIELD IF NOT EXISTS to_skill ON TABLE skill_graph TYPE string;
    DEFINE FIELD IF NOT EXISTS relation ON TABLE skill_graph TYPE string ASSERT $value IN ['requires', 'complements', 'supersedes', 'conflicts'];
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE skill_graph TYPE string;
    DEFINE INDEX IF NOT EXISTS skill_graph_edge ON TABLE skill_graph FIELDS from_skill, to_skill, relation UNIQUE;

    DEFINE TABLE IF NOT EXISTS skill_curator SCHEMAFULL CHANGEFEED 90d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE skill_curator TYPE string;
    DEFINE FIELD IF NOT EXISTS action ON TABLE skill_curator TYPE string;
    DEFINE FIELD IF NOT EXISTS skill_name ON TABLE skill_curator TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS detail ON TABLE skill_curator TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE skill_curator TYPE string;
    DEFINE INDEX IF NOT EXISTS skill_curator_record_id ON TABLE skill_curator FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS skill_curator_created ON TABLE skill_curator FIELDS created_at;
