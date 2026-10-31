// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-cli\src\onboard.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_credential_in_the_environment_becomes_a_candidate() {
        let candidates = detect_from_environment(|name| {
            if name == "OPENAI_API_KEY" {
                Some("sk-test".into())
            } else {
                None
            }
        });
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].provider_id, "openai");
        assert_eq!(
            candidates[0].api_key_ref.as_deref(),
            Some("env:OPENAI_API_KEY")
        );
        assert_eq!(candidates[0].model, "gpt-4o-mini");
