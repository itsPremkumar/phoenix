//! Thin adapters between the legacy A-stack event/usage shapes and the canonical
//! provider contracts.
//!
//! DEPRECATED (W3, master plan §8.3): the legacy `AssistantMessageEvent` /
//! `Usage` types remain the default surface of `phoenix_agent_ai::stream`.
//! New code should consume `phoenix_provider_contracts::events::AssistantMessageEvent`
//! and `phoenix_provider_contracts::usage_marker::Usage` via `stream_canonical`
//! / `complete_canonical`. Nothing here changes the default stream behaviour.

use serde_json::{Map, Value};

use crate::event_stream::AssistantMessageEventStream;
use crate::types::{
    AssistantContent, AssistantMessage, AssistantMessageDiagnostic, AssistantMessageEvent,
    DiagnosticErrorInfo, DoneStopReason, ErrorStopReason, StopReason, ToolCall, Usage,
};

use phoenix_provider_contracts::events as canonical;

const fn clamp_counter(value: u64) -> i32 {
    if value > i32::MAX as u64 {
        i32::MAX
    } else {
        value as i32
    }
}

const fn unclamp_counter(value: i32) -> u64 {
    if value < 0 {
        0
    } else {
        value as u64
    }
}

/// Legacy `Usage` → canonical `Usage`.
///
/// The legacy `usage_reported` flag has no dedicated field on the canonical
/// type: it is carried by counter presence. An unreported legacy usage maps to
/// the canonical `zero()` (all counters absent); a reported one maps to fully
/// observed counters, including an explicit zero when every counter is zero.
/// Costs stay on the legacy side (the canonical `Usage` has no cost fields).
#[must_use]
pub fn usage_to_canonical(legacy: &Usage) -> canonical::Usage {
    if !legacy.was_reported() {
        return canonical::Usage::zero();
    }
    let usage = canonical::Usage {
        input_tokens: Some(clamp_counter(legacy.input)),
        output_tokens: Some(clamp_counter(legacy.output)),
        total_tokens: Some(clamp_counter(legacy.total_tokens)),
        cache_read_input_tokens: Some(clamp_counter(legacy.cache_read)),
        cache_write_input_tokens: Some(clamp_counter(legacy.cache_write)),
    };
    if usage.was_reported() {
        usage
    } else {
        usage.reported()
    }
}

/// Canonical `Usage` → legacy `Usage`, preserving `usage_reported`.
#[must_use]
pub fn usage_from_canonical(usage: &canonical::Usage) -> Usage {
    let mut legacy = Usage {
        input: unclamp_counter(usage.input_tokens.unwrap_or(0)),
        output: unclamp_counter(usage.output_tokens.unwrap_or(0)),
        cache_read: unclamp_counter(usage.cache_read_input_tokens.unwrap_or(0)),
        cache_write: unclamp_counter(usage.cache_write_input_tokens.unwrap_or(0)),
        total_tokens: unclamp_counter(usage.total_tokens.unwrap_or(0)),
        cost: crate::types::UsageCost::default(),
        usage_reported: false,
    };
    // `was_reported()` is the canonical `usage_has_any_field` helper; an
    // explicitly reported zero stays a reported zero.
    legacy.usage_reported = usage.was_reported() || usage.usage_reported();
    legacy
}

fn stop_reason_to_canonical(reason: StopReason) -> canonical::StopReason {
    match reason {
        StopReason::Stop => canonical::StopReason::Stop,
        StopReason::Length => canonical::StopReason::Length,
        StopReason::ToolUse => canonical::StopReason::ToolUse,
        StopReason::Error => canonical::StopReason::Error,
        StopReason::Aborted => canonical::StopReason::Aborted,
    }
}

fn stop_reason_from_canonical(reason: canonical::StopReason) -> StopReason {
    match reason {
        canonical::StopReason::Stop => StopReason::Stop,
        canonical::StopReason::Length => StopReason::Length,
        canonical::StopReason::ToolUse => StopReason::ToolUse,
        canonical::StopReason::Error => StopReason::Error,
        canonical::StopReason::Aborted => StopReason::Aborted,
    }
}

fn diagnostic_to_canonical(
    diagnostic: &AssistantMessageDiagnostic,
) -> canonical::AssistantMessageDiagnostic {
    canonical::AssistantMessageDiagnostic {
        type_: diagnostic.type_.clone(),
        timestamp: diagnostic.timestamp,
        error: diagnostic
            .error
            .as_ref()
            .and_then(|error| serde_json::to_value(error).ok()),
        details: diagnostic.details.clone(),
    }
}

fn diagnostic_from_canonical(
    diagnostic: &canonical::AssistantMessageDiagnostic,
) -> AssistantMessageDiagnostic {
    AssistantMessageDiagnostic {
        type_: diagnostic.type_.clone(),
        timestamp: diagnostic.timestamp,
        error: diagnostic
            .error
            .as_ref()
            .and_then(|error| serde_json::from_value::<DiagnosticErrorInfo>(error.clone()).ok()),
        details: diagnostic.details.clone(),
    }
}

fn content_to_canonical(content: &AssistantContent) -> canonical::AssistantContent {
    match content {
        AssistantContent::Text(text) => canonical::AssistantContent::Text {
            text: text.text.clone(),
        },
        AssistantContent::Thinking(thinking) => canonical::AssistantContent::Thinking {
            thinking: thinking.thinking.clone(),
            thinking_signature: thinking.thinking_signature.clone(),
        },
        AssistantContent::ToolCall(call) => canonical::AssistantContent::ToolCall {
            id: call.id.clone(),
            name: call.name.clone(),
            arguments: Value::Object(call.arguments.clone()),
        },
    }
}

fn content_from_canonical(content: &canonical::AssistantContent) -> AssistantContent {
    match content {
        canonical::AssistantContent::Text { text } => {
            AssistantContent::Text(crate::types::TextContent {
                text: text.clone(),
                text_signature: None,
                rest: Map::new(),
            })
        }
        canonical::AssistantContent::Thinking {
            thinking,
            thinking_signature,
        } => AssistantContent::Thinking(crate::types::ThinkingContent {
            thinking: thinking.clone(),
            thinking_signature: thinking_signature.clone(),
            redacted: None,
            rest: Map::new(),
        }),
        canonical::AssistantContent::ToolCall {
            id,
            name,
            arguments,
        } => AssistantContent::ToolCall(ToolCall {
            id: id.clone(),
            name: name.clone(),
            arguments: arguments.as_object().cloned().unwrap_or_default(),
            thought_signature: None,
            rest: Map::new(),
        }),
    }
}

/// Legacy `AssistantMessage` → canonical `AssistantMessage`.
///
/// Provider-specific extras (`redacted`, `thought_signature`, `text_signature`,
/// `rest`) are intentionally not carried over: the canonical event vocabulary
/// only needs the clonable content snapshot.
#[must_use]
pub fn message_to_canonical(message: &AssistantMessage) -> canonical::AssistantMessage {
    canonical::AssistantMessage {
        content: message.content.iter().map(content_to_canonical).collect(),
        api: message.api.clone(),
        provider: message.provider.clone(),
        model: message.model.clone(),
        response_model: message.response_model.clone(),
        response_id: message.response_id.clone(),
        diagnostics: message
            .diagnostics
            .as_ref()
            .map(|items| items.iter().map(diagnostic_to_canonical).collect()),
        usage: usage_to_canonical(&message.usage),
        stop_reason: stop_reason_to_canonical(message.stop_reason),
        stop_reason_raw: message.stop_reason_raw.clone(),
        error_message: message.error_message.clone(),
        timestamp: message.timestamp,
        rest: message.rest.clone(),
    }
}

/// Canonical `AssistantMessage` → legacy `AssistantMessage`.
#[must_use]
pub fn message_from_canonical(message: &canonical::AssistantMessage) -> AssistantMessage {
    AssistantMessage {
        content: message.content.iter().map(content_from_canonical).collect(),
        api: message.api.clone(),
        provider: message.provider.clone(),
        model: message.model.clone(),
        response_model: message.response_model.clone(),
        response_id: message.response_id.clone(),
        diagnostics: message
            .diagnostics
            .as_ref()
            .map(|items| items.iter().map(diagnostic_from_canonical).collect()),
        usage: usage_from_canonical(&message.usage),
        stop_reason: stop_reason_from_canonical(message.stop_reason),
        stop_reason_raw: message.stop_reason_raw.clone(),
        error_message: message.error_message.clone(),
        timestamp: message.timestamp,
        rest: message.rest.clone(),
    }
}

/// Convert one of the legacy twelve event variants to its canonical twin.
#[must_use]
pub fn event_to_canonical(event: &AssistantMessageEvent) -> canonical::AssistantMessageEvent {
    match event {
        AssistantMessageEvent::Start { partial } => canonical::AssistantMessageEvent::Start {
            partial: message_to_canonical(partial),
        },
        AssistantMessageEvent::TextStart {
            content_index,
            partial,
        } => canonical::AssistantMessageEvent::TextStart {
            content_index: *content_index,
            partial: message_to_canonical(partial),
        },
        AssistantMessageEvent::TextDelta {
            content_index,
            delta,
            partial,
        } => canonical::AssistantMessageEvent::TextDelta {
            content_index: *content_index,
            delta: delta.clone(),
            partial: message_to_canonical(partial),
        },
        AssistantMessageEvent::TextEnd {
            content_index,
            content,
            partial,
        } => canonical::AssistantMessageEvent::TextEnd {
            content_index: *content_index,
            content: content.clone(),
            partial: message_to_canonical(partial),
        },
        AssistantMessageEvent::ThinkingStart {
            content_index,
            partial,
        } => canonical::AssistantMessageEvent::ThinkingStart {
            content_index: *content_index,
            partial: message_to_canonical(partial),
        },
        AssistantMessageEvent::ThinkingDelta {
            content_index,
            delta,
            partial,
        } => canonical::AssistantMessageEvent::ThinkingDelta {
            content_index: *content_index,
            delta: delta.clone(),
            partial: message_to_canonical(partial),
        },
        AssistantMessageEvent::ThinkingEnd {
            content_index,
            content,
            partial,
        } => canonical::AssistantMessageEvent::ThinkingEnd {
            content_index: *content_index,
            content: content.clone(),
            partial: message_to_canonical(partial),
        },
        AssistantMessageEvent::ToolcallStart {
            content_index,
            partial,
        } => canonical::AssistantMessageEvent::ToolcallStart {
            content_index: *content_index,
            partial: message_to_canonical(partial),
        },
        AssistantMessageEvent::ToolcallDelta {
            content_index,
            delta,
            partial,
        } => canonical::AssistantMessageEvent::ToolcallDelta {
            content_index: *content_index,
            delta: delta.clone(),
            partial: message_to_canonical(partial),
        },
        AssistantMessageEvent::ToolcallEnd {
            content_index,
            tool_call,
            partial,
        } => canonical::AssistantMessageEvent::ToolcallEnd {
            content_index: *content_index,
            tool_call: canonical::ToolCall {
                id: tool_call.id.clone(),
                name: tool_call.name.clone(),
                arguments: Value::Object(tool_call.arguments.clone()),
                partial_json: None,
            },
            partial: message_to_canonical(partial),
        },
        AssistantMessageEvent::Done { reason, message } => canonical::AssistantMessageEvent::Done {
            reason: match reason {
                DoneStopReason::Stop => canonical::DoneStopReason::Stop,
                DoneStopReason::Length => canonical::DoneStopReason::Length,
                DoneStopReason::ToolUse => canonical::DoneStopReason::ToolUse,
            },
            message: message_to_canonical(message),
        },
        AssistantMessageEvent::Error { reason, error } => canonical::AssistantMessageEvent::Error {
            reason: match reason {
                ErrorStopReason::Aborted => canonical::ErrorStopReason::Aborted,
                ErrorStopReason::Error => canonical::ErrorStopReason::Error,
            },
            error: message_to_canonical(error),
        },
    }
}

/// Convert one canonical event back to its legacy twin.
#[must_use]
pub fn event_from_canonical(event: &canonical::AssistantMessageEvent) -> AssistantMessageEvent {
    match event {
        canonical::AssistantMessageEvent::Start { partial } => AssistantMessageEvent::Start {
            partial: message_from_canonical(partial),
        },
        canonical::AssistantMessageEvent::TextStart {
            content_index,
            partial,
        } => AssistantMessageEvent::TextStart {
            content_index: *content_index,
            partial: message_from_canonical(partial),
        },
        canonical::AssistantMessageEvent::TextDelta {
            content_index,
            delta,
            partial,
        } => AssistantMessageEvent::TextDelta {
            content_index: *content_index,
            delta: delta.clone(),
            partial: message_from_canonical(partial),
        },
        canonical::AssistantMessageEvent::TextEnd {
            content_index,
            content,
            partial,
        } => AssistantMessageEvent::TextEnd {
            content_index: *content_index,
            content: content.clone(),
            partial: message_from_canonical(partial),
        },
        canonical::AssistantMessageEvent::ThinkingStart {
            content_index,
            partial,
        } => AssistantMessageEvent::ThinkingStart {
            content_index: *content_index,
            partial: message_from_canonical(partial),
        },
        canonical::AssistantMessageEvent::ThinkingDelta {
            content_index,
            delta,
            partial,
        } => AssistantMessageEvent::ThinkingDelta {
            content_index: *content_index,
            delta: delta.clone(),
            partial: message_from_canonical(partial),
        },
        canonical::AssistantMessageEvent::ThinkingEnd {
            content_index,
            content,
            partial,
        } => AssistantMessageEvent::ThinkingEnd {
            content_index: *content_index,
            content: content.clone(),
            partial: message_from_canonical(partial),
        },
        canonical::AssistantMessageEvent::ToolcallStart {
            content_index,
            partial,
        } => AssistantMessageEvent::ToolcallStart {
            content_index: *content_index,
            partial: message_from_canonical(partial),
        },
        canonical::AssistantMessageEvent::ToolcallDelta {
            content_index,
            delta,
            partial,
        } => AssistantMessageEvent::ToolcallDelta {
            content_index: *content_index,
            delta: delta.clone(),
            partial: message_from_canonical(partial),
        },
        canonical::AssistantMessageEvent::ToolcallEnd {
            content_index,
            tool_call,
            partial,
        } => AssistantMessageEvent::ToolcallEnd {
            content_index: *content_index,
            tool_call: ToolCall {
                id: tool_call.id.clone(),
                name: tool_call.name.clone(),
                arguments: tool_call.arguments.as_object().cloned().unwrap_or_default(),
                thought_signature: None,
                rest: Map::new(),
            },
            partial: message_from_canonical(partial),
        },
        canonical::AssistantMessageEvent::Done { reason, message } => AssistantMessageEvent::Done {
            reason: match reason {
                canonical::DoneStopReason::Stop => DoneStopReason::Stop,
                canonical::DoneStopReason::Length => DoneStopReason::Length,
                canonical::DoneStopReason::ToolUse => DoneStopReason::ToolUse,
            },
            message: message_from_canonical(message),
        },
        canonical::AssistantMessageEvent::Error { reason, error } => AssistantMessageEvent::Error {
            reason: match reason {
                canonical::ErrorStopReason::Aborted => ErrorStopReason::Aborted,
                canonical::ErrorStopReason::Error => ErrorStopReason::Error,
            },
            error: message_from_canonical(error),
        },
    }
}

/// Lifts a legacy stream into the canonical event stream without touching the
/// legacy producer. Terminal events are forwarded first and close the
/// canonical stream in exactly the same position.
#[must_use]
pub fn upgrade_stream(
    legacy: AssistantMessageEventStream,
) -> canonical::AssistantMessageEventStream {
    let (writer, upgraded) = canonical::create_assistant_message_event_stream();
    tokio::spawn(async move {
        let mut legacy = legacy;
        while let Some(event) = legacy.next_event().await {
            let terminal = matches!(
                event,
                AssistantMessageEvent::Done { .. } | AssistantMessageEvent::Error { .. }
            );
            writer.push(event_to_canonical(&event));
            if terminal {
                break;
            }
        }
        writer.end(None);
    });
    upgraded
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event_stream::AssistantMessageEventExt as _;
    use crate::types::UsageCost;
    use phoenix_provider_contracts::events::AssistantMessageEventExt as _;
    use serde_json::json;

    fn message(usage: Usage) -> AssistantMessage {
        AssistantMessage {
            content: vec![
                AssistantContent::Text(crate::types::TextContent {
                    text: "hello".into(),
                    text_signature: Some("sig".into()),
                    rest: Map::new(),
                }),
                AssistantContent::ToolCall(ToolCall::new(
                    "call-1",
                    "search",
                    json!({"q": "x"}).as_object().cloned().unwrap(),
                )),
            ],
            api: "openai-completions".into(),
            provider: "openai".into(),
            model: "gpt-5".into(),
            response_model: None,
            response_id: Some("resp-1".into()),
            diagnostics: None,
            usage,
            stop_reason: StopReason::Stop,
            stop_reason_raw: None,
            error_message: None,
            timestamp: 42,
            rest: Map::new(),
        }
    }

    #[test]
    fn all_twelve_event_variants_round_trip_through_canonical() {
        let reported = Usage {
            input: 10,
            output: 5,
            cache_read: 2,
            cache_write: 1,
            total_tokens: 18,
            cost: UsageCost::default(),
            usage_reported: true,
        };
        let base = message(reported);
        let tool_call = ToolCall::new(
            "call-1",
            "search",
            json!({"q": "x"}).as_object().cloned().unwrap(),
        );
        let events = [
            AssistantMessageEvent::Start {
                partial: base.clone(),
            },
            AssistantMessageEvent::TextStart {
                content_index: 0,
                partial: base.clone(),
            },
            AssistantMessageEvent::TextDelta {
                content_index: 0,
                delta: "hi".into(),
                partial: base.clone(),
            },
            AssistantMessageEvent::TextEnd {
                content_index: 0,
                content: "hello".into(),
                partial: base.clone(),
            },
            AssistantMessageEvent::ThinkingStart {
                content_index: 1,
                partial: base.clone(),
            },
            AssistantMessageEvent::ThinkingDelta {
                content_index: 1,
                delta: "think".into(),
                partial: base.clone(),
            },
            AssistantMessageEvent::ThinkingEnd {
                content_index: 1,
                content: "thought".into(),
                partial: base.clone(),
            },
            AssistantMessageEvent::ToolcallStart {
                content_index: 2,
                partial: base.clone(),
            },
            AssistantMessageEvent::ToolcallDelta {
                content_index: 2,
                delta: "{".into(),
                partial: base.clone(),
            },
            AssistantMessageEvent::ToolcallEnd {
                content_index: 2,
                tool_call: tool_call.clone(),
                partial: base.clone(),
            },
            AssistantMessageEvent::Done {
                reason: DoneStopReason::ToolUse,
                message: base.clone(),
            },
            AssistantMessageEvent::Error {
                reason: ErrorStopReason::Aborted,
                error: base,
            },
        ];
        assert_eq!(events.len(), 12);
        for event in events {
            let expected_type = event.event_type();
            let canonical = event_to_canonical(&event);
            assert_eq!(canonical.event_type(), expected_type);
            let back = event_from_canonical(&canonical);
            assert_eq!(back.event_type(), expected_type);
            assert_eq!(back.content_index(), event.content_index());
            assert_eq!(
                back.delta().map(str::to_string),
                event.delta().map(str::to_string)
            );
        }
    }

    #[test]
    fn usage_marker_survives_both_directions_including_explicit_zero() {
        let unreported = Usage::zero();
        let canonical = usage_to_canonical(&unreported);
        assert!(!canonical.was_reported());
        assert!(!usage_from_canonical(&canonical).usage_reported);

        let explicit_zero = usage_to_canonical(&Usage {
            cost: UsageCost::default(),
            usage_reported: true,
            ..Usage::zero()
        });
        assert!(explicit_zero.was_reported());
        assert_eq!(explicit_zero.total_tokens, Some(0));
        let back = usage_from_canonical(&explicit_zero);
        assert!(back.was_reported(), "explicit zero stays reported");
        assert_eq!(back.total_tokens, 0);

        let reported = usage_to_canonical(&Usage {
            input: 100,
            output: 20,
            cache_read: 30,
            cache_write: 0,
            total_tokens: 150,
            cost: UsageCost::default(),
            usage_reported: true,
        });
        assert_eq!(reported.input_tokens, Some(100));
        assert_eq!(reported.reported_total(), Some(150));
        let back = usage_from_canonical(&reported);
        assert!(back.was_reported());
        assert_eq!(back.input, 100);
        assert_eq!(back.total_tokens, 150);
    }

    #[tokio::test]
    async fn upgraded_stream_preserves_event_order_and_terminal_result() {
        let (writer, legacy) = crate::event_stream::create_assistant_message_event_stream();
        let base = message(Usage::zero());
        writer.push(AssistantMessageEvent::Start {
            partial: base.clone(),
        });
        writer.push(AssistantMessageEvent::Done {
            reason: DoneStopReason::Stop,
            message: base.clone(),
        });
        let mut upgraded = upgrade_stream(legacy);
        let mut types = Vec::new();
        while let Some(event) = upgraded.next_event().await {
            types.push(event.event_type().to_string());
        }
        assert_eq!(types, vec!["start", "done"]);
        let result = upgraded.result().await;
        assert_eq!(result.model, "gpt-5");
    }
}
