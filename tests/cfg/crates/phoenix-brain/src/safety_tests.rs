// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-brain\src\safety.rs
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
            Utc::now().timestamp_nanos_opt().unwrap_or_default(),
            sequence
        )
    }

    fn temp_root() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("phoenix-brain-safety-{}", unique_suffix()));
        fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    #[test]
    fn a_shrinking_write_is_refused_without_cleanup_intent() {
        let root = temp_root();
        fs::write(root.join("AGENTS.md"), "a long original body\n").unwrap();
        let error = write_brain_file(&root, "AGENTS.md", "short\n", WriteOptions::default())
            .expect_err("the shrink must be refused");
        assert!(matches!(error, SafetyError::ShrinkRefused { .. }));
        // The file is untouched.
        assert_eq!(
            fs::read_to_string(root.join("AGENTS.md")).unwrap(),
            "a long original body\n"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_shrinking_write_is_allowed_with_cleanup_intent() {
        let root = temp_root();
        fs::write(root.join("AGENTS.md"), "a long original body\n").unwrap();
        let outcome = write_brain_file(
            &root,
            "AGENTS.md",
            "short\n",
            WriteOptions {
                cleanup_intent: true,
                ..WriteOptions::default()
            },
        )
        .expect("written");
        assert!(outcome.shrank);
        assert_eq!(
            fs::read_to_string(root.join("AGENTS.md")).unwrap(),
            "short\n"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_growing_write_keeps_the_previous_contents_in_a_backup() {
        let root = temp_root();
        fs::write(root.join("AGENTS.md"), "first\n").unwrap();
        let outcome = write_brain_file(
            &root,
            "AGENTS.md",
            "first\nsecond\n",
            WriteOptions::default(),
        )
        .expect("written");
        let backup = outcome.backup.expect("a backup was taken");
        assert_eq!(fs::read_to_string(&backup.path).unwrap(), "first\n");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn the_backup_count_is_capped() {
        let root = temp_root();
        fs::write(root.join("AGENTS.md"), "0\n").unwrap();
        for index in 1..12 {
            write_brain_file(
                &root,
                "AGENTS.md",
                &format!("{index}\n"),
                WriteOptions {
                    max_backups: 3,
                    ..WriteOptions::default()
                },
            )
            .expect("written");
        }
        let backups = list_backups(&root, "AGENTS.md");
        assert!(backups.len() <= 3, "backups must be rotated");
        let _ = fs::remove_dir_all(&root);
