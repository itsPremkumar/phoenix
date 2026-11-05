//! Alpha-parity middleware builtins.
//!
//! Alpha runs its agent loop through a middleware pipeline: loop detection, token
//! budgets, subagent limits, input sanitization, system-message coalescing and friends.
//! Phoenix's [`crate::middleware`] framework is the same idea expressed in Rust:
//! synchronous, infallible observers with denial as the only control flow. This module
//! ports the alpha middlewares that belong in that frame — each one is a small,
//! testable guard the host composes into a [`MiddlewareStack`].

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Mutex;

use phoenix_core::{Role, ToolCall, ToolOutput};
use phoenix_models::ChatRequest;

use crate::middleware::{AgentMiddleware, MiddlewareContext, ToolGate};

/// Deny a tool call that repeats an identical (tool, arguments) pair too many times in
/// a row.
///
/// A model stuck in a loop re-issues the same call verbatim. Watching only the recent
/// window keeps the check cheap and avoids false positives on legitimately repeated
/// reads after a write.
#[derive(Debug)]
pub struct LoopDetectionMiddleware {
    window: usize,
    recent: Mutex<HashMap<String, VecDeque<String>>>,
}

impl LoopDetectionMiddleware {
    /// Deny after `window` consecutive identical calls.
    pub fn new(window: usize) -> Self {
        Self {
            window: window.max(2),
            recent: Mutex::new(HashMap::new()),
        }
    }

    fn fingerprint(call: &ToolCall) -> String {
        format!("{}|{}", call.name, call.arguments)
    }
}

impl Default for LoopDetectionMiddleware {
    fn default() -> Self {
        Self::new(3)
    }
}

impl AgentMiddleware for LoopDetectionMiddleware {
    fn on_tool_call(&self, context: &MiddlewareContext, call: &ToolCall) -> ToolGate {
        let fingerprint = Self::fingerprint(call);
        let mut runs = self
            .recent
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let recent = runs.entry(context.run_id.clone()).or_default();
        let repeated = recent
            .iter()
            .rev()
            .take_while(|entry| **entry == fingerprint)
            .count();
        recent.push_back(fingerprint);
        while recent.len() > self.window {
            recent.pop_front();
        }
        if repeated + 1 >= self.window {
            return ToolGate::Deny(format!(
                "the same `{}` call was issued {} times in a row; change the approach or the arguments",
                call.name, repeated + 1
            ));
        }
        ToolGate::Allow
    }

    fn on_run_finished(&self, context: &MiddlewareContext) {
        self.recent
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .remove(&context.run_id);
    }

    fn on_tool_result(&self, _context: &MiddlewareContext, _call: &ToolCall, output: &ToolOutput) {
        // A denied or failed call still counts toward the loop; a *changed* outcome on
        // the same fingerprint is impossible because the fingerprint covers the
        // arguments. Nothing else to do here.
        let _ = output;
    }
}

/// Stop dispatching tools once the run has consumed its token budget.
///
/// The middleware sums provider-reported usage after every model response and denies
/// further tool calls past the ceiling, so a runaway run ends at a boundary the
/// operator chose instead of at the provider's rate limit.
#[derive(Debug)]
pub struct TokenBudgetMiddleware {
    max_total_tokens: u64,
    used: Mutex<HashMap<String, u64>>,
}

impl TokenBudgetMiddleware {
    pub fn new(max_total_tokens: u64) -> Self {
        Self {
            max_total_tokens,
            used: Mutex::new(HashMap::new()),
        }
    }

    /// Tokens charged so far, as the provider reported them.
    pub fn used_tokens(&self) -> u64 {
        self.used
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .values()
            .fold(0u64, |total, used| total.saturating_add(*used))
    }

    pub fn used_tokens_for(&self, run_id: &str) -> u64 {
        self.used
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .get(run_id)
            .copied()
            .unwrap_or(0)
    }
}

impl AgentMiddleware for TokenBudgetMiddleware {
    fn on_model_response(
        &self,
        context: &MiddlewareContext,
        response: &phoenix_models::ChatResponse,
    ) {
        let tokens = response
            .usage
            .input_tokens
            .saturating_add(response.usage.output_tokens);
        let mut used = self
            .used
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let run_used = used.entry(context.run_id.clone()).or_default();
        *run_used = run_used.saturating_add(tokens);
    }

    fn on_tool_call(&self, context: &MiddlewareContext, call: &ToolCall) -> ToolGate {
        let used = self.used_tokens_for(&context.run_id);
        if used >= self.max_total_tokens {
            return ToolGate::Deny(format!(
                "run `{}` exceeded its token budget ({} >= {}); wrap up with the information you have",
                context.run_id, used, self.max_total_tokens
            ));
        }
        let _ = call;
        ToolGate::Allow
    }

    fn on_run_finished(&self, context: &MiddlewareContext) {
        self.used
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .remove(&context.run_id);
    }
}

/// Cap how many subagent-producing tool calls may be in flight at once.
///
/// Every accepted call is counted; the matching [`AgentMiddleware::on_tool_result`]
/// releases it. A denied call never dispatches, so the counter cannot leak on the deny
/// path.
#[derive(Debug)]
pub struct SubagentLimitMiddleware {
    tool_names: Vec<String>,
    max_in_flight: usize,
    in_flight: Mutex<HashMap<String, HashSet<String>>>,
}

impl SubagentLimitMiddleware {
    /// Limit the given spawning tool names (for example a batch or delegate tool).
    pub fn new(tool_names: Vec<String>, max_in_flight: usize) -> Self {
        Self {
            tool_names,
            max_in_flight: max_in_flight.max(1),
            in_flight: Mutex::new(HashMap::new()),
        }
    }

    fn is_spawner(&self, name: &str) -> bool {
        self.tool_names.iter().any(|candidate| candidate == name)
    }
}

impl AgentMiddleware for SubagentLimitMiddleware {
    fn on_tool_call(&self, context: &MiddlewareContext, call: &ToolCall) -> ToolGate {
        if !self.is_spawner(&call.name) {
            return ToolGate::Allow;
        }
        let mut runs = self
            .in_flight
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let in_flight = runs.entry(context.run_id.clone()).or_default();
        if in_flight.len() >= self.max_in_flight {
            return ToolGate::Deny(format!(
                "run `{}` already has {}/{} subagent calls in flight; wait for one to finish",
                context.run_id,
                in_flight.len(),
                self.max_in_flight
            ));
        }
        in_flight.insert(call.id.clone());
        ToolGate::Allow
    }

    fn on_tool_result(&self, context: &MiddlewareContext, call: &ToolCall, _output: &ToolOutput) {
        if !self.is_spawner(&call.name) {
            return;
        }
        let mut runs = self
            .in_flight
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if let Some(in_flight) = runs.get_mut(&context.run_id) {
            in_flight.remove(&call.id);
            if in_flight.is_empty() {
                runs.remove(&context.run_id);
            }
        }
    }

    fn on_run_finished(&self, context: &MiddlewareContext) {
        self.in_flight
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .remove(&context.run_id);
    }
}

/// Strip control characters from message text before it reaches a provider.
///
/// Providers reject or mangle raw control bytes. Removing them at the request boundary
/// is cheaper than diagnosing the per-provider failure modes.
#[derive(Debug, Default)]
pub struct InputSanitizationMiddleware;

impl InputSanitizationMiddleware {
    fn clean(text: &str) -> String {
        text.chars()
            .filter(|ch| !ch.is_control() || *ch == '\n' || *ch == '\t')
            .collect()
    }
}

impl AgentMiddleware for InputSanitizationMiddleware {
    fn on_model_request(&self, _context: &MiddlewareContext, request: &mut ChatRequest) {
        for message in &mut request.messages {
            for part in &mut message.parts {
                if let phoenix_core::ContentPart::Text { text } = part {
                    *text = Self::clean(text);
                }
            }
        }
    }
}

/// Merge runs of consecutive system messages into one.
///
/// Frameworks that assemble context from several sources often emit three system
/// messages in a row. Coalescing them restores the one-system-prefix shape most
/// providers were trained on and keeps the request deterministic.
#[derive(Debug, Default)]
pub struct SystemMessageCoalescingMiddleware;

impl AgentMiddleware for SystemMessageCoalescingMiddleware {
    fn on_model_request(&self, _context: &MiddlewareContext, request: &mut ChatRequest) {
        let mut merged: Vec<phoenix_core::Message> = Vec::with_capacity(request.messages.len());
        for message in request.messages.drain(..) {
            let is_system = message.role == Role::System;
            let previous_is_system = merged
                .last()
                .is_some_and(|previous| previous.role == Role::System);
            if is_system && previous_is_system {
                let previous_index = merged.len() - 1;
                let previous = &mut merged[previous_index];
                previous.parts.extend(message.parts);
            } else {
                merged.push(message);
            }
        }
        request.messages = merged;
    }
}

#[cfg(test)]
mod tests {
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
    }

    #[test]
    fn token_usage_is_isolated_and_removed_per_run() {
        let middleware = TokenBudgetMiddleware::new(1_000);
        let mut response = ChatResponse {
            content: String::new(),
            tool_calls: Vec::new(),
            reasoning_content: None,
            finish_reason: phoenix_core::FinishReason::Stop,
            usage: phoenix_core::Usage {
                input_tokens: 700,
                ..Default::default()
            },
            model: "test-model".into(),
            latency_ms: 0,
            raw_finish: None,
        };
        middleware.on_model_response(&context(), &response);
        let mut other_run = context();
        other_run.run_id = "run_other".into();
        response.usage.input_tokens = 400;
        middleware.on_model_response(&other_run, &response);
        assert_eq!(middleware.used_tokens_for("run_test"), 700);
        assert_eq!(middleware.used_tokens_for("run_other"), 400);
        middleware.on_run_finished(&context());
        assert_eq!(middleware.used_tokens_for("run_test"), 0);
        assert_eq!(middleware.used_tokens(), 400);
    }

    #[test]
    fn subagent_limit_tracks_in_flight_calls() {
        let middleware = SubagentLimitMiddleware::new(vec!["batch".into()], 1);
        let first = call("batch", json!({}));
        assert_eq!(middleware.on_tool_call(&context(), &first), ToolGate::Allow);
        let denied = call("batch", json!({}));
        assert!(matches!(
            middleware.on_tool_call(&context(), &denied),
            ToolGate::Deny(_)
        ));
        // A denied call has no reservation to release and cannot free the accepted call's slot.
        middleware.on_tool_result(&context(), &denied, &ToolOutput::ok("{}"));
        assert!(matches!(
            middleware.on_tool_call(&context(), &call("batch", json!({}))),
            ToolGate::Deny(_)
        ));
        let output = ToolOutput::ok("{}");
        middleware.on_tool_result(&context(), &first, &output);
        assert_eq!(
            middleware.on_tool_call(&context(), &call("batch", json!({}))),
            ToolGate::Allow
        );
    }

    #[test]
    fn sanitization_strips_control_characters() {
        let middleware = InputSanitizationMiddleware;
        let mut request = ChatRequest::new(
            "test-model",
            vec![Message::new(
                Role::User,
                "he\u{0000}llo\u{0007}wo\u{0001}rld",
            )],
        );
        middleware.on_model_request(&context(), &mut request);
        let ContentPart::Text { text } = &request.messages[0].parts[0] else {
            panic!("expected text");
        };
        assert_eq!(text, "helloworld");
    }

    #[test]
    fn coalescing_merges_consecutive_system_messages() {
        let middleware = SystemMessageCoalescingMiddleware;
        let mut request = ChatRequest::new(
            "test-model",
            vec![
                Message::system("first"),
                Message::system("second"),
                Message::user("question"),
                Message::system("tail"),
            ],
        );
        middleware.on_model_request(&context(), &mut request);
        assert_eq!(request.messages.len(), 3);
        assert_eq!(request.messages[0].role, Role::System);
        assert_eq!(request.messages[0].parts.len(), 2);
        assert_eq!(request.messages[1].role, Role::User);
        assert_eq!(request.messages[2].role, Role::System);
    }

    #[test]
    fn stack_composition_runs_every_middleware() {
        let mut stack = MiddlewareStack::new();
        stack.push(std::sync::Arc::new(InputSanitizationMiddleware));
        stack.push(std::sync::Arc::new(SystemMessageCoalescingMiddleware));
        let mut request = ChatRequest::new(
            "test-model",
            vec![
                Message::system("a\u{0002}"),
                Message::system("b"),
                Message::user("q"),
            ],
        );
        stack.on_model_request(&context(), &mut request);
        assert_eq!(request.messages.len(), 2);
        let ContentPart::Text { text } = &request.messages[0].parts[0] else {
            panic!("expected text");
        };
        assert_eq!(text, "a");
    }
}
