//! Hook contexts and outcomes.
//!
//! A hook receives a context it may inspect and mutate, and returns an outcome. The three
//! hook kinds mirror the three places an agent runtime can be extended:
//!
//! - **Model** — before a provider call: the messages, the tool catalogue and the model.
//! - **Tool** — before a tool is dispatched: the tool name and its arguments.
//! - **Lifecycle** — around a turn: start and end.
//!
//! A hook may also contribute *context* — bounded text that is appended to the system
//! message. Retrieved memory, the skill index and a conversation summary all arrive this way.

use std::collections::BTreeMap;

use phoenix_core::{Message, RunId, ThreadId, ToolCall, ToolOutput, ToolSpec};
use serde_json::Value;

/// The marker a turn records when a human interrupts it.
pub const TURN_ABORTED_MARKER: &str = "<turn_aborted>";

/// What a hook decided.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HookOutcome {
    /// Continue with the call as it stands.
    Continue,
    /// Stop the call. The reason is surfaced to the model or to the operator.
    Veto {
        /// Why the call was refused.
        reason: String,
    },
    /// Continue, but with a different payload.
    Replace {
        /// The replacement payload. For a model hook this is the message list; for a tool hook
        /// it is the argument object.
        value: Value,
    },
}

impl HookOutcome {
    /// Whether the call may proceed.
    pub fn is_continue(&self) -> bool {
        matches!(self, HookOutcome::Continue | HookOutcome::Replace { .. })
    }

    /// The veto reason, if this outcome refuses the call.
    pub fn veto_reason(&self) -> Option<&str> {
        match self {
            HookOutcome::Veto { reason } => Some(reason),
            _ => None,
        }
    }
}

/// Context handed to a model hook.
pub struct ModelCallCtx<'a> {
    /// The model the call is bound to.
    pub model_id: &'a str,
    /// The conversation, mutable by design: a hook may rewrite or truncate it.
    pub messages: &'a mut Vec<Message>,
    /// The tool catalogue the model may call.
    pub tools: &'a [ToolSpec],
    /// Bounded context blocks contributed by hooks, in contribution order.
    pub system_context: Vec<String>,
    /// Free-form per-call metadata, shared between hooks.
    pub metadata: BTreeMap<String, Value>,
}

impl<'a> ModelCallCtx<'a> {
    /// Build a context for a model call.
    pub fn new(model_id: &'a str, messages: &'a mut Vec<Message>, tools: &'a [ToolSpec]) -> Self {
        Self {
            model_id,
            messages,
            tools,
            system_context: Vec::new(),
            metadata: BTreeMap::new(),
        }
    }

    /// Contribute a bounded context block.
    ///
    /// The block is truncated so a hook cannot inflate the prompt without limit.
    pub fn add_context(&mut self, block: impl Into<String>, max_bytes: usize) {
        let block = block.into();
        if block.trim().is_empty() {
            return;
        }
        if self.system_context.is_empty() {
            self.system_context.push(block);
            return;
        }
        let current = self.system_context.join("\n\n");
        if current.len() + block.len() + 2 > max_bytes {
            return;
        }
        self.system_context.push(block);
    }

    /// The contributed context, joined.
    pub fn context_text(&self) -> String {
        self.system_context.join("\n\n")
    }
}

/// Context handed to a tool hook.
pub struct ToolCallCtx<'a> {
    /// The tool being called.
    pub tool: &'a str,
    /// The call arguments, mutable by design.
    pub call: &'a mut ToolCall,
    /// The tool outcome, once the tool has run. A hook that runs after dispatch sees it here.
    pub outcome: Option<&'a ToolOutput>,
    /// Free-form per-call metadata, shared between hooks.
    pub metadata: BTreeMap<String, Value>,
}

impl<'a> ToolCallCtx<'a> {
    /// Build a context for a pre-dispatch tool hook.
    pub fn new(tool: &'a str, call: &'a mut ToolCall) -> Self {
        Self {
            tool,
            call,
            outcome: None,
            metadata: BTreeMap::new(),
        }
    }
}

/// Context handed to a lifecycle hook.
pub struct TurnCtx {
    /// The thread the turn belongs to.
    pub thread_id: ThreadId,
    /// The run the turn belongs to.
    pub run_id: RunId,
    /// Free-form per-turn metadata, shared between hooks.
    pub metadata: BTreeMap<String, Value>,
}

impl TurnCtx {
    /// Build a context for a lifecycle hook.
    pub fn new(thread_id: ThreadId, run_id: RunId) -> Self {
        Self {
            thread_id,
            run_id,
            metadata: BTreeMap::new(),
        }
    }
}
