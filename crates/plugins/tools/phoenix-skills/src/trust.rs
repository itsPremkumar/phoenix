use serde::{Deserialize, Serialize};

use crate::SkillSource;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkillTrust {
    Installed = 0,
    Trusted = 1,
}

impl SkillTrust {
    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "public API; by-value change ripples across the workspace and is tracked as a follow-up"
    )]
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            SkillTrust::Installed => "installed",
            SkillTrust::Trusted => "trusted",
        }
    }

    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "public API; by-value change ripples across the workspace and is tracked as a follow-up"
    )]
    #[must_use]
    pub fn exposes_body(&self) -> bool {
        matches!(self, SkillTrust::Trusted)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SkillTrustPolicy {
    pub treat_all_as_installed: bool,
}

impl SkillTrustPolicy {
    #[must_use]
    pub fn standard() -> Self {
        Self {
            treat_all_as_installed: false,
        }
    }

    #[must_use]
    pub fn restrictive() -> Self {
        Self {
            treat_all_as_installed: true,
        }
    }

    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "public API; by-value change ripples across the workspace and is tracked as a follow-up"
    )]
    #[must_use]
    pub fn trust_for(&self, source: SkillSource) -> SkillTrust {
        if self.treat_all_as_installed {
            SkillTrust::Installed
        } else {
            source.trust()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installed_trust_is_never_greater_than_trusted_trust() {
        assert!(SkillTrust::Installed < SkillTrust::Trusted);
        assert!(!SkillTrust::Installed.exposes_body());
        assert!(SkillTrust::Trusted.exposes_body());
    }

    #[test]
    fn trust_is_derived_from_the_origin_and_never_from_the_manifest() {
        assert_eq!(SkillSource::User.trust(), SkillTrust::Trusted);
        assert_eq!(SkillSource::Project.trust(), SkillTrust::Trusted);
        assert_eq!(SkillSource::Installed.trust(), SkillTrust::Installed);
    }

    #[test]
    fn the_restrictive_policy_can_only_lower_trust() {
        let policy = SkillTrustPolicy::restrictive();
        assert_eq!(policy.trust_for(SkillSource::User), SkillTrust::Installed);
        assert_eq!(
            policy.trust_for(SkillSource::Project),
            SkillTrust::Installed
        );
        assert_eq!(
            policy.trust_for(SkillSource::Installed),
            SkillTrust::Installed
        );
    }

    #[test]
    fn the_standard_policy_leaves_origins_alone() {
        let policy = SkillTrustPolicy::standard();
        assert_eq!(policy.trust_for(SkillSource::User), SkillTrust::Trusted);
        assert_eq!(
            policy.trust_for(SkillSource::Installed),
            SkillTrust::Installed
        );
    }
}
