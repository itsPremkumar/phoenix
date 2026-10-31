// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-update-core\src\lib.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn version_comparison_works() {
        assert!(version_is_newer("v0.2.0", "0.1.9"));
        assert!(!version_is_newer("v0.1.0", "0.1.0"));
    }

    #[test]
    fn update_versions_follow_semver_precedence_not_build_metadata() {
        for (release, current) in [
            ("v1.0.0-preview.10", "1.0.0-preview.9"),
            ("v1.0.0", "1.0.0-preview.10"),
            ("v1.0.0-preview.1", "0.99.999"),
            ("v1.1.0", "1.0.99"),
            ("v2.0.0", "1.99.99"),
        ] {
            assert!(version_is_newer(release, current), "{release} > {current}");
            assert!(!version_is_newer(current, release), "{current} < {release}");
        }
        for (release, current) in [
            ("v1.0.0-preview.9+build.2", "1.0.0-preview.9+build.1"),
            ("v1.0.0-preview.9", "1.0.0-preview.9+abc"),
            ("v1.0.0+build.2", "1.0.0+build.1"),
        ] {
            assert!(!version_is_newer(release, current));
            assert!(!version_is_newer(current, release));
        }
        for malformed in [
            "",
            "unknown",
            "main-abcdef0",
            "vv1.0.0",
            "1.0",
            "1.0.x",
            "1.0.0-preview.01",
        ] {
            assert!(!version_is_newer(malformed, "0.1.0"), "{malformed}");
            assert!(!version_is_newer("1.0.0", malformed), "{malformed}");
        }
