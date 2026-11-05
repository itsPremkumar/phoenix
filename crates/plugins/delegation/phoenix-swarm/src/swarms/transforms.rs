//! Message transforms (`swarms/structs/transforms.py` port): middle-out context
//! compression applied per agent loop when a target token budget is exceeded.

use serde::{Deserialize, Serialize};

use crate::swarms::types::{estimate_tokens, ChatTurn, TurnRole};

/// Transform configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TransformConfig {
    pub enabled: bool,
    /// Only `middle-out` is supported (parity with the default).
    pub method: String,
    /// Token budget; when `None` the agent's context window is used.
    pub max_tokens: Option<u64>,
    /// Keep the N most recent messages untouched.
    pub preserve_recent: usize,
    /// Keep leading system messages untouched.
    pub preserve_system: bool,
}

impl Default for TransformConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            method: "middle-out".to_owned(),
            max_tokens: None,
            preserve_recent: 2,
            preserve_system: true,
        }
    }
}

/// Result of applying transforms.
#[derive(Debug, Clone)]
pub struct TransformResult {
    pub messages: Vec<ChatTurn>,
    pub original_tokens: u64,
    pub transformed_tokens: u64,
    pub was_compressed: bool,
}

/// Middle-out compression: keep system messages and the `preserve_recent` newest
/// turns, truncate the middle until the budget fits.
pub fn transform_messages(messages: Vec<ChatTurn>, config: &TransformConfig) -> TransformResult {
    let original_tokens: u64 = messages.iter().map(|m| estimate_tokens(&m.content)).sum();
    let Some(budget) = config.max_tokens.filter(|_| config.enabled) else {
        return TransformResult {
            messages,
            original_tokens,
            transformed_tokens: original_tokens,
            was_compressed: false,
        };
    };
    if original_tokens <= budget {
        return TransformResult {
            messages,
            original_tokens,
            transformed_tokens: original_tokens,
            was_compressed: false,
        };
    }
    let total = messages.len();
    let protected_head = if config.preserve_system {
        messages
            .iter()
            .take_while(|m| m.role == TurnRole::System)
            .count()
    } else {
        0
    };
    let protected_tail = config
        .preserve_recent
        .min(total.saturating_sub(protected_head));
    let head: Vec<ChatTurn> = messages[..protected_head].to_vec();
    let tail_start = total.saturating_sub(protected_tail);
    let tail: Vec<ChatTurn> = messages[tail_start..].to_vec();
    let middle: Vec<ChatTurn> = messages[protected_head..tail_start].to_vec();

    // Drop middle messages from the center outward until it fits.
    let mut middle = middle;
    while !middle.is_empty() {
        let current: u64 = head
            .iter()
            .chain(middle.iter())
            .chain(tail.iter())
            .map(|m| estimate_tokens(&m.content))
            .sum();
        if current <= budget {
            break;
        }
        let drop_index = middle.len() / 2;
        middle.remove(drop_index);
    }
    // If still over budget, hard-truncate remaining middle contents.
    for index in 0..middle.len() {
        let current: u64 = head
            .iter()
            .chain(middle.iter())
            .chain(tail.iter())
            .map(|m| estimate_tokens(&m.content))
            .sum();
        if current <= budget {
            break;
        }
        let excess = current - budget;
        let chars_to_remove = (excess * 4).min(middle[index].content.len() as u64) as usize;
        if chars_to_remove > 0 {
            middle[index].content = middle[index].content[chars_to_remove..].to_owned();
        }
    }
    let mut result = head;
    result.extend(middle);
    result.extend(tail);
    let transformed_tokens: u64 = result.iter().map(|m| estimate_tokens(&m.content)).sum();
    TransformResult {
        messages: result,
        original_tokens,
        transformed_tokens,
        was_compressed: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn middle_out_compresses_center_only() {
        let mut messages = vec![ChatTurn::system("system prompt")];
        for i in 0..20 {
            messages.push(ChatTurn::user(format!(
                "message {i} with a fair amount of padding text to fill tokens"
            )));
            messages.push(ChatTurn::assistant(format!(
                "reply {i} also padded out to consume estimated tokens in the window"
            )));
        }
        let config = TransformConfig {
            enabled: true,
            max_tokens: Some(200),
            ..Default::default()
        };
        let result = transform_messages(messages, &config);
        assert!(result.was_compressed);
        assert!(result.transformed_tokens < result.original_tokens);
        assert_eq!(result.messages.first().unwrap().content, "system prompt");
        let last = result.messages.last().unwrap();
        assert!(last.content.starts_with("reply 19"));
    }
}
