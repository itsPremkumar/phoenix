// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-harness\src\spec.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_prompt_that_names_the_grader_is_refused() {
        let prompts = BenchPrompts {
            work: "the grader wants a spreadsheet".to_string(),
            ..Default::default()
        };
        let error = prompts.validate().unwrap_err();
        assert!(error.to_string().contains("grader"));
    }

    #[test]
    fn a_clean_prompt_validates() {
        let prompts = BenchPrompts {
            work: "Reconcile the payroll ledger against the bank statement.".to_string(),
            ..Default::default()
        };
        prompts.validate().unwrap();
    }

    #[test]
    fn a_small_truncation_is_refused() {
        let spec = BenchSpec {
            name: "demo".to_string(),
            runs_root: PathBuf::from("runs"),
            install_mode: InstallMode::PhoenixNative,
            prompts: BenchPrompts::default(),
            channels: BTreeMap::from([
                (
                    "proposer".to_string(),
                    ChannelSpec::new("phoenix", "demo-model").unwrap(),
                ),
                (
                    "selector".to_string(),
                    ChannelSpec::new("phoenix", "demo-model").unwrap(),
                ),
            ]),
            domain_word: "domain".to_string(),
            leak_globs: Vec::new(),
            allow_subagents: true,
            reserved_scripts: Vec::new(),
            proposer_deliverables: "contents".to_string(),
            state_deliverable: false,
            obs_trunc: 100,
        };
        let error = spec.validate().unwrap_err();
        assert!(error.to_string().contains("fabricates defects"));
    }
