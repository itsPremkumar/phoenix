// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-execpolicy\src\error.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn located_errors_render_the_file_position() {
        let error = Error::new("invalid decision: deny").or_location(ErrorLocation {
            path: "rules/default.rules".into(),
            position: TextPosition { line: 3, column: 5 },
        });
        assert_eq!(
            error.to_string(),
            "rules/default.rules:3:5: invalid decision: deny"
        );
