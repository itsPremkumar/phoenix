// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-sanitization\src\sanitize.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn shared_vocabulary_redacts_camel_case_and_keeps_safe_key_names() {
        for key in [
            "accessToken",
            "clientSecret",
            "privateKey",
            "refreshToken",
            "APIKey",
            "X-API-Key",
            "sessionKey",
            "oauth2Token",
            "aUtHoRiZaTiOn",
            "Ocp-Apim-Subscription-Key",
            "Set-Cookie",
            "sas",
        ] {
            assert!(is_sensitive_key_name(key), "{key}");
            let mut value = serde_json::json!({key: "s10-synthetic-value"});
            redact_json(&mut value, None);
            assert!(!value.to_string().contains("s10-synthetic-value"), "{key}");
        }
        for key in [
            "max_tokens",
            "token_budget",
            "maxTokens",
            "api_key_source",
            "authMode",
            "publicKey",
            "endpoint_key",
            "monkey",
        ] {
            assert!(!is_sensitive_key_name(key), "{key}");
        }
        assert_eq!(normalize_key("APIKey"), "api_key");
