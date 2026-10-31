// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-sandbox\src\windows.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn quoting_matches_msvc_rules() {
        assert_eq!(quote_windows_arg("plain"), "plain");
        assert_eq!(quote_windows_arg("has space"), "\"has space\"");
        assert_eq!(quote_windows_arg(""), "\"\"");
        assert_eq!(quote_windows_arg("say \"hi\""), "\"say \\\"hi\\\"\"");
        assert_eq!(quote_windows_arg("trailing\\"), "trailing\\");
        assert_eq!(quote_windows_arg("path with\\"), "\"path with\\\\\"");
    }

    #[test]
    fn root_keys_are_lowercase_and_stripped() {
        let key = root_key(Path::new("C:\\Windows"));
        assert!(!key.starts_with(r"\\?\"));
        assert_eq!(key, key.to_lowercase());
    }

    #[test]
    fn random_sids_are_distinct_and_well_formed() {
        let first = random_sid_string();
        let second = random_sid_string();
        assert_ne!(first, second);
        assert!(first.starts_with("S-1-5-21-"));
        assert_eq!(first.split('-').count(), 8);
    }

    #[test]
    fn an_executable_inside_a_writable_root_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let program = root.join("tool.exe");
        std::fs::write(&program, b"MZ").unwrap();
        // The program lives inside a root the sandboxed child can write, so it could be
        // replaced between the check and the spawn.
        assert!(ensure_trusted_executable(&program, &[root.clone()]).is_err());
        // With no writable roots the same program is trusted.
        assert!(ensure_trusted_executable(&program, &[]).is_ok());
    }

    #[test]
    fn the_executable_is_resolved_on_the_path() {
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("phoenix-test-tool.exe");
        std::fs::write(&program, b"MZ").unwrap();
        let path = std::env::var_os("PATH").unwrap_or_default();
        let mut entries: Vec<std::path::PathBuf> = std::env::split_paths(&path).collect();
        entries.push(dir.path().to_path_buf());
        let with_program = std::env::join_paths(entries).unwrap();
        // SAFETY: the test sets the process-wide PATH for its own duration.
        unsafe { std::env::set_var("PATH", &with_program) };
        let resolved = resolve_executable("phoenix-test-tool").unwrap();
        assert_eq!(
            std::fs::canonicalize(resolved).unwrap(),
            std::fs::canonicalize(&program).unwrap()
        );
        unsafe { std::env::set_var("PATH", path) };
        assert!(resolve_executable("phoenix-test-tool-that-does-not-exist").is_err());
    }
