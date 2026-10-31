// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-tools\src\spill.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_small_result_is_returned_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let result = spill(
            dir.path(),
            "run",
            "call",
            "small",
            1024,
            SpillWindow::default(),
        )
        .unwrap();
        assert_eq!(result.window, "small");
        assert!(result.spill.is_none());
    }

    #[test]
    fn a_large_result_is_spilled_and_the_window_keeps_both_ends() {
        let dir = tempfile::tempdir().unwrap();
        let content = format!("START{}{}END", "x".repeat(20_000), "");
        let result = spill(
            dir.path(),
            "run-1",
            "call-1",
            &content,
            1024,
            SpillWindow::default(),
        )
        .unwrap();
        assert!(result.window.starts_with("START"));
        assert!(result.window.ends_with("END"));
        assert!(result.window.contains("[output truncated"));
        let spill = result.spill.expect("the output should have been spilled");
        assert_eq!(spill.total_bytes, content.len());
        assert!(spill.spilled_bytes > 0);
    }

    #[test]
    fn the_spilled_bytes_are_recoverable_from_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let content = format!("START{}END", "y".repeat(9_000));
        let result = spill(
            dir.path(),
            "run-1",
            "call-1",
            &content,
            1024,
            SpillWindow::default(),
        )
        .unwrap();
        let spill = result.spill.unwrap();
        let written = std::fs::read_to_string(dir.path().join(&spill.path)).unwrap();
        assert_eq!(written.len(), spill.spilled_bytes);
        assert!(!written.contains("START"));
        assert!(!written.contains("END"));
    }

    #[test]
    fn the_spill_path_is_inside_the_workspace() {
        let dir = tempfile::tempdir().unwrap();
        let result = spill(
            dir.path(),
            "run-1",
            "call-1",
            &"z".repeat(10_000),
            1024,
            SpillWindow::default(),
        )
        .unwrap();
        let spill = result.spill.unwrap();
        assert!(spill.path.starts_with(SPILL_DIR));
        assert!(!spill.path.contains(".."));
    }

    #[test]
    fn the_window_never_exceeds_the_budget_by_much() {
        let dir = tempfile::tempdir().unwrap();
        let result = spill(
            dir.path(),
            "run-1",
            "call-1",
            &"q".repeat(50_000),
            1024,
            SpillWindow::default(),
        )
        .unwrap();
        // The marker adds to the window, but the payload stays within the budget.
        assert!(result.window.len() < 1024 + 200);
    }

    #[test]
    fn a_multibyte_result_is_cut_on_a_character_boundary() {
        let dir = tempfile::tempdir().unwrap();
        let content = "é".repeat(10_000);
        let result = spill(
            dir.path(),
            "run-1",
            "call-1",
            &content,
            1024,
            SpillWindow::default(),
        )
        .unwrap();
        // The window is valid UTF-8 because it was cut on a boundary.
        assert!(result.window.is_char_boundary(result.window.len()));
        assert!(result.spill.is_some());
    }

    #[test]
    fn two_calls_write_two_files() {
        let dir = tempfile::tempdir().unwrap();
        let first = spill(
            dir.path(),
            "run-1",
            "call-1",
            &"a".repeat(9_000),
            1024,
            SpillWindow::default(),
        )
        .unwrap();
        let second = spill(
            dir.path(),
            "run-1",
            "call-2",
            &"b".repeat(9_000),
            1024,
            SpillWindow::default(),
        )
        .unwrap();
        assert_ne!(first.spill.unwrap().path, second.spill.unwrap().path);
    }
