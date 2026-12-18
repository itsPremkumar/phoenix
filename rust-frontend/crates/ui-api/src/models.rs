//! Typed chat events decoded from server-sent event frames.
//!
//! The mapping follows the recorded gateway stream shapes consumed by the
//! browser frontend: assistant output arrives on `messages` frames, a run
//! ends with an `end` frame, and failures arrive as an `error` frame.

use serde_json::{Map, Value};

use crate::sse::{SseError, SseFrame};

/// Event name used by SSE when a frame carries no `event:` field.
const DEFAULT_EVENT: &str = "message";
const EVENT_MESSAGES: &str = "messages";
const EVENT_MESSAGES_TUPLE: &str = "messages-tuple";
const EVENT_MESSAGES_PARTIAL: &str = "messages/partial";
const EVENT_MESSAGES_COMPLETE: &str = "messages/complete";
const EVENT_END: &str = "end";
const EVENT_DONE: &str = "done";
const EVENT_ERROR: &str = "error";

/// Message types that carry assistant output.
const ASSISTANT_MESSAGE_TYPES: &[&str] = &["ai", "AIMessageChunk", "AIMessage", "assistant"];
/// Content block types that carry answer text.
const TEXT_BLOCK_TYPES: &[&str] = &["text", "text_delta", "output_text"];
/// Content block types that carry reasoning text.
const REASONING_BLOCK_TYPES: &[&str] = &["thinking", "thinking_delta", "reasoning"];
/// Content block types that carry a tool call.
const TOOL_BLOCK_TYPES: &[&str] = &["tool_use", "tool_call"];
/// Keys an error payload may use for its human-readable message.
const ERROR_MESSAGE_KEYS: &[&str] = &["message", "detail", "error", "reason", "description"];

/// One tool call requested by the assistant.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolCall {
    /// Provider-assigned call id, used to match the later tool result.
    pub id: String,
    /// Tool name.
    pub name: String,
    /// Decoded arguments; a partial JSON string stays a string value.
    pub arguments: Value,
}

/// One typed event from the chat stream.
#[derive(Debug, Clone, PartialEq)]
pub enum ChatEvent {
    /// Assistant answer text appended to the streaming message.
    Delta {
        /// Text fragment.
        text: String,
    },
    /// A tool call issued by the assistant.
    ToolCall(ToolCall),
    /// Reasoning (thinking) text that is not part of the answer.
    Reasoning {
        /// Text fragment.
        text: String,
    },
    /// The run finished.
    Done {
        /// Run id reported by the frame, or empty when it reported none.
        run_id: String,
    },
    /// The run failed.
    Error {
        /// Human-readable failure message.
        message: String,
    },
    /// An event this decoder does not model yet.
    Unknown {
        /// Event name as it appeared on the wire.
        event: String,
        /// Raw data payload, kept for forward compatibility.
        data: String,
    },
}

impl ChatEvent {
    /// Decodes one SSE frame into a typed chat event.
    ///
    /// Unrecognized event names map to [`ChatEvent::Unknown`], so a newer
    /// gateway can add events without breaking the client.
    ///
    /// # Errors
    ///
    /// Returns [`SseError::MalformedFrame`] when a message frame's data is not
    /// valid JSON.
    pub fn from_frame(frame: &SseFrame) -> Result<Self, SseError> {
        let event = frame.event.as_deref().unwrap_or(DEFAULT_EVENT);
        match event {
            EVENT_MESSAGES | EVENT_MESSAGES_TUPLE => {
                message_event(event, &frame.data, MessageOrder::First)
            }
            EVENT_MESSAGES_PARTIAL | EVENT_MESSAGES_COMPLETE => {
                message_event(event, &frame.data, MessageOrder::Last)
            }
            EVENT_END | EVENT_DONE => Ok(done_event(&frame.data)),
            EVENT_ERROR => Ok(error_event(&frame.data)),
            other => Ok(Self::Unknown {
                event: other.to_owned(),
                data: frame.data.clone(),
            }),
        }
    }
}

/// Which message to take from a frame that carries several.
#[derive(Debug, Clone, Copy)]
enum MessageOrder {
    /// The newest message is the first entry (tuple frames).
    First,
    /// The newest message is the last entry (partial snapshots).
    Last,
}

/// Decodes a `messages` family frame into a delta, tool call or reasoning event.
fn message_event(event: &str, data: &str, order: MessageOrder) -> Result<ChatEvent, SseError> {
    let value: Value = serde_json::from_str(data).map_err(|_| SseError::MalformedFrame {
        line: data.to_owned(),
    })?;
    let messages: Vec<&Map<String, Value>> = match &value {
        Value::Array(items) => items.iter().filter_map(Value::as_object).collect(),
        Value::Object(object) => vec![object],
        _ => Vec::new(),
    };
    let message = match order {
        MessageOrder::First => messages.first(),
        MessageOrder::Last => messages.last(),
    };
    let unknown = || ChatEvent::Unknown {
        event: event.to_owned(),
        data: data.to_owned(),
    };
    let Some(message) = message.copied() else {
        return Ok(unknown());
    };
    if !is_assistant_message(message) {
        return Ok(unknown());
    }
    if let Some(call) = tool_call(message) {
        return Ok(ChatEvent::ToolCall(call));
    }
    if let Some(text) = reasoning_text(message) {
        return Ok(ChatEvent::Reasoning { text });
    }
    if let Some(text) = answer_text(message) {
        return Ok(ChatEvent::Delta { text });
    }
    Ok(unknown())
}

/// True when the message is assistant output rather than user, system or tool.
fn is_assistant_message(message: &Map<String, Value>) -> bool {
    let kind = message
        .get("type")
        .or_else(|| message.get("role"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    ASSISTANT_MESSAGE_TYPES.contains(&kind)
}

/// Reads the first non-empty string among `keys`.
fn string_field(object: &Map<String, Value>, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|key| {
        object
            .get(*key)
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
    })
}

/// Decodes a tool call's arguments, keeping partial JSON as raw text.
fn parse_arguments(value: &Value) -> Value {
    match value {
        Value::String(raw) => {
            serde_json::from_str(raw).unwrap_or_else(|_| Value::String(raw.clone()))
        }
        other => other.clone(),
    }
}

/// Builds a tool call from one wire entry, if it names a call.
fn tool_call_from(entry: &Map<String, Value>) -> Option<ToolCall> {
    let function = entry.get("function").and_then(Value::as_object);
    let id = string_field(entry, &["id"])?;
    let name = string_field(entry, &["name"]).or_else(|| {
        function
            .and_then(|function| string_field(function, &["name"]))
            .filter(|name| !name.is_empty())
    })?;
    let arguments = entry
        .get("args")
        .or_else(|| entry.get("input"))
        .or_else(|| function.and_then(|function| function.get("arguments")));
    Some(ToolCall {
        id,
        name,
        arguments: arguments.map_or(Value::Null, parse_arguments),
    })
}

/// Content blocks of a message, when its content is a block array.
fn content_blocks(message: &Map<String, Value>) -> impl Iterator<Item = &Map<String, Value>> {
    message
        .get("content")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_object)
}

/// True when a content block has one of `kinds` as its type.
fn block_is(block: &Map<String, Value>, kinds: &[&str]) -> bool {
    block
        .get("type")
        .and_then(Value::as_str)
        .is_some_and(|kind| kinds.contains(&kind))
}

/// Finds the first tool call carried by a message.
fn tool_call(message: &Map<String, Value>) -> Option<ToolCall> {
    let lists = [
        message.get("tool_call_chunks"),
        message.get("tool_calls"),
        message
            .get("additional_kwargs")
            .and_then(|extra| extra.get("tool_calls")),
    ];
    for list in lists.into_iter().flatten() {
        if let Some(items) = list.as_array()
            && let Some(call) = items
                .iter()
                .filter_map(Value::as_object)
                .find_map(tool_call_from)
        {
            return Some(call);
        }
    }
    content_blocks(message)
        .filter(|block| block_is(block, TOOL_BLOCK_TYPES))
        .find_map(tool_call_from)
}

/// Finds reasoning text carried by a message.
fn reasoning_text(message: &Map<String, Value>) -> Option<String> {
    let text: String = content_blocks(message)
        .filter(|block| block_is(block, REASONING_BLOCK_TYPES))
        .filter_map(|block| string_field(block, &["thinking", "reasoning", "text"]))
        .collect();
    if !text.is_empty() {
        return Some(text);
    }
    message
        .get("additional_kwargs")
        .and_then(Value::as_object)
        .and_then(|extra| string_field(extra, &["reasoning_content"]))
}

/// Finds answer text carried by a message.
fn answer_text(message: &Map<String, Value>) -> Option<String> {
    match message.get("content") {
        Some(Value::String(text)) if !text.is_empty() => Some(text.clone()),
        Some(Value::Array(_)) => {
            let text: String = content_blocks(message)
                .filter(|block| block_is(block, TEXT_BLOCK_TYPES))
                .filter_map(|block| string_field(block, &["text"]))
                .collect();
            (!text.is_empty()).then_some(text)
        }
        _ => None,
    }
}

/// Decodes an `end`/`done` frame; a missing run id stays empty rather than failing.
fn done_event(data: &str) -> ChatEvent {
    let run_id = match serde_json::from_str::<Value>(data) {
        Ok(Value::Object(object)) => string_field(&object, &["run_id"]).unwrap_or_default(),
        _ => String::new(),
    };
    ChatEvent::Done { run_id }
}

/// Decodes an `error` frame, always keeping a message for the user.
fn error_event(data: &str) -> ChatEvent {
    let message = match serde_json::from_str::<Value>(data) {
        Ok(Value::Object(object)) => string_field(&object, ERROR_MESSAGE_KEYS),
        Ok(Value::String(text)) if !text.is_empty() => Some(text),
        _ => None,
    };
    ChatEvent::Error {
        message: message.unwrap_or_else(|| data.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{ChatEvent, ToolCall};
    use crate::sse::{SseError, SseFrame};

    fn frame(event: &str, data: &str) -> SseFrame {
        SseFrame {
            event: Some(event.to_owned()),
            data: data.to_owned(),
            id: None,
        }
    }

    #[test]
    fn unknown_event_is_forwarded() -> Result<(), SseError> {
        let event = ChatEvent::from_frame(&frame("tasks", "{\"id\":1}"))?;
        assert_eq!(
            event,
            ChatEvent::Unknown {
                event: "tasks".to_owned(),
                data: "{\"id\":1}".to_owned(),
            }
        );
        Ok(())
    }

    #[test]
    fn invalid_message_data_is_malformed() {
        let result = ChatEvent::from_frame(&frame("messages", "not-json"));
        assert!(matches!(result, Err(SseError::MalformedFrame { .. })));
    }

    #[test]
    fn tool_call_chunk_decodes_arguments() -> Result<(), SseError> {
        let data = json!([
            {
                "type": "AIMessageChunk",
                "content": "",
                "tool_call_chunks": [
                    { "id": "call-1", "name": "read_file", "args": "{\"path\": \"src/lib.rs\"}" }
                ]
            },
            { "langgraph_node": "model" }
        ])
        .to_string();
        let event = ChatEvent::from_frame(&frame("messages", &data))?;
        assert_eq!(
            event,
            ChatEvent::ToolCall(ToolCall {
                id: "call-1".to_owned(),
                name: "read_file".to_owned(),
                arguments: json!({ "path": "src/lib.rs" }),
            })
        );
        Ok(())
    }

    #[test]
    fn error_payload_without_message_keeps_raw_data() -> Result<(), SseError> {
        let event = ChatEvent::from_frame(&frame("error", "{\"code\":\"E_RUN\"}"))?;
        assert_eq!(
            event,
            ChatEvent::Error {
                message: "{\"code\":\"E_RUN\"}".to_owned(),
            }
        );
        Ok(())
    }
}
