-- Phoenix schema migration: 0005_mod.surql (source: MOD_SCHEMA)
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS mod_rule SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE mod_rule TYPE string;
    DEFINE FIELD IF NOT EXISTS name ON TABLE mod_rule TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD IF NOT EXISTS origin ON TABLE mod_rule TYPE string;
    DEFINE FIELD IF NOT EXISTS position ON TABLE mod_rule TYPE int;
    DEFINE FIELD IF NOT EXISTS command_pattern ON TABLE mod_rule TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD IF NOT EXISTS argument_contains ON TABLE mod_rule TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS action ON TABLE mod_rule TYPE string ASSERT $value IN ['hold', 'deny', 'note'];
    DEFINE FIELD IF NOT EXISTS reason ON TABLE mod_rule TYPE string;
    DEFINE FIELD IF NOT EXISTS enabled ON TABLE mod_rule TYPE bool;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE mod_rule TYPE string;
    DEFINE INDEX IF NOT EXISTS mod_rule_record_id ON TABLE mod_rule FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS mod_rule_order ON TABLE mod_rule FIELDS position, created_at;

    DEFINE TABLE IF NOT EXISTS mod_hold SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE mod_hold TYPE string;
    DEFINE FIELD IF NOT EXISTS command ON TABLE mod_hold TYPE string ASSERT string::len($value) > 0;
    DEFINE FIELD IF NOT EXISTS arguments ON TABLE mod_hold TYPE string;
    DEFINE FIELD IF NOT EXISTS rule_id ON TABLE mod_hold TYPE string;
    DEFINE FIELD IF NOT EXISTS reason ON TABLE mod_hold TYPE string;
    DEFINE FIELD IF NOT EXISTS state ON TABLE mod_hold TYPE string ASSERT $value IN ['held', 'released', 'approved'];
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE mod_hold TYPE string;
    DEFINE FIELD IF NOT EXISTS resolved_at ON TABLE mod_hold TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS resolved_by ON TABLE mod_hold TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS note ON TABLE mod_hold TYPE option<string>;
    DEFINE INDEX IF NOT EXISTS mod_hold_record_id ON TABLE mod_hold FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS mod_hold_state_created ON TABLE mod_hold FIELDS state, created_at;

    DEFINE TABLE IF NOT EXISTS mod_audit SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE mod_audit TYPE string;
    DEFINE FIELD IF NOT EXISTS command ON TABLE mod_audit TYPE string;
    DEFINE FIELD IF NOT EXISTS decision ON TABLE mod_audit TYPE string;
    DEFINE FIELD IF NOT EXISTS rule_id ON TABLE mod_audit TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS reason ON TABLE mod_audit TYPE string;
    DEFINE FIELD IF NOT EXISTS actor ON TABLE mod_audit TYPE string;
    DEFINE FIELD IF NOT EXISTS created_at ON TABLE mod_audit TYPE string;
    DEFINE INDEX IF NOT EXISTS mod_audit_record_id ON TABLE mod_audit FIELDS record_id UNIQUE;
    DEFINE INDEX IF NOT EXISTS mod_audit_created ON TABLE mod_audit FIELDS created_at;
