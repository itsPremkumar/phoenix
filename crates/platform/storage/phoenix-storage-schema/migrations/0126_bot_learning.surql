-- Phoenix schema migration: 0126_bot_learning.surql
-- Durable bot learning ledger: proposals, revisions, the active revision per
-- skill and the transition timeline, all partitioned by owner and bot. The
-- route layer owns the transitions; these tables only guarantee the stored
-- envelope and the per-bot uniqueness a concurrent writer must not violate.
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS bot_learning_proposal SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE bot_learning_proposal TYPE string;
    DEFINE FIELD IF NOT EXISTS bot_id ON TABLE bot_learning_proposal TYPE string;
    DEFINE FIELD IF NOT EXISTS proposal_id ON TABLE bot_learning_proposal TYPE string;
    DEFINE FIELD IF NOT EXISTS skill ON TABLE bot_learning_proposal TYPE string;
    DEFINE FIELD IF NOT EXISTS body ON TABLE bot_learning_proposal TYPE string;
    DEFINE FIELD IF NOT EXISTS state ON TABLE bot_learning_proposal TYPE string ASSERT $value IN ['pending', 'evaluated', 'rejected', 'promoted'];
    DEFINE FIELD IF NOT EXISTS score ON TABLE bot_learning_proposal TYPE option<float>;
    DEFINE FIELD IF NOT EXISTS passed ON TABLE bot_learning_proposal TYPE option<bool>;
    DEFINE FIELD IF NOT EXISTS reasons ON TABLE bot_learning_proposal TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS evidence ON TABLE bot_learning_proposal TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS confidence ON TABLE bot_learning_proposal TYPE option<float>;
    DEFINE FIELD IF NOT EXISTS salience ON TABLE bot_learning_proposal TYPE option<float>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE bot_learning_proposal TYPE string;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE bot_learning_proposal TYPE string;
    DEFINE INDEX IF NOT EXISTS bot_learning_proposal_bot ON TABLE bot_learning_proposal FIELDS owner_id, bot_id, proposal_id UNIQUE;

    DEFINE TABLE IF NOT EXISTS bot_learning_revision SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE bot_learning_revision TYPE string;
    DEFINE FIELD IF NOT EXISTS bot_id ON TABLE bot_learning_revision TYPE string;
    DEFINE FIELD IF NOT EXISTS revision_id ON TABLE bot_learning_revision TYPE string;
    DEFINE FIELD IF NOT EXISTS skill ON TABLE bot_learning_revision TYPE string;
    DEFINE FIELD IF NOT EXISTS version ON TABLE bot_learning_revision TYPE int;
    DEFINE FIELD IF NOT EXISTS body ON TABLE bot_learning_revision TYPE string;
    DEFINE FIELD IF NOT EXISTS proposal_id ON TABLE bot_learning_revision TYPE string;
    DEFINE FIELD IF NOT EXISTS rolled_back_from ON TABLE bot_learning_revision TYPE option<int>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE bot_learning_revision TYPE string;
    DEFINE INDEX IF NOT EXISTS bot_learning_revision_version ON TABLE bot_learning_revision FIELDS owner_id, bot_id, skill, version UNIQUE;

    DEFINE TABLE IF NOT EXISTS bot_learning_active SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE bot_learning_active TYPE string;
    DEFINE FIELD IF NOT EXISTS bot_id ON TABLE bot_learning_active TYPE string;
    DEFINE FIELD IF NOT EXISTS skill ON TABLE bot_learning_active TYPE string;
    DEFINE FIELD IF NOT EXISTS version ON TABLE bot_learning_active TYPE int;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE bot_learning_active TYPE string;
    DEFINE INDEX IF NOT EXISTS bot_learning_active_skill ON TABLE bot_learning_active FIELDS owner_id, bot_id, skill UNIQUE;

    DEFINE TABLE IF NOT EXISTS bot_learning_timeline SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE bot_learning_timeline TYPE string;
    DEFINE FIELD IF NOT EXISTS bot_id ON TABLE bot_learning_timeline TYPE string;
    DEFINE FIELD IF NOT EXISTS seq ON TABLE bot_learning_timeline TYPE int;
    DEFINE FIELD IF NOT EXISTS actor ON TABLE bot_learning_timeline TYPE string;
    DEFINE FIELD IF NOT EXISTS at ON TABLE bot_learning_timeline TYPE string;
    DEFINE FIELD IF NOT EXISTS state ON TABLE bot_learning_timeline TYPE string;
    DEFINE FIELD IF NOT EXISTS outcome ON TABLE bot_learning_timeline TYPE string;
    DEFINE FIELD IF NOT EXISTS proposal_id ON TABLE bot_learning_timeline TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS skill ON TABLE bot_learning_timeline TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS revision ON TABLE bot_learning_timeline TYPE option<int>;
    DEFINE INDEX IF NOT EXISTS bot_learning_timeline_seq ON TABLE bot_learning_timeline FIELDS owner_id, bot_id, seq UNIQUE;
