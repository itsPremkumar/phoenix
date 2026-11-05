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
    /// The policy version under which this mandate was granted.
    #[serde(default)]
    pub policy_version: u64,
}

impl OperatorMandate {
    /// Validates whether an action is authorized under this mandate.
    pub fn authorizes(
        &self,
        action_kind: &str,
        requested_level: AutonomyLevel,
    ) -> Result<(), String> {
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
            return Err(format!(
                "Action '{}' is not in allowed mandate actions",
                action_kind
            ));
        }

        if self.current_spent_usd >= self.max_daily_budget_usd {
            return Err(format!(
                "Daily financial budget exceeded (${:.2}/${:.2})",
                self.current_spent_usd, self.max_daily_budget_usd
            ));
        }

        Ok(())
    }

    /// Revalidates this mandate before resuming snoozed or paused work against
    /// the current policy version.
    pub fn revalidate(&self, current_policy_version: u64) -> Result<(), String> {
        if !self.is_active {
            return Err("Mandate is inactive".into());
        }
        if let Some(exp) = self.expires_at {
            if exp < Utc::now() {
                return Err("Mandate has expired".into());
            }
        }
        if self.current_spent_usd >= self.max_daily_budget_usd {
            return Err(format!(
                "Daily financial budget exceeded (${:.2}/${:.2})",
                self.current_spent_usd, self.max_daily_budget_usd
            ));
        }
        if self.policy_version != current_policy_version {
            return Err(format!(
                "Mandate policy_version {} does not match current policy_version {}",
                self.policy_version, current_policy_version
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mandate_revalidate_checks_active_and_policy_version() {
        let mandate = OperatorMandate {
            mandate_id: "m1".to_string(),
            title: "CI Triage".to_string(),
            max_autonomy: AutonomyLevel::L3Prepare,
            allowed_action_kinds: vec!["open_thread".to_string()],
            max_daily_budget_usd: 10.0,
            current_spent_usd: 1.0,
            expires_at: None,
            is_active: true,
            policy_version: 3,
        };
        assert!(mandate.revalidate(3).is_ok());
        assert!(mandate.revalidate(4).is_err());
    }
}
