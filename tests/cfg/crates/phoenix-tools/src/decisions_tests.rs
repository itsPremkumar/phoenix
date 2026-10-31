// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-tools\src\decisions.rs
// original inline module name: tests

    use super::*;
    use serde_json::json;

    #[test]
    fn only_the_two_file_reads_are_cacheable() {
        assert!(is_cacheable("fs_read"));
        assert!(is_cacheable("fs_list_dir"));
        assert!(!is_cacheable("fs_write"));
        assert!(!is_cacheable("shell_exec"));
        assert!(!is_cacheable("fs_grep"));
        assert!(!is_cacheable("fs_find"));
    }

    #[test]
    fn a_missing_file_has_no_fingerprint() {
        let path = std::path::Path::new("this-file-does-not-exist-12345");
        assert!(fingerprint("fs_read", path).is_none());
    }

    #[test]
    fn a_file_has_a_fingerprint_that_changes_with_its_size() {
        let dir = std::env::temp_dir().join(format!(
            "phoenix-decision-fingerprint-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.txt");
        std::fs::write(&path, "one").unwrap();
        let first = fingerprint("fs_read", &path).expect("fingerprint");
        std::fs::write(&path, "one two three").unwrap();
        let second = fingerprint("fs_read", &path).expect("fingerprint");
        assert_ne!(first, second);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn the_cache_serves_a_repeated_read_in_live_mode() {
        let cache = new_cache(DecisionMode::Live);
        let arguments = json!({"path": "a.txt"});
        let output = resolve(&cache, "fs_read", &arguments, "fp", || async { ToolOutput::ok("the contents") }).await;
        assert_eq!(output.content, "the contents");
        let second = resolve(&cache, "fs_read", &arguments, "fp", || async { panic!("the work must not run again") }).await;
        assert_eq!(second.content, "the contents");
    }

    #[tokio::test]
    async fn the_cache_does_the_work_again_in_shadow_mode() {
        let cache = new_cache(DecisionMode::Shadow);
        let arguments = json!({"path": "a.txt"});
        resolve(&cache, "fs_read", &arguments, "fp", || async { ToolOutput::ok("first") }).await;
        let second = resolve(&cache, "fs_read", &arguments, "fp", || async { ToolOutput::ok("second") }).await;
        assert_eq!(second.content, "second");
    }

    #[tokio::test]
    async fn a_different_fingerprint_is_a_miss() {
        let cache = new_cache(DecisionMode::Live);
        let arguments = json!({"path": "a.txt"});
        resolve(&cache, "fs_read", &arguments, "fp-1", || async { ToolOutput::ok("first") }).await;
        let second = resolve(&cache, "fs_read", &arguments, "fp-2", || async { ToolOutput::ok("second") }).await;
        assert_eq!(second.content, "second");
    }
