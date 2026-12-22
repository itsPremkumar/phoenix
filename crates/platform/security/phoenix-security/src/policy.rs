use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use phoenix_core::{RiskLevel, ToolDecision, ToolSpec};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    pub action: PolicyAction,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicyAction {
    Allow,
    Deny,
    Ask,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PermissionPolicy {
    pub default_action: PolicyAction,
    pub max_auto_risk: RiskLevel,
    #[serde(default)]
    pub rules: HashMap<String, Rule>,
    #[serde(default)]
    pub denied: HashSet<String>,
    pub read_only_mode: bool,
    pub allow_network: bool,
}

impl Default for PermissionPolicy {
    fn default() -> Self {
        Self {
            default_action: PolicyAction::Ask,
            max_auto_risk: RiskLevel::ReadOnly,
            rules: HashMap::new(),
            denied: HashSet::new(),
            read_only_mode: false,
            allow_network: true,
        }
    }
}

impl PermissionPolicy {
    #[must_use]
    pub fn local_default() -> Self {
        Self {
            default_action: PolicyAction::Ask,
            max_auto_risk: RiskLevel::Mutating,
            rules: HashMap::new(),
            denied: HashSet::new(),
            read_only_mode: false,
            allow_network: true,
        }
    }

    #[must_use]
    pub fn sandbox() -> Self {
        let mut denied = HashSet::new();
        denied.insert("shell_exec".to_string());
        denied.insert("exec_command".to_string());
        denied.insert("write_stdin".to_string());
        denied.insert("credential_request_tool".to_string());
        Self {
            default_action: PolicyAction::Deny,
            max_auto_risk: RiskLevel::ReadOnly,
            rules: HashMap::new(),
            denied,
            read_only_mode: true,
            allow_network: false,
        }
    }

    #[must_use]
    pub fn evaluate(&self, spec: &ToolSpec) -> ToolDecision {
        if self.denied.contains(&spec.name) {
            return ToolDecision::Deny {
                reason: "tool is on the deny-list".to_string(),
            };
        }
        if self.read_only_mode && spec.risk >= RiskLevel::Mutating {
            return ToolDecision::Deny {
                reason: "read-only mode is enabled".to_string(),
            };
        }
        if spec.risk == RiskLevel::External && !self.allow_network {
            return ToolDecision::Deny {
                reason: "network is disabled in the current policy".to_string(),
            };
        }
        if let Some(rule) = self.rules.get(&spec.name) {
            return Self::rule_to_decision(rule, &spec.name);
        }
        if spec.risk <= self.max_auto_risk {
            return ToolDecision::Allow;
        }
        match self.default_action {
            PolicyAction::Allow => ToolDecision::Allow,
            PolicyAction::Deny => ToolDecision::Deny {
                reason: "tool exceeds automatic risk threshold".to_string(),
            },
            PolicyAction::Ask => ToolDecision::Ask {
                reason: format!(
                    "{} (risk={}) exceeds max_auto_risk={}",
                    spec.name,
                    spec.risk.as_str(),
                    self.max_auto_risk.as_str()
                ),
            },
        }
    }

    fn rule_to_decision(rule: &Rule, tool: &str) -> ToolDecision {
        match rule.action {
            PolicyAction::Allow => ToolDecision::Allow,
            PolicyAction::Deny => ToolDecision::Deny {
                reason: rule
                    .reason
                    .clone()
                    .unwrap_or_else(|| format!("explicit deny rule for {tool}")),
            },
            PolicyAction::Ask => ToolDecision::Ask {
                reason: rule
                    .reason
                    .clone()
                    .unwrap_or_else(|| format!("explicit ask rule for {tool}")),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_core::ToolSpec;

    #[test]
    fn read_only_mode_blocks_mutating_tools() {
        let mut policy = PermissionPolicy::sandbox();
        policy.read_only_mode = true;
        let spec = ToolSpec::new(
            "fs_write",
            "write a file",
            serde_json::json!({}),
            RiskLevel::Mutating,
        );
        assert!(matches!(policy.evaluate(&spec), ToolDecision::Deny { .. }));
    }

    #[test]
    fn low_risk_is_auto_allowed_by_default() {
        let policy = PermissionPolicy::local_default();
        let spec = ToolSpec::new(
            "fs_read",
            "read a file",
            serde_json::json!({}),
            RiskLevel::ReadOnly,
        );
        assert_eq!(policy.evaluate(&spec), ToolDecision::Allow);
    }

    #[test]
    fn destructive_tool_requires_ask() {
        let policy = PermissionPolicy::local_default();
        let spec = ToolSpec::new(
            "shell_exec",
            "run a command",
            serde_json::json!({}),
            RiskLevel::Destructive,
        );
        assert!(matches!(policy.evaluate(&spec), ToolDecision::Ask { .. }));
    }

    #[test]
    fn denied_tool_overrides_risk() {
        let mut policy = PermissionPolicy::local_default();
        policy.denied.insert("rm".to_string());
        let spec = ToolSpec::new("rm", "remove", serde_json::json!({}), RiskLevel::ReadOnly);
        assert!(matches!(policy.evaluate(&spec), ToolDecision::Deny { .. }));
    }

    #[test]
    fn network_disabled_blocks_external_tools() {
        let mut policy = PermissionPolicy::local_default();
        policy.allow_network = false;
        let spec = ToolSpec::new(
            "http_request",
            "fetch url",
            serde_json::json!({}),
            RiskLevel::External,
        );
        assert!(matches!(policy.evaluate(&spec), ToolDecision::Deny { .. }));
    }

    #[test]
    fn per_tool_allow_rule_cannot_override_read_only_safety_gate() {
        let mut policy = PermissionPolicy::sandbox();
        policy.rules.insert(
            "trusted".to_string(),
            Rule {
                action: PolicyAction::Allow,
                reason: Some("exempted".to_string()),
            },
        );
        let spec = ToolSpec::new("trusted", "", serde_json::json!({}), RiskLevel::Privileged);
        assert!(matches!(policy.evaluate(&spec), ToolDecision::Deny { .. }));
    }
}
