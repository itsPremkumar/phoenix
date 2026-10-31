// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-tools\src\code_exec.rs
// original inline module name: tests

    use super::*;

    fn temporary_root() -> tempfile::TempDir {
        tempfile::tempdir().expect("a temporary workspace")
    }

    #[test]
    fn the_spec_is_opt_in_and_destructive() {
        let spec = spec();
        assert_eq!(spec.name, EXECUTE_CODE_TOOL);
        assert_eq!(spec.risk, RiskLevel::Destructive);
        assert_eq!(spec.input_schema["required"], json!(["code"]));
    }

    #[test]
    fn a_language_alias_is_accepted() {
        assert_eq!(Language::parse("py"), Some(Language::Python));
        assert_eq!(Language::parse("JavaScript"), Some(Language::Node));
        assert_eq!(Language::parse("ruby"), None);
    }

    #[tokio::test]
    async fn empty_code_is_refused() {
        let root = temporary_root();
        let error = run(
            root.path(),
            &KernelConfig::default(),
            "  ",
            Language::Python,
            None,
            None,
        )
        .await
        .unwrap_err();
        assert!(error.contains("must not be empty"));
    }

    #[tokio::test]
    async fn an_unknown_cwd_is_refused() {
        let root = temporary_root();
        if program_on_path("node").is_none() {
            return;
        }
        let error = run(
            root.path(),
            &KernelConfig::default(),
            "console.log(1)",
            Language::Node,
            None,
            Some("does-not-exist"),
        )
        .await
        .unwrap_err();
        assert!(error.contains("not a directory"));
    }

    #[tokio::test]
    async fn node_code_runs_and_its_output_comes_back() {
        if program_on_path("node").is_none() {
            return;
        }
        let root = temporary_root();
        let run = run(
            root.path(),
            &KernelConfig::default(),
            r#"console.log("hello from node")"#,
            Language::Node,
            None,
            None,
        )
        .await
        .unwrap();
        assert!(run.output.contains("hello from node"), "{}", run.output);
        assert_eq!(run.exit_code, Some(0));
        assert!(!run.truncated);
    }

    #[tokio::test]
    async fn python_code_runs_when_the_interpreter_is_present() {
        let config = KernelConfig::default();
        if program_on_path(&config.python).is_none() {
            return;
        }
        let root = temporary_root();
        let run = run(
            root.path(),
            &config,
            "print(6 * 7)",
            Language::Python,
            None,
            None,
        )
        .await
        .unwrap();
        assert!(run.output.contains("42"), "{}", run.output);
        assert_eq!(run.exit_code, Some(0));
    }

    #[tokio::test]
    async fn a_non_zero_exit_is_reported() {
        if program_on_path("node").is_none() {
            return;
        }
        let root = temporary_root();
        let run = run(
            root.path(),
            &KernelConfig::default(),
            r#"console.error("bad"); process.exit(3)"#,
            Language::Node,
            None,
            None,
        )
        .await
        .unwrap();
        assert_eq!(run.exit_code, Some(3));
        assert!(run.output.contains("bad"));
        let (rendered, structured) = render(&run);
        assert!(rendered.contains("[exit code 3]"));
        assert_eq!(structured["exit_code"], 3);
    }

    #[tokio::test]
    async fn a_program_that_runs_too_long_is_killed() {
        if program_on_path("node").is_none() {
            return;
        }
        let root = temporary_root();
        let error = run(
            root.path(),
            &KernelConfig::default(),
            "setTimeout(() => {}, 60_000)",
            Language::Node,
            Some(100),
            None,
        )
        .await
        .unwrap_err();
        assert!(error.contains("timed out"), "{error}");
    }

    #[tokio::test]
    async fn the_output_is_bounded() {
        if program_on_path("node").is_none() {
            return;
        }
        let root = temporary_root();
        let mut config = KernelConfig::default();
        config.max_output_bytes = 64;
        let run = run(
            root.path(),
            &config,
            r#"console.log("y".repeat(10_000))"#,
            Language::Node,
            None,
            None,
        )
        .await
        .unwrap();
        assert!(run.truncated);
        assert!(run.output.len() <= 64);
    }

    #[tokio::test]
    async fn the_program_file_is_removed() {
        if program_on_path("node").is_none() {
            return;
        }
        let root = temporary_root();
        run(
            root.path(),
            &KernelConfig::default(),
            "console.log(1)",
            Language::Node,
            None,
            None,
        )
        .await
        .unwrap();
        let directory = root.path().join(".phoenix").join("exec");
        let leftovers: Vec<_> = std::fs::read_dir(directory)
            .unwrap()
            .filter_map(Result::ok)
            .collect();
        assert!(leftovers.is_empty());
    }

    #[tokio::test]
    async fn a_missing_interpreter_is_reported_by_name() {
        let root = temporary_root();
        let config = KernelConfig {
            python: "definitely-not-a-python".into(),
            ..KernelConfig::default()
        };
        let error = run(
            root.path(),
            &config,
            "print(1)",
            Language::Python,
            None,
            None,
        )
        .await
        .unwrap_err();
        assert!(error.contains("definitely-not-a-python"));
    }
