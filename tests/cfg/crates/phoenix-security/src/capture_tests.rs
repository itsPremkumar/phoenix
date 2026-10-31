// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-security\src\capture.rs
// original inline module name: tests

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
