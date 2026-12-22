use std::collections::BTreeMap;

use crate::redact::{Redactor, REDACTED};

pub const SENSITIVE_HEADER_NAMES: &[&str] = &[
    "authorization",
    "proxy-authorization",
    "cookie",
    "set-cookie",
    "x-api-key",
    "api-key",
    "apikey",
    "x-auth-token",
    "auth-token",
    "x-access-token",
    "access-token",
    "x-goog-api-key",
];

pub const SENSITIVE_HEADER_FRAGMENTS: &[&str] = &[
    "api-key",
    "apikey",
    "token",
    "secret",
    "password",
    "credential",
    "session",
];

#[must_use]
pub fn is_sensitive_header(name: &str) -> bool {
    // Normalize snake_case to kebab-case so `api_key`, `x_api_key` and
    // `access_token` match the header/fragment lists (which use dashes).
    // Otherwise arbitrary credentials echoed into captured logs stay visible.
    let normalized = name.trim().to_lowercase().replace('_', "-");
    if normalized.is_empty() {
        return false;
    }
    if SENSITIVE_HEADER_NAMES.contains(&normalized.as_str()) {
        return true;
    }
    SENSITIVE_HEADER_FRAGMENTS
        .iter()
        .any(|fragment| normalized.contains(fragment))
}

#[must_use]
pub fn redact_headers(
    headers: &[(String, String)],
    redactor: &Redactor,
) -> BTreeMap<String, String> {
    let mut redacted = BTreeMap::new();
    for (name, value) in headers {
        if is_sensitive_header(name) {
            redacted.insert(name.clone(), REDACTED.to_string());
            continue;
        }
        redacted.insert(name.clone(), redactor.redact(value));
    }
    redacted
}

#[must_use]
pub fn redact_url(url: &str, redactor: &Redactor) -> String {
    let Some((base, query)) = url.split_once('?') else {
        return redactor.redact(url);
    };
    let mut parts = Vec::new();
    for pair in query.split('&') {
        let Some((name, value)) = pair.split_once('=') else {
            parts.push(pair.to_string());
            continue;
        };
        if is_sensitive_header(name) || name.eq_ignore_ascii_case("key") {
            parts.push(format!("{name}={REDACTED}"));
        } else {
            parts.push(format!("{name}={}", redactor.redact(value)));
        }
    }
    format!("{base}?{}", parts.join("&"))
}

#[must_use]
pub fn redact_json(value: &serde_json::Value, redactor: &Redactor) -> serde_json::Value {
    match value {
        serde_json::Value::Object(map) => {
            let mut out = serde_json::Map::with_capacity(map.len());
            for (name, item) in map {
                if is_sensitive_header(name) {
                    out.insert(
                        name.clone(),
                        serde_json::Value::String(REDACTED.to_string()),
                    );
                    continue;
                }
                out.insert(name.clone(), redact_json(item, redactor));
            }
            serde_json::Value::Object(out)
        }
        serde_json::Value::Array(items) => serde_json::Value::Array(
            items
                .iter()
                .map(|item| redact_json(item, redactor))
                .collect(),
        ),
        serde_json::Value::String(text) => serde_json::Value::String(redactor.redact(text)),
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credential_shaped_headers_are_replaced_wholesale() {
        let headers = vec![
            (
                "Authorization".to_string(),
                "Bearer sk-secret-value".to_string(),
            ),
            ("x-api-key".to_string(), "another-secret".to_string()),
            ("Content-Type".to_string(), "application/json".to_string()),
        ];
        let redacted = redact_headers(&headers, &Redactor::new());
        assert_eq!(redacted["Authorization"], REDACTED);
        assert_eq!(redacted["x-api-key"], REDACTED);
        assert_eq!(redacted["Content-Type"], "application/json");
    }

    #[test]
    fn a_secret_in_an_innocuous_header_is_still_removed() {
        let mut redactor = Redactor::new();
        redactor.register_secret("sk-super-secret-value");
        let headers = vec![(
            "X-Trace".to_string(),
            "token=sk-super-secret-value".to_string(),
        )];
        let redacted = redact_headers(&headers, &redactor);
        assert!(!redacted["X-Trace"].contains("sk-super-secret-value"));
    }

    #[test]
    fn a_credential_in_the_query_string_is_removed() {
        let mut redactor = Redactor::new();
        redactor.register_secret("secret-key-value");
        let url = redact_url(
            "https://example.invalid/v1/models?key=secret-key-value&model=x",
            &redactor,
        );
        assert!(!url.contains("secret-key-value"));
        assert!(url.contains("model=x"));
    }

    #[test]
    fn a_json_credential_key_is_replaced() {
        let mut redactor = Redactor::new();
        redactor.register_secret("sk-super-secret-value");
        let value = serde_json::json!({
            "model": "gpt-4o",
            "api_key": "sk-super-secret-value",
            "messages": [{"content": "sk-super-secret-value"}],
        });
        let redacted = redact_json(&value, &redactor);
        assert_eq!(redacted["api_key"], REDACTED);
        assert_eq!(redacted["model"], "gpt-4o");
        assert!(!redacted.to_string().contains("sk-super-secret-value"));
    }

    #[test]
    fn the_header_name_rules_cover_the_common_variants() {
        for name in [
            "authorization",
            "Authorization",
            "X-API-Key",
            "x-auth-token",
            "Cookie",
            "x-session-id",
            "my-client-secret",
        ] {
            assert!(
                is_sensitive_header(name),
                "{name} was not treated as sensitive"
            );
        }
        for name in ["content-type", "accept", "user-agent", "x-request-id"] {
            assert!(
                !is_sensitive_header(name),
                "{name} was treated as sensitive"
            );
        }
    }
}
