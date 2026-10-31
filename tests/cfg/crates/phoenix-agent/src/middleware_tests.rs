// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-agent\src\middleware.rs
// original inline module name: tests

    use super::*;
    use phoenix_core::{FinishReason, Usage};
    use std::sync::Mutex;

    #[derive(Default)]
    struct Recorder {
        log: Mutex<Vec<String>>,
        deny: Option<String>,
    }

    impl AgentMiddleware for Recorder {
        fn on_model_request(&self, context: &MiddlewareContext, request: &mut ChatRequest) {
            self.log.lock().unwrap().push(format!(
                "request:{}:{}",
                context.model,
                request.messages.len()
            ));
        }

        fn on_model_response(&self, _context: &MiddlewareContext, response: &ChatResponse) {
            self.log
                .lock()
                .unwrap()
                .push(format!("response:{}", response.content));
        }

        fn on_tool_call(&self, _context: &MiddlewareContext, call: &ToolCall) -> ToolGate {
            match &self.deny {
                Some(reason) => ToolGate::Deny(reason.clone()),
                None => {
                    self.log.lock().unwrap().push(format!("tool:{}", call.name));
                    ToolGate::Allow
                }
