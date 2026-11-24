-- Phoenix schema migration: 0009_capability.surql (source: CAPABILITY_SCHEMA)
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS capability_profile SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS bot_name ON TABLE capability_profile TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD IF NOT EXISTS capabilities ON TABLE capability_profile TYPE string;
    DEFINE FIELD IF NOT EXISTS calibration ON TABLE capability_profile TYPE string;
    DEFINE FIELD IF NOT EXISTS version ON TABLE capability_profile TYPE int DEFAULT 1 ASSERT $value > 0;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE capability_profile TYPE string;
    DEFINE INDEX IF NOT EXISTS capability_profile_bot ON TABLE capability_profile FIELDS bot_name UNIQUE;

    DEFINE TABLE IF NOT EXISTS capability_record SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS id ON TABLE capability_record TYPE string;
    DEFINE FIELD IF NOT EXISTS bot_name ON TABLE capability_record TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD IF NOT EXISTS capability ON TABLE capability_record TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD IF NOT EXISTS status ON TABLE capability_record TYPE string ASSERT $value IN ['observed', 'assigned', 'shadowed', 'retired'];
    DEFINE FIELD IF NOT EXISTS score ON TABLE capability_record TYPE float ASSERT $value >= 0 AND $value <= 1;
    DEFINE FIELD IF NOT EXISTS samples ON TABLE capability_record TYPE int ASSERT $value >= 0;
    DEFINE FIELD IF NOT EXISTS detail ON TABLE capability_record TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE capability_record TYPE string;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE capability_record TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS capability_record_id ON TABLE capability_record FIELDS id UNIQUE;
    DEFINE INDEX IF NOT EXISTS capability_record_bot_capability ON TABLE capability_record FIELDS bot_name, capability UNIQUE;

    DEFINE TABLE IF NOT EXISTS capability_composition SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS id ON TABLE capability_composition TYPE string;
    DEFINE FIELD IF NOT EXISTS name ON TABLE capability_composition TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD IF NOT EXISTS members ON TABLE capability_composition TYPE string;
    DEFINE FIELD IF NOT EXISTS intent ON TABLE capability_composition TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS state ON TABLE capability_composition TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE capability_composition TYPE string;
    DEFINE INDEX IF NOT EXISTS capability_composition_id ON TABLE capability_composition FIELDS id UNIQUE;
    DEFINE INDEX IF NOT EXISTS capability_composition_name ON TABLE capability_composition FIELDS name UNIQUE;
