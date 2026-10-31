// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-execpolicy\src\reasons.rs
// original inline module name: tests

    use super::*;

    fn tokens(tokens: &[&str]) -> Vec<String> {
        tokens.iter().map(|token| token.to_string()).collect()
    }

    fn evaluate(matched: Vec<RuleMatch>) -> Evaluation {
        let decision = matched.iter().map(RuleMatch::decision).max().unwrap();
        Evaluation {
            decision,
            matched_rules: matched,
        }
    }

    #[test]
    fn plain_commands_render_without_quotes() {
        assert_eq!(
            render_command(&tokens(&["git", "reset", "--hard"])),
            "git reset --hard"
        );
        assert_eq!(
            render_command(&tokens(&["echo", "two words"])),
            "echo 'two words'"
        );
    }

    #[test]
    fn prompt_reasons_use_the_justification_of_the_most_specific_rule() {
        let evaluation = evaluate(vec![
            RuleMatch::PrefixRuleMatch {
                matched_prefix: tokens(&["deploy"]),
                decision: Decision::Prompt,
                resolved_program: None,
                justification: Some("production deploys need review".into()),
            },
            RuleMatch::PrefixRuleMatch {
                matched_prefix: tokens(&["deploy", "prod"]),
                decision: Decision::Prompt,
                resolved_program: None,
                justification: Some("prod deploys are dangerous".into()),
            },
        ]);
        assert_eq!(
            prompt_reason(&tokens(&["deploy", "prod", "api"]), &evaluation).unwrap(),
            "`deploy prod api` requires approval: prod deploys are dangerous"
        );
    }

    #[test]
    fn prompt_reasons_without_justification_say_by_policy() {
        let evaluation = evaluate(vec![RuleMatch::PrefixRuleMatch {
            matched_prefix: tokens(&["deploy"]),
            decision: Decision::Prompt,
            resolved_program: None,
            justification: None,
        }]);
        assert_eq!(
            prompt_reason(&tokens(&["deploy"]), &evaluation).unwrap(),
            "`deploy` requires approval by policy"
        );
    }

    #[test]
    fn prompt_reasons_are_none_without_a_prompt_rule() {
        let evaluation = evaluate(vec![RuleMatch::HeuristicsRuleMatch {
            command: tokens(&["ls"]),
            decision: Decision::Prompt,
        }]);
        assert!(prompt_reason(&tokens(&["ls"]), &evaluation).is_none());
    }

    #[test]
    fn forbidden_reasons_prefer_justification_then_prefix_then_policy() {
        let justified = evaluate(vec![RuleMatch::PrefixRuleMatch {
            matched_prefix: tokens(&["git", "reset"]),
            decision: Decision::Forbidden,
            resolved_program: None,
            justification: Some("Use `git restore` instead".into()),
        }]);
        assert_eq!(
            forbidden_reason(&tokens(&["git", "reset", "--hard"]), &justified),
            "`git reset --hard` rejected: Use `git restore` instead"
        );

        let bare = evaluate(vec![RuleMatch::PrefixRuleMatch {
            matched_prefix: tokens(&["git", "reset"]),
            decision: Decision::Forbidden,
            resolved_program: None,
            justification: None,
        }]);
        assert_eq!(
            forbidden_reason(&tokens(&["git", "reset", "--hard"]), &bare),
            "`git reset --hard` rejected: policy forbids commands starting with `git reset`"
        );

        let heuristics = evaluate(vec![RuleMatch::HeuristicsRuleMatch {
            command: tokens(&["ls"]),
            decision: Decision::Forbidden,
        }]);
        assert_eq!(
            forbidden_reason(&tokens(&["ls"]), &heuristics),
            "`ls` rejected: blocked by policy"
        );
    }

    #[test]
    fn forbidden_reasons_choose_the_longest_matching_prefix() {
        let evaluation = evaluate(vec![
            RuleMatch::PrefixRuleMatch {
                matched_prefix: tokens(&["git"]),
                decision: Decision::Forbidden,
                resolved_program: None,
                justification: Some("no git at all".into()),
            },
            RuleMatch::PrefixRuleMatch {
                matched_prefix: tokens(&["git", "push"]),
                decision: Decision::Forbidden,
                resolved_program: None,
                justification: Some("no pushes".into()),
            },
        ]);
        assert_eq!(
            forbidden_reason(&tokens(&["git", "push", "origin"]), &evaluation),
            "`git push origin` rejected: no pushes"
        );
    }
