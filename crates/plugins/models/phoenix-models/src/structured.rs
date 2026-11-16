use phoenix_core::{PhoenixError, Result as PResult};
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::types::{ChatRequest, ChatResponse, ResponseFormat};

pub fn json_schema_format(name: impl Into<String>, schema: Value) -> ResponseFormat {
    ResponseFormat::JsonSchema {
        name: name.into(),
        schema,
    }
}

pub fn with_json_schema(
    mut request: ChatRequest,
    name: impl Into<String>,
    schema: Value,
) -> ChatRequest {
    request.response_format = Some(json_schema_format(name, schema));
    request
}

pub fn extract_json_text(content: &str) -> &str {
    let trimmed = content.trim();
    let Some(rest) = trimmed.strip_prefix("```") else {
        return trimmed;
    };
    let body = match rest.split_once('\n') {
        Some((_tag, body)) => body,
        None => rest,
    };
    body.trim_end().trim_end_matches("```").trim()
}

pub fn parse_structured<T: DeserializeOwned>(content: &str) -> PResult<T> {
    let payload = extract_json_text(content);
    serde_json::from_str(payload).map_err(|error| {
        PhoenixError::Invalid(format!(
            "model response did not match the requested structured-output schema: {error}"
        ))
    })
}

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
        let request = with_json_schema(ChatRequest::new("m", Vec::new()), "answer", schema.clone());
        assert_eq!(
            request.response_format,
            Some(ResponseFormat::JsonSchema {
                name: "answer".into(),
                schema
            })
        );
    }
}
