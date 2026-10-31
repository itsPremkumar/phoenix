// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-terminal-tool-display\src\lib.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn canonicalizes_edit_tool_names() {
        assert_eq!(canonical_tool_name("ApplyPatch"), "apply_patch");
        assert!(is_edit_tool_name("MultiEdit"));
        assert!(!is_edit_tool_name("read"));
    }

    #[test]
    fn summarizes_tool_errors() {
        assert_eq!(
            concise_tool_error_summary("Error: missing field `command`").as_deref(),
            Some("missing field `command`")
        );
        assert_eq!(
            concise_tool_error_summary("--- Command finished with exit code: 2 ---").as_deref(),
            Some("exit 2")
        );
    }

    #[test]
    fn structural_failure_regressions() {
        for (input, reason, code) in [
            (
                "Error: [selfdev] Error: source metadata was for /old/path",
                "source metadata was for /old/path",
                None,
            ),
            (
                "Error: error: Error: Unexpected string",
                "Unexpected string",
                None,
            ),
            (
                "[stderr] warning: unused variable\n[stderr] error[E0308]: mismatched types",
                "[E0308]: mismatched types",
                None,
            ),
            (
                "Command exited code101\nError: /src/main.rs: incorrect argument",
                "/src/main.rs: incorrect argument",
                Some(101),
            ),
            (
                "error: could not compile `demo` due to 1 previous error\nerror[E0308]: mismatched types",
                "[E0308]: mismatched types",
                None,
            ),
            ("Error: Command exited with code 101", "exit 101", Some(101)),
            ("Exit code: 2", "exit 2", Some(2)),
            (
                "Error: request failed\nCaused by:\n    0: opening /tmp/data\n    1: permission denied",
                "permission denied",
                None,
            ),
            (
                "thread 'main' panicked at src/main.rs:4:2:\nmissing configuration /etc/demo",
                "src/main.rs:4:2: missing configuration /etc/demo",
                None,
            ),
            (
                "Traceback (most recent call last):\n  File \"main.py\", line 3\nValueError: invalid value",
                "ValueError: invalid value",
                None,
            ),
            (
                "[tool timing: duration=3ms]\nError: [read] Failed: unavailable",
                "unavailable",
                None,
            ),
        ] {
            assert_eq!(
                parse_tool_failure(input),
                Some(ToolFailureSummary {
                    reason: reason.into(),
                    exit_code: code
                }),
                "{input}"
            );
            assert!(tool_output_looks_failed(input));
            assert_eq!(concise_tool_error_summary(input).as_deref(), Some(reason));
        }
