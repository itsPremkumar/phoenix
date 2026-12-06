-- Phoenix schema migration: 0103_runtime_config.surql
-- Runtime configuration written by the admin API, one row per
-- (owner scope, section), plus its append-only audit trail. `value` holds
-- redacted configuration only: callers redact secret-like fields before the
-- write, and secret material itself lives in the secret store, never here.
-- @phoenix-statement

    DEFINE TABLE IF NOT EXISTS runtime_config SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE runtime_config TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE runtime_config TYPE string;
    DEFINE FIELD IF NOT EXISTS section ON TABLE runtime_config TYPE string;
    DEFINE FIELD IF NOT EXISTS value ON TABLE runtime_config TYPE object FLEXIBLE;
    DEFINE FIELD IF NOT EXISTS version ON TABLE runtime_config TYPE int DEFAULT 1;
    DEFINE FIELD IF NOT EXISTS source ON TABLE runtime_config TYPE string;
    DEFINE FIELD IF NOT EXISTS updated_at ON TABLE runtime_config TYPE datetime DEFAULT time::now();
    DEFINE INDEX IF NOT EXISTS runtime_config_owner_section ON TABLE runtime_config FIELDS owner_id, section UNIQUE;

    -- Audit rows are append-only: the repository exposes only append and
    -- list (no update or delete path), and every row keeps the versions it
    -- moved between plus a value-free diff summary.
    DEFINE TABLE IF NOT EXISTS runtime_config_audit SCHEMAFULL PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS record_id ON TABLE runtime_config_audit TYPE string;
    DEFINE FIELD IF NOT EXISTS owner_id ON TABLE runtime_config_audit TYPE string;
    DEFINE FIELD IF NOT EXISTS actor ON TABLE runtime_config_audit TYPE string;
    DEFINE FIELD IF NOT EXISTS action ON TABLE runtime_config_audit TYPE string;
    DEFINE FIELD IF NOT EXISTS section ON TABLE runtime_config_audit TYPE string;
    DEFINE FIELD IF NOT EXISTS from_version ON TABLE runtime_config_audit TYPE int;
    DEFINE FIELD IF NOT EXISTS to_version ON TABLE runtime_config_audit TYPE int;
    DEFINE FIELD IF NOT EXISTS diff_summary ON TABLE runtime_config_audit TYPE string;
    DEFINE FIELD IF NOT EXISTS at ON TABLE runtime_config_audit TYPE datetime DEFAULT time::now();
    DEFINE INDEX IF NOT EXISTS runtime_config_audit_owner_at ON TABLE runtime_config_audit FIELDS owner_id, at;
