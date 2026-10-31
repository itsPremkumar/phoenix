//! The archive-only envelope belongs to conversion tooling, not runtime repositories.

pub const ARCHIVE_SCHEMA: &str = r#"
    DEFINE TABLE IF NOT EXISTS legacy_row SCHEMAFULL CHANGEFEED 30d PERMISSIONS NONE;
    DEFINE FIELD IF NOT EXISTS source_table ON legacy_row TYPE string;
    DEFINE FIELD IF NOT EXISTS source_digest ON legacy_row TYPE string;
    DEFINE FIELD IF NOT EXISTS duplicate_ordinal ON legacy_row TYPE int;
    DEFINE FIELD IF NOT EXISTS column_order ON legacy_row TYPE array<string>;
    DEFINE FIELD IF NOT EXISTS sqlite_types ON legacy_row TYPE array<string>;
    DEFINE FIELD IF NOT EXISTS source_values ON legacy_row TYPE array<any>;
    DEFINE INDEX IF NOT EXISTS legacy_row_source ON legacy_row FIELDS source_table, source_digest;
"#;
