// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-models\src\cli.rs
// original inline module name: tests

    use super::*;
    use phoenix_core::Message;

    #[test]
    fn the_flavours_parse_from_their_names() {
        assert_eq!(CliFlavour::parse("claude"), Some(CliFlavour::Claude));
        assert_eq!(CliFlavour::parse("opencode"), Some(CliFlavour::OpenCode));
        assert_eq!(CliFlavour::parse("codex"), Some(CliFlavour::Codex));
        assert_eq!(CliFlavour::parse("nonsense"), None);
    }

    #[test]
    fn the_prompt_keeps_the_roles() {
        let request = ChatRequest::new(
            "model",
            vec![
                Message::system("be brief"),
                Message::user("what is 2 + 2?"),
            ],
        );
        let prompt = CliProvider::render_prompt(&request);
        assert!(prompt.contains("System: be brief"));
        assert!(prompt.contains("User: what is 2 + 2?"));
    }

    #[test]
    fn the_prompt_lists_the_tools() {
        let request = ChatRequest::new("model", vec![Message::user("go")])
            .with_tools(vec![phoenix_core::ToolSpec::new(
                "fs_read",
                "read a file",
                json!({"type": "object"}),
                RiskLevel::ReadOnly,
            )]);
        let prompt = CliProvider::render_prompt(&request);
        assert!(prompt.contains("fs_read"));
    }

    #[test]
    fn a_missing_binary_is_reported_clearly() {
        let provider = CliProvider::new(
            "cli",
            CliFlavour::Claude,
            "model",
            5,
            Vec::new(),
        );
        // The binary is looked up before the process is spawned, so a missing tool costs
        // nothing and says exactly what is wrong.
        let error = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime")
            .block_on(async {
                provider
                    .run(&ChatRequest::new("model", vec![Message::user("hi")]))
                    .await
            });
        // The test does not assert *which* failure happened: a machine with the CLI
        // installed would succeed. It asserts that the failure is a clear one.
        if let Err(error) = error {
            let message = error.to_string();
            assert!(
                message.contains("claude") || message.contains("codex"),
                "the failure should name the command: {message}"
            );
        }
