//! Redaction of credentials and sensitive payloads.
//!
//! Redaction is applied at the boundary where data leaves the process (logs, events, API
//! responses, audit rows). Two mechanisms are combined:
//!
//! 1. **Known secrets** — every configured credential is registered, so an exact-value match is
//!    replaced even when it appears in an unexpected place.
//! 2. **Shape heuristics** — common token formats and `key = value` pairs, for secrets Phoenix
//!    was never configured with (for example a token pasted into a prompt).

use regex::Regex;
use serde_json::Value;

/// Placeholder used in place of redacted material.
pub const REDACTED: &str = "[REDACTED]";

/// A reusable redactor. Cheap to clone-by-reference; build once per process.
#[derive(Clone)]
pub struct Redactor {
    secrets: Vec<String>,
    patterns: Vec<Regex>,
}

impl Default for Redactor {
    fn default() -> Self {
        Self::new()
    }
}

impl Redactor {
    pub fn new() -> Self {
        let raw_patterns = [
            // OpenAI / Anthropic / generic provider keys.
            r"(?i)\bsk-[a-z0-9_\-]{12,}\b",
            r"(?i)\bsk-ant-[a-z0-9_\-]{12,}\b",
            // GitHub.
            r"\bgh[pousr]_[A-Za-z0-9]{16,}\b",
            r"\bgithub_pat_[A-Za-z0-9_]{20,}\b",
            // Slack.
            r"\bxox[baprs]-[A-Za-z0-9\-]{10,}\b",
            // AWS access key id.
            r"\bAKIA[0-9A-Z]{16}\b",
            // Google API key.
            r"\bAIza[0-9A-Za-z_\-]{30,}\b",
            // Generic bearer tokens.
            r"(?i)\bBearer\s+[A-Za-z0-9\-._~+/]{10,}=*",
            // key = value / key: value for credential-ish names.
            r#"(?i)\b(api[_-]?key|access[_-]?token|auth[_-]?token|secret[_-]?key|client[_-]?secret|password|passwd)\b\s*[:=]\s*["']?([^\s"',;}]{6,})"#,
            // PEM private key bodies.
            r"-----BEGIN [A-Z ]*PRIVATE KEY-----",
        ];
        let patterns = raw_patterns
            .iter()
            .filter_map(|p| Regex::new(p).ok())
            .collect();
        Self {
            secrets: Vec::new(),
            patterns,
        }
    }

    /// Register an exact secret value for literal replacement.
    pub fn register_secret(&mut self, secret: &str) {
        let trimmed = secret.trim();
        // Ignore trivially short values: replacing every "a" would corrupt the text.
        if trimmed.len() >= 6 && !self.secrets.iter().any(|s| s == trimmed) {
            self.secrets.push(trimmed.to_string());
            // Longest-first so a secret containing another secret is fully masked.
            self.secrets.sort_by_key(|s| std::cmp::Reverse(s.len()));
        }
    }

    pub fn with_secrets(mut self, secrets: &[&str]) -> Self {
        for secret in secrets {
            self.register_secret(secret);
        }
        self
    }

    /// Redact a string.
    pub fn redact(&self, input: &str) -> String {
        if input.is_empty() {
            return String::new();
        }
        let mut output = input.to_string();
        for secret in &self.secrets {
            if output.contains(secret.as_str()) {
                output = output.replace(secret.as_str(), REDACTED);
            }
        }
        for pattern in &self.patterns {
            if pattern.as_str().contains("BEGIN") {
                // Collapse the whole PEM body, not just the header line.
                output = self.redact_pem(&output);
                continue;
            }
            output = pattern.replace_all(&output, REDACTED).to_string();
        }
        output
    }

    fn redact_pem(&self, input: &str) -> String {
        let begin = match input.find("-----BEGIN") {
            Some(idx) => idx,
            None => return input.to_string(),
        };
        // No END marker: redact from the header to the end of the text.
        let end_marker = match input[begin..].find("-----END") {
            Some(rel) => begin + rel,
            None => return format!("{}{}", &input[..begin], REDACTED),
        };
        // Skip the leading "-----" of the END line, then find its closing "-----".
        let closing = input[end_marker + 5..]
            .find("-----")
            .map(|offset| end_marker + 5 + offset + 5)
            .unwrap_or(input.len());
        format!("{}{}{}", &input[..begin], REDACTED, &input[closing..])
    }

    /// Recursively redact all string values in a JSON document.
    pub fn redact_json(&self, value: &Value) -> Value {
        match value {
            Value::String(s) => Value::String(self.redact(s)),
            Value::Array(items) => {
                Value::Array(items.iter().map(|v| self.redact_json(v)).collect())
            }
            Value::Object(map) => {
                let mut out = serde_json::Map::with_capacity(map.len());
                for (k, v) in map {
                    if is_sensitive_key(k) {
                        out.insert(k.clone(), Value::String(REDACTED.to_string()));
                    } else {
                        out.insert(k.clone(), self.redact_json(v));
                    }
                }
                Value::Object(out)
            }
            other => other.clone(),
        }
    }
}

fn is_sensitive_key(key: &str) -> bool {
    let k = key.to_ascii_lowercase().replace(['-', ' '], "_");
    matches!(
        k.as_str(),
        "api_key"
            | "apikey"
            | "authorization"
            | "access_token"
            | "refresh_token"
            | "auth_token"
            | "client_secret"
            | "password"
            | "passwd"
            | "secret"
            | "secret_key"
            | "private_key"
            | "cookie"
            | "set_cookie"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registered_secrets_are_removed_verbatim() {
        let redactor = Redactor::new().with_secrets(&["super-secret-token-value"]);
        let out = redactor.redact("header is super-secret-token-value, done");
        assert!(!out.contains("super-secret-token-value"));
        assert!(out.contains(REDACTED));
    }

    #[test]
    fn openai_style_keys_are_masked() {
        let redactor = Redactor::new();
        let out = redactor.redact("key sk-abcdefghijklmnopqrstuvwxyz123456");
        assert!(!out.contains("abcdefghijklmnop"));
    }

    #[test]
    fn bearer_tokens_are_masked() {
        let redactor = Redactor::new();
        let out = redactor.redact("Authorization: Bearer abcdefghijklmnopqrstuvwxyz");
        assert!(!out.contains("abcdefghijklmnopqrstuvwxyz"));
    }

    #[test]
    fn key_value_pairs_are_masked() {
        let redactor = Redactor::new();
        let out = redactor.redact("api_key = \"abcd1234efgh5678\"");
        assert!(!out.contains("abcd1234efgh5678"));
    }

    #[test]
    fn json_object_keys_are_masked() {
        let redactor = Redactor::new();
        let value = serde_json::json!({
            "api_key": "anything",
            "nested": { "password": "hunter2", "safe": "visible" }
        });
        let out = redactor.redact_json(&value);
        assert_eq!(out["api_key"], REDACTED);
        assert_eq!(out["nested"]["password"], REDACTED);
        assert_eq!(out["nested"]["safe"], "visible");
    }

    #[test]
    fn ordinary_text_is_untouched() {
        let redactor = Redactor::new();
        let text = "The build succeeded in 42 seconds.";
        assert_eq!(redactor.redact(text), text);
    }

    #[test]
    fn short_secrets_are_not_registered() {
        let mut redactor = Redactor::new();
        redactor.register_secret("abc");
        assert_eq!(redactor.redact("abc def"), "abc def");
    }

    #[test]
    fn pem_blocks_are_collapsed() {
        let redactor = Redactor::new();
        let pem = "before\n-----BEGIN RSA PRIVATE KEY-----\nMIIEow\nAAAA\n-----END RSA PRIVATE KEY-----\nafter";
        let out = redactor.redact(pem);
        assert!(!out.contains("MIIEow"));
        assert!(out.contains("before"));
        assert!(out.contains("after"));
    }
}
