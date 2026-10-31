// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-api\src\routes\policy.rs
// original inline module name: tests

    use super::*;

    fn policy(id: &str, pattern: &str, auto: &str) -> PolicyRow {
        PolicyRow {
            policy_id: id.to_string(),
            action_pattern: pattern.to_string(),
            actor: "*".to_string(),
            project_id: "*".to_string(),
            auto: auto.to_string(),
            note: String::new(),
            created_at: "2026-01-01T00:00:00.000Z".to_string(),
        }
    }

    #[test]
    fn the_base_table_is_fail_closed() {
        let verdict = classify("some:unknown-action", "*", "*", &[]);
        assert_eq!(verdict["verdict"], "approval");
        assert_eq!(verdict["matched_rule"], Value::Null);
    }

    #[test]
    fn destructive_actions_are_denied_without_a_policy() {
        assert_eq!(
            classify("db:drop", "*", "*", &[])["verdict"],
            "deny",
            "an irreversible action must not need its own rule to be refused"
        );
        assert_eq!(classify("secret:export", "*", "*", &[])["verdict"], "deny");
    }

    #[test]
    fn read_only_actions_are_allowed() {
        assert_eq!(classify("read:file", "*", "*", &[])["verdict"], "allow");
        assert_eq!(classify("test:cargo", "*", "*", &[])["verdict"], "allow");
    }

    #[test]
    fn an_operator_policy_is_evaluated_before_the_base_table() {
        let policies = vec![policy("pol-1", "deploy:*", "allow")];
        let verdict = classify("deploy:prod", "*", "*", &policies);
        assert_eq!(verdict["verdict"], "allow");
        assert_eq!(verdict["matched_rule"], "pol-1");
    }

    #[test]
    fn an_operator_policy_can_tighten_an_allowed_action() {
        let policies = vec![policy("pol-2", "read:*", "deny")];
        assert_eq!(
            classify("read:file", "*", "*", &policies)["verdict"],
            "deny"
        );
    }

    #[test]
    fn glob_matching_covers_stars_questions_and_classes() {
        assert!(glob_match("read:*", "read:file"));
        assert!(!glob_match("read:*", "write:file"));
        assert!(glob_match("git:push", "git:push"));
        assert!(glob_match("git:pus?", "git:push"));
        assert!(glob_match("shell:rm -rf*", "shell:rm -rf /tmp"));
        assert!(glob_match("fs:delete:[ab]*", "fs:delete:a-file"));
        assert!(!glob_match("fs:delete:[!ab]*", "fs:delete:a-file"));
        // An unterminated class is the literal character.
        assert!(glob_match("[abc", "[abc"));
        assert!(!glob_match("read:", "read:file"));
        assert!(glob_match("*", ""));
    }

    #[test]
    fn a_policy_note_becomes_the_reason_it_was_written_for() {
        let mut policies = vec![policy("pol-3", "email:send", "deny")];
        policies[0].note = "no outbound mail from this account".into();
        let verdict = classify("email:send", "*", "*", &policies);
        assert_eq!(verdict["reason"], "no outbound mail from this account");
    }
