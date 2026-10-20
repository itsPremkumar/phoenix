//! Standing approvals, per-capability overrides and the auto-approve setting.
//!
//! An *interactive* approval answers one call. A *standing* approval answers a class of
//! calls: "always allow this, from this origin, for this fingerprint". The second kind
//! is what makes an assistant usable, and it is also what makes it dangerous, so the
//! standing approval is deliberately narrow.
//!
//! A standing approval carries:
//!
//! * the **capability** it covers, always;
//! * an optional **fingerprint**, which pins it to one exact call;
//! * an optional **origin**, which pins it to one kind of caller.
//!
//! The narrower the grant, the fewer calls it covers. A grant with neither a
//! fingerprint nor an origin is the broadest thing this module can express, and it is
//! deliberately still narrower than "allow everything": it names one capability.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::origin::{GateRequirement, Origin};

/// How the operator wants permission prompts handled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionMode {
    /// Ask about everything that is not ungated.
    Ask,
    /// Allow anything that is not forbidden.
    Allow,
    /// Allow nothing that needs a decision.
    Deny,
}

impl PermissionMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            PermissionMode::Ask => "ask",
            PermissionMode::Allow => "allow",
            PermissionMode::Deny => "deny",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "ask" => PermissionMode::Ask,
            "allow" => PermissionMode::Allow,
            "deny" => PermissionMode::Deny,
            _ => return None,
        })
    }
}

/// A standing approval.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersistentApproval {
    /// The capability the approval covers.
    pub capability: String,
    /// The exact call the approval covers. `None` means any call of that capability.
    pub fingerprint: Option<String>,
    /// The caller kind the approval covers. `None` means any origin.
    pub origin: Option<Origin>,
    /// When the approval was granted.
    pub granted_at: String,
}

impl PersistentApproval {
    /// A standing approval for one capability, at one origin, for one exact call.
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

    /// Whether this approval covers a call.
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

/// The set of standing approvals.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersistentApprovalPolicy {
    grants: Vec<PersistentApproval>,
}

impl PersistentApprovalPolicy {
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a standing approval.
    pub fn grant(&mut self, approval: PersistentApproval) {
        self.grants.push(approval);
    }

    /// Remove the standing approvals for a capability.
    pub fn revoke(&mut self, capability: &str) -> usize {
        let before = self.grants.len();
        self.grants.retain(|grant| grant.capability != capability);
        before - self.grants.len()
    }

    /// Whether a standing approval covers a call.
    pub fn allows(&self, capability: &str, fingerprint: &str, origin: Origin) -> bool {
        self.grants
            .iter()
            .any(|grant| grant.covers(capability, fingerprint, origin))
    }

    /// The standing approvals.
    pub fn grants(&self) -> &[PersistentApproval] {
        &self.grants
    }
}

/// A per-capability override of the gate requirement.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapabilityPermissionOverride {
    /// The capability the override covers.
    pub capability: String,
    /// The requirement the override installs.
    pub requirement: GateRequirement,
}

/// The set of per-capability overrides.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapabilityOverridePolicy {
    overrides: BTreeMap<String, GateRequirement>,
}

impl CapabilityOverridePolicy {
    pub fn new() -> Self {
        Self::default()
    }

    /// Install an override.
    pub fn set(&mut self, capability: &str, requirement: GateRequirement) {
        self.overrides
            .insert(capability.to_string(), requirement);
    }

    /// Remove an override.
    pub fn remove(&mut self, capability: &str) -> bool {
        self.overrides.remove(capability).is_some()
    }

    /// The override for a capability, if there is one.
    pub fn get(&self, capability: &str) -> Option<GateRequirement> {
        self.overrides.get(capability).copied()
    }

    /// The requirement for a capability at an origin, with the override applied.
    ///
    /// An override replaces the matrix entry for every origin. That is what "override"
    /// means, and it is why overrides are a separate mechanism from the matrix rather
    /// than a special case in it.
    pub fn resolve(
        &self,
        matrix: &crate::origin::OriginGateMatrix,
        capability: &str,
        origin: Origin,
    ) -> GateRequirement {
        self.get(capability)
            .unwrap_or_else(|| matrix.requirement(capability, origin))
    }
}

/// Whether low-risk calls are approved without a human.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutoApproveSetting {
    /// Whether auto-approval is on.
    pub enabled: bool,
    /// The highest risk level that may be auto-approved.
    pub max_risk: Option<phoenix_core::RiskLevel>,
}

impl Default for AutoApproveSetting {
    fn default() -> Self {
        Self {
            enabled: false,
            max_risk: None,
        }
    }
}

impl AutoApproveSetting {
    /// Whether a call of this risk may be auto-approved.
    pub fn allows(&self, risk: phoenix_core::RiskLevel) -> bool {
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
        let mut matrix = crate::origin::OriginGateMatrix::new();
        matrix.set("memory_read", Origin::Automation, GateRequirement::Forbidden);
        let mut overrides = CapabilityOverridePolicy::new();
        overrides.set("memory_read", GateRequirement::Ungated);
        assert_eq!(
            overrides.resolve(&matrix, "memory_read", Origin::Automation),
            GateRequirement::Ungated
        );
        // A capability with no override still follows the matrix.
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
