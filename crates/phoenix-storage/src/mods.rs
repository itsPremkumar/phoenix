//! Recovered backend-neutral contracts; no database implementation.

pub const ACTION_HOLD: &str = "hold";

pub const ACTION_DENY: &str = "deny";

pub const ACTION_NOTE: &str = "note";

pub const HOLD_HELD: &str = "held";

pub const HOLD_RELEASED: &str = "released";

pub const HOLD_APPROVED: &str = "approved";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModRule {
    pub id: String,
    pub name: String,
    pub origin: String,
    pub position: i64,
    pub command_pattern: String,
    pub argument_contains: Option<String>,
    pub action: String,
    pub reason: String,
    pub enabled: bool,
    pub created_at: String,
}

impl ModRule {
    pub fn holds(&self) -> bool {
        self.action == ACTION_HOLD
    }
    pub fn denies(&self) -> bool {
        self.action == ACTION_DENY
    }
    pub fn notes(&self) -> bool {
        self.action == ACTION_NOTE
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModHold {
    pub id: String,
    pub command: String,
    pub arguments: String,
    pub rule_id: String,
    pub reason: String,
    pub state: String,
    pub created_at: String,
    pub resolved_at: Option<String>,
    pub resolved_by: Option<String>,
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModAuditEntry {
    pub id: String,
    pub command: String,
    pub decision: String,
    pub rule_id: Option<String>,
    pub reason: String,
    pub actor: String,
    pub created_at: String,
}
