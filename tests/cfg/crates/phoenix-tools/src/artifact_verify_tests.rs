// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-tools\src\artifact_verify.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn an_empty_artifact_is_refused() {
        let kind = ArtifactKind::Widget { title: "w".into() };
        assert_eq!(
            verify(&kind, "", &ArtifactLimits::default()),
            Verification::Failed(VerificationFailure::Empty)
        );
    }

    #[test]
    fn a_too_large_artifact_is_refused_by_size() {
        let kind = ArtifactKind::Widget { title: "w".into() };
        let body = "x".repeat(300 * 1024);
        assert_eq!(
            verify(&kind, &body, &ArtifactLimits::default()),
            Verification::Failed(VerificationFailure::TooLarge {
                bytes: 300 * 1024,
                limit: 256 * 1024
            })
        );
    }

    #[test]
    fn a_balanced_widget_passes_and_an_unclosed_one_does_not() {
        let limits = ArtifactLimits::default();
        let kind = ArtifactKind::Widget {
            title: "count".into(),
        };
        let good = "<div><div>hi</div></div>";
        assert!(matches!(
            verify(&kind, good, &limits),
            Verification::Passed { .. }
        ));
        let bad = "<div><div>hi</div>";
        assert_eq!(
            verify(&kind, bad, &limits),
            Verification::Failed(VerificationFailure::Structure {
                reason: "2 `<div>` opened and 1 closed".into()
            })
        );
    }

    #[test]
    fn the_script_allowlist_gates_the_scripts() {
        let limits = ArtifactLimits::default();
        let kind = ArtifactKind::Widget {
            title: "chart".into(),
        };
        let good = "<div><script src=\"https://cdn.jsdelivr.net/npm/react\"></script></div>";
        assert!(matches!(
            verify(&kind, good, &limits),
            Verification::Passed { .. }
        ));
        let bad = "<div><script src=\"http://evil.example/x.js\"></script></div>";
        assert!(matches!(
            verify(&kind, bad, &limits),
            Verification::Failed(VerificationFailure::Script { .. })
        ));
    }

    #[test]
    fn an_svg_must_be_an_svg() {
        let limits = ArtifactLimits::default();
        let svg = ArtifactKind::Svg {
            title: "diagram".into(),
        };
        let good = "<svg viewBox=\"0 0 2 2\"><circle r=\"1\"/></svg>";
        assert!(matches!(
            verify(&svg, good, &limits),
            Verification::Passed { .. }
        ));
        let not_svg = "<div>x</div>";
        assert!(matches!(
            verify(&svg, not_svg, &limits),
            Verification::Failed(VerificationFailure::Structure { .. })
        ));
    }

    #[test]
    fn math_must_be_delimited() {
        let limits = ArtifactLimits::default();
        let kind = ArtifactKind::Math;
        assert!(matches!(
            verify(&kind, "$E = mc^2$", &limits),
            Verification::Passed { .. }
        ));
        assert!(matches!(
            verify(&kind, "E = mc^2", &limits),
            Verification::Failed(VerificationFailure::Math { .. })
        ));
    }

    #[test]
    fn a_table_agrees_with_its_declared_columns() {
        let limits = ArtifactLimits::default();
        let good = ArtifactKind::Table { columns: 2 };
        let body = "| one | two |\n| --- | --- |\n| a | b |";
        assert!(matches!(
            verify(&good, body, &limits),
            Verification::Passed { .. }
        ));
        let body = "| one | two | three |\n| --- | --- |\n| a | b | c |";
        assert!(matches!(
            verify(&good, body, &limits),
            Verification::Failed(VerificationFailure::Table { .. })
        ));
    }

    #[test]
    fn a_component_is_a_function_of_a_capitalized_name() {
        let limits = ArtifactLimits::default();
        let kind = ArtifactKind::ReactComponent {
            name: "Sparkline".into(),
        };
        let good = "function Sparkline({data}) { return <svg>{data}</svg>; }";
        assert!(matches!(
            verify(&kind, good, &limits),
            Verification::Passed { .. }
        ));
        let bad_name = ArtifactKind::ReactComponent {
            name: "sparkline".into(),
        };
        assert!(matches!(
            verify(&bad_name, good, &limits),
            Verification::Failed(VerificationFailure::Component { .. })
        ));
