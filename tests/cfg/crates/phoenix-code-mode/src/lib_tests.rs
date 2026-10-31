// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-code-mode\src\lib.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn modes_round_trip() {
        for mode in [CodeModeMode::Off, CodeModeMode::Bridge, CodeModeMode::Full] {
            assert_eq!(CodeModeMode::parse(mode.as_str()), Some(mode));
        }
        assert_eq!(CodeModeMode::parse("unknown"), None);
        assert_eq!(CodeModeMode::parse("FULL"), Some(CodeModeMode::Full));
    }

    #[tokio::test]
    async fn a_program_over_the_code_limit_is_refused() {
        let config = CodeModeConfig {
            max_code_bytes: 10,
            ..CodeModeConfig::default()
        };
        let result = crate::execute(
            "async function run() { return 1; }".into(),
            std::sync::Arc::new(|_, _| Box::pin(async { Ok(serde_json::Value::Null) })),
            &config,
            tokio_util::sync::CancellationToken::new(),
            tokio_util::sync::CancellationToken::new(),
        )
        .await;
        assert!(result.unwrap_err().contains("byte limit"));
    }
