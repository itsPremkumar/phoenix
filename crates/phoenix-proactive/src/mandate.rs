//! Autonomy Levels and Operator Mandates.
//!
//! Provides strict governance over proactive behavior so agents never execute
//! arbitrary operations without explicit authorization, budget, and scope.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// The six-tiered autonomy spectrum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum AutonomyLevel {
    /// Level 0: Pure observation. Log to audit trail only.
    L0Observe = 0,
    /// Level 1: Inform. Dispatch non-intrusive UI notifications.
    L1Inform = 1,
    /// Level 2: Recommend. Create actionable suggestion card in the inbox.
    L2Recommend = 2,
    /// Level 3: Prepare. Draft PR/email/code fix and await 1-click confirmation.
    L3Prepare = 3,
    /// Level 4: Bounded execute. Automatically run reversible actions within budget.
    L4BoundedExecute = 4,
    /// Level 5: Workflow mandate. Autonomous multi-step execution with rollbacks.
    L5WorkflowMandate = 5,
}

/// An operator-granted mandate allowing autonomous execution within strict bounds.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OperatorMandate {
    pub mandate_id: String,
    pub title: String,
    pub max_autonomy: AutonomyLevel,
    pub allowed_action_kinds: Vec<String>,
    pub max_daily_budget_usd: f64,
    pub current_spent_usd: f64,
    pub expires_at: Option<DateTime<Utc>>,
    pub is_active: bool,
}

impl OperatorMandate {
    /// Validates whether an action is authorized under this mandate.
    pub fn authorizes(&self, action_kind: &str, requested_level: AutonomyLevel) -> Result<(), String> {
        if !self.is_active {
            return Err("Mandate is inactive".into());
        }

        if let Some(exp) = self.expires_at {
            if exp < Utc::now() {
                return Err("Mandate has expired".into());
            }
        }

        if requested_level > self.max_autonomy {
            return Err(format!(
                "Requested autonomy {:?} exceeds maximum authorized {:?}",
                requested_level, self.max_autonomy
            ));
        }

        if !self.allowed_action_kinds.is_empty()
            && !self.allowed_action_kinds.iter().any(|k| k == action_kind)
        {
            return Err(format!("Action '{}' is not in allowed mandate actions", action_kind));
        }

        if self.current_spent_usd >= self.max_daily_budget_usd {
            return Err(format!(
                "Daily financial budget exceeded (${:.2}/${:.2})",
                self.current_spent_usd, self.max_daily_budget_usd
            ));
        }

        Ok(())
    }
}
