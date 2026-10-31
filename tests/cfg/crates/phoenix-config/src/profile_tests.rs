// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-config\src\profile.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn the_builtin_catalogue_covers_twenty_six_provider_profiles() {
        let registry = ProviderProfileRegistry::builtin();
        assert!(
            registry.visible().len() >= 26,
            "expected at least 26 profiles, found {}",
            registry.visible().len()
        );
        for profile in registry.visible() {
            assert!(
                profile.base_url.is_some(),
                "{} has no base URL",
                profile.name
            );
            assert!(!profile.name.is_empty());
        }
