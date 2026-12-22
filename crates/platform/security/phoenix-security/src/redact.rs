use phoenix_core::redact::security_sensitive_keys;
use regex::Regex;
use serde_json::Value;

pub const REDACTED: &str = "[REDACTED]";

#[derive(Clone)]
pub struct Redactor {
    secrets: Vec<String>,
    patterns: Vec<Regex>,
}

impl std::fmt::Debug for Redactor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never render the registered secrets themselves.
        f.debug_struct("Redactor")
            .field("registered_secrets", &self.secrets.len())
            .field("patterns", &self.patterns.len())
            .finish()
    }
}

impl Default for Redactor {
    fn default() -> Self {
        Self::new()
    }
}

impl Redactor {
    #[must_use]
    pub fn new() -> Self {
        // These regexes are the credential-shaped half of the redaction policy;
        // the plain prefix lists live in config/security-redaction.json and are
        // loaded through phoenix_core::redact.
        let raw_patterns = [
            r"(?i)\bsk-[a-z0-9_\-]{12,}\b",
            r"(?i)\bsk-ant-[a-z0-9_\-]{12,}\b",
            r"\bgh[pousr]_[A-Za-z0-9]{16,}\b",
            r"\bgithub_pat_[A-Za-z0-9_]{20,}\b",
            r"\bxox[baprs]-[A-Za-z0-9\-]{10,}\b",
            r"\bAKIA[0-9A-Z]{16}\b",
            r"\bAIza[0-9A-Za-z_\-]{30,}\b",
            r"(?i)\bBearer\s+[A-Za-z0-9\-._~+/]{10,}=*",
            r#"(?i)\b(api[_-]?key|access[_-]?token|auth[_-]?token|secret[_-]?key|client[_-]?secret|password|passwd)\b\s*[:=]\s*["']?([^\s"',;}]{6,})"#,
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

    pub fn register_secret(&mut self, secret: &str) {
        let trimmed = secret.trim();
        if trimmed.len() >= 6 && !self.secrets.iter().any(|s| s == trimmed) {
            self.secrets.push(trimmed.to_string());
            self.secrets.sort_by_key(|s| std::cmp::Reverse(s.len()));
        }
    }

    #[must_use]
    pub fn with_secrets(mut self, secrets: &[&str]) -> Self {
        for secret in secrets {
            self.register_secret(secret);
        }
        self
    }

    #[must_use]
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
                output = Self::redact_pem(&output);
                continue;
            }
            output = pattern.replace_all(&output, REDACTED).to_string();
        }
        output
    }

    fn redact_pem(input: &str) -> String {
        let Some(begin) = input.find("-----BEGIN") else {
            return input.to_string();
        };
        let end_marker = match input[begin..].find("-----END") {
            Some(rel) => begin + rel,
            None => return format!("{}{}", &input[..begin], REDACTED),
        };
        let closing = input[end_marker + 5..]
            .find("-----")
            .map_or(input.len(), |offset| end_marker + 5 + offset + 5);
        format!("{}{}{}", &input[..begin], REDACTED, &input[closing..])
    }

    #[must_use]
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
    security_sensitive_keys().contains(&k.as_str())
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
