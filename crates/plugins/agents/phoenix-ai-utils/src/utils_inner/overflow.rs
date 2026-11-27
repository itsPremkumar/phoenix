use regex::Regex;
use std::sync::OnceLock;

use crate::types::{AssistantContent, AssistantMessage, StopReason};

fn overflow_patterns() -> &'static Vec<Regex> {
    static PATTERNS: OnceLock<Vec<Regex>> = OnceLock::new();
    PATTERNS.get_or_init(|| {
        [
            r"prompt is too long",
            r"request_too_large",
            r"input is too long for requested model",
            r"exceeds the context window",
            r"(?i)input token count.*exceeds the maximum",
            r"(?i)maximum prompt length is \d+",
            r"(?i)reduce the length of the messages",
            r"(?i)maximum context length is \d+ tokens",
            r"(?i)exceeds the model's maximum context length",
            r"(?i)exceeds the limit of \d+",
            r"(?i)exceeds the available context size",
            r"(?i)greater than the context length",
            r"(?i)context window exceeds limit",
            r"(?i)exceeded model token limit",
            r"(?i)too large for model with \d+ maximum context length",
            r"(?i)model_context_window_exceeded",
            r"(?i)combined input and output tokens",
            r"(?i)accepts at most \d+ combined",
            r"(?i)reduce the input length or requested output length",
            r"(?i)prompt too long; exceeded (?:max )?context length",
            r"(?i)context[_ ]length[_ ]exceeded",
            r"(?i)too many tokens",
            r"(?i)token limit exceeded",
            r"(?i)^4(?:00|13)\s*(?:status code)?\s*\(no body\)",
        ]
        .iter()
        .map(|pattern| Regex::new(pattern).expect("static regex"))
        .collect()
    })
}

fn non_overflow_patterns() -> &'static Vec<Regex> {
    static PATTERNS: OnceLock<Vec<Regex>> = OnceLock::new();
    PATTERNS.get_or_init(|| {
        [
            r"(?i)^(Throttling error|Service unavailable):",
            r"(?i)rate limit",
            r"(?i)too many requests",
        ]
        .iter()
        .map(|pattern| Regex::new(pattern).expect("static regex"))
        .collect()
    })
}

#[must_use]
pub fn is_context_overflow(message: &AssistantMessage, context_window: Option<u64>) -> bool {
    if message.stop_reason == StopReason::Error {
        if let Some(error_message) = &message.error_message {
            let is_non_overflow = non_overflow_patterns()
                .iter()
                .any(|p| p.is_match(error_message));
            if !is_non_overflow
                && overflow_patterns()
                    .iter()
                    .any(|p| p.is_match(error_message))
            {
                return true;
            }
        }
    }

    // Token counters are only evidence when a provider actually reported
    // them. A synthesized `Usage::zero()` must not be read as a measured
    // zero-token request (the "provider did not report usage" case).
    if let Some(context_window) = context_window.filter(|_| message.usage.was_reported()) {
        if message.stop_reason == StopReason::Stop {
            let input_tokens = message.usage.input + message.usage.cache_read;
            if input_tokens > context_window {
                return true;
            }
        }

        if message.stop_reason == StopReason::Length && message.usage.output == 0 {
            let input_tokens = message.usage.input + message.usage.cache_read;
            #[allow(clippy::cast_precision_loss)]
            if (input_tokens as f64) >= context_window as f64 * 0.99 {
                return true;
            }
        }
    }

    false
}

#[must_use]
pub fn error_message_has_overflow(error_message: &str) -> bool {
    let is_non_overflow = non_overflow_patterns()
        .iter()
        .any(|p| p.is_match(error_message));
    !is_non_overflow
        && overflow_patterns()
            .iter()
            .any(|p| p.is_match(error_message))
}

#[allow(dead_code)]
fn content_text(message: &AssistantMessage) -> String {
    message
        .content
        .iter()
        .map(|block| match block {
            AssistantContent::Text(text) => text.text.clone(),
            _ => String::new(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Usage;
    use serde_json::Map;

    fn message(
        stop_reason: StopReason,
        error_message: Option<&str>,
        usage: Usage,
    ) -> AssistantMessage {
        AssistantMessage {
            content: Vec::new(),
            api: "openai-completions".into(),
            provider: "test".into(),
            model: "m".into(),
            response_model: None,
            response_id: None,
            diagnostics: None,
            usage,
            stop_reason,
            stop_reason_raw: None,
            error_message: error_message.map(std::string::ToString::to_string),
            timestamp: 0,
            rest: Map::default(),
        }
    }

    fn usage(input: u64, output: u64, cache_read: u64) -> Usage {
        Usage {
            input,
            output,
            cache_read,
            total_tokens: input + output + cache_read,
            ..Usage::default()
        }
        // These fixtures simulate a provider that did report its counters.
        .reported()
    }

    fn unreported_usage(input: u64, output: u64, cache_read: u64) -> Usage {
        Usage {
            input,
            output,
            cache_read,
            total_tokens: input + output + cache_read,
            ..Usage::default()
        }
    }

    #[test]
    fn detects_error_overflow() {
        let m = message(
            StopReason::Error,
            Some("prompt is too long: 213462 tokens > 200000 maximum"),
            usage(0, 0, 0),
        );
        assert!(is_context_overflow(&m, None));
    }

    #[test]
    fn excludes_rate_limit_noise() {
        let m = message(
            StopReason::Error,
            Some("Throttling error: Too many tokens, please wait before trying again."),
            usage(0, 0, 0),
        );
        assert!(!is_context_overflow(&m, None));
    }

    #[test]
    fn detects_silent_overflow() {
        let m = message(StopReason::Stop, None, usage(100_001, 10, 0));
        assert!(is_context_overflow(&m, Some(100_000)));
    }

    #[test]
    fn detects_length_stop_overflow() {
        let m = message(StopReason::Length, None, usage(99_500, 0, 0));
        assert!(is_context_overflow(&m, Some(100_000)));
    }

    #[test]
    fn detects_combined_input_output_limit_overflow() {
        let m = message(
            StopReason::Error,
            Some(
                "Error: 400 This model configuration accepts at most 1048576 combined input and output tokens. However, your request has 1017457 input tokens and asks for 32000 output tokens (1049457 tokens total). Please reduce the input length or requested output length and try again.",
            ),
            usage(1_017_457, 0, 0),
        );
        assert!(is_context_overflow(&m, Some(1_048_576)));
        assert!(error_message_has_overflow(
            m.error_message.as_deref().unwrap()
        ));
    }

    #[test]
    fn combined_limit_remedy_text_alone_classifies() {
        let m = message(
            StopReason::Error,
            Some("400: Please reduce the input length or requested output length and try again."),
            usage(0, 0, 0),
        );
        assert!(is_context_overflow(&m, None));
    }

    #[test]
    fn normal_success_is_not_overflow() {
        let m = message(StopReason::Stop, None, usage(100, 10, 0));
        assert!(!is_context_overflow(&m, Some(100_000)));
    }

    #[test]
    fn unreported_counters_are_not_evidence_of_overflow() {
        // Even if counters happen to be populated, an unreported Usage is not
        // a provider observation and must not drive the token heuristics.
        let m = message(StopReason::Stop, None, unreported_usage(100_001, 10, 0));
        assert!(!is_context_overflow(&m, Some(100_000)));

        let m = message(StopReason::Length, None, unreported_usage(99_500, 0, 0));
        assert!(!is_context_overflow(&m, Some(100_000)));
    }

    #[test]
    fn an_unreported_zero_usage_is_not_a_measurement() {
        let m = message(StopReason::Length, None, Usage::zero());
        assert!(!m.usage.was_reported());
        assert!(!is_context_overflow(&m, Some(1)));
    }

    #[test]
    fn error_text_still_detects_overflow_without_reported_usage() {
        let m = message(
            StopReason::Error,
            Some("prompt is too long: 213462 tokens > 200000 maximum"),
            Usage::zero(),
        );
        assert!(is_context_overflow(&m, None));
    }
}
