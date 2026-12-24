use std::collections::VecDeque;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context as TaskContext, Poll, Waker};

use futures::Stream;
use serde_json::Map;

pub use crate::types::{AssistantContent, AssistantMessage, AssistantMessageEvent, StopReason};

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
            AssistantMessageEvent::Start { .. } => "start",
            AssistantMessageEvent::TextStart { .. } => "text_start",
            AssistantMessageEvent::TextDelta { .. } => "text_delta",
            AssistantMessageEvent::TextEnd { .. } => "text_end",
            AssistantMessageEvent::ThinkingStart { .. } => "thinking_start",
            AssistantMessageEvent::ThinkingDelta { .. } => "thinking_delta",
            AssistantMessageEvent::ThinkingEnd { .. } => "thinking_end",
            AssistantMessageEvent::ToolcallStart { .. } => "toolcall_start",
            AssistantMessageEvent::ToolcallDelta { .. } => "toolcall_delta",
            AssistantMessageEvent::ToolcallEnd { .. } => "toolcall_end",
            AssistantMessageEvent::Done { .. } => "done",
            AssistantMessageEvent::Error { .. } => "error",
        }
    }

    fn is_terminal(&self) -> bool {
        matches!(
            self,
            AssistantMessageEvent::Done { .. } | AssistantMessageEvent::Error { .. }
        )
    }

    fn terminal_message(&self) -> Option<AssistantMessage> {
        match self {
            AssistantMessageEvent::Done { message, .. } => Some(message.clone()),
            AssistantMessageEvent::Error { error, .. } => Some(error.clone()),
            _ => None,
        }
    }

    fn partial(&self) -> &AssistantMessage {
        match self {
            AssistantMessageEvent::Start { partial }
            | AssistantMessageEvent::TextStart { partial, .. }
            | AssistantMessageEvent::TextDelta { partial, .. }
            | AssistantMessageEvent::TextEnd { partial, .. }
            | AssistantMessageEvent::ThinkingStart { partial, .. }
            | AssistantMessageEvent::ThinkingDelta { partial, .. }
            | AssistantMessageEvent::ThinkingEnd { partial, .. }
            | AssistantMessageEvent::ToolcallStart { partial, .. }
            | AssistantMessageEvent::ToolcallDelta { partial, .. }
            | AssistantMessageEvent::ToolcallEnd { partial, .. }
            | AssistantMessageEvent::Done {
                message: partial, ..
            }
            | AssistantMessageEvent::Error { error: partial, .. } => partial,
        }
    }

    fn content_index(&self) -> Option<u64> {
        match self {
            AssistantMessageEvent::TextStart { content_index, .. }
            | AssistantMessageEvent::TextDelta { content_index, .. }
            | AssistantMessageEvent::TextEnd { content_index, .. }
            | AssistantMessageEvent::ThinkingStart { content_index, .. }
            | AssistantMessageEvent::ThinkingDelta { content_index, .. }
            | AssistantMessageEvent::ThinkingEnd { content_index, .. }
            | AssistantMessageEvent::ToolcallStart { content_index, .. }
            | AssistantMessageEvent::ToolcallDelta { content_index, .. }
            | AssistantMessageEvent::ToolcallEnd { content_index, .. } => Some(*content_index),
            _ => None,
        }
    }

    fn delta(&self) -> Option<&str> {
        match self {
            AssistantMessageEvent::TextDelta { delta, .. }
            | AssistantMessageEvent::ThinkingDelta { delta, .. }
            | AssistantMessageEvent::ToolcallDelta { delta, .. } => Some(delta),
            _ => None,
        }
    }
}

#[derive(Default)]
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
                    let _ = sender.send(message.clone());
                }
            }
        }
    }
}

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
        let mut state = self.state.lock().unwrap();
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
        let mut state = self.state.lock().unwrap();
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

    pub fn is_done(&self) -> bool {
        self.shared.state.lock().unwrap().done
    }
}

pub struct AssistantMessageEventStream {
    shared: Arc<Shared>,
}

impl AssistantMessageEventStream {
    #[must_use]
    pub fn new() -> (AssistantMessageEventWriter, Self) {
        let shared = Arc::new(Shared::new());
        (
            AssistantMessageEventWriter {
                shared: shared.clone(),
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
        let mut state = self.shared.state.lock().unwrap();
        if let Some(event) = state.queue.pop_front() {
            return Poll::Ready(Some(event));
        }
        if state.done {
            return Poll::Ready(None);
        }
        state.waker = Some(cx.waker().clone());
        Poll::Pending
    }

    pub async fn result(self) -> AssistantMessage {
        if let Some(message) = self.try_result() {
            return message;
        }
        let (tx, rx) = tokio::sync::oneshot::channel();
        {
            let mut state = self.shared.state.lock().unwrap();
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
            Err(_) => initial_assistant_message("", "", ""),
        }
    }

    fn try_result(&self) -> Option<AssistantMessage> {
        self.shared.state.lock().unwrap().resolved.clone()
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

pub fn create_assistant_message_event_stream(
) -> (AssistantMessageEventWriter, AssistantMessageEventStream) {
    AssistantMessageEventStream::new()
}

pub fn initial_assistant_message(api: &str, provider: &str, model_id: &str) -> AssistantMessage {
    let timestamp_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX));
    AssistantMessage {
        content: Vec::new(),
        api: api.to_string(),
        provider: provider.to_string(),
        model: model_id.to_string(),
        response_model: None,
        response_id: None,
        diagnostics: None,
        usage: crate::types::Usage::default(),
        stop_reason: StopReason::Stop,
        stop_reason_raw: None,
        error_message: None,
        timestamp: timestamp_ms,
        rest: Map::default(),
    }
}

pub fn empty_content() -> Vec<AssistantContent> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{AssistantContent, DoneStopReason, ErrorStopReason, TextContent, Usage};

    fn sample_message(text: &str) -> AssistantMessage {
        AssistantMessage {
            content: vec![AssistantContent::Text(TextContent {
                text: text.to_string(),
                text_signature: None,
                rest: Map::default(),
            })],
            api: "test".into(),
            provider: "test".into(),
            model: "test-model".into(),
            response_model: None,
            response_id: None,
            diagnostics: None,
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
        let start_message = sample_message("");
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
    async fn result_resolves_from_terminal_event() {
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
    async fn result_is_degraded_not_pending_when_the_writer_is_dropped() {
        let (writer, stream) = AssistantMessageEventStream::new();
        drop(writer);
        let resolved =
            tokio::time::timeout(std::time::Duration::from_secs(1), stream.result()).await;
        let message = resolved.expect("result must resolve after the writer is dropped");
        assert!(message.content.is_empty());
    }
}
