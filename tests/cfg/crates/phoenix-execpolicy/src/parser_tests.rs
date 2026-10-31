// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-execpolicy\src\parser.rs
// original inline module name: tests

    use super::*;

    fn tokens(tokens: &[&str]) -> Vec<String> {
        tokens.iter().map(|token| token.to_string()).collect()
    }

    fn parse_one(contents: &str) -> Result<Policy> {
        let mut parser = PolicyParser::new();
        parser.parse("test.rules", contents)?;
        Ok(parser.build())
    }

    #[test]
    fn documented_policy_shapes_parse() {
        let host_executable_line = if cfg!(windows) {
            r#"host_executable(name = "git", paths = ["C:\\tools\\git.exe", "D:\\Git\\cmd\\git.exe"])"#
        } else {
            r#"host_executable(name = "git", paths = ["/usr/bin/git", "/opt/homebrew/bin/git"])"#
        };
        let contents = format!(
            r#"
# Allow read-only git commands.
prefix_rule(
    pattern = ["git", "status"],
    decision = "allow",
)
prefix_rule(pattern = ["git", "checkout", "gh-pages"], decision = "forbidden")
prefix_rule(pattern = [["bash", "sh"], "-c"], decision = "prompt", justification = "shells run arbitrary code")
network_rule(host = "api.github.com", protocol = "https", decision = "allow")
{host_executable_line}
"#
        );
        let policy = parse_one(&contents).unwrap();

        let git = policy.rules().get("git").unwrap();
        assert_eq!(git.len(), 2);
        assert_eq!(git[0].decision, Decision::Allow);
        assert_eq!(git[0].justification, None);
        assert_eq!(git[1].decision, Decision::Forbidden);

        // First-token alternatives expand into one rule per alternative.
        let bash = policy.rules().get("bash").unwrap();
        let sh = policy.rules().get("sh").unwrap();
        assert_eq!(bash.len(), 1);
        assert_eq!(sh.len(), 1);
        let matched = bash[0]
            .matches(&tokens(&["bash", "-c", "echo hi"]))
            .unwrap();
        assert_eq!(matched.decision(), Decision::Prompt);
        let matched = sh[0].matches(&tokens(&["sh", "-c", "echo hi"])).unwrap();
        assert_eq!(matched.decision(), Decision::Prompt);
        assert!(sh[0].matches(&tokens(&["sh", "-l"])).is_none());

        assert_eq!(policy.network_rules().len(), 1);
        assert_eq!(policy.network_rules()[0].host, "api.github.com");
        assert_eq!(policy.network_rules()[0].decision, Decision::Allow);
        assert_eq!(policy.host_executables().get("git").unwrap().len(), 2);
    }

    #[test]
    fn decisions_default_to_allow_and_deny_maps_to_forbidden() {
        let policy = parse_one(
            r#"
prefix_rule(pattern = ["ls"])
network_rule(host = "example.com", protocol = "https", decision = "deny")
"#,
        )
        .unwrap();
        let ls = &policy.rules().get("ls").unwrap()[0];
        assert_eq!(ls.decision, Decision::Allow);
        assert_eq!(policy.network_rules()[0].decision, Decision::Forbidden);
    }

    #[test]
    fn match_and_not_match_examples_are_validated_at_parse_time() {
        let policy = parse_one(
            r#"
prefix_rule(
    pattern = ["git", "status"],
    decision = "allow",
    match = ["git status", ["git", "status", "--short"]],
    not_match = ["git log", ["git", "push"]],
)
"#,
        )
        .unwrap();
        assert_eq!(policy.rules().get("git").unwrap().len(), 1);

        let error =
            parse_one("prefix_rule(pattern = [\"git\", \"status\"], match = [\"git log\"])\n")
                .unwrap_err();
        let message = error.to_string();
        assert!(
            message
                .starts_with("test.rules:1:1: expected every example to match at least one rule."),
            "unexpected message: {message}"
        );
        assert!(message.contains("unmatched examples: [\"git log\"]"));

        let error = parse_one(
            "prefix_rule(pattern = [\"git\", \"status\"], not_match = [\"git status\"])\n",
        )
        .unwrap_err();
        let message = error.to_string();
        assert!(
            message
                .starts_with("test.rules:1:1: expected example to not match rule `PrefixRuleMatch"),
            "unexpected message: {message}"
        );
        assert!(message.contains("git status"));
    }

    #[test]
    fn examples_must_be_non_empty() {
        let error = parse_one("prefix_rule(pattern = [\"ls\"], match = [\"   \"])\n").unwrap_err();
        assert!(error
            .message()
            .contains("example cannot be an empty string"));
        let error = parse_one("prefix_rule(pattern = [\"ls\"], not_match = [[]])\n").unwrap_err();
        assert!(error.message().contains("example cannot be an empty list"));
    }

    #[test]
    fn unknown_functions_and_arguments_fail_loudly() {
        let error = parse_one("bogus_rule(pattern = [\"ls\"])\n").unwrap_err();
        assert_eq!(
            error.to_string(),
            "test.rules:1:1: unknown policy function `bogus_rule`"
        );

        let error = parse_one("prefix_rule(patternx = [\"ls\"])\n").unwrap_err();
        assert_eq!(
            error.to_string(),
            "test.rules:1:1: missing required argument `pattern`"
        );

        let error = parse_one("prefix_rule(pattern = [\"ls\"], extra = \"x\")\n").unwrap_err();
        assert_eq!(error.message(), "unknown argument `extra`");

        let error = parse_one(
            "prefix_rule(pattern = [\"ls\"], decision = \"allow\", decision = \"prompt\")\n",
        )
        .unwrap_err();
        assert_eq!(error.message(), "duplicate argument `decision`");

        let error = parse_one("prefix_rule(decision = \"allow\", [\"ls\"])\n").unwrap_err();
        assert_eq!(
            error.message(),
            "positional argument after keyword argument"
        );

        let error = parse_one("prefix_rule([\"ls\"], pattern = [\"ls\"])\n").unwrap_err();
        assert_eq!(error.message(), "argument `pattern` was provided twice");
    }

    #[test]
    fn malformed_patterns_are_rejected() {
        let error = parse_one("prefix_rule(pattern = [])\n").unwrap_err();
        assert_eq!(
            error.message(),
            "invalid pattern element: pattern cannot be empty"
        );

        let error = parse_one("prefix_rule(pattern = [[]])\n").unwrap_err();
        assert_eq!(
            error.message(),
            "invalid pattern element: pattern alternatives cannot be empty"
        );

        let error = parse_one("prefix_rule(pattern = [[\"a\", [\"b\"]]])\n").unwrap_err();
        assert_eq!(
            error.message(),
            "invalid pattern element: pattern alternative must be a string (got list)"
        );

        let error = parse_one("prefix_rule(pattern = \"git\")\n").unwrap_err();
        assert_eq!(
            error.message(),
            "expected a list for `pattern` (got string)"
        );
    }

    #[test]
    fn justifications_must_not_be_blank() {
        let error =
            parse_one("prefix_rule(pattern = [\"ls\"], justification = \"  \")\n").unwrap_err();
        assert_eq!(
            error.message(),
            "invalid rule: justification cannot be empty"
        );
    }

    #[test]
    fn invalid_decisions_and_protocols_report_located_errors() {
        let error =
            parse_one("prefix_rule(pattern = [\"ls\"], decision = \"deny\")\n").unwrap_err();
        assert_eq!(error.to_string(), "test.rules:1:1: invalid decision: deny");

        let error = parse_one(
            "network_rule(host = \"example.com\", protocol = \"ftp\", decision = \"allow\")\n",
        )
        .unwrap_err();
        assert!(error
            .message()
            .contains("network_rule protocol must be one of"));
    }

    #[test]
    fn host_executables_require_absolute_matching_basenames() {
        let error =
            parse_one("host_executable(name = \"git\", paths = [\"bin/git\"])\n").unwrap_err();
        assert!(error
            .message()
            .contains("host_executable paths must be absolute"));

        let wrong_basename = if cfg!(windows) {
            r#"host_executable(name = "git", paths = ["C:\\usr\\bin\\hg.exe"])"#
        } else {
            r#"host_executable(name = "git", paths = ["/usr/bin/hg"])"#
        };
        let error = parse_one(&format!("{wrong_basename}\n")).unwrap_err();
        assert!(error.message().contains("must have basename `git`"));

        let error = parse_one("host_executable(name = \"bin/git\", paths = [])\n").unwrap_err();
        assert!(error
            .message()
            .contains("host_executable name must be a bare executable name"));
    }

    #[test]
    fn structural_errors_carry_positions() {
        let error = parse_one("prefix_rule(pattern = [\"ls\"]\n").unwrap_err();
        assert!(error.to_string().starts_with("test.rules:2:1:"), "{error}");

        let error = parse_one("prefix_rule(pattern = [\"ls\")\n").unwrap_err();
        assert!(
            error.message().contains("expected `,` or `]` in list"),
            "{error}"
        );

        let error = parse_one("prefix_rule(pattern = ['unterminated)\n").unwrap_err();
        assert!(
            error.message().contains("unterminated string literal"),
            "{error}"
        );

        let error = parse_one("x = \"y\"\n").unwrap_err();
        assert!(
            error.message().contains("expected `(` after `x`"),
            "{error}"
        );

        let error = parse_one("\"hello\"\n").unwrap_err();
        assert!(
            error
                .message()
                .contains("expected a call to prefix_rule, network_rule or host_executable"),
            "{error}"
        );

        let error = parse_one("prefix_rule(pattern = [\"ls\"]) $ \n").unwrap_err();
        assert!(
            error.message().contains("unexpected character `$`"),
            "{error}"
        );
    }

    #[test]
    fn multiple_files_and_statements_accumulate() {
        let mut parser = PolicyParser::new();
        parser
            .parse("a.rules", "prefix_rule(pattern = [\"ls\"])\n")
            .unwrap();
        parser
            .parse(
                "b.rules",
                "prefix_rule(pattern = [\"pwd\"], decision = \"prompt\");\n",
            )
            .unwrap();
        let policy = parser.build();
        assert_eq!(policy.rules().len(), 2);
        assert_eq!(
            policy.rules().get("pwd").unwrap()[0].decision,
            Decision::Prompt
        );
    }

    #[test]
    fn shell_split_handles_quotes_and_escapes() {
        assert_eq!(
            shell_split("rm -rf /").unwrap(),
            tokens(&["rm", "-rf", "/"])
        );
        assert_eq!(
            shell_split("echo 'two words' \"three words\"").unwrap(),
            tokens(&["echo", "two words", "three words"])
        );
        assert_eq!(
            shell_split(r#"grep -e "a\"b" /file"#).unwrap(),
            tokens(&["grep", "-e", "a\"b", "/file"])
        );
        assert!(shell_split("'unterminated").is_none());
        assert!(shell_split("trailing\\").is_none());
        assert!(shell_split("   ").unwrap().is_empty());
    }

    #[test]
    fn load_policy_files_reports_read_and_parse_failures() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing.rules");
        let error = load_policy_files(&[missing]).unwrap_err();
        assert!(error.message().starts_with("failed to read policy at"));

        let broken = dir.path().join("broken.rules");
        std::fs::write(
            &broken,
            "prefix_rule(pattern = [\"ls\"], decision = \"nope\")\n",
        )
        .unwrap();
        let error = load_policy_files(&[broken]).unwrap_err();
        assert!(error.message().contains("invalid decision: nope"));

        let good = dir.path().join("good.rules");
        std::fs::write(&good, "prefix_rule(pattern = [\"ls\"])\n").unwrap();
        let policy = load_policy_files(&[good]).unwrap();
        assert_eq!(policy.rules().len(), 1);
    }
