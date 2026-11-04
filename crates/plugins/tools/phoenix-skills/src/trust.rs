//! Skill trust: how much of a skill the model is allowed to see.
//!
//! Trust is **derived from where the skill came from**, never from the skill's own
//! manifest. A `SKILL.md` that declares `trust: trusted` is ignored, because a manifest is
//! untrusted input written by whoever authored the skill. Only the host decides trust.
//!
//! The ordering `Installed < Trusted` is a security invariant: `Installed` must always
//! compare less than `Trusted`, because every exposure decision compares against it. A
//! test asserts the ordering so a refactor cannot silently invert it.

use serde::{Deserialize, Serialize};

use crate::SkillSource;

/// How much of a skill the model may see.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkillTrust {
    /// A skill from a registry, bundle or other installed package. Only its name and
    /// description are exposed. The body is never injected, because the operator has not
    /// necessarily reviewed the instructions inside it.
    Installed = 0,
    /// A skill the operator authored or placed in their own workspace. The full body is
    /// available to the model once the skill is activated.
    Trusted = 1,
}

impl SkillTrust {
    pub fn as_str(&self) -> &'static str {
        match self {
            SkillTrust::Installed => "installed",
            SkillTrust::Trusted => "trusted",
        }
    }

    /// Whether the full body of a skill at this trust level may be exposed to the model.
    pub fn exposes_body(&self) -> bool {
        matches!(self, SkillTrust::Trusted)
    }
}

/// The host policy that turns an origin into a trust level.
///
/// A deployment may tighten this: an operator who wants every skill to be reviewed can
/// force `Installed` for user skills too. The policy can only ever *lower* trust, never
/// raise it above what the origin allows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SkillTrustPolicy {
    /// When true, every skill is treated as installed regardless of origin.
    pub treat_all_as_installed: bool,
}

impl SkillTrustPolicy {
    /// The default policy: user and project skills are trusted, installed skills are not.
    pub fn standard() -> Self {
        Self {
            treat_all_as_installed: false,
        }
    }

    /// A policy that trusts nothing but explicitly reviewed skills.
    pub fn restrictive() -> Self {
        Self {
            treat_all_as_installed: true,
        }
    }

    /// The trust level for a skill from `source`.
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
        // The ordering is load-bearing: every exposure decision compares against it.
        assert!(SkillTrust::Installed < SkillTrust::Trusted);
        assert!(SkillTrust::Installed.exposes_body() == false);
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
