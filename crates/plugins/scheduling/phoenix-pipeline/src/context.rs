use std::collections::BTreeMap;

use phoenix_core::{Message, RunId, ThreadId, ToolCall, ToolOutput, ToolSpec};
use serde_json::Value;

pub const TURN_ABORTED_MARKER: &str = "<turn_aborted>";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HookOutcome {
    Continue,
    Veto {
        reason: String,
    },
    Replace {
        value: Value,
    },
}

impl HookOutcome {
    pub fn is_continue(&self) -> bool {
        matches!(self, HookOutcome::Continue | HookOutcome::Replace { .. })
    }

    pub fn veto_reason(&self) -> Option<&str> {
        match self {
            HookOutcome::Veto { reason } => Some(reason),
            _ => None,
        }
    }
}

pub struct ModelCallCtx<'a> {
    pub model_id: &'a str,
    pub messages: &'a mut Vec<Message>,
    pub tools: &'a [ToolSpec],
    pub system_context: Vec<String>,
    pub metadata: BTreeMap<String, Value>,
}

impl<'a> ModelCallCtx<'a> {
    pub fn new(model_id: &'a str, messages: &'a mut Vec<Message>, tools: &'a [ToolSpec]) -> Self {
        Self {
            model_id,
            messages,
            tools,
            system_context: Vec::new(),
            metadata: BTreeMap::new(),
        }
    }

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

    pub fn context_text(&self) -> String {
        self.system_context.join("\n\n")
    }
}

pub struct ToolCallCtx<'a> {
    pub tool: &'a str,
    pub call: &'a mut ToolCall,
    pub outcome: Option<&'a ToolOutput>,
    pub metadata: BTreeMap<String, Value>,
}

impl<'a> ToolCallCtx<'a> {
    pub fn new(tool: &'a str, call: &'a mut ToolCall) -> Self {
        Self {
            tool,
            call,
            outcome: None,
            metadata: BTreeMap::new(),
        }
    }
}

pub struct TurnCtx {
    pub thread_id: ThreadId,
    pub run_id: RunId,
    pub metadata: BTreeMap<String, Value>,
}

impl TurnCtx {
    pub fn new(thread_id: ThreadId, run_id: RunId) -> Self {
        Self {
            thread_id,
            run_id,
            metadata: BTreeMap::new(),
        }
    }
}
