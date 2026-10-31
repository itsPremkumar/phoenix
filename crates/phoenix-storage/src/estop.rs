//! Recovered backend-neutral contracts; no database implementation.

pub const SCOPE_GLOBAL: &str = "global";

pub const SCOPE_OWNER: &str = "owner";

pub const STATE_ACTIVE: &str = "active";

pub const STATE_CLEARED: &str = "cleared";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Estop {
    pub id: String,
    pub scope: String,
    pub reason: String,
    pub raised_by: String,
    pub state: String,
    pub created_at: String,
    pub cleared_at: Option<String>,
    pub cleared_by: Option<String>,
    pub note: Option<String>,
}

impl Estop {
    pub fn is_active(&self) -> bool {
        self.state == STATE_ACTIVE
    }
}
