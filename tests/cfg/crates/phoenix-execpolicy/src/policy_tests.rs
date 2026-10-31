// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-execpolicy\src\policy.rs
// original inline module name: tests

    use super::*;

    fn tokens(tokens: &[&str]) -> Vec<String> {
        tokens.iter().map(|token| token.to_string()).collect()
    }

    fn allow_all(_: &[String]) -> Decision {
        Decision::Allow
    }

    fn prompt_all(_: &[String]) -> Decision {
        Decision::Prompt
    }

    #[test]
    fn unmatched_commands_use_the_heuristics_fallback() {
        let policy = Policy::empty();
        let evaluation = policy.check(&tokens(&["ls"]), &prompt_all);
        assert_eq!(evaluation.decision, Decision::Prompt);
        assert!(!evaluation.is_match());
        assert_eq!(
            evaluation.matched_rules,
            vec![RuleMatch::HeuristicsRuleMatch {
                command: tokens(&["ls"]),
                decision: Decision::Prompt,
            }]
        );
    }

    #[test]
    fn a_policy_match_overrides_the_heuristics_fallback() {
        let mut policy = Policy::empty();
        policy
            .add_prefix_rule(&tokens(&["ls"]), Decision::Allow)
            .unwrap();
        // The fallback would forbid, but the matched allow rule is the whole evaluation:
        // the fallback only renders a decision when *no* rule matched.
        let evaluation = policy.check(&tokens(&["ls", "-la"]), &|_: &[String]| Decision::Forbidden);
        assert_eq!(evaluation.decision, Decision::Allow);
        assert!(evaluation.is_match());
    }

    #[test]
    fn strictest_decision_wins_across_matched_rules() {
        let mut policy = Policy::empty();
        policy
            .add_prefix_rule(&tokens(&["git"]), Decision::Allow)
            .unwrap();
        policy
            .add_prefix_rule(&tokens(&["git", "reset"]), Decision::Forbidden)
            .unwrap();
        let evaluation = policy.check(&tokens(&["git", "reset", "--hard"]), &allow_all);
        assert_eq!(evaluation.decision, Decision::Forbidden);
        assert_eq!(evaluation.matched_rules.len(), 2);
    }

    #[test]
    fn multiple_commands_aggregate_to_the_strictest_decision() {
        let mut policy = Policy::empty();
        policy
            .add_prefix_rule(&tokens(&["cargo", "test"]), Decision::Allow)
            .unwrap();
        policy
            .add_prefix_rule(&tokens(&["rm"]), Decision::Forbidden)
            .unwrap();
        let commands = vec![tokens(&["cargo", "test"]), tokens(&["rm", "-rf", "/"])];
        let evaluation = policy.check_multiple(commands, &prompt_all);
        assert_eq!(evaluation.decision, Decision::Forbidden);
        assert_eq!(evaluation.matched_rules.len(), 2);
    }

    #[test]
    fn empty_prefixes_and_empty_commands_are_handled() {
        let mut policy = Policy::empty();
        let error = policy.add_prefix_rule(&[], Decision::Allow).unwrap_err();
        assert_eq!(
            error.to_string(),
            "invalid pattern element: prefix cannot be empty"
        );
        assert!(policy.matches_for_command(&[], None).is_empty());
    }

    #[test]
    fn allowed_prefixes_are_sorted_and_deduplicated() {
        let mut policy = Policy::empty();
        policy
            .add_prefix_rule(&tokens(&["git", "status"]), Decision::Allow)
            .unwrap();
        policy
            .add_prefix_rule(&tokens(&["git", "status"]), Decision::Allow)
            .unwrap();
        policy
            .add_prefix_rule(&tokens(&["git", "log"]), Decision::Forbidden)
            .unwrap();
        policy
            .add_prefix_rule(&tokens(&["cargo", "test"]), Decision::Allow)
            .unwrap();
        assert_eq!(
            policy.get_allowed_prefixes(),
            vec![tokens(&["cargo", "test"]), tokens(&["git", "status"])]
        );
    }

    #[test]
    fn network_rules_compile_with_last_wins_ordering() {
        let mut policy = Policy::empty();
        policy
            .add_network_rule(
                "example.com",
                NetworkRuleProtocol::Https,
                Decision::Forbidden,
                None,
            )
            .unwrap();
        policy
            .add_network_rule(
                "example.com",
                NetworkRuleProtocol::Https,
                Decision::Allow,
                None,
            )
            .unwrap();
        policy
            .add_network_rule(
                "blocked.test",
                NetworkRuleProtocol::Https,
                Decision::Prompt,
                None,
            )
            .unwrap();
        policy
            .add_network_rule(
                "denied.test",
                NetworkRuleProtocol::Http,
                Decision::Forbidden,
                None,
            )
            .unwrap();
        let (allowed, denied) = policy.compiled_network_domains();
        assert_eq!(allowed, vec!["example.com"]);
        assert_eq!(denied, vec!["denied.test"]);
    }

    #[test]
    fn network_rules_reject_empty_justifications() {
        let mut policy = Policy::empty();
        let error = policy
            .add_network_rule(
                "example.com",
                NetworkRuleProtocol::Https,
                Decision::Allow,
                Some("  ".into()),
            )
            .unwrap_err();
        assert_eq!(
            error.to_string(),
            "invalid rule: justification cannot be empty"
        );
    }

    #[test]
    fn absolute_paths_resolve_basename_rules_when_enabled() {
        let absolute = if cfg!(windows) {
            r"C:\tools\git.exe"
        } else {
            "/usr/bin/git"
        };
        let mut policy = Policy::empty();
        policy
            .add_prefix_rule(&tokens(&["git", "status"]), Decision::Allow)
            .unwrap();
        let command = vec![absolute.to_string(), "status".to_string()];
        let options = MatchOptions {
            resolve_host_executables: true,
        };

        // Without resolution the literal first token has no rules.
        assert!(policy.matches_for_command(&command, None).is_empty());
        let matched = policy.matches_for_command_with_options(&command, None, &options);
        assert_eq!(matched.len(), 1);
        match &matched[0] {
            RuleMatch::PrefixRuleMatch {
                resolved_program,
                matched_prefix,
                ..
            } => {
                assert_eq!(
                    resolved_program.as_deref(),
                    Some(PathBuf::from(absolute).as_path())
                );
                assert_eq!(matched_prefix, &tokens(&["git", "status"]));
            }
            other => panic!("expected a prefix rule match, got {other:?}"),
        }
