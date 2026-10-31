// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-environments\src\lib.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_local_environment_runs_a_command() {
        let environment = LocalEnvironment::new("local", std::env::temp_dir());
        let outcome = environment
            .run(&ExecRequest {
                program: if cfg!(windows) { "cmd" } else { "sh" }.into(),
                args: if cfg!(windows) {
                    vec!["/C".into(), "echo".into(), "hello".into()]
                } else {
                    vec!["-c".into(), "echo hello".into()]
                },
                ..Default::default()
            })
            .unwrap();
        assert!(outcome.output.contains("hello"));
        assert_eq!(outcome.exit_code, Some(0));
        assert!(!outcome.running);
