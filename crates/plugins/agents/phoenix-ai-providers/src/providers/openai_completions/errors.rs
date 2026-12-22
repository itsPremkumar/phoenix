use phoenix_security::Redactor;
use serde_json::Value;

use crate::utils_inner::stream_failure::{ProviderError, ProviderHttpError};

/// Upstream error text is persisted and re-served through run APIs, so it is
/// bounded and passed through the standard redactor before it leaves here.
const MAX_ERROR_MESSAGE_CHARS: usize = 500;

fn bounded_redacted(message: &str) -> String {
    Redactor::new()
        .redact(message)
        .chars()
        .take(MAX_ERROR_MESSAGE_CHARS)
        .collect()
}

pub(crate) fn openai_sdk_error_message(status: u16, body: &str) -> String {
    let parsed = match serde_json::from_str::<Value>(body) {
        Ok(value) if js_truthy(&value) => Some(value),
        _ => None,
    };
    let err_message = parsed.is_none().then_some(body);
    let error = parsed
        .as_ref()
        .and_then(|value| value.get("error"))
        .filter(|error| js_truthy(error));
    let msg = match error {
        Some(error) => match error.get("message").filter(|message| js_truthy(message)) {
            Some(Value::String(message)) => Some(message.clone()),
            Some(message) => Some(message.to_string()),
            None => Some(error.to_string()),
        },
        None => err_message.map(str::to_string),
    };
    match msg.filter(|msg| !msg.is_empty()) {
        Some(msg) => format!("{status} {}", bounded_redacted(&msg)),
        None => format!("{status} status code (no body)"),
    }
}

pub(crate) fn openai_http_error(
    status: u16,
    body: &str,
    headers: std::collections::HashMap<String, String>,
) -> ProviderError {
    ProviderError::Http(Box::new(ProviderHttpError {
        message: openai_sdk_error_message(status, body),
        status: Some(status),
        body: Some(body.to_string()),
        headers,
        request_id: None,
        sdk_name: None,
        retry_after_ms: None,
        provider_error_type: None,
    }))
}

pub(crate) fn openrouter_raw_metadata(error: &ProviderError) -> Option<String> {
    let body = match error {
        ProviderError::Http(http) => http.body.as_deref()?,
        _ => return None,
    };
    let parsed = serde_json::from_str::<Value>(body).ok()?;
    let raw = parsed.get("error")?.get("metadata")?.get("raw")?.clone();
    js_truthy(&raw).then(|| js_to_string(&raw))
}

fn js_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(bool) => *bool,
        Value::Number(number) => number.as_f64() != Some(0.0),
        Value::String(text) => !text.is_empty(),
        _ => true,
    }
}

fn js_to_string(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Bool(bool) => bool.to_string(),
        Value::Number(number) => number.to_string(),
        Value::Null => String::new(),
        Value::Array(items) => items
            .iter()
            .map(|item| match item {
                Value::Null => String::new(),
                other => js_to_string(other),
            })
            .collect::<Vec<_>>()
            .join(","),
        Value::Object(_) => "[object Object]".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn sdk_message_from_error_body_message() {
        let body =
            r#"{"error": {"message": "prompt is too long: 213462 tokens > 200000 maximum"}}"#;
        assert_eq!(
            openai_sdk_error_message(400, body),
            "400 prompt is too long: 213462 tokens > 200000 maximum"
        );
    }

    #[test]
    fn sdk_message_compositions() {
        assert_eq!(
            openai_sdk_error_message(
                429,
                r#"{"error": {"message": "Rate limit", "type": "rate_limit_error"}}"#
            ),
            "429 Rate limit"
        );
        assert_eq!(
            openai_sdk_error_message(500, "upstream exploded"),
            "500 upstream exploded"
        );
        assert_eq!(
            openai_sdk_error_message(400, r#"{"detail": "bad request"}"#),
            "400 status code (no body)"
        );
        assert_eq!(
            openai_sdk_error_message(400, ""),
            "400 status code (no body)"
        );
        assert_eq!(
            openai_sdk_error_message(400, r#"{"error": {"code": "x"}}"#),
            r#"400 {"code":"x"}"#
        );
        assert_eq!(
            openai_sdk_error_message(400, r#"{"error": {"message": ""}}"#),
            r#"400 {"message":""}"#
        );
        assert_eq!(
            openai_sdk_error_message(400, r#"{"error": {"message": 42}}"#),
            "400 42"
        );
        assert_eq!(
            openai_sdk_error_message(400, r#"{"error": null}"#),
            "400 status code (no body)"
        );
        assert_eq!(openai_sdk_error_message(400, "  "), "400   ");
    }

    #[test]
    fn a_credential_in_the_error_body_is_redacted() {
        let body = r#"{"error": {"message": "Incorrect API key provided: sk-abcdefghijklmnopqrstuvwxyz123456"}}"#;
        let message = openai_sdk_error_message(401, body);
        assert!(
            !message.contains("sk-abcdefghijklmnopqrstuvwxyz123456"),
            "{message}"
        );
        assert!(message.contains("[REDACTED]"), "{message}");
        assert!(message.starts_with("401 "), "{message}");
        assert!(message.contains("Incorrect API key provided"), "{message}");
    }

    #[test]
    fn the_error_message_is_bounded() {
        let body = "boom ".repeat(10_000);
        let message = openai_sdk_error_message(500, &body);
        assert!(
            message.chars().count() <= "500 ".len() + MAX_ERROR_MESSAGE_CHARS,
            "{}",
            message.chars().count()
        );
    }

    #[test]
    fn http_error_carries_structured_pieces() {
        let mut headers = HashMap::new();
        headers.insert("x-request-id".to_string(), "req_1".to_string());
        let error = openai_http_error(400, r#"{"error": {"message": "bad"}}"#, headers.clone());
        let http = match &error {
            ProviderError::Http(http) => http,
            other => panic!("expected http error, got {other:?}"),
        };
        assert_eq!(http.message, "400 bad");
        assert_eq!(http.status, Some(400));
        assert_eq!(
            http.headers.get("x-request-id").map(String::as_str),
            Some("req_1")
        );
    }

    #[test]
    fn openrouter_metadata_appends_only_when_truthy() {
        let body = r#"{"error": {"message": "boom", "metadata": {"raw": "extra context"}}}"#;
        let error = openai_http_error(400, body, HashMap::default());
        assert_eq!(
            openrouter_raw_metadata(&error).as_deref(),
            Some("extra context")
        );

        let no_metadata =
            openai_http_error(400, r#"{"error": {"message": "boom"}}"#, HashMap::default());
        assert_eq!(openrouter_raw_metadata(&no_metadata), None);

        let falsy = openai_http_error(
            400,
            r#"{"error": {"message": "boom", "metadata": {"raw": ""}}}"#,
            HashMap::default(),
        );
        assert_eq!(openrouter_raw_metadata(&falsy), None);

        assert_eq!(
            openrouter_raw_metadata(&ProviderError::Message("boom".into())),
            None
        );
    }
}
