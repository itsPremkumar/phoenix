pub const MAX_ACK_LENGTH: usize = 200;

const ACKNOWLEDGEMENTS: &[&str] = &[
    "on it",
    "got it",
    "sure",
    "okay",
    "ok",
    "will do",
    "working on it",
    "i am on it",
    "i'm on it",
    "give me a moment",
    "give me a second",
    "one moment",
    "just a moment",
    "a moment",
    "pulling everything together",
    "putting it together",
    "let me check",
    "let me look",
    "let me see",
    "i'll check",
    "i will check",
    "i'll look into it",
    "i will look into it",
    "let me think",
    "i'll think about it",
    "one moment while i",
    "hang on",
    "stand by",
    "working on that",
    "processing that",
    "running that now",
    "starting now",
    "in progress",
];

pub fn is_interim_acknowledgement(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.chars().count() > MAX_ACK_LENGTH {
        return false;
    }
    if trimmed.contains(':') || trimmed.contains('\n') {
        return false;
    }
    let normalized = normalize(trimmed);
    if normalized.is_empty() {
        return false;
    }
    normalized_acknowledgements()
        .iter()
        .any(|acknowledgement| normalized == *acknowledgement)
}

fn normalized_acknowledgements() -> &'static [String] {
    static NORMALIZED: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    NORMALIZED.get_or_init(|| {
        ACKNOWLEDGEMENTS
            .iter()
            .map(|acknowledgement| normalize(acknowledgement))
            .collect()
    })
}

fn normalize(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for character in text.chars() {
        if character.is_alphanumeric() || character.is_whitespace() {
            out.push(character.to_ascii_lowercase());
        }
    }
    let mut collapsed = String::with_capacity(out.len());
    let mut previous_space = false;
    for character in out.chars() {
        if character.is_whitespace() {
            if !previous_space {
                collapsed.push(' ');
            }
            previous_space = true;
            continue;
        }
        previous_space = false;
        collapsed.push(character);
    }
    let collapsed = collapsed.trim();
    for prefix in ["sure ", "okay ", "ok ", "alright ", "right ", "well "] {
        if let Some(rest) = collapsed.strip_prefix(prefix) {
            return rest.trim().to_string();
        }
    }
    for suffix in [" please", " thanks", " thank you"] {
        if let Some(rest) = collapsed.strip_suffix(suffix) {
            return rest.trim().to_string();
        }
    }
    collapsed.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_acknowledgement_is_recognized() {
        for text in [
            "on it",
            "On it.",
            "Sure — on it!",
            "Okay, got it.",
            "Give me a moment.",
            "pulling everything together",
            "Let me check.",
            "I'll look into it.",
        ] {
            assert!(
                is_interim_acknowledgement(text),
                "{text:?} was not recognised"
            );
        }
    }

    #[test]
    fn a_reply_with_a_result_is_not_an_acknowledgement() {
        for text in [
            "The build failed on the migration.",
            "On it — the answer is 42.",
            "Here is the summary: three files changed.",
            "on it, and I will finish the migration next.",
            "Done: the tests pass.",
        ] {
            assert!(
                !is_interim_acknowledgement(text),
                "{text:?} was wrongly recognised"
            );
        }
    }

    #[test]
    fn a_long_reply_is_never_an_acknowledgement() {
        let long = "on it. ".repeat(100);
        assert!(!is_interim_acknowledgement(&long));
    }

    #[test]
    fn an_empty_reply_is_not_an_acknowledgement() {
        assert!(!is_interim_acknowledgement(""));
        assert!(!is_interim_acknowledgement("   "));
    }
}
