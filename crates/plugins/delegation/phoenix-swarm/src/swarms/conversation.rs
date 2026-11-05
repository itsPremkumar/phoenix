//! The shared conversation transcript (`swarms/structs/conversation.py` port).
//!
//! A `Conversation` is the single source of truth for every multi-agent structure:
//! each structure appends rows under the speaking agent's name, and every other
//! agent reads the shared history as typed chat turns via [`Conversation::messages_for`]
//! — the recipient's own rows become `assistant` turns, everyone else's become
//! `"{speaker}: {content}"` user turns, and `System`/`Tool Executor` rows are skipped.
//! This "typed messages" discipline is what keeps context from growing exponentially.

use chrono::Utc;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::swarms::error::{Result, SwarmsError};
use crate::swarms::types::{
    estimate_tokens, generate_id, ChatTurn, OutputType, ToolCallRecord, TurnRole,
};

/// A single row in a conversation transcript.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConversationMessage {
    pub role: String,
    pub content: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timestamp: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<Value>,
    /// Tool calls attached to an assistant turn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_calls: Option<Vec<ToolCallRecord>>,
    /// Tool results keyed by call id (flushed after execution).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_results: Option<std::collections::BTreeMap<String, String>>,
}

/// Interior state guarded by a mutex so one conversation can be shared across
/// concurrently executing agents.
#[derive(Debug)]
struct ConvState {
    messages: Vec<ConversationMessage>,
}

/// Shared transcript with persistence hooks.
#[derive(Debug, Clone)]
pub struct Conversation {
    id: String,
    name: String,
    system_prompt: Option<String>,
    user_name: String,
    context_length: u64,
    dynamic_context_window: bool,
    state: std::sync::Arc<Mutex<ConvState>>,
}

impl Conversation {
    /// Create a new conversation. `system_prompt` is recorded as the first `System`
    /// row; `rules` (when present) is appended as a user row, matching swarms.
    pub fn new(
        name: Option<&str>,
        system_prompt: Option<&str>,
        rules: Option<&str>,
        user_name: &str,
        context_length: u64,
    ) -> Self {
        let name = name
            .map(str::to_owned)
            .unwrap_or_else(|| generate_id("conversation"));
        let conv = Self {
            id: generate_id("conv"),
            name,
            system_prompt: system_prompt.map(str::to_owned),
            user_name: user_name.to_owned(),
            context_length: context_length.max(1),
            dynamic_context_window: true,
            state: std::sync::Arc::new(Mutex::new(ConvState {
                messages: Vec::new(),
            })),
        };
        if let Some(sp) = system_prompt {
            conv.add("System", sp, None, None);
        }
        if let Some(r) = rules {
            conv.add(&conv.user_name, r, None, None);
        }
        conv
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn user_name(&self) -> &str {
        &self.user_name
    }

    pub fn context_length(&self) -> u64 {
        self.context_length
    }

    // -- writes -------------------------------------------------------------

    /// Append a row attributed to `role` (a speaker name, `System`, `User`, ...).
    pub fn add(
        &self,
        role: &str,
        content: impl Into<String>,
        category: Option<&str>,
        metadata: Option<Value>,
    ) {
        let mut state = self.state.lock();
        state.messages.push(ConversationMessage {
            role: role.to_owned(),
            content: content.into(),
            timestamp: Some(Utc::now().to_rfc3339()),
            message_id: Some(uuid::Uuid::new_v4().to_string()),
            category: category.map(str::to_owned),
            metadata,
            tool_calls: None,
            tool_results: None,
        });
    }

    pub fn add_system(&self, content: impl Into<String>) {
        self.add("System", content, None, None);
    }

    pub fn add_user(&self, content: impl Into<String>) {
        self.add(&self.user_name, content, None, None);
    }

    /// Record an agent turn; returns any tool calls the model requested so the
    /// caller can execute them and later [`Conversation::attach_tool_results`].
    pub fn record_assistant(
        &self,
        agent_name: &str,
        content: &str,
        tool_calls: Vec<ToolCallRecord>,
    ) -> Vec<ToolCallRecord> {
        let calls = if tool_calls.is_empty() {
            None
        } else {
            Some(tool_calls.clone())
        };
        let results = if tool_calls.is_empty() {
            None
        } else {
            Some(Default::default())
        };
        let mut state = self.state.lock();
        state.messages.push(ConversationMessage {
            role: agent_name.to_owned(),
            content: content.to_owned(),
            timestamp: Some(Utc::now().to_rfc3339()),
            message_id: Some(uuid::Uuid::new_v4().to_string()),
            category: None,
            metadata: None,
            tool_calls: calls,
            tool_results: results,
        });
        tool_calls
    }

    /// Attach executed tool results to the most recent assistant turn carrying
    /// tool calls (`flush_tool_results` in swarms).
    pub fn attach_tool_results(&self, results: std::collections::BTreeMap<String, String>) {
        if results.is_empty() {
            return;
        }
        let mut state = self.state.lock();
        for msg in state.messages.iter_mut().rev() {
            if msg.tool_calls.is_some() {
                let slot = msg.tool_results.get_or_insert_with(Default::default);
                for (id, output) in results {
                    slot.insert(id, output);
                }
                return;
            }
        }
    }

    /// Record a tool-failure row the way swarms does (`Tool Executor` role).
    pub fn add_tool_executor(&self, content: impl Into<String>) {
        self.add("Tool Executor", content, None, None);
    }

    /// Drop the last `n` rows (used to roll back a failed run).
    pub fn delete_last(&self, n: usize) {
        let mut state = self.state.lock();
        let keep = state.messages.len().saturating_sub(n);
        state.messages.truncate(keep);
    }

    /// Replace the interaction history with a summary, keeping the system/rules
    /// preamble (`Conversation.compact`).
    pub fn compact(&self, summary: &str) {
        let mut state = self.state.lock();
        let preamble: Vec<ConversationMessage> = state
            .messages
            .iter()
            .take_while(|m| m.role == "System")
            .cloned()
            .collect();
        state.messages = preamble;
        state.messages.push(ConversationMessage {
            role: "System".to_owned(),
            content: summary.to_owned(),
            timestamp: Some(Utc::now().to_rfc3339()),
            message_id: Some(uuid::Uuid::new_v4().to_string()),
            category: Some("compressed".to_owned()),
            metadata: None,
            tool_calls: None,
            tool_results: None,
        });
    }

    /// Remove every row (used by RoundRobin-style resets).
    pub fn clear(&self) {
        self.state.lock().messages.clear();
    }

    // -- reads --------------------------------------------------------------

    pub fn len(&self) -> usize {
        self.state.lock().messages.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn messages(&self) -> Vec<ConversationMessage> {
        self.state.lock().messages.clone()
    }

    /// The final row's content (`get_final_message`).
    pub fn last_content(&self) -> Option<String> {
        self.state.lock().messages.last().map(|m| m.content.clone())
    }

    /// The last row attributed to an agent (not System / user), i.e. `agent_answer`.
    pub fn last_agent_content(&self) -> Option<String> {
        self.state
            .lock()
            .messages
            .iter()
            .rev()
            .find(|m| m.role != "System" && m.role != self.user_name && m.role != "Tool Executor")
            .map(|m| m.content.clone())
    }

    /// Substring search over contents (`Conversation.search`).
    pub fn search(&self, keyword: &str) -> Vec<ConversationMessage> {
        let lowered = keyword.to_lowercase();
        self.state
            .lock()
            .messages
            .iter()
            .filter(|m| m.content.to_lowercase().contains(&lowered))
            .cloned()
            .collect()
    }

    /// Count rows grouped by role (`count_messages_by_role`).
    pub fn count_by_role(&self) -> std::collections::BTreeMap<String, usize> {
        let mut counts = std::collections::BTreeMap::new();
        for m in self.state.lock().messages.iter() {
            *counts.entry(m.role.clone()).or_insert(0) += 1;
        }
        counts
    }

    /// Estimated token usage of the full rendered transcript.
    pub fn estimated_tokens(&self) -> u64 {
        self.state
            .lock()
            .messages
            .iter()
            .map(|m| estimate_tokens(&m.content) + 8)
            .sum()
    }

    // -- LLM-facing projections ---------------------------------------------

    /// Render rows as chat turns: rows attributed to `as_agent` become assistant
    /// turns; other speaker rows become `"{role}: {content}"` user turns; System,
    /// user, and Tool Executor rows are skipped (parity with `messages_for`).
    pub fn messages_for(&self, as_agent: &str, start: usize) -> Vec<ChatTurn> {
        let state = self.state.lock();
        let mut turns = Vec::new();
        for m in state.messages.iter().skip(start) {
            if m.role == "System" || m.role == "Tool Executor" {
                continue;
            }
            if m.role == as_agent {
                turns.push(ChatTurn {
                    role: TurnRole::Assistant,
                    content: m.content.clone(),
                    name: Some(m.role.clone()),
                    tool_calls: None,
                    tool_call_id: None,
                    tool_name: None,
                });
            } else {
                turns.push(ChatTurn {
                    role: TurnRole::User,
                    content: format!("{}: {}", m.role, m.content),
                    name: Some(m.role.clone()),
                    tool_calls: None,
                    tool_call_id: None,
                    tool_name: None,
                });
            }
        }
        turns
    }

    /// Full transcript as chat turns including System preamble and user rows,
    /// plus tool rows rendered as assistant-with-calls + per-call tool results.
    pub fn to_llm_turns(&self, start: usize) -> Vec<ChatTurn> {
        let state = self.state.lock();
        let mut turns = Vec::new();
        for m in state.messages.iter().skip(start) {
            if m.role.as_str() == "Tool Executor" {
                continue;
            }
            if let (Some(calls), Some(results)) = (&m.tool_calls, &m.tool_results) {
                turns.push(ChatTurn {
                    role: TurnRole::Assistant,
                    content: m.content.clone(),
                    name: Some(m.role.clone()),
                    tool_calls: Some(calls.clone()),
                    tool_call_id: None,
                    tool_name: None,
                });
                for call in calls {
                    turns.push(ChatTurn {
                        role: TurnRole::Tool,
                        content: results
                            .get(&call.id)
                            .cloned()
                            .unwrap_or_else(|| "no result".to_owned()),
                        name: Some(m.role.clone()),
                        tool_calls: None,
                        tool_call_id: Some(call.id.clone()),
                        tool_name: Some(call.name.clone()),
                    });
                }
                continue;
            }
            let role = match m.role.as_str() {
                "System" => TurnRole::System,
                r if r == self.user_name => TurnRole::User,
                _ => TurnRole::Assistant,
            };
            turns.push(ChatTurn {
                role,
                content: m.content.clone(),
                name: Some(m.role.clone()),
                tool_calls: None,
                tool_call_id: None,
                tool_name: None,
            });
        }
        turns
    }

    /// Rendered transcript string (`return_history_as_string`), honoring
    /// `dynamic_context_window` by dropping oldest interaction rows until the
    /// estimate fits `context_length`.
    pub fn history_string(&self) -> String {
        let state = self.state.lock();
        let render = |msgs: &[ConversationMessage]| {
            msgs.iter()
                .map(|m| {
                    if m.role == "System" {
                        format!("System: {}", m.content)
                    } else {
                        format!("{}: {}", m.role, m.content)
                    }
                })
                .collect::<Vec<_>>()
                .join("\n\n")
        };
        if self.dynamic_context_window {
            let mut msgs = state.messages.clone();
            while estimate_tokens(&render(&msgs)) > self.context_length && msgs.len() > 2 {
                // Drop the oldest non-System rows.
                let drop_idx = msgs.iter().position(|m| m.role != "System").unwrap_or(0);
                msgs.remove(drop_idx);
            }
            render(&msgs)
        } else {
            render(&state.messages)
        }
    }

    // -- export / import ------------------------------------------------------

    /// Full transcript as a JSON value (array of message objects).
    pub fn to_value(&self) -> Value {
        Value::Array(self.messages().iter().map(message_to_json).collect())
    }

    /// Apply [`OutputType`] to this conversation (the `history_output_formatter`).
    pub fn format(&self, output_type: OutputType) -> Value {
        let msgs = self.messages();
        let mut objects: Vec<Value> = msgs.iter().map(message_to_json).collect();
        let mut msgs = msgs;
        match output_type {
            OutputType::List | OutputType::Dict => Value::Array(objects),
            OutputType::Str => Value::String(self.history_string()),
            OutputType::Final => {
                Value::String(msgs.last().map(|m| m.content.clone()).unwrap_or_default())
            }
            OutputType::Json => {
                Value::String(serde_json::to_string(&objects).unwrap_or_else(|_| "[]".to_owned()))
            }
            OutputType::Yaml => {
                Value::String(serde_json::to_string(&objects).unwrap_or_else(|_| "[]".to_owned()))
            }
            OutputType::DictAllExceptFirst => {
                if !objects.is_empty() {
                    objects.remove(0);
                }
                Value::Array(objects)
            }
            OutputType::ListFinal => Value::Array(vec![Value::String(
                msgs.last().map(|m| m.content.clone()).unwrap_or_default(),
            )]),
            OutputType::StrAllExceptFirst => {
                if !msgs.is_empty() {
                    msgs.remove(0);
                }
                Value::String(
                    msgs.iter()
                        .map(|m| format!("{}: {}", m.role, m.content))
                        .collect::<Vec<_>>()
                        .join("\n\n"),
                )
            }
            OutputType::DictFinal => objects
                .pop()
                .map(|v| json!({ "final": v }))
                .unwrap_or_else(|| json!({})),
        }
    }

    /// Serialize to a portable JSON snapshot (`export_conversation`).
    pub fn export_json(&self) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "system_prompt": self.system_prompt,
            "user_name": self.user_name,
            "context_length": self.context_length,
            "conversation_history": self.to_value(),
        })
    }

    /// Import rows from a snapshot produced by [`Conversation::export_json`]
    /// (accepts both the object shape and a bare list).
    pub fn import_json(&self, value: &Value) -> Result<()> {
        let rows: Vec<ConversationMessage> = match value {
            Value::Array(items) => items
                .iter()
                .map(|v| serde_json::from_value(v.clone()))
                .collect::<std::result::Result<Vec<_>, _>>()?,
            Value::Object(obj) => {
                let history = obj
                    .get("conversation_history")
                    .ok_or_else(|| SwarmsError::Parse("missing conversation_history".into()))?;
                serde_json::from_value(history.clone())?
            }
            _ => {
                return Err(SwarmsError::Parse(
                    "conversation snapshot must be list or object".into(),
                ))
            }
        };
        self.state.lock().messages = rows;
        Ok(())
    }
}

fn message_to_json(m: &ConversationMessage) -> Value {
    let mut obj = json!({
        "role": m.role,
        "content": m.content,
    });
    if let Some(ts) = &m.timestamp {
        obj["timestamp"] = Value::String(ts.clone());
    }
    if let Some(mid) = &m.message_id {
        obj["message_id"] = Value::String(mid.clone());
    }
    if let Some(cat) = &m.category {
        obj["category"] = Value::String(cat.clone());
    }
    if let Some(meta) = &m.metadata {
        obj["metadata"] = meta.clone();
    }
    if let Some(calls) = &m.tool_calls {
        obj["tool_calls"] = serde_json::to_value(calls).unwrap_or(Value::Null);
    }
    if let Some(results) = &m.tool_results {
        obj["tool_results"] = serde_json::to_value(results).unwrap_or(Value::Null);
    }
    obj
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_for_projects_speakers() {
        let conv = Conversation::new(Some("t"), Some("sys"), None, "User", 8192);
        conv.add_user("do the thing");
        conv.add("alpha", "alpha did it", None, None);
        conv.add("beta", "beta did it", None, None);
        let turns = conv.messages_for("beta", 0);
        assert_eq!(turns.len(), 3);
        assert_eq!(turns[0].role, TurnRole::User);
        assert_eq!(turns[0].content, "User: do the thing");
        assert_eq!(turns[1].role, TurnRole::User);
        assert_eq!(turns[1].content, "alpha: alpha did it");
        assert_eq!(turns[2].role, TurnRole::Assistant);
        let turns = conv.messages_for("alpha", 0);
        assert_eq!(turns[1].role, TurnRole::Assistant);
        assert_eq!(turns[1].content, "alpha did it");
    }

    #[test]
    fn output_types_shape() {
        let conv = Conversation::new(Some("t"), None, None, "User", 8192);
        conv.add_user("hello");
        conv.add("bot", "hi there", None, None);
        assert_eq!(
            conv.format(OutputType::Final),
            Value::String("hi there".into())
        );
        match conv.format(OutputType::List) {
            Value::Array(items) => assert_eq!(items.len(), 2),
            other => panic!("expected array, got {other}"),
        }
        assert!(conv
            .format(OutputType::StrAllExceptFirst)
            .as_str()
            .unwrap()
            .starts_with("bot:"));
    }

    #[test]
    fn tool_results_attach() {
        let conv = Conversation::new(Some("t"), None, None, "User", 8192);
        let calls = vec![ToolCallRecord {
            id: "call_1".into(),
            name: "search".into(),
            arguments: serde_json::json!({"q": "x"}),
        }];
        conv.record_assistant("bot", "", calls);
        conv.attach_tool_results(
            [("call_1".to_owned(), "result!".to_owned())]
                .into_iter()
                .collect(),
        );
        let turns = conv.to_llm_turns(0);
        assert!(turns.iter().any(|t| t.role == TurnRole::Tool
            && t.content == "result!"
            && t.tool_call_id.as_deref() == Some("call_1")));
    }
}
