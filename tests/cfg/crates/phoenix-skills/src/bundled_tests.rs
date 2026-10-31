// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-skills\src\bundled.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn every_bundled_skill_parses() {
        let (skills, rejects) = bundled_skills_with_rejects();
        assert!(
            rejects.is_empty(),
            "bundled skills failed to parse: {rejects:?}"
        );
        assert_eq!(skills.len(), BUNDLED.len());
        assert_eq!(skills.len(), 16);
    }

    #[test]
    fn every_bundled_skill_has_a_description_and_activation_criteria() {
        for skill in bundled_skills() {
            assert!(
                !skill.description.is_empty(),
                "{} has no description",
                skill.name
            );
            assert!(
                !skill.activation.keywords.is_empty(),
                "{} has no activation keywords",
                skill.name
            );
            assert!(
                skill.activation.enforce_limits().is_ok(),
                "{} breaks an activation limit",
                skill.name
            );
        }
