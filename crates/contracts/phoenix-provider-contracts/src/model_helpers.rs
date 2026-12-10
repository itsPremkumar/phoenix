//! Small format-detection helpers moved here to break the formats<->contracts cycle.
use regex::Regex;
use std::sync::OnceLock;

pub fn extract_reasoning_effort(model_name: &str) -> (String, Option<String>) {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();

    if !is_openai_responses_model(model_name) {
        return (model_name.to_string(), None);
    }

    // The pattern is a compile-time constant; a rejection can only mean a
    // broken build of this crate, so degrade to "no effort suffix" instead of
    // panicking.
    let Some(re) = RE
        .get_or_init(|| {
            Regex::new(r"(?i)^(?P<base>.+)-(?P<effort>none|low|medium|high|xhigh)$").ok()
        })
        .as_ref()
    else {
        return (model_name.to_string(), None);
    };

    if let Some(captures) = re.captures(model_name) {
        let base = captures["base"].to_string();
        let effort = captures["effort"].to_ascii_lowercase();
        return (base, Some(effort));
    }

    (model_name.to_string(), None)
}

pub fn is_openai_responses_model(model_name: &str) -> bool {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    // See `extract_reasoning_effort`: the pattern is constant and valid, and a
    // failure degrades to the conservative "not a responses model" answer.
    RE.get_or_init(|| {
        Regex::new(r"(?i)(?:^|[-/])(?:o\d+(?:$|-)|gpt-(?:5|6)(?:$|[-.]))").ok()
    })
    .as_ref()
    .is_some_and(|re| re.is_match(model_name))
}

#[must_use]
pub fn is_xai_reasoning_model(model_name: &str) -> bool {
    let model_name = model_name.to_ascii_lowercase();

    if model_name.contains("non-reasoning") || model_name.contains("non_reasoning") {
        return false;
    }

    supports_xai_reasoning_effort(&model_name)
        || model_name.starts_with("grok-4.20")
        || model_name.starts_with("grok-4-0709")
        || model_name.starts_with("grok-4-fast-reasoning")
        || model_name.starts_with("grok-4-1-fast-reasoning")
}

#[must_use]
pub fn supports_xai_reasoning_effort(model_name: &str) -> bool {
    let model_name = model_name.to_ascii_lowercase();

    model_name.starts_with("grok-4.5")
        || model_name.starts_with("grok-4.3")
        || model_name.starts_with("grok-3-mini")
}

#[must_use]
pub fn is_thinking_signature_error(message: &str) -> bool {
    let lower = message.to_lowercase();
    lower.contains("thinking")
        && (lower.contains("signature")
            || lower.contains("cannot be modified")
            || lower.contains("block_binding"))
}
