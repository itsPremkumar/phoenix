use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum AutonomyLevel {
    L0Observe = 0,
    L1Inform = 1,
    L2Recommend = 2,
    L3Prepare = 3,
    L4BoundedExecute = 4,
    L5WorkflowMandate = 5,
}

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
    #[serde(default)]
    pub policy_version: u64,
}

impl OperatorMandate {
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
