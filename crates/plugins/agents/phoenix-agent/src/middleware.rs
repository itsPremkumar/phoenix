//! Native, in-process middleware for the agent loop.
//!
//! Phoenix already supports external command hooks ([`phoenix_hooks`]). Those run as
//! separate processes and are best for operator-authored policy. This module is the
//! in-process counterpart: trusted Rust code can observe every model request and
//! response, refuse a tool call before it runs, and inspect a tool result after it
//! completes. Middleware is deliberately synchronous and infallible so a broken
//! observer can never abort a run; a denial is the only control-flow decision.
//!
//! Middleware is installed on an [`crate::AgentRunner`] and applies to the main turn
//! loop. It is not persisted: the host process owns the middleware lifecycle.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::RwLock;

use phoenix_core::{ToolCall, ToolOutput};
use phoenix_models::{ChatRequest, ChatResponse};

/// What a middleware knows about where it is being called.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MiddlewareContext {
    pub thread_id: String,
    pub run_id: String,
    /// The Phoenix model id, not the upstream model name.
    pub model: String,
    /// Zero-based step in the agent loop.
    pub step: usize,
}

/// The only control a tool middleware has: allow the call, or refuse it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolGate {
    Allow,
    /// The call is reported to the model as a denial and is not dispatched.
    Deny(String),
}

/// A trusted, in-process observer/guard for one agent run.
///
/// All methods have defaults so an implementation only needs the callbacks it cares
/// about. Implementations must be cheap and must not panic: the loop calls them on
/// every step.
pub trait AgentMiddleware: Send + Sync + 'static {
    /// Called immediately before a model request is sent. The middleware may adjust
    /// the request (for example, tighten `max_tokens`), but must not add tools the
    /// registry did not offer or bypass capability checks.
    fn on_model_request(&self, _context: &MiddlewareContext, _request: &mut ChatRequest) {}

    /// Called after a model response is received and normalized.
    fn on_model_response(&self, _context: &MiddlewareContext, _response: &ChatResponse) {}

    /// Called before a tool call is resolved. The first denial short-circuits the
    /// remaining middleware and the call is never dispatched.
    fn on_tool_call(&self, _context: &MiddlewareContext, _call: &ToolCall) -> ToolGate {
        ToolGate::Allow
    }

    /// Called after a tool call reaches a terminal result, including failures and
    /// denials.
    fn on_tool_result(&self, _context: &MiddlewareContext, _call: &ToolCall, _output: &ToolOutput) {
    }

    /// Called exactly once when an agent loop exits, including cancellation and errors.
    /// Stateful middleware should release per-run state here.
    fn on_run_finished(&self, _context: &MiddlewareContext) {}
}

/// Factory for a run-local middleware instance. Stateful guards must not leak counters or
/// loop fingerprints between unrelated runs.
pub type AgentMiddlewareFactory = Arc<dyn Fn() -> Arc<dyn AgentMiddleware> + Send + Sync>;

struct MiddlewareRegistration {
    priority: i32,
    factory: AgentMiddlewareFactory,
}

/// Host-owned catalog populated and drained by middleware plugins during lifecycle transitions.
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

    /// Build an isolated ordered stack for one AgentRunner. Priority ties sort by stable plugin ID.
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

/// An ordered collection of middleware.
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

    /// Append one middleware. Order is significant: request callbacks run in insertion
    /// order, response callbacks run in the same order, and the first tool denial wins.
    pub fn push(&mut self, middleware: Arc<dyn AgentMiddleware>) {
        self.entries.push(middleware);
    }

    pub fn with(mut self, middleware: Arc<dyn AgentMiddleware>) -> Self {
        self.push(middleware);
        self
    }

    /// Let the middleware adjust the request.
    ///
    /// The tool set is protected: middleware may tune sampling parameters or the token
    /// budget, but it cannot add or remove a tool. A middleware that tries is reported and
    /// the original tool set is restored, so a tool the registry never offered can never
    /// reach a provider or a dispatcher.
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

    /// Ask the middleware whether the call may proceed.
    ///
    /// The first denial wins. A middleware that panics is reported and treated as
    /// "no opinion", so a broken observer cannot silently block or enable a call: the
    /// tool registry's own policy and the approval flow still decide.
    pub fn on_tool_call(&self, context: &MiddlewareContext, call: &ToolCall) -> ToolGate {
        for middleware in &self.entries {
            let decision = guard(|| middleware.on_tool_call(context, call), "on_tool_call");
            if let Some(ToolGate::Deny(reason)) = decision {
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

/// RAII lifecycle hook for a runner loop. The owned stack clone ensures callbacks still run if
/// the loop returns early or is dropped by cancellation.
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

/// Run one middleware callback so that a panic cannot abort the run.
///
/// A panicking middleware is a host bug, not a provider-visible failure. The panic is
/// reported and the callback is treated as having done nothing.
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
                usage: Usage::default(),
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
    fn a_panicking_middleware_is_ignored_instead_of_aborting_the_run() {
        let stack = MiddlewareStack::new().with(Arc::new(Panicking));
        assert_eq!(
            stack.on_tool_call(&context(), &call("fs_read")),
            ToolGate::Allow,
            "a broken observer must not silently block a call"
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
