// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-agent\src\selfheal\phantom.rs
// original inline module name: tests

    use super::*;
    use phoenix_core::ToolCall;
    use serde_json::json;

    fn context<'a>(text: &'a str, calls: &'a [ToolCall]) -> SelfHealContext<'a> {
        SelfHealContext {
            text,
            tool_calls: calls,
            iteration: 0,
            previous_tool_keys: &[],
            current_tool_key: None,
        }
    }

    #[test]
    fn a_turn_that_claims_an_action_without_a_call_is_a_phantom() {
        let detector = PhantomToolDetector::new();
        let action = detector
            .inspect(&context(
                "I have read the file and it contains the configuration you asked for.",
                &[],
            ))
            .expect("a phantom");
        match action {
            SelfHealAction::Retry { reason, inject } => {
                assert!(reason.contains("no tool"));
                assert!(inject.is_some());
            }
            other => panic!("expected a retry, got {other:?}"),
        }
