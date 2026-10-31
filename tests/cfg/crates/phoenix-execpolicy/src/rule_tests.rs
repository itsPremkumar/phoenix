// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-execpolicy\src\rule.rs
// original inline module name: tests

    use super::*;

    fn tokens(tokens: &[&str]) -> Vec<String> {
        tokens.iter().map(|token| token.to_string()).collect()
    }

    #[test]
    fn prefix_patterns_match_the_documented_shapes() {
        let pattern = PrefixPattern {
            first: Arc::from("git"),
            rest: vec![PatternToken::Single("status".to_string())].into(),
        };
        assert_eq!(
            pattern.matches_prefix(&tokens(&["git", "status", "--short"])),
            Some(tokens(&["git", "status"]))
        );
        // Extra command tokens are fine; a shorter command or a different token is not.
        assert!(pattern.matches_prefix(&tokens(&["git"])).is_none());
        assert!(pattern.matches_prefix(&tokens(&["git", "log"])).is_none());
        assert!(pattern
            .matches_prefix(&tokens(&["hub", "status"]))
            .is_none());
    }

    #[test]
    fn pattern_tokens_accept_alternatives() {
        let pattern = PrefixPattern {
            first: Arc::from("sh"),
            rest: vec![PatternToken::Alts(vec!["-c".to_string(), "-l".to_string()])].into(),
        };
        assert!(pattern
            .matches_prefix(&tokens(&["sh", "-c", "boom"]))
            .is_some());
        assert!(pattern
            .matches_prefix(&tokens(&["sh", "-l", "boom"]))
            .is_some());
        assert!(pattern
            .matches_prefix(&tokens(&["sh", "-x", "boom"]))
            .is_none());

        let token = PatternToken::Alts(vec!["a".to_string(), "b".to_string()]);
        assert_eq!(token.alternatives(), ["a", "b"]);
    }

    #[test]
    fn network_hosts_are_normalized_like_codex() {
        assert_eq!(
            normalize_network_rule_host(" Example.COM. ").unwrap(),
            "example.com"
        );
        assert_eq!(
            normalize_network_rule_host("example.com:443").unwrap(),
            "example.com"
        );
        assert_eq!(normalize_network_rule_host("[::1]:8080").unwrap(), "::1");
        assert_eq!(
            normalize_network_rule_host("[2001:db8::1]").unwrap(),
            "2001:db8::1"
        );
        assert_eq!(
            normalize_network_rule_host("2001:db8::1").unwrap(),
            "2001:db8::1"
        );
    }

    #[test]
    fn network_hosts_reject_schemes_wildcards_and_whitespace() {
        for raw in [
            "https://example.com",
            "example.com/path",
            "example.com?x=1",
            "example.com#frag",
            "*.example.com",
            "exa mple.com",
            "",
            "   ",
            "[::1",
        ] {
            assert!(
                normalize_network_rule_host(raw).is_err(),
                "expected {raw:?} to be rejected"
            );
        }
        assert_eq!(
            normalize_network_rule_host("*.example.com")
                .unwrap_err()
                .to_string(),
            "invalid rule: network_rule host must be a specific host; wildcards are not allowed"
        );
        assert_eq!(
            normalize_network_rule_host("exa mple.com")
                .unwrap_err()
                .to_string(),
            "invalid rule: network_rule host cannot contain whitespace"
        );
        assert_eq!(
            normalize_network_rule_host("").unwrap_err().to_string(),
            "invalid rule: network_rule host cannot be empty"
        );
