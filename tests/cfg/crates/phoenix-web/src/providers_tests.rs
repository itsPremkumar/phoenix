// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-web\src\providers.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn every_source_is_free_and_reachable() {
        for source in source_catalogue() {
            assert!(!source.needs_key, "{} must not need a key", source.id);
            assert!(
                source.endpoint.starts_with("http") || source.endpoint.starts_with('{'),
                "{} must name a reachable endpoint",
                source.id
            );
        }
