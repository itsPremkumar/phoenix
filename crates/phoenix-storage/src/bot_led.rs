//! Recovered backend-neutral contracts; no database implementation.

pub const ROLE_LEAD: &str = "lead";

pub const ROLE_ENGINEER: &str = "engineer";

pub const ROLE_REVIEWER: &str = "reviewer";

pub const ROLE_ANALYST: &str = "analyst";

pub const ROLE_OBSERVER: &str = "observer";

pub fn role_valid(role: &str) -> bool {
    matches!(
        role,
        ROLE_LEAD | ROLE_ENGINEER | ROLE_REVIEWER | ROLE_ANALYST | ROLE_OBSERVER
    )
}

#[derive(Debug, Clone, PartialEq, Eq, serde :: Serialize)]
pub struct ProjectMemberRow {
    pub id: String,
    pub project_id: String,
    pub bot_id: String,
    pub role: String,
    pub state: String,
    pub assigned_by: Option<String>,
    pub created_at: String,
}
