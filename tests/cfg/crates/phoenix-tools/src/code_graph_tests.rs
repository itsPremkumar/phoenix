// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-tools\src\code_graph.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn the_arguments_are_read() {
        let parsed = CodeGraphArguments::parse(&json!({
            "action": "callers",
            "name": "foo",
            "limit": 10
        }))
        .expect("parsed");
        assert_eq!(parsed.action, "callers");
        assert_eq!(parsed.name.as_deref(), Some("foo"));
        assert_eq!(parsed.limit, Some(10));
    }

    #[test]
    fn an_unexpected_argument_is_refused() {
        assert!(CodeGraphArguments::parse(&json!({"action": "symbols", "surprise": 1})).is_err());
    }

    #[test]
    fn an_action_that_needs_a_name_says_so() {
        let output = execute(
            &[PathBuf::from(".")],
            &CodeGraphArguments {
                action: "callers".into(),
                ..CodeGraphArguments::default()
            },
        );
        assert!(output.is_error);
    }

    #[test]
    fn an_unknown_action_is_refused() {
        let output = execute(
            &[PathBuf::from(".")],
            &CodeGraphArguments {
                action: "nonsense".into(),
                name: Some("x".into()),
                ..CodeGraphArguments::default()
            },
        );
        assert!(output.is_error);
    }

    #[test]
    fn a_symbol_is_found_in_a_workspace() {
        let dir = std::env::temp_dir().join(format!(
            "phoenix-code-graph-tool-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("lib.rs"),
            "/// The answer.\npub fn answer() -> u32 { 42 }\n",
        )
        .unwrap();

        let output = execute(
            &[dir.clone()],
            &CodeGraphArguments {
                action: "symbols".into(),
                name: Some("answer".into()),
                ..CodeGraphArguments::default()
            },
        );
        assert!(!output.is_error, "{}", output.content);
        assert!(output.content.contains("answer"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_callers_of_a_function_are_found() {
        let dir = std::env::temp_dir().join(format!(
            "phoenix-code-graph-callers-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("lib.rs"),
            "fn target() -> u32 { 1 }\nfn caller() -> u32 { target() }\n",
        )
        .unwrap();

        let output = execute(
            &[dir.clone()],
            &CodeGraphArguments {
                action: "callers".into(),
                name: Some("target".into()),
                ..CodeGraphArguments::default()
            },
        );
        assert!(!output.is_error, "{}", output.content);
        assert!(output.content.contains("caller"));
        let _ = std::fs::remove_dir_all(&dir);
    }
