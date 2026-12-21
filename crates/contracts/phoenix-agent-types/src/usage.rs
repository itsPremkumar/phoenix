use serde_json::Value;

/// Lossless `usize` -> `u64` conversion for character counts; saturates only on
/// a target where `usize` is wider than 64 bits.
fn char_count_u64(count: usize) -> u64 {
    u64::try_from(count).unwrap_or(u64::MAX)
}

pub fn calculate_context_tokens(usage: &Value) -> u64 {
    usage
        .get("totalTokens")
        .and_then(Value::as_u64)
        .filter(|total| *total > 0)
        .unwrap_or_else(|| {
            usage
                .get("input")
                .and_then(Value::as_u64)
                .unwrap_or_default()
                + usage
                    .get("output")
                    .and_then(Value::as_u64)
                    .unwrap_or_default()
                + usage
                    .get("cacheRead")
                    .and_then(Value::as_u64)
                    .unwrap_or_default()
                + usage
                    .get("cacheWrite")
                    .and_then(Value::as_u64)
                    .unwrap_or_default()
        })
}

pub fn valid_assistant_usage(message: &Value) -> Option<Value> {
    if message.get("role").and_then(Value::as_str) != Some("assistant") {
        return None;
    }
    if let Some("aborted" | "error") = message.get("stopReason").and_then(Value::as_str) {
        return None;
    }
    message
        .get("usage")
        .cloned()
        .filter(|usage| !usage.is_null())
}

pub fn estimate_tokens(message: &Value) -> u64 {
    let role = message
        .get("role")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let mut chars = 0u64;
    match message.get("content") {
        Some(Value::String(text)) if role == "user" || role == "custom" || role == "toolResult" => {
            chars += char_count_u64(text.chars().count());
        }
        Some(Value::Array(blocks)) => {
            for block in blocks {
                match block.get("type").and_then(Value::as_str) {
                    Some("text") => {
                        chars += block
                            .get("text")
                            .and_then(Value::as_str)
                            .map_or_else(u64::default, |text| char_count_u64(text.chars().count()));
                    }
                    Some("thinking") => {
                        chars += block
                            .get("thinking")
                            .and_then(Value::as_str)
                            .map_or_else(u64::default, |text| char_count_u64(text.chars().count()));
                    }
                    Some("toolCall") => {
                        chars += block
                            .get("name")
                            .and_then(Value::as_str)
                            .map_or_else(u64::default, |name| char_count_u64(name.chars().count()));
                        if let Some(arguments) = block.get("arguments") {
                            chars += serde_json::to_string(arguments).map_or_else(
                                |_error| u64::default(),
                                |text| char_count_u64(text.chars().count()),
                            );
                        }
                    }
                    Some("image") => {
                        chars += 4800;
                    }
                    _ => {}
                }
            }
        }
        _ => {}
    }
    chars.div_ceil(4)
}

pub const CHARS_PER_TOKEN: u64 = 4;

#[must_use]
pub fn estimate_tokens_ceil(text: &str) -> u64 {
    char_count_u64(text.chars().count()).div_ceil(CHARS_PER_TOKEN)
}

#[must_use]
pub fn estimate_tokens_from_chars(chars: usize) -> usize {
    // Ceiling, matching estimate_tokens_ceil: floor division dropped the
    // 1-3 char remainder per string (logic audit L5).
    // `CHARS_PER_TOKEN` is 4, so the conversion never falls back.
    chars.div_ceil(usize::try_from(CHARS_PER_TOKEN).unwrap_or(1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn total_tokens_wins_when_positive() {
        assert_eq!(
            calculate_context_tokens(&json!({ "totalTokens": 42, "input": 100 })),
            42
        );
        assert_eq!(
            calculate_context_tokens(
                &json!({ "totalTokens": 0, "input": 10, "output": 20, "cacheRead": 5, "cacheWrite": 7 })
            ),
            42
        );
    }

    #[test]
    fn assistant_usage_skips_aborted_and_error_stops() {
        assert_eq!(
            valid_assistant_usage(&json!({ "role": "user", "usage": { "input": 1 } })),
            None
        );
        assert_eq!(
            valid_assistant_usage(
                &json!({ "role": "assistant", "stopReason": "aborted", "usage": { "input": 1 } })
            ),
            None
        );
        assert_eq!(
            valid_assistant_usage(
                &json!({ "role": "assistant", "stopReason": "error", "usage": { "input": 1 } })
            ),
            None
        );
        let usage = valid_assistant_usage(&json!({ "role": "assistant", "usage": { "input": 3 } }));
        assert_eq!(usage, Some(json!({ "input": 3 })));
    }

    #[test]
    fn estimate_counts_text_thinking_and_tool_calls_by_chars() {
        assert_eq!(
            estimate_tokens(&json!({ "role": "user", "content": "12345678" })),
            2
        );
        let message = json!({
            "role": "assistant",
            "content": [
                { "type": "text", "text": "abcd" },
                { "type": "thinking", "thinking": "efgh" },
                { "type": "toolCall", "name": "ipython", "arguments": { "code": "x = 1" } },
                { "type": "image" },
            ],
        });
        let expected = (4_u64 + 4 + 7  + 17  + 4800).div_ceil(4);
        assert_eq!(estimate_tokens(&message), expected);
        assert_eq!(
            estimate_tokens(&json!({ "role": "assistant", "content": "12345678" })),
            0
        );
        assert_eq!(
            estimate_tokens(&json!({ "role": "toolResult", "content": "12345678" })),
            2
        );
    }
}
