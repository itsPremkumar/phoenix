// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-security\src\secret.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn debug_and_display_never_leak() {
        let secret = Secret::new("sk-super-secret-value");
        assert_eq!(format!("{:?}", secret), "Secret(***)");
        assert_eq!(format!("{}", secret), "***");
        assert!(!format!("{:?}", secret).contains("super"));
    }

    #[test]
    fn serialization_is_redacted() {
        let secret = Secret::new("tok_live_123456789");
        let json = serde_json::to_string(&secret).unwrap();
        assert_eq!(json, "\"***\"");
        assert!(!json.contains("123456789"));
    }

    #[test]
    fn placeholder_deserializes_to_empty() {
        let secret: Secret = serde_json::from_str("\"***\"").unwrap();
        assert!(secret.is_empty());
    }

    #[test]
    fn hint_exposes_at_most_four_characters() {
        let secret = Secret::new("abcdefghijklmnop");
        assert_eq!(secret.hint(), "****mnop");
        assert_eq!(Secret::new("short").hint(), "****");
    }

    #[test]
    fn env_reference_resolution() {
        std::env::set_var("PHOENIX_TEST_SECRET_XYZ", "value-from-env");
        let secret = Secret::resolve("env:PHOENIX_TEST_SECRET_XYZ").unwrap();
        assert_eq!(secret.expose(), "value-from-env");
        let secret = Secret::resolve("${PHOENIX_TEST_SECRET_XYZ}").unwrap();
        assert_eq!(secret.expose(), "value-from-env");
    }

    #[test]
    fn missing_env_is_an_error_not_an_empty_secret() {
        let err = Secret::resolve("env:PHOENIX_DEFINITELY_NOT_SET_12345").unwrap_err();
        assert!(matches!(err, SecretError::MissingEnv(_)));
    }

    #[test]
    fn literal_values_pass_through() {
        let secret = Secret::resolve("sk-literal").unwrap();
        assert_eq!(secret.expose(), "sk-literal");
    }
