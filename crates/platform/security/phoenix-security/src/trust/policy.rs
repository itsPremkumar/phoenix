use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::trust::origin::{GateRequirement, Origin};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionMode {
    Ask,
    Allow,
    Deny,
}

impl PermissionMode {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            PermissionMode::Ask => "ask",
            PermissionMode::Allow => "allow",
            PermissionMode::Deny => "deny",
        }
    }

    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "ask" => PermissionMode::Ask,
            "allow" => PermissionMode::Allow,
            "deny" => PermissionMode::Deny,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersistentApproval {
    pub capability: String,
    pub fingerprint: Option<String>,
    pub origin: Option<Origin>,
    pub granted_at: String,
}

impl PersistentApproval {
    pub fn exact(
        capability: impl Into<String>,
        fingerprint: impl Into<String>,
        origin: Origin,
        granted_at: impl Into<String>,
    ) -> Self {
        Self {
            capability: capability.into(),
            fingerprint: Some(fingerprint.into()),
            origin: Some(origin),
            granted_at: granted_at.into(),
        }
    }

    #[must_use]
    pub fn covers(&self, capability: &str, fingerprint: &str, origin: Origin) -> bool {
        if self.capability != capability {
            return false;
        }
        if let Some(expected) = &self.fingerprint {
            if expected != fingerprint {
                return false;
            }
        }
        if let Some(expected) = self.origin {
            if expected != origin {
                return false;
            }
        }
        true
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersistentApprovalPolicy {
    grants: Vec<PersistentApproval>,
}

impl PersistentApprovalPolicy {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn grant(&mut self, approval: PersistentApproval) {
        self.grants.push(approval);
    }

    pub fn revoke(&mut self, capability: &str) -> usize {
        let before = self.grants.len();
        self.grants.retain(|grant| grant.capability != capability);
        before - self.grants.len()
    }

    #[must_use]
    pub fn allows(&self, capability: &str, fingerprint: &str, origin: Origin) -> bool {
        self.grants
            .iter()
            .any(|grant| grant.covers(capability, fingerprint, origin))
    }

    #[must_use]
    pub fn grants(&self) -> &[PersistentApproval] {
        &self.grants
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapabilityPermissionOverride {
    pub capability: String,
    pub requirement: GateRequirement,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapabilityOverridePolicy {
    overrides: BTreeMap<String, GateRequirement>,
}

impl CapabilityOverridePolicy {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set(&mut self, capability: &str, requirement: GateRequirement) {
        self.overrides.insert(capability.to_string(), requirement);
    }

    pub fn remove(&mut self, capability: &str) -> bool {
        self.overrides.remove(capability).is_some()
    }

    #[must_use]
    pub fn get(&self, capability: &str) -> Option<GateRequirement> {
        self.overrides.get(capability).copied()
    }

    #[must_use]
    pub fn resolve(
        &self,
        matrix: &crate::trust::origin::OriginGateMatrix,
        capability: &str,
        origin: Origin,
    ) -> GateRequirement {
        self.get(capability)
            .unwrap_or_else(|| matrix.requirement(capability, origin))
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutoApproveSetting {
    pub enabled: bool,
    pub max_risk: Option<phoenix_core::RiskLevel>,
}
impl AutoApproveSetting {
    #[must_use]
    pub fn allows(self, risk: phoenix_core::RiskLevel) -> bool {
        if !self.enabled {
            return false;
        }
        match self.max_risk {
            None => true,
            Some(ceiling) => risk <= ceiling,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_core::RiskLevel;

    #[test]
    fn a_standing_approval_covers_the_call_it_was_granted_for() {
        let mut policy = PersistentApprovalPolicy::new();
        policy.grant(PersistentApproval::exact(
            "shell_exec",
            "fingerprint-abc",
            Origin::LoopRun,
            "2026-10-20T00:00:00Z",
        ));
        assert!(policy.allows("shell_exec", "fingerprint-abc", Origin::LoopRun));
        assert!(!policy.allows("shell_exec", "fingerprint-xyz", Origin::LoopRun));
        assert!(!policy.allows("shell_exec", "fingerprint-abc", Origin::Automation));
        assert!(!policy.allows("fs_write", "fingerprint-abc", Origin::LoopRun));
    }

    #[test]
    fn revoking_removes_every_standing_approval_for_the_capability() {
        let mut policy = PersistentApprovalPolicy::new();
        policy.grant(PersistentApproval::exact(
            "shell_exec",
            "a",
            Origin::LoopRun,
            "2026-10-20T00:00:00Z",
        ));
        policy.grant(PersistentApproval::exact(
            "shell_exec",
            "b",
            Origin::Product,
            "2026-10-20T00:00:00Z",
        ));
        assert_eq!(policy.revoke("shell_exec"), 2);
        assert!(!policy.allows("shell_exec", "a", Origin::LoopRun));
    }

    #[test]
    fn an_override_replaces_the_matrix_entry() {
        let mut matrix = crate::trust::origin::OriginGateMatrix::new();
        matrix.set(
            "memory_read",
            Origin::Automation,
            GateRequirement::Forbidden,
        );
        let mut overrides = CapabilityOverridePolicy::new();
        overrides.set("memory_read", GateRequirement::Ungated);
        assert_eq!(
            overrides.resolve(&matrix, "memory_read", Origin::Automation),
            GateRequirement::Ungated
        );
        assert_eq!(
            overrides.resolve(&matrix, "fs_write", Origin::Automation),
            GateRequirement::Forbidden
        );
    }

    #[test]
    fn auto_approval_is_off_by_default() {
        let setting = AutoApproveSetting::default();
        assert!(!setting.allows(RiskLevel::ReadOnly));
    }

    #[test]
    fn auto_approval_respects_the_risk_ceiling() {
        let setting = AutoApproveSetting {
            enabled: true,
            max_risk: Some(RiskLevel::Mutating),
        };
        assert!(setting.allows(RiskLevel::ReadOnly));
        assert!(setting.allows(RiskLevel::Mutating));
        assert!(!setting.allows(RiskLevel::Destructive));
        assert!(!setting.allows(RiskLevel::External));
    }
}
