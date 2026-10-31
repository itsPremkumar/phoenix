//! Recovered backend-neutral contracts; no database implementation.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolPermissionRow {
    pub id: String,
    pub owner_id: String,
    pub capability: String,
    pub requirement: String,
    pub fingerprint: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}
