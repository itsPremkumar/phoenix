// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-tools\src\brain_tools.rs
// original inline module name: tests

    use super::*;
    use std::fs;

    /// A unique suffix for a temporary directory.
    ///
    /// The clock alone is not enough: Windows' system clock has a coarse resolution, so
    /// two tests that start in the same tick would pick the same directory.
    fn unique_suffix() -> String {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let sequence = COUNTER.fetch_add(1, Ordering::Relaxed);
        format!(
            "{}-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default(),
            sequence
        )
    }

    fn temp_root() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("phoenix-brain-tool-{}", unique_suffix()));
        fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    #[test]
    fn a_directive_file_is_returned_in_full() {
        let root = temp_root();
        fs::write(root.join("CODE.md"), "> **Owns:** standards\n\nUse rustfmt.\n").unwrap();
        let output = execute_load_brain_file(&root, "CODE.md");
        assert!(!output.is_error);
        assert!(output.content.contains("Use rustfmt."));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn an_unknown_file_is_an_error_not_an_empty_result() {
        let root = temp_root();
        let output = execute_load_brain_file(&root, "NOPE.md");
        assert!(output.is_error);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_path_in_the_name_is_refused() {
        let root = temp_root();
        let output = execute_load_brain_file(&root, "../../etc/passwd");
        assert!(output.is_error);
        let _ = fs::remove_dir_all(&root);
    }
