// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-evolution\src\metacompiler.rs
// original inline module name: tests

    use super::*;
    use crate::avo::Diagnostic;

    const SOURCE: &str = "fn alpha() {\n    let x = 1;\n}\n\nfn beta() {\n    let y = 2;\n}\n";

    #[test]
    fn a_function_is_compiled_into_a_plan_and_applied() {
        let task = MetaTask::AddFunction {
            name: "gamma".into(),
            signature: "gamma() -> i32".into(),
            body: vec!["3".into()],
            doc: Some("The third function.".into()),
        };
        let plan = compile(&task, SOURCE).unwrap();
        assert_eq!(plan.edits.len(), 1);
        let applied = apply(&plan, SOURCE).unwrap();
        assert!(applied.contains("fn gamma() -> i32 {"));
        assert!(applied.contains("/// The third function."));
        assert!(applied.ends_with('\n'));
    }

    #[test]
    fn a_rename_only_touches_the_whole_word() {
        let task = MetaTask::RenameSymbol {
            from: "alpha".into(),
            to: "alphabet".into(),
        };
        let plan = compile(&task, SOURCE).unwrap();
        let applied = apply(&plan, SOURCE).unwrap();
        assert!(applied.contains("fn alphabet()"));
        assert!(!applied.contains("fn alpha()"));
    }

    #[test]
    fn a_function_is_removed_with_its_body() {
        let task = MetaTask::RemoveFunction {
            name: "beta".into(),
        };
        let plan = compile(&task, SOURCE).unwrap();
        let applied = apply(&plan, SOURCE).unwrap();
        assert!(!applied.contains("fn beta()"));
        assert!(applied.contains("fn alpha()"));
    }

    #[test]
    fn a_task_that_names_something_absent_is_refused() {
        let task = MetaTask::RemoveFunction {
            name: "nothing".into(),
        };
        assert!(compile(&task, SOURCE).is_err());
    }

    #[test]
    fn a_function_that_already_exists_is_refused() {
        let task = MetaTask::AddFunction {
            name: "alpha".into(),
            signature: "alpha()".into(),
            body: vec![],
            doc: None,
        };
        assert!(compile(&task, SOURCE).is_err());
    }

    #[test]
    fn a_compilation_error_fails_the_verification() {
        let feedback = CompilerFeedback {
            exit_code: 1,
            errors: vec![Diagnostic::new("E0425", "cannot find value `x`").at_line(3)],
            warnings: Vec::new(),
        };
        let error = verify(&feedback).unwrap_err();
        assert!(error.contains("line 3"));
        assert!(error.contains("cannot find value"));
    }

    #[test]
    fn a_clean_compilation_passes_the_verification() {
        assert!(verify(&CompilerFeedback::clean()).is_ok());
    }
