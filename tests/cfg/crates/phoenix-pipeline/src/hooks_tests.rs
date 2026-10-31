// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-pipeline\src\hooks.rs
// original inline module name: tests

    use super::*;
    use phoenix_core::ToolSpec;

    fn message(role: Role, text: &str) -> Message {
        Message::new(role, text)
    }

    #[test]
    fn output_budget_keeps_short_output_untouched() {
        let output = ToolOutput::ok("hello");
        let bounded = apply_output_budget(&output, 1024);
        assert_eq!(bounded.content, "hello");
        assert!(!bounded.truncated);
    }

    #[test]
    fn output_budget_truncates_and_marks() {
        let output = ToolOutput::ok("x".repeat(10_000));
        let bounded = apply_output_budget(&output, 1000);
        assert!(bounded.truncated);
        assert!(bounded.content.len() <= 1000);
        assert!(bounded.content.contains("[output truncated]"));
    }

    #[test]
    fn control_characters_are_stripped_but_newlines_survive() {
        assert_eq!(strip_control_characters("a\u{0}b\nc\td"), "ab\nc\td");
    }

    #[tokio::test]
    async fn budget_hook_vetoes_an_exhausted_turn() {
        let hook = TokenBudgetHook::new(Some(0), None);
        let mut messages = vec![message(Role::User, "hi")];
        let tools: Vec<ToolSpec> = Vec::new();
        let mut ctx = ModelCallCtx::new("m", &mut messages, &tools);
        let outcome = hook.on_model_call(&mut ctx).await.unwrap();
        assert!(outcome.veto_reason().unwrap().contains("exhausted"));
    }

    #[tokio::test]
    async fn context_window_hook_drops_old_messages() {
        let hook = ContextWindowHook::new(200, 2);
        let mut messages = vec![
            message(Role::User, "old ".repeat(500).as_str()),
            message(Role::User, "middle ".repeat(500).as_str()),
            message(Role::User, "recent question"),
        ];
        let tools: Vec<ToolSpec> = Vec::new();
        let mut ctx = ModelCallCtx::new("m", &mut messages, &tools);
        let outcome = hook.on_model_call(&mut ctx).await.unwrap();
        assert!(outcome.is_continue());
        assert_eq!(ctx.messages.len(), 2);
        assert!(ctx.context_text().contains("dropped"));
    }

    #[tokio::test]
    async fn read_before_write_vetoes_an_unread_target() {
        let hook = ReadBeforeWriteHook::new(vec!["fs_write".into()]);
        let mut call = test_call("fs_write", serde_json::json!({"path": "a.txt"}));
        let mut ctx = ToolCallCtx::new("fs_write", &mut call);
        let outcome = hook.on_tool_call(&mut ctx).await.unwrap();
        assert!(outcome.veto_reason().unwrap().contains("must be read"));
    }

    #[test]
    fn circuit_breaker_opens_after_the_threshold() {
        let breaker = CircuitBreakerHook::new("openai", 2, Duration::from_secs(60));
        assert!(!breaker.is_open());
        breaker.record_failure("boom");
        assert!(!breaker.is_open());
        breaker.record_failure("boom again");
        assert!(breaker.is_open());
        assert_eq!(breaker.last_error().as_deref(), Some("boom again"));
    }

    #[test]
    fn circuit_breaker_recovers_after_the_cooldown() {
        let breaker = CircuitBreakerHook::new("openai", 1, Duration::from_millis(1));
        breaker.record_failure("boom");
        assert!(breaker.is_open());
        std::thread::sleep(Duration::from_millis(5));
        assert!(!breaker.is_open());
    }

    #[tokio::test]
    async fn loop_detection_vetoes_a_repeated_call() {
        let hook = LoopDetectionHook::new(2);
        let arguments = serde_json::json!({"path": "a.txt"});
        for _ in 0..2 {
            let mut call = test_call("fs_read", arguments.clone());
            let mut ctx = ToolCallCtx::new("fs_read", &mut call);
            let outcome = hook.on_tool_call(&mut ctx).await.unwrap();
            assert!(outcome.is_continue());
        }
        let mut call = test_call("fs_read", arguments);
        let mut ctx = ToolCallCtx::new("fs_read", &mut call);
        let outcome = hook.on_tool_call(&mut ctx).await.unwrap();
        assert!(outcome.veto_reason().unwrap().contains("already been made"));
    }

    #[tokio::test]
    async fn trajectory_hook_records_calls_without_arguments() {
        let hook = TrajectoryHook::new();
        let mut call = test_call("fs_read", serde_json::json!({"path": "secret.txt"}));
        let mut ctx = ToolCallCtx::new("fs_read", &mut call);
        hook.on_tool_call(&mut ctx).await.unwrap();
        let entries = hook.entries();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].tool, "fs_read");
        assert!(!entries[0].arguments_digest.contains("secret.txt"));
    }

    #[tokio::test]
    async fn memory_context_is_marked_untrusted() {
        let hook = MemoryContextHook::new("a remembered fact", 1024);
        let mut messages = vec![message(Role::User, "hi")];
        let tools: Vec<ToolSpec> = Vec::new();
        let mut ctx = ModelCallCtx::new("m", &mut messages, &tools);
        hook.on_model_call(&mut ctx).await.unwrap();
        assert!(ctx.context_text().contains("Untrusted"));
        assert!(ctx.context_text().contains("a remembered fact"));
    }

    #[tokio::test]
    async fn abort_guard_vetoes_after_an_interrupted_turn() {
        let hook = TurnAbortGuardHook::new();
        let mut messages = vec![
            message(Role::User, "before"),
            message(Role::User, crate::context::TURN_ABORTED_MARKER),
        ];
        let tools: Vec<ToolSpec> = Vec::new();
        let mut ctx = ModelCallCtx::new("m", &mut messages, &tools);
        let outcome = hook.on_model_call(&mut ctx).await.unwrap();
        assert!(outcome.veto_reason().unwrap().contains("interrupted"));
    }
