// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-evolution\src\avo.rs
// original inline module name: tests

    use super::*;

    fn failing() -> CompilerFeedback {
        CompilerFeedback {
            exit_code: 1,
            errors: vec![Diagnostic::new("E0425", "cannot find value `foo`")],
            warnings: Vec::new(),
        }
    }

    #[test]
    fn an_error_calls_for_an_expansion() {
        let mutation = mutate("Do the thing.", &failing());
        assert_eq!(mutation.operator, Operator::Expand);
        assert!(mutation.body.contains("cannot find value `foo`"));
    }

    #[test]
    fn a_warning_calls_for_a_compression() {
        let feedback = CompilerFeedback {
            exit_code: 0,
            errors: Vec::new(),
            warnings: vec![Diagnostic::new("unused", "unused import").at_line(2)],
        };
        let mutation = mutate("keep\ndrop\nkeep too", &feedback);
        assert_eq!(mutation.operator, Operator::Compress);
        assert_eq!(mutation.body, "keep\nkeep too");
    }

    #[test]
    fn a_clean_compile_calls_for_a_generalization() {
        let mutation = mutate("keep\ndrop", &CompilerFeedback::clean());
        assert_eq!(mutation.operator, Operator::Generalize);
    }

    #[test]
    fn the_same_feedback_gives_the_same_mutation() {
        let first = mutate("Do the thing.", &failing());
        let second = mutate("Do the thing.", &failing());
        assert_eq!(first, second);
    }

    #[test]
    fn the_paraphrase_keeps_the_meaning() {
        let (out, _) = apply(
            "You must not write to /etc",
            Operator::Paraphrase,
            &CompilerFeedback::clean(),
        );
        assert!(out.contains("forbidden"));
        assert!(!out.contains("must"));
    }

    #[test]
    fn the_restructure_puts_the_constraints_first() {
        let (out, _) = apply(
            "Some context.\nYou must be careful.\nMore context.",
            Operator::Restructure,
            &CompilerFeedback::clean(),
        );
        assert!(out.starts_with("You must be careful."));
    }

    #[test]
    fn the_specialize_narrows_the_body_to_the_subject() {
        let (out, _) = apply(
            "Handle foo carefully.\nHandle bar carefully.",
            Operator::Specialize,
            &failing(),
        );
        assert_eq!(out, "Handle foo carefully.");
    }
