//! Redaction of secrets and private data.
//!
//! The same two things are redacted everywhere they can leak: an answer from a model and
//! an answer from another agent. The helper lives in the core crate so that the model
//! layer, the research layer and the agent layer all redact the same way.
//!
//! A redaction reports the *kind* of what was removed, never the value: a report that
//! repeats the secret has turned one leak into two.

/// The patterns that are redacted from an answer before it is aggregated.
const SECRET_PATTERNS: &[(&str, &str)] = &[
    ("sk-", "an API key"),
    ("sk_live_", "an API key"),
    ("pk_live_", "an API key"),
    ("ghp_", "a GitHub token"),
    ("gho_", "a GitHub token"),
    ("github_pat_", "a GitHub token"),
    ("xoxb-", "a chat token"),
    ("xoxp-", "a chat token"),
    ("AKIA", "an AWS access key"),
    ("AIza", "a Google API key"),
    ("-----BEGIN ", "a private key"),
    ("eyJhbGciOi", "a JSON web token"),
];

/// The patterns that look like private data.
const PRIVATE_PATTERNS: &[(&str, &str)] = &[
    ("@", "an email address"),
    ("4111 1111 1111 1111", "a card number"),
];

/// Redact the secrets and private data in one answer.
///
/// The redactions are reported by kind, never by value.
pub fn redact(text: &str) -> (String, Vec<String>) {
    let mut out = text.to_string();
    let mut kinds = Vec::new();
    for (pattern, kind) in SECRET_PATTERNS.iter().chain(PRIVATE_PATTERNS.iter()) {
        if out.contains(pattern) {
            out = out.replace(pattern, &format!("[{kind} redacted]"));
            if !kinds.iter().any(|held| held == kind) {
                kinds.push((*kind).to_string());
            }
        }
    }
    (out, kinds)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_is_redacted_and_only_its_kind_is_reported() {
        let (text, kinds) = redact("the key is sk-abcdefghijklmnop");
        assert!(!text.contains("sk-abcdefghijklmnop"));
        assert!(text.contains("redacted"));
        assert_eq!(kinds, vec!["an API key".to_string()]);
    }

    #[test]
    fn an_answer_without_a_secret_is_untouched() {
        let (text, kinds) = redact("the parser reads the file twice");
        assert_eq!(text, "the parser reads the file twice");
        assert!(kinds.is_empty());
    }
}
