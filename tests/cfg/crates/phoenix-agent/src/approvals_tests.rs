// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-agent\src\approvals.rs
// original inline module name: tests

    use super::*;
    use serde_json::json;

    fn call(name: &str, arguments: Value) -> ToolCall {
        ToolCall {
            id: "call-1".into(),
            name: name.into(),
            arguments,
        }
    }

    #[test]
    fn shell_keys_cover_the_exact_command_and_escalation() {
        let plain = approval_keys(&call(
            "shell_exec",
            json!({"program":"cargo","args":["test"]}),
        ));
        assert_eq!(
            plain,
            vec![ApprovalKey::ExecCommand(vec![
                "cargo".into(),
                "test".into()
            ])]
        );
        let escalated = approval_keys(&call(
            "shell_exec",
            json!({"program":"cargo","args":["test"],"sandbox_permissions":"require_escalated"}),
        ));
        assert_eq!(
            escalated,
            vec![
                ApprovalKey::ExecCommand(vec!["cargo".into(), "test".into()]),
                ApprovalKey::Escalation
            ]
        );
        // `exec_command` shares the shell key space, so a session grant carries across transports.
        let managed = approval_keys(&call(
            "exec_command",
            json!({"program":"cargo","args":["test"],"yield_time_ms":250}),
        ));
        assert_eq!(
            managed,
            vec![ApprovalKey::ExecCommand(vec![
                "cargo".into(),
                "test".into()
            ])]
        );
    }

    #[test]
    fn patch_keys_cover_every_file_and_move_target() {
        let patch = "*** Begin Patch\n*** Update File: a.txt\n*** Move to: b.txt\n-old\n+new\n*** Delete File: c.txt\n*** End Patch\n";
        assert_eq!(
            approval_keys(&call("apply_patch", json!({"patch":patch}))),
            vec![
                ApprovalKey::ApplyPatchFile("a.txt".into()),
                ApprovalKey::ApplyPatchFile("b.txt".into()),
                ApprovalKey::ApplyPatchFile("c.txt".into())
            ]
        );
        // A malformed patch falls back to the exact-call key instead of guessing paths.
        assert!(matches!(
            approval_keys(&call("apply_patch", json!({"patch":"not a patch"}))).as_slice(),
            [ApprovalKey::Call { .. }]
        ));
    }

    #[test]
    fn permission_requests_map_escalated_shell_to_the_escalation_key() {
        let keys = approval_keys(&call(
            "request_permissions",
            json!({"permissions":["escalated_shell"]}),
        ));
        assert_eq!(keys, vec![ApprovalKey::Escalation]);
    }

    #[test]
    fn other_tools_key_on_their_exact_arguments() {
        let first = approval_keys(&call("fs_write", json!({"path":"a.txt","content":"x"})));
        let second = approval_keys(&call("fs_write", json!({"path":"a.txt","content":"y"})));
        assert!(matches!(first.as_slice(), [ApprovalKey::Call { tool, .. }] if tool == "fs_write"));
        assert_ne!(first, second);
    }

    #[test]
    fn grants_are_scoped_to_one_thread_and_never_empty_covered() {
        let store = ApprovalStore::new();
        let keys = vec![ApprovalKey::ApplyPatchFile("a.txt".into())];
        assert!(!store.covered("thread-a", &keys));
        assert!(!store.covered("thread-a", &[]));
        store.record_session_grant("thread-a", &keys);
        assert!(store.covered("thread-a", &keys));
        assert!(!store.covered("thread-b", &keys));
        assert_eq!(store.len(), 1);
    }

    #[test]
    fn auto_review_answers_parse_strictly_from_json_and_fail_closed() {
        let approved = parse_review_answer(r#"{"decision":"approve","reason":"routine test run"}"#);
        assert_eq!(approved.decision, ReviewDecision::Approved);
        assert_eq!(approved.reason, "routine test run");
        let session = parse_review_answer(
            "```json\n{\"decision\":\"approved_for_session\",\"reason\":\"bounded\"}\n```",
        );
        assert_eq!(session.decision, ReviewDecision::ApprovedForSession);
        let denied = parse_review_answer(r#"{"decision":"deny","reason":"deletes data"}"#);
        assert_eq!(denied.decision, ReviewDecision::Denied);
        assert_eq!(denied.reason, "deletes data");
        for garbage in ["", "sure, go ahead", r#"{"decision":"maybe"}"#] {
            let answer = parse_review_answer(garbage);
            assert_eq!(answer.decision, ReviewDecision::Denied);
            assert!(answer.reason.contains("usable decision"));
        }
    }
