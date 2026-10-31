// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-models\src\metadata.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_known_model_is_found() {
        let metadata = lookup("openai", "gpt-4o").metadata().unwrap();
        assert_eq!(metadata.context_window, 128_000);
        assert_eq!(metadata.input_per_million, 2.50);
    }

    #[test]
    fn an_unknown_model_is_unknown_rather_than_guessed() {
        assert_eq!(lookup("openai", "gpt-9-ultra"), Lookup::Unknown);
        assert!(lookup("nobody", "nothing").metadata().is_none());
    }

    #[test]
    fn the_provider_disambiguates_the_same_upstream_name() {
        // A model listed under two providers resolves by the provider.
        assert!(lookup("openai", "gpt-4o").metadata().is_some());
        assert!(lookup("someone-else", "gpt-4o").metadata().is_none());
    }

    #[test]
    fn a_model_is_found_by_its_name_alone() {
        let (provider, metadata) = lookup_by_name("claude-sonnet-4-5").unwrap();
        assert_eq!(provider, "anthropic");
        assert_eq!(metadata.context_window, 200_000);
    }

    #[test]
    fn a_local_model_has_no_price() {
        let metadata = lookup("ollama", "llama3.1").metadata().unwrap();
        assert_eq!(metadata.input_per_million, 0.0);
    }

    #[test]
    fn the_token_estimate_is_about_four_characters_each() {
        assert_eq!(estimate_tokens(400), 100);
        assert_eq!(estimate_chars(100), 400);
    }

    #[test]
    fn the_table_has_no_duplicate_provider_and_model_pairs() {
        let mut seen = std::collections::BTreeSet::new();
        for row in table() {
            assert!(
                seen.insert((row.provider, row.upstream)),
                "the table lists `{}` twice",
                row.upstream
            );
        }
