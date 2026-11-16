const MIN_COMPLETE_CHARS: usize = 200;

pub fn text_looks_complete(text: &str) -> bool {
    let trimmed = text.trim_end();
    if trimmed.chars().count() < MIN_COMPLETE_CHARS {
        return false;
    }
    if has_unmatched_code_fence(trimmed) {
        return false;
    }
    let Some(last) = trimmed.chars().next_back() else {
        return false;
    };
    if matches!(
        last,
        '.' | '!' | '?' | '"' | '\'' | ')' | ']' | '}' | '`' | '*' | '_' | '\u{2026}'
    ) {
        return true;
    }
    if matches!(last, ':' | ',' | ';' | '-' | '(' | '[' | '{') {
        return false;
    }
    true
}

fn has_unmatched_code_fence(text: &str) -> bool {
    let fences = text.matches("```").count();
    fences.is_multiple_of(2).not()
}

use std::ops::Not;
