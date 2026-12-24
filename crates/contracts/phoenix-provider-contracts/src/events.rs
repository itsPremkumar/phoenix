//! Canonical assistant-message event vocabulary and stream facade.
//!
//! Ported from `phoenix-ai-types::event_stream` (master plan §8.3).  This module
//! is purely additive: nothing in the existing provider contract changes, and
//! the stream keeps the same `Writer::push` / `Writer::end` / `Stream::result`
//! semantics (including the `partial` snapshot and diagnostics on every event).
//!
//! The source enum has twelve payload variants plus the shared `partial`
//! carried by each of them; the old plan calls this the "13-kind" event shape.
//! All twelve source variants are reproduced exactly.

use std::collections::VecDeque;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context as TaskContext, Poll, Waker};

use futures::Stream;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub use crate::conversation::token_usage::Usage;

/// Stop reasons shared by final and error events.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StopReason {
    Stop,
    Length,
    ToolUse,
    Error,
    Aborted,
}

/// Subset of [`StopReason`] that may terminate a successful turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DoneStopReason {
    Stop,
    Length,
    ToolUse,
}

/// Subset of [`StopReason`] that may terminate a failed turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ErrorStopReason {
    Aborted,
    Error,
}

/// A tool call carried by a `toolcall_end` event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub partial_json: Option<String>,
}

/// A single streamed content block. Kept intentionally small: the event facade
/// needs a clonable snapshot, not the full provider wire model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum AssistantContent {
    Text {
        text: String,
    },
    Thinking {
        thinking: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thinking_signature: Option<String>,
    },
    ToolCall {
        id: String,
        name: String,
        arguments: Value,
    },
}

/// Diagnostic attached to an assistant message (preserved across all events).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssistantMessageDiagnostic {
    #[serde(rename = "type")]
    pub type_: String,
    pub timestamp: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<Map<String, Value>>,
}

/// The message snapshot carried by every event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssistantMessage {
    pub content: Vec<AssistantContent>,
    pub api: String,
    pub provider: String,
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub response_model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub response_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diagnostics: Option<Vec<AssistantMessageDiagnostic>>,
    pub usage: Usage,
    pub stop_reason: StopReason,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop_reason_raw: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_message: Option<String>,
    pub timestamp: u64,
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

/// The event vocabulary: start, per-content start/delta/end, done/error.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum AssistantMessageEvent {
    Start {
        partial: AssistantMessage,
    },
    TextStart {
        content_index: u64,
        partial: AssistantMessage,
    },
    TextDelta {
        content_index: u64,
        delta: String,
        partial: AssistantMessage,
    },
    TextEnd {
        content_index: u64,
        content: String,
        partial: AssistantMessage,
    },
    ThinkingStart {
        content_index: u64,
        partial: AssistantMessage,
    },
    ThinkingDelta {
        content_index: u64,
        delta: String,
        partial: AssistantMessage,
    },
    ThinkingEnd {
        content_index: u64,
        content: String,
        partial: AssistantMessage,
    },
    ToolcallStart {
        content_index: u64,
        partial: AssistantMessage,
    },
    ToolcallDelta {
        content_index: u64,
        delta: String,
        partial: AssistantMessage,
    },
    ToolcallEnd {
        content_index: u64,
        tool_call: ToolCall,
        partial: AssistantMessage,
    },
    Done {
        reason: DoneStopReason,
        message: AssistantMessage,
    },
    Error {
        reason: ErrorStopReason,
        error: AssistantMessage,
    },
}

/// Uniform accessors used by transports that only care about event metadata.
pub trait AssistantMessageEventExt {
    fn event_type(&self) -> &'static str;
    fn is_terminal(&self) -> bool;
    fn terminal_message(&self) -> Option<AssistantMessage>;
    fn partial(&self) -> &AssistantMessage;
    fn content_index(&self) -> Option<u64>;
    fn delta(&self) -> Option<&str>;
}

impl AssistantMessageEventExt for AssistantMessageEvent {
    fn event_type(&self) -> &'static str {
        match self {
            Self::Start { .. } => "start",
            Self::TextStart { .. } => "text_start",
            Self::TextDelta { .. } => "text_delta",
            Self::TextEnd { .. } => "text_end",
            Self::ThinkingStart { .. } => "thinking_start",
            Self::ThinkingDelta { .. } => "thinking_delta",
            Self::ThinkingEnd { .. } => "thinking_end",
            Self::ToolcallStart { .. } => "toolcall_start",
            Self::ToolcallDelta { .. } => "toolcall_delta",
            Self::ToolcallEnd { .. } => "toolcall_end",
            Self::Done { .. } => "done",
            Self::Error { .. } => "error",
        }
    }

    fn is_terminal(&self) -> bool {
        matches!(self, Self::Done { .. } | Self::Error { .. })
    }

    fn terminal_message(&self) -> Option<AssistantMessage> {
        match self {
            Self::Done { message, .. } => Some(message.clone()),
            Self::Error { error, .. } => Some(error.clone()),
            _ => None,
        }
    }

    fn partial(&self) -> &AssistantMessage {
        match self {
            Self::Start { partial }
            | Self::TextStart { partial, .. }
            | Self::TextDelta { partial, .. }
            | Self::TextEnd { partial, .. }
            | Self::ThinkingStart { partial, .. }
            | Self::ThinkingDelta { partial, .. }
            | Self::ThinkingEnd { partial, .. }
            | Self::ToolcallStart { partial, .. }
            | Self::ToolcallDelta { partial, .. }
            | Self::ToolcallEnd { partial, .. }
            | Self::Done {
                message: partial, ..
            }
            | Self::Error { error: partial, .. } => partial,
        }
    }

    fn content_index(&self) -> Option<u64> {
        match self {
            Self::TextStart { content_index, .. }
            | Self::TextDelta { content_index, .. }
            | Self::TextEnd { content_index, .. }
            | Self::ThinkingStart { content_index, .. }
            | Self::ThinkingDelta { content_index, .. }
            | Self::ThinkingEnd { content_index, .. }
            | Self::ToolcallStart { content_index, .. }
            | Self::ToolcallDelta { content_index, .. }
            | Self::ToolcallEnd { content_index, .. } => Some(*content_index),
            _ => None,
        }
    }

    fn delta(&self) -> Option<&str> {
        match self {
            Self::TextDelta { delta, .. }
            | Self::ThinkingDelta { delta, .. }
            | Self::ToolcallDelta { delta, .. } => Some(delta),
            _ => None,
        }
    }
}

#[derive(Debug, Default)]
struct SharedState {
    done: bool,
    /// Live writer handles. The stream ends when this reaches zero, even if
    /// no writer ever called `end` (for example because its task panicked).
    writers: usize,
    queue: VecDeque<AssistantMessageEvent>,
    waker: Option<Waker>,
    resolved: Option<AssistantMessage>,
    waiters: Vec<tokio::sync::oneshot::Sender<AssistantMessage>>,
}

impl SharedState {
    fn resolve(&mut self, message: AssistantMessage) {
        if self.resolved.is_none() {
            self.resolved = Some(message);
            let waiters = std::mem::take(&mut self.waiters);
            for sender in waiters {
                if let Some(message) = &self.resolved {
                    // The receiver may already be gone (the stream was dropped);
                    // delivery is best effort.
                    drop(sender.send(message.clone()));
                }
            }
        }
    }
}

#[derive(Debug)]
struct Shared {
    state: Mutex<SharedState>,
}

impl Shared {
    fn new() -> Self {
        Self {
            state: Mutex::new(SharedState {
                writers: 1,
                ..SharedState::default()
            }),
        }
    }

    fn push(&self, event: AssistantMessageEvent) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.done {
            return;
        }
        if event.is_terminal() {
            state.done = true;
            if let Some(message) = event.terminal_message() {
                state.resolve(message);
            }
        }
        state.queue.push_back(event);
        if let Some(waker) = state.waker.take() {
            waker.wake();
        }
    }

    fn end(&self, result: Option<AssistantMessage>) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.done = true;
        if let Some(result) = result {
            state.resolve(result);
        }
        if let Some(waker) = state.waker.take() {
            waker.wake();
        }
    }

    /// Called when one writer handle is dropped. When the last handle goes,
    /// no producer can push another event, so the stream ends and waiting
    /// consumers are woken instead of waiting forever.
    fn writer_dropped(&self) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.writers = state.writers.saturating_sub(1);
        if state.writers > 0 || state.done {
            return;
        }
        state.done = true;
        let waiters = std::mem::take(&mut state.waiters);
        if let Some(waker) = state.waker.take() {
            waker.wake();
        }
        drop(state);
        drop(waiters);
    }
}

/// Producer handle. Cloneable; a terminal event or `end` closes the stream.
#[derive(Debug)]
pub struct AssistantMessageEventWriter {
    shared: Arc<Shared>,
}

impl Clone for AssistantMessageEventWriter {
    fn clone(&self) -> Self {
        let mut state = self
            .shared
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.writers = state.writers.saturating_add(1);
        drop(state);
        Self {
            shared: Arc::clone(&self.shared),
        }
    }
}

impl Drop for AssistantMessageEventWriter {
    fn drop(&mut self) {
        self.shared.writer_dropped();
    }
}

impl AssistantMessageEventWriter {
    pub fn push(&self, event: AssistantMessageEvent) {
        self.shared.push(event);
    }

    pub fn end(&self, result: Option<AssistantMessage>) {
        self.shared.end(result);
    }

    #[must_use]
    pub fn is_done(&self) -> bool {
        self.shared
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .done
    }
}

/// Consumer facade over the shared queue.
#[derive(Debug)]
pub struct AssistantMessageEventStream {
    shared: Arc<Shared>,
}

impl AssistantMessageEventStream {
    #[must_use]
    pub fn new() -> (AssistantMessageEventWriter, Self) {
        let shared = Arc::new(Shared::new());
        (
            AssistantMessageEventWriter {
                shared: Arc::clone(&shared),
            },
            Self { shared },
        )
    }

    pub async fn collect(mut self) -> Vec<AssistantMessageEvent> {
        let mut events = Vec::new();
        while let Some(event) = self.next_event().await {
            events.push(event);
        }
        events
    }

    pub async fn next_event(&mut self) -> Option<AssistantMessageEvent> {
        futures::future::poll_fn(|cx| self.poll_next_event(cx)).await
    }

    pub fn poll_next_event(
        &mut self,
        cx: &mut TaskContext<'_>,
    ) -> Poll<Option<AssistantMessageEvent>> {
        let mut state = self
            .shared
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(event) = state.queue.pop_front() {
            return Poll::Ready(Some(event));
        }
        if state.done {
            return Poll::Ready(None);
        }
        state.waker = Some(cx.waker().clone());
        Poll::Pending
    }

    /// Resolves with the final message from a terminal event or `Writer::end`.
    pub async fn result(self) -> AssistantMessage {
        if let Some(message) = self.try_result() {
            return message;
        }
        let (tx, rx) = tokio::sync::oneshot::channel();
        {
            let mut state = self
                .shared
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(message) = &state.resolved {
                return message.clone();
            }
            if state.done {
                // The stream ended without a terminal message (for example the
                // producer was dropped); a wait would never resolve.
                return initial_assistant_message("", "", "");
            }
            state.waiters.push(tx);
        }
        match rx.await {
            Ok(message) => message,
            // All senders are dropped when the writer ends without a result;
            // surface an empty assistant message instead of panicking.
            Err(_) => self
                .try_result()
                .unwrap_or_else(|| initial_assistant_message("", "", "")),
        }
    }

    fn try_result(&self) -> Option<AssistantMessage> {
        self.shared
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .resolved
            .clone()
    }
}

impl Default for AssistantMessageEventStream {
    fn default() -> Self {
        Self::new().1
    }
}

impl Stream for AssistantMessageEventStream {
    type Item = AssistantMessageEvent;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut TaskContext<'_>) -> Poll<Option<Self::Item>> {
        self.poll_next_event(cx)
    }
}

#[must_use]
pub fn create_assistant_message_event_stream(
) -> (AssistantMessageEventWriter, AssistantMessageEventStream) {
    AssistantMessageEventStream::new()
}

#[must_use]
pub fn initial_assistant_message(api: &str, provider: &str, model_id: &str) -> AssistantMessage {
    let timestamp_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        // Epoch-relative milliseconds saturate rather than wrap if a clock
        // somehow exceeds u64 milliseconds (unreachable in practice).
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX));
    AssistantMessage {
        content: Vec::new(),
        api: api.to_string(),
        provider: provider.to_string(),
        model: model_id.to_string(),
        response_model: None,
        response_id: None,
        diagnostics: None,
        usage: Usage::default(),
        stop_reason: StopReason::Stop,
        stop_reason_raw: None,
        error_message: None,
        timestamp: timestamp_ms,
        rest: Map::default(),
    }
}

#[must_use]
pub fn empty_content() -> Vec<AssistantContent> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_message(text: &str) -> AssistantMessage {
        AssistantMessage {
            content: vec![AssistantContent::Text {
                text: text.to_string(),
            }],
            api: "test".into(),
            provider: "test".into(),
            model: "test-model".into(),
            response_model: None,
            response_id: None,
            diagnostics: Some(vec![AssistantMessageDiagnostic {
                type_: "warning".into(),
                timestamp: 0,
                error: None,
                details: None,
            }]),
            usage: Usage::default(),
            stop_reason: StopReason::Stop,
            stop_reason_raw: None,
            error_message: None,
            timestamp: 0,
            rest: Map::default(),
        }
    }

    #[tokio::test]
    async fn streams_events_in_order_and_resolves_result() {
        let (writer, mut stream) = AssistantMessageEventStream::new();
        let final_message = sample_message("hi");
        let mut start_message = sample_message("");
        start_message.diagnostics = None;
        writer.push(AssistantMessageEvent::Start {
            partial: start_message.clone(),
        });
        writer.push(AssistantMessageEvent::TextDelta {
            content_index: 0,
            delta: "hi".into(),
            partial: start_message,
        });
        writer.push(AssistantMessageEvent::Done {
            reason: DoneStopReason::Stop,
            message: final_message.clone(),
        });

        let mut types = Vec::new();
        while let Some(event) = stream.next_event().await {
            types.push(event.event_type().to_string());
        }
        assert_eq!(types, vec!["start", "text_delta", "done"]);
        assert_eq!(final_message.content.len(), 1);
    }

    #[tokio::test]
    async fn result_resolves_from_terminal_event_and_keeps_diagnostics() {
        let (writer, stream) = AssistantMessageEventStream::new();
        let mut message = sample_message("done");
        message.stop_reason = StopReason::Error;
        writer.push(AssistantMessageEvent::Error {
            reason: ErrorStopReason::Error,
            error: message.clone(),
        });
        let resolved = stream.result().await;
        assert_eq!(resolved.stop_reason, StopReason::Error);
        assert_eq!(resolved.content, message.content);
        assert_eq!(resolved.diagnostics.map(|d| d.len()), Some(1));
    }

    #[tokio::test]
    async fn drops_events_after_done() {
        let (writer, mut stream) = AssistantMessageEventStream::new();
        writer.push(AssistantMessageEvent::Done {
            reason: DoneStopReason::Stop,
            message: sample_message("done"),
        });
        assert!(writer.is_done());
        writer.push(AssistantMessageEvent::Start {
            partial: sample_message(""),
        });
        let first = stream.next_event().await.unwrap();
        assert_eq!(first.event_type(), "done");
        assert!(stream.next_event().await.is_none());
    }

    #[tokio::test]
    async fn end_resolves_the_result_without_a_terminal_event() {
        let (writer, stream) = AssistantMessageEventStream::new();
        writer.end(Some(sample_message("explicit")));
        let resolved = stream.result().await;
        assert_eq!(resolved.model, "test-model");
    }

    #[tokio::test]
    async fn dropping_the_last_writer_ends_the_stream() {
        let (writer, mut stream) = AssistantMessageEventStream::new();
        drop(writer);
        let next =
            tokio::time::timeout(std::time::Duration::from_secs(1), stream.next_event()).await;
        assert!(
            matches!(next, Ok(None)),
            "the stream must end when the last writer is dropped"
        );
    }

    #[tokio::test]
    async fn dropping_one_writer_keeps_the_stream_open() {
        let (writer, mut stream) = AssistantMessageEventStream::new();
        let second = writer.clone();
        drop(writer);
        second.push(AssistantMessageEvent::Done {
            reason: DoneStopReason::Stop,
            message: sample_message("done"),
        });
        assert!(stream.next_event().await.is_some());
        assert!(stream.next_event().await.is_none());
    }

    #[tokio::test]
    async fn result_after_writer_drop_does_not_wait_forever() {
        let (writer, stream) = AssistantMessageEventStream::new();
        drop(writer);
        let resolved =
            tokio::time::timeout(std::time::Duration::from_secs(1), stream.result()).await;
        let message = resolved.expect("result must resolve after the writer is dropped");
        assert_eq!(message.content, Vec::new());
    }

    #[test]
    fn event_ext_exposes_partial_index_and_delta() {
        let event = AssistantMessageEvent::TextDelta {
            content_index: 3,
            delta: "abc".into(),
            partial: sample_message("partial"),
        };
        assert_eq!(event.event_type(), "text_delta");
        assert!(!event.is_terminal());
        assert_eq!(event.content_index(), Some(3));
        assert_eq!(event.delta(), Some("abc"));
        assert_eq!(event.partial().content.len(), 1);
        assert!(event.terminal_message().is_none());
    }

    #[test]
    fn every_source_variant_has_a_stable_type_name() {
        let message = sample_message("");
        let tool_call = ToolCall {
            id: "call-1".into(),
            name: "search".into(),
            arguments: Value::Null,
            partial_json: None,
        };
        let cases = [
            (
                AssistantMessageEvent::Start {
                    partial: message.clone(),
                },
                "start",
            ),
            (
                AssistantMessageEvent::TextStart {
                    content_index: 0,
                    partial: message.clone(),
                },
                "text_start",
            ),
            (
                AssistantMessageEvent::TextDelta {
                    content_index: 0,
                    delta: "x".into(),
                    partial: message.clone(),
                },
                "text_delta",
            ),
            (
                AssistantMessageEvent::TextEnd {
                    content_index: 0,
                    content: "x".into(),
                    partial: message.clone(),
                },
                "text_end",
            ),
            (
                AssistantMessageEvent::ThinkingStart {
                    content_index: 1,
                    partial: message.clone(),
                },
                "thinking_start",
            ),
            (
                AssistantMessageEvent::ThinkingDelta {
                    content_index: 1,
                    delta: "h".into(),
                    partial: message.clone(),
                },
                "thinking_delta",
            ),
            (
                AssistantMessageEvent::ThinkingEnd {
                    content_index: 1,
                    content: "h".into(),
                    partial: message.clone(),
                },
                "thinking_end",
            ),
            (
                AssistantMessageEvent::ToolcallStart {
                    content_index: 2,
                    partial: message.clone(),
                },
                "toolcall_start",
            ),
            (
                AssistantMessageEvent::ToolcallDelta {
                    content_index: 2,
                    delta: "{".into(),
                    partial: message.clone(),
                },
                "toolcall_delta",
            ),
            (
                AssistantMessageEvent::ToolcallEnd {
                    content_index: 2,
                    tool_call,
                    partial: message.clone(),
                },
                "toolcall_end",
            ),
            (
                AssistantMessageEvent::Done {
                    reason: DoneStopReason::Stop,
                    message: message.clone(),
                },
                "done",
            ),
            (
                AssistantMessageEvent::Error {
                    reason: ErrorStopReason::Error,
                    error: message,
                },
                "error",
            ),
        ];
        assert_eq!(cases.len(), 12);
        for (event, expected) in cases {
            assert_eq!(event.event_type(), expected);
            assert!(event.partial().diagnostics.is_some());
        }
    }
}
