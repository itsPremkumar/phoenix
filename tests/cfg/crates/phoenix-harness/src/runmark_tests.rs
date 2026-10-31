// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-harness\src\runmark.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_completion_is_reusable_and_a_tampered_one_is_not() {
        let dir = tempfile::tempdir().unwrap();
        let run_dir = dir.path().join("run");
        std::fs::create_dir_all(&run_dir).unwrap();
        std::fs::write(run_dir.join("deliverable.md"), "body").unwrap();

        assert!(!is_complete(&run_dir, None));
        mark_complete(&run_dir, "ns/task/base1", None, None).unwrap();
        assert!(is_complete(&run_dir, None));
        assert_eq!(why_not(&run_dir, None), "reusable");

        // A different configuration's fingerprint is not this marker's fingerprint.
        let other = dir.path().join("other-harness");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join("systemprompt.md"), "different").unwrap();
        assert!(!is_complete(&run_dir, Some(&other)));
        assert!(why_not(&run_dir, Some(&other)).contains("different configuration"));
    }

    #[test]
    fn a_partial_marker_is_never_written() {
        let dir = tempfile::tempdir().unwrap();
        // The temporary file is renamed into place; nothing partial is left readable.
        let entries: Vec<String> = std::fs::read_dir(dir.path())
            .unwrap()
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        assert!(entries.is_empty());
        mark_complete(dir.path(), "run", None, None).unwrap();
        let entries: Vec<String> = std::fs::read_dir(dir.path())
            .unwrap()
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(entries, vec![MARK.to_string()]);
    }

    #[test]
    fn a_base_rollout_and_a_harnessed_rollout_have_different_identities() {
        assert_eq!(harness_identity(None), "base");
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(harness_identity(Some(&dir.path().join("missing"))), "absent");
        std::fs::write(dir.path().join("guardrails.md"), "rule").unwrap();
        assert_ne!(harness_identity(Some(dir.path())), "base");
        assert!(is_byproduct(&dir.path().join("notes.pyc")));
        assert!(is_byproduct(&dir.path().join("__pycache__/x.pyc")));
        assert!(!is_byproduct(&dir.path().join("systemprompt.md")));
    }
