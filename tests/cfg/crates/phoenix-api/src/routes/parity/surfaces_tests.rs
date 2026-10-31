// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-api\src\routes\parity\surfaces.rs
// original inline module name: background_job_tests

    use super::{
        normalized_loopback_models_url, parse_job_command, redact_job_environment,
        should_clear_provider_api_key,
        truncate_job_output, valid_job_env_name,
    };
    use std::collections::BTreeMap;

    #[test]
    fn command_parser_preserves_quoted_arguments_without_shell_expansion() {
        let (program, args) = parse_job_command("cargo test --package 'phoenix-api'").unwrap();
        assert_eq!(program, "cargo");
        assert_eq!(args, ["test", "--package", "phoenix-api"]);
        assert!(parse_job_command("echo $(whoami)").is_err());
        assert!(parse_job_command("echo hello && whoami").is_err());
    }

    #[test]
    fn environment_names_are_bounded_identifiers_and_values_are_redacted() {
        assert!(valid_job_env_name("CI_TOKEN"));
        assert!(!valid_job_env_name("9INVALID"));
        assert!(!valid_job_env_name("PATH=other"));
        let env = BTreeMap::from([("CI_TOKEN".to_owned(), "secret-value".to_owned())]);
        assert_eq!(redact_job_environment("printed secret-value", &env), "printed [REDACTED]");
    }

    #[test]
    fn output_limit_never_splits_a_utf8_character() {
        let mut output = "ééé".to_owned();
        truncate_job_output(&mut output, 3);
        assert_eq!(output, "é");
    }

    #[test]
    fn local_model_probe_rejects_non_loopback_and_url_credentials() {
        assert_eq!(
            normalized_loopback_models_url("http://127.0.0.1:1234/v1")
                .unwrap()
                .as_str(),
            "http://127.0.0.1:1234/v1/models"
        );
        assert_eq!(
            normalized_loopback_models_url("http://[::1]:1234/v1")
                .unwrap()
                .as_str(),
            "http://[::1]:1234/v1/models"
        );
        assert!(normalized_loopback_models_url("http://example.com/v1").is_err());
        assert!(normalized_loopback_models_url("http://user:pass@127.0.0.1/v1").is_err());
        assert!(normalized_loopback_models_url("http://127.0.0.1/v1?token=x").is_err());
    }

    #[tokio::test]
    async fn provider_endpoint_policy_allows_https_and_explicit_localhost_only() {
        assert!(super::validate_provider_base_url("http://127.0.0.1:11434/v1", true).await.is_ok());
        assert!(super::validate_provider_base_url("http://127.0.0.1:11434/v1", false).await.is_err());
        assert!(super::validate_provider_base_url("http://10.0.0.4/v1", true).await.is_err());
        assert!(super::validate_provider_base_url("https://169.254.169.254/latest", false).await.is_err());
        assert!(super::validate_provider_base_url("https://user:pass@api.example.com/v1", false).await.is_err());
        assert!(super::validate_provider_resolved_addresses("api.example.com", &["8.8.8.8".parse().unwrap()]).is_ok());
        assert!(super::validate_provider_resolved_addresses("rebind.example", &["10.0.0.2".parse().unwrap()]).is_err());
        assert!(super::validate_provider_resolved_addresses("empty.example", &[]).is_err());
    }

    #[test]
    fn provider_headers_are_normalized_bounded_and_reject_framing_controls() {
        let headers = super::validate_provider_headers(&serde_json::json!({
            "HTTP-Referer": "https://phoenix.example",
            "Authorization": "Bearer private-gateway-token",
        })).unwrap();
        assert_eq!(headers.get("http-referer").map(String::as_str), Some("https://phoenix.example"));
        assert_eq!(headers.get("authorization").map(String::as_str), Some("Bearer private-gateway-token"));
        assert!(super::validate_provider_headers(&serde_json::json!({"Host": "internal"})).is_err());
        assert!(super::validate_provider_headers(&serde_json::json!({"X-Title": "unsafe\r\nInjected: yes"})).is_err());
        assert!(super::validate_provider_headers(&serde_json::json!({"X-Title": true})).is_err());
        assert!(super::valid_env_name("PHOENIX_PROVIDER_TOKEN"));
        assert!(!super::valid_env_name("9INVALID"));
        assert!(!super::valid_env_name("TOKEN=embedded"));
    }

    #[test]
    fn explicit_null_provider_key_clears_only_without_a_replacement() {
        assert!(should_clear_provider_api_key(&serde_json::json!({"api_key": null}), false, false));
        assert!(!should_clear_provider_api_key(&serde_json::json!({}), false, false));
        assert!(!should_clear_provider_api_key(&serde_json::json!({"api_key": null}), true, false));
        assert!(!should_clear_provider_api_key(&serde_json::json!({"api_key": null}), false, true));
    }
