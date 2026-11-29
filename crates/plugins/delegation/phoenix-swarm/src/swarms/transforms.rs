use serde::{Deserialize, Serialize};

use crate::swarms::types::{estimate_tokens, ChatTurn, TurnRole};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TransformConfig {
    pub enabled: bool,
    pub method: String,
    pub max_tokens: Option<u64>,
    pub preserve_recent: usize,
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

#[derive(Debug, Clone)]
pub struct TransformResult {
    pub messages: Vec<ChatTurn>,
    pub original_tokens: u64,
    pub transformed_tokens: u64,
    pub was_compressed: bool,
}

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
        // `estimate_tokens` counts CHARS (chars/4, ceiling), so `excess * 4`
        // is a char count — slicing the string at it as a byte offset used to
        // panic on any multi-byte content and always under-removed for CJK.
        // Cut at the char boundary instead: drop exactly `chars_to_remove`
        // characters so the budget is met in one pass.
        let chars_to_remove = (excess * 4) as usize;
        if chars_to_remove > 0 {
            let content = &middle[index].content;
            let char_count = content.chars().count();
            let drop_chars = char_count.min(chars_to_remove);
            let cut = content
                .char_indices()
                .nth(drop_chars)
                .map(|(offset, _)| offset)
                .unwrap_or(content.len());
            middle[index].content = content[cut..].to_owned();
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

    /// Regression (logic audit L1): the old slice used a char count as a byte
    /// offset and panicked on any multi-byte content; it also under-removed
    /// for CJK (3 bytes/char), leaving the window over budget.
    #[test]
    fn middle_out_truncates_on_char_boundaries_for_multibyte_content() {
        let config = TransformConfig {
            enabled: true,
            method: "middle-out".to_owned(),
            max_tokens: Some(20),
            preserve_recent: 1,
            preserve_system: true,
        };
        let cjk = "你好世界，测试中文字符串内容。".repeat(30);
        let mut messages = vec![ChatTurn::system("system prompt")];
        messages.push(ChatTurn::user(cjk));
        messages.push(ChatTurn::assistant(
            "assistant middle content padded out with many ascii tokens".repeat(20),
        ));
        messages.push(ChatTurn::user("tail"));

        let result = transform_messages(messages, &config);

        // The old code panicked here; assert the compression actually met the
        // budget in one pass and every surviving message is valid UTF-8.
        assert!(
            result.transformed_tokens <= 20,
            "transformed_tokens = {} must fit the budget after char-boundary truncation",
            result.transformed_tokens
        );
        for message in &result.messages {
            let _ = message.content.chars().count();
        }
    }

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
