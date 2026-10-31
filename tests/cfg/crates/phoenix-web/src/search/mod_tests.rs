// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-web\src\search\mod.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn provider_names_round_trip() {
        for provider in ProviderId::all() {
            assert_eq!(
                ProviderId::parse(provider.as_str()),
                Some(*provider),
                "{} must round trip",
                provider.as_str()
            );
        }
