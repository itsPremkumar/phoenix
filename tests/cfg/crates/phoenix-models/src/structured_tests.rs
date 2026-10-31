// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-models\src\structured.rs
// original inline module name: tests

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
