// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-skills\src\trust.rs
// original inline module name: tests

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
