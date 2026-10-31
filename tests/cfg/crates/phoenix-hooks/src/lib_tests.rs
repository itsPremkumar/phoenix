// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-hooks\src\lib.rs
// original inline module name: tests

    use super::*;
    use serde_json::json;

    #[test]
    fn a_command_outside_the_allowlist_is_refused() {
        let hook = HookConfig {
            event: HookEvent::PreToolUse,
            command: "echo".into(),
            args: vec![],
            tools: vec![],
            blocking: false,
            timeout_ms: 1000,
        };
        let error = run_hook(&hook, &["git".to_string()], &json!({})).unwrap_err();
        assert!(matches!(error, HookError::NotAllowlisted));
    }

    #[test]
    fn a_failing_hook_is_reported_but_never_fatal() {
        let hook = HookConfig {
            event: HookEvent::PreToolUse,
            command: "cmd".into(),
            args: vec!["/C".into(), "exit".into(), "3".into()],
            tools: vec![],
            blocking: false,
            timeout_ms: 5_000,
        };
        let decision = run_hook(&hook, &["cmd".to_string()], &json!({})).unwrap();
        assert!(matches!(decision, HookDecision::Failed(_)));
    }

    #[test]
    fn the_event_names_are_the_ones_operators_know() {
        assert_eq!(HookEvent::PreToolUse.as_str(), "pre_tool_use");
        assert_eq!(HookEvent::UserPromptSubmit.as_str(), "user_prompt_submit");
        assert_eq!(HookEvent::SessionStart.as_str(), "session_start");
        assert_eq!(HookEvent::parse("PreToolUse"), Some(HookEvent::PreToolUse));
        assert_eq!(
            HookEvent::parse("pre-tool-use"),
            Some(HookEvent::PreToolUse)
        );
        assert_eq!(HookEvent::parse("nonsense"), None);
    }

    #[test]
    fn only_the_events_where_blocking_means_something_block() {
        assert!(HookEvent::PreToolUse.is_blocking());
        assert!(HookEvent::UserPromptSubmit.is_blocking());
        assert!(HookEvent::Stop.is_blocking());
        assert!(HookEvent::SubagentStop.is_blocking());
        assert!(HookEvent::PreCompact.is_blocking());
        // A hook that runs after the fact cannot un-run it.
        assert!(!HookEvent::PostToolUse.is_blocking());
        assert!(!HookEvent::PostModelRequest.is_blocking());
        assert!(!HookEvent::Notification.is_blocking());
    }

    #[test]
    fn a_block_decision_carries_its_reason() {
        let decision = interpret(json!({"decision": "block", "reason": "the tests are failing"}));
        assert_eq!(decision.denial(), Some("the tests are failing"));
    }

    #[test]
    fn a_hook_may_add_context_without_deciding_anything() {
        let decision = interpret(json!({
            "hookSpecificOutput": {"additionalContext": "the migration is done"}
        }));
        assert_eq!(decision.additional_context(), Some("the migration is done"));
        assert!(decision.denial().is_none());
