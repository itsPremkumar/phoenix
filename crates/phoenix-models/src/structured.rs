//! Helpers for typed structured output.
//!
//! Providers differ in how strictly they honour a JSON schema, and a model may wrap its
//! JSON in a Markdown code fence even when asked not to. These helpers keep that
//! normalization in one place so callers can parse a typed value without duplicating
//! fence handling or string matching on provider errors.
//!
//! The request side is [`ResponseFormat::JsonSchema`], which the router checks against the
//! model's declared `structured_output` capability before dispatch.

use phoenix_core::{PhoenixError, Result as PResult};
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::types::{ChatRequest, ChatResponse, ResponseFormat};

/// Build the response format for a named JSON schema.
pub fn json_schema_format(name: impl Into<String>, schema: Value) -> ResponseFormat {
    ResponseFormat::JsonSchema {
        name: name.into(),
        schema,
    }
}

/// Set a named JSON schema on a request, returning the request for chaining.
pub fn with_json_schema(
    mut request: ChatRequest,
    name: impl Into<String>,
    schema: Value,
) -> ChatRequest {
    request.response_format = Some(json_schema_format(name, schema));
    request
}

/// Return the JSON payload from a model response, removing one Markdown code fence if the
/// model added it. The result is trimmed but otherwise unmodified: this never guesses at
/// missing braces or repairs invalid JSON.
pub fn extract_json_text(content: &str) -> &str {
    let trimmed = content.trim();
    let Some(rest) = trimmed.strip_prefix("```") else {
        return trimmed;
    };
    // A fence may carry a language tag (` ```json `) on the same line.
    let body = match rest.split_once('\n') {
        Some((_tag, body)) => body,
        None => rest,
    };
    body.trim_end().trim_end_matches("```").trim()
}

/// Parse a typed value from a model response body.
///
/// A fenced JSON payload is accepted; anything else must be valid JSON on its own. A
/// failure is reported as [`PhoenixError::Invalid`] so callers can distinguish a model
/// contract violation from a transport or provider failure.
pub fn parse_structured<T: DeserializeOwned>(content: &str) -> PResult<T> {
    let payload = extract_json_text(content);
    serde_json::from_str(payload).map_err(|error| {
        PhoenixError::Invalid(format!(
            "model response did not match the requested structured-output schema: {error}"
        ))
    })
}

/// Parse a typed value from an already-normalized response.
pub fn parse_structured_response<T: DeserializeOwned>(response: &ChatResponse) -> PResult<T> {
    parse_structured(&response.content)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Debug, Deserialize, PartialEq)]
    struct Answer {
        answer: String,
        confidence: f32,
    }

    #[test]
    fn plain_json_is_parsed() {
        let value: Answer =
            parse_structured(r#"{"answer":"yes","confidence":0.9}"#).expect("valid JSON");
        assert_eq!(value.answer, "yes");
    }

    #[test]
    fn a_language_tagged_fence_is_unwrapped() {
        let content = "```json\n{\"answer\":\"yes\",\"confidence\":0.5}\n```";
        let value: Answer = parse_structured(content).expect("fenced JSON");
        assert_eq!(value.confidence, 0.5);
    }

    #[test]
    fn an_untagged_fence_is_unwrapped() {
        let content = "```\n{\"answer\":\"no\",\"confidence\":1.0}\n```";
        let value: Answer = parse_structured(content).expect("fenced JSON");
        assert_eq!(value.answer, "no");
    }

    #[test]
    fn invalid_json_is_a_validation_failure_not_a_provider_failure() {
        let error = parse_structured::<Answer>("I think the answer is yes").unwrap_err();
        assert!(matches!(error, PhoenixError::Invalid(_)));
    }

    #[test]
    fn a_schema_request_sets_the_structured_format() {
        let schema = serde_json::json!({
            "type": "object",
            "properties": {"answer": {"type": "string"}},
            "required": ["answer"]
        });
        let request = with_json_schema(
            ChatRequest::new("m", Vec::new()),
            "answer",
            schema.clone(),
        );
        assert_eq!(
            request.response_format,
            Some(ResponseFormat::JsonSchema {
                name: "answer".into(),
                schema
            })
        );
    }
}
