// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-agent\src\middleware_builtins.rs
// original inline module name: tests

    use super::*;
    use crate::middleware::MiddlewareStack;
    use phoenix_core::{ContentPart, Message, ToolOutput};
    use phoenix_models::{ChatRequest, ChatResponse};
    use serde_json::json;

    fn context() -> MiddlewareContext {
        MiddlewareContext {
            thread_id: "th_test".into(),
            run_id: "run_test".into(),
            model: "test-model".into(),
            step: 0,
        }
    }

    fn call(name: &str, arguments: serde_json::Value) -> ToolCall {
        ToolCall::new(name, arguments)
    }

    #[test]
    fn loop_detection_denies_the_third_identical_call() {
        let middleware = LoopDetectionMiddleware::new(3);
        let arguments = json!({"path": "src/lib.rs"});
        assert_eq!(
            middleware.on_tool_call(&context(), &call("fs_read", arguments.clone())),
            ToolGate::Allow
        );
        assert_eq!(
            middleware.on_tool_call(&context(), &call("fs_read", arguments.clone())),
            ToolGate::Allow
        );
        match middleware.on_tool_call(&context(), &call("fs_read", arguments)) {
            ToolGate::Deny(reason) => assert!(reason.contains("fs_read")),
            ToolGate::Allow => panic!("the loop must be denied"),
        }
    }

    #[test]
    fn loop_detection_allows_changed_arguments() {
        let middleware = LoopDetectionMiddleware::new(3);
        middleware.on_tool_call(&context(), &call("fs_read", json!({"path": "a"})));
        middleware.on_tool_call(&context(), &call("fs_read", json!({"path": "b"})));
        assert_eq!(
            middleware.on_tool_call(&context(), &call("fs_read", json!({"path": "c"}))),
            ToolGate::Allow
        );
    }

    #[test]
    fn loop_state_is_isolated_by_run_and_released_when_a_run_exits() {
        let middleware = LoopDetectionMiddleware::new(3);
        let call = call("fs_read", json!({"path": "same"}));
        middleware.on_tool_call(&context(), &call);
        middleware.on_tool_call(&context(), &call);
        let mut other_run = context();
        other_run.run_id = "run_other".into();
        assert_eq!(middleware.on_tool_call(&other_run, &call), ToolGate::Allow);
        middleware.on_run_finished(&context());
        assert_eq!(middleware.on_tool_call(&context(), &call), ToolGate::Allow);
    }

    #[test]
    fn token_budget_denies_once_exhausted() {
        let middleware = TokenBudgetMiddleware::new(1_000);
        let mut response = ChatResponse {
            content: String::new(),
            tool_calls: Vec::new(),
            reasoning_content: None,
            finish_reason: phoenix_core::FinishReason::Stop,
            usage: phoenix_core::Usage {
                input_tokens: 600,
                output_tokens: 500,
                ..Default::default()
            },
            model: "test-model".into(),
            latency_ms: 10,
            raw_finish: None,
        };
        middleware.on_model_response(&context(), &mut response.clone());
        assert_eq!(middleware.used_tokens(), 1_100);
        match middleware.on_tool_call(&context(), &call("fs_read", json!({}))) {
            ToolGate::Deny(reason) => assert!(reason.contains("token budget")),
            ToolGate::Allow => panic!("the over-budget call must be denied"),
        }
