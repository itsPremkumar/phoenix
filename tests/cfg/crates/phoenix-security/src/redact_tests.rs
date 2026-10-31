// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-security\src\redact.rs
// original inline module name: tests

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
