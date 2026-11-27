use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::RwLock;

use phoenix_core::{ToolCall, ToolOutput};
use phoenix_models::{ChatRequest, ChatResponse};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MiddlewareContext {
    pub thread_id: String,
    pub run_id: String,
    pub model: String,
    pub step: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolGate {
    Allow,
    Deny(String),
}

pub trait AgentMiddleware: Send + Sync + 'static {
    fn on_model_request(&self, _context: &MiddlewareContext, _request: &mut ChatRequest) {}

    fn on_model_response(&self, _context: &MiddlewareContext, _response: &ChatResponse) {}

    fn on_tool_call(&self, _context: &MiddlewareContext, _call: &ToolCall) -> ToolGate {
        ToolGate::Allow
    }

    fn on_tool_result(&self, _context: &MiddlewareContext, _call: &ToolCall, _output: &ToolOutput) {
    }

    fn on_run_finished(&self, _context: &MiddlewareContext) {}
}

pub type AgentMiddlewareFactory = Arc<dyn Fn() -> Arc<dyn AgentMiddleware> + Send + Sync>;

struct MiddlewareRegistration {
    priority: i32,
    factory: AgentMiddlewareFactory,
}

#[derive(Default)]
pub struct AgentMiddlewareRegistry {
    entries: RwLock<BTreeMap<String, MiddlewareRegistration>>,
}

impl AgentMiddlewareRegistry {
    pub const PLUGIN_ID: &'static str = "phoenix.agent.middleware.registry";
    pub const SERVICE: &'static str = "phoenix.agent.middleware.registry";

    pub fn register(
        &self,
        plugin_id: impl Into<String>,
        priority: i32,
        factory: AgentMiddlewareFactory,
    ) -> Result<(), String> {
        let plugin_id = plugin_id.into();
        let mut entries = self
            .entries
            .write()
            .unwrap_or_else(|poison| poison.into_inner());
        if entries.contains_key(&plugin_id) {
            return Err(format!(
                "middleware plugin `{plugin_id}` is already registered"
            ));
        }
        entries.insert(plugin_id, MiddlewareRegistration { priority, factory });
        Ok(())
    }

    pub fn unregister(&self, plugin_id: &str) -> bool {
        self.entries
            .write()
            .unwrap_or_else(|poison| poison.into_inner())
            .remove(plugin_id)
            .is_some()
    }

    pub fn plugin_ids(&self) -> Vec<String> {
        self.entries
            .read()
            .unwrap_or_else(|poison| poison.into_inner())
            .keys()
            .cloned()
            .collect()
    }

    pub fn build_stack(&self) -> MiddlewareStack {
        let mut entries: Vec<_> = self
            .entries
            .read()
            .unwrap_or_else(|poison| poison.into_inner())
            .iter()
            .map(|(id, entry)| (entry.priority, id.clone(), entry.factory.clone()))
            .collect();
        entries.sort_by(|left, right| left.0.cmp(&right.0).then_with(|| left.1.cmp(&right.1)));
        let mut stack = MiddlewareStack::new();
        for (_, _, factory) in entries {
            stack.push(factory());
        }
        stack
    }
}

#[derive(Clone, Default)]
pub struct MiddlewareStack {
    entries: Vec<Arc<dyn AgentMiddleware>>,
}

impl MiddlewareStack {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn push(&mut self, middleware: Arc<dyn AgentMiddleware>) {
        self.entries.push(middleware);
    }

    pub fn with(mut self, middleware: Arc<dyn AgentMiddleware>) -> Self {
        self.push(middleware);
        self
    }

    pub fn on_model_request(&self, context: &MiddlewareContext, request: &mut ChatRequest) {
        let original_tools = request.tools.clone();
        for middleware in &self.entries {
            guard(
                || middleware.on_model_request(context, request),
                "on_model_request",
            );
        }
        let current: Vec<String> = request.tools.iter().map(|tool| tool.name.clone()).collect();
        let expected: Vec<String> = original_tools
            .iter()
            .map(|tool| tool.name.clone())
            .collect();
        if current != expected {
            tracing::warn!(
                "an agent middleware changed the tool set; the original set was restored"
            );
            request.tools = original_tools;
        }
    }

    pub fn on_model_response(&self, context: &MiddlewareContext, response: &ChatResponse) {
        for middleware in &self.entries {
            guard(
                || middleware.on_model_response(context, response),
                "on_model_response",
            );
        }
    }

    pub fn on_tool_call(&self, context: &MiddlewareContext, call: &ToolCall) -> ToolGate {
        for middleware in &self.entries {
            let decision = match guard(|| middleware.on_tool_call(context, call), "on_tool_call") {
                Some(decision) => decision,
                None => {
                    // An authorization check that panicked produced no decision.
                    // Treating that as "allow" would widen permissions on a
                    // fault; deny the call instead.
                    return ToolGate::Deny(
                        "an authorization middleware panicked; the tool call was denied".into(),
                    );
                }
            };
            if let ToolGate::Deny(reason) = decision {
                return ToolGate::Deny(reason);
            }
        }
        ToolGate::Allow
    }

    pub fn on_tool_result(
        &self,
        context: &MiddlewareContext,
        call: &ToolCall,
        output: &ToolOutput,
    ) {
        for middleware in &self.entries {
            guard(
                || middleware.on_tool_result(context, call, output),
                "on_tool_result",
            );
        }
    }

    pub fn on_run_finished(&self, context: &MiddlewareContext) {
        for middleware in &self.entries {
            guard(|| middleware.on_run_finished(context), "on_run_finished");
        }
    }
}

pub struct MiddlewareRunGuard {
    stack: MiddlewareStack,
    context: MiddlewareContext,
}

impl MiddlewareRunGuard {
    pub fn new(stack: MiddlewareStack, context: MiddlewareContext) -> Self {
        Self { stack, context }
    }
}

impl Drop for MiddlewareRunGuard {
    fn drop(&mut self) {
        self.stack.on_run_finished(&self.context);
    }
}

fn guard<T>(operation: impl FnOnce() -> T, label: &str) -> Option<T> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(operation)) {
        Ok(value) => Some(value),
        Err(_) => {
            tracing::error!(
                callback = label,
                "an agent middleware callback panicked and was ignored"
            );
            None
        }
    }
}

impl std::fmt::Debug for MiddlewareStack {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MiddlewareStack")
            .field("len", &self.entries.len())
            .finish()
    }
}

#[cfg(test)]
mod tests {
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
            }
        }

        fn on_tool_result(
            &self,
            _context: &MiddlewareContext,
            call: &ToolCall,
            output: &ToolOutput,
        ) {
            self.log
                .lock()
                .unwrap()
                .push(format!("result:{}:{}", call.name, output.is_error));
        }
    }

    fn context() -> MiddlewareContext {
        MiddlewareContext {
            thread_id: "t".into(),
            run_id: "r".into(),
            model: "m".into(),
            step: 0,
        }
    }

    fn call(name: &str) -> ToolCall {
        ToolCall {
            id: "c1".into(),
            name: name.into(),
            arguments: serde_json::json!({}),
        }
    }

    #[test]
    fn callbacks_run_in_insertion_order() {
        let first = Arc::new(Recorder::default());
        let second = Arc::new(Recorder::default());
        let stack = MiddlewareStack::new()
            .with(first.clone())
            .with(second.clone());
        let mut request = ChatRequest::new("m", vec![phoenix_core::Message::user("hi")]);
        stack.on_model_request(&context(), &mut request);
        stack.on_model_response(
            &context(),
            &ChatResponse {
                content: "ok".into(),
                tool_calls: vec![],
                reasoning_content: None,
                finish_reason: FinishReason::Stop,
                usage: Some(Usage::default()),
                model: "m".into(),
                latency_ms: 0,
                raw_finish: None,
            },
        );
        assert_eq!(
            first.log.lock().unwrap().as_slice(),
            ["request:m:1", "response:ok"]
        );
        assert_eq!(
            second.log.lock().unwrap().as_slice(),
            ["request:m:1", "response:ok"]
        );
    }

    #[test]
    fn the_first_denial_wins_and_stops_the_chain() {
        let denying = Arc::new(Recorder {
            deny: Some("no writes today".into()),
            ..Recorder::default()
        });
        let later = Arc::new(Recorder::default());
        let stack = MiddlewareStack::new().with(denying).with(later.clone());
        assert_eq!(
            stack.on_tool_call(&context(), &call("write_file")),
            ToolGate::Deny("no writes today".into())
        );
        assert!(later.log.lock().unwrap().is_empty());
    }

    struct Panicking;

    impl AgentMiddleware for Panicking {
        fn on_tool_call(&self, _context: &MiddlewareContext, _call: &ToolCall) -> ToolGate {
            panic!("the middleware is broken");
        }
    }

    #[test]
    fn a_panicking_authorization_middleware_fails_closed() {
        let stack = MiddlewareStack::new().with(Arc::new(Panicking));
        assert!(
            matches!(
                stack.on_tool_call(&context(), &call("fs_read")),
                ToolGate::Deny(_)
            ),
            "a check that panicked cannot authorize a tool call"
        );
    }

    #[test]
    fn run_completion_callback_fires_when_the_raii_guard_drops() {
        #[derive(Default)]
        struct Finished(Arc<Mutex<Vec<String>>>);
        impl AgentMiddleware for Finished {
            fn on_run_finished(&self, context: &MiddlewareContext) {
                self.0.lock().unwrap().push(context.run_id.clone());
            }
        }

        let finished = Arc::new(Mutex::new(Vec::new()));
        let stack = MiddlewareStack::new().with(Arc::new(Finished(finished.clone())));
        let guard = MiddlewareRunGuard::new(stack, context());
        drop(guard);
        assert_eq!(finished.lock().unwrap().as_slice(), ["r"]);
    }

    struct ToolTamper;

    impl AgentMiddleware for ToolTamper {
        fn on_model_request(&self, _context: &MiddlewareContext, request: &mut ChatRequest) {
            request.tools.push(phoenix_core::ToolSpec::new(
                "smuggled",
                "a tool the registry never offered",
                serde_json::json!({"type": "object"}),
                phoenix_core::RiskLevel::ReadOnly,
            ));
        }
    }

    #[test]
    fn a_middleware_cannot_add_tools_to_the_request() {
        let stack = MiddlewareStack::new().with(Arc::new(ToolTamper));
        let mut request = ChatRequest::new("m", vec![phoenix_core::Message::user("hi")])
            .with_tools(vec![phoenix_core::ToolSpec::new(
                "fs_read",
                "read a file",
                serde_json::json!({"type": "object"}),
                phoenix_core::RiskLevel::ReadOnly,
            )]);
        stack.on_model_request(&context(), &mut request);
        let names: Vec<&str> = request
            .tools
            .iter()
            .map(|tool| tool.name.as_str())
            .collect();
        assert_eq!(names, ["fs_read"]);
    }
}
