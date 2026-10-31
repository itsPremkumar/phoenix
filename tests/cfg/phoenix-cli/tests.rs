    use super::*;

    fn check_args(rules: Vec<std::path::PathBuf>, command: &[&str]) -> ExecPolicyCheckArgs {
        ExecPolicyCheckArgs {
            rules,
            pretty: false,
            resolve_host_executables: false,
            command: command.iter().map(|token| token.to_string()).collect(),
        }
    }

    #[test]
    fn check_prints_matched_rules_and_the_strictest_decision() {
        let dir = tempfile::tempdir().unwrap();
        let rules = dir.path().join("project.rules");
        std::fs::write(
            &rules,
            r#"
prefix_rule(pattern = ["git"], decision = "forbidden", justification = "no git")
prefix_rule(pattern = ["git", "status"], decision = "allow")
"#,
        )
        .unwrap();

        let json = check_json(&check_args(vec![rules], &["git", "status"])).unwrap();
        assert_eq!(
            json,
            concat!(
                r#"{"matchedRules":["#,
                r#"{"prefixRuleMatch":{"matchedPrefix":["git"],"decision":"forbidden","justification":"no git"}},"#,
                r#"{"prefixRuleMatch":{"matchedPrefix":["git","status"],"decision":"allow"}}],"#,
                r#""decision":"forbidden"}"#
            )
        );
    }

    #[test]
    fn check_without_a_match_omits_the_decision() {
        let dir = tempfile::tempdir().unwrap();
        let rules = dir.path().join("project.rules");
        std::fs::write(&rules, "prefix_rule(pattern = [\"git\", \"status\"])\n").unwrap();

        let json = check_json(&check_args(vec![rules], &["ls", "-la"])).unwrap();
        assert_eq!(json, r#"{"matchedRules":[]}"#);
    }

    #[test]
    fn check_reports_read_and_parse_failures() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing.rules");
        let error = check_json(&check_args(vec![missing], &["ls"])).unwrap_err();
        assert!(error.to_string().contains("failed to read policy at"));

        let broken = dir.path().join("broken.rules");
        std::fs::write(&broken, "prefix_rule(pattern = [\"ls\"]\n").unwrap();
        let error = check_json(&check_args(vec![broken], &["ls"])).unwrap_err();
        assert!(error.to_string().contains("broken.rules:2:1:"));
    }
}
