/// One persisted runtime-configuration section for an owner scope.
///
/// `value` is redacted configuration only. Callers must remove secret-like
/// fields before writing (the contracts crate provides
/// `redact_secrets_in_value`); secret material itself lives in the secret
/// store and is never persisted in this row.
#[derive(Debug, Clone, PartialEq)]
pub struct RuntimeConfigRow {
    pub record_id: String,
    pub owner_id: String,
    pub section: String,
    pub value: serde_json::Value,
    pub version: i64,
    pub source: String,
    pub updated_at: String,
}

/// One entry in the append-only runtime-config audit trail.
///
/// `diff_summary` names the changed keys (never their values) so an audit read
/// cannot leak configuration content. Rows are only appended: there is no
/// update or delete path for this table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeConfigAuditRow {
    pub record_id: String,
    pub owner_id: String,
    pub actor: String,
    pub action: String,
    pub section: String,
    pub from_version: i64,
    pub to_version: i64,
    pub diff_summary: String,
    pub at: String,
}
