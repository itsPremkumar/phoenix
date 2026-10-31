// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-sandbox\src\linux.rs
// original inline module name: tests

    use super::*;

    fn root() -> PathBuf {
        std::env::temp_dir()
    }

    #[test]
    fn workspace_write_binds_roots_and_isolates_network() {
        let workspace = root();
        let mut policy = SandboxPolicy::workspace_write(vec![workspace.clone()]);
        policy.network_access = false;
        let args = bwrap_args(&policy, "cargo", &["test".into()]).unwrap();

        assert!(args.contains(&"--unshare-net".to_string()));
        assert!(args.contains(&"--unshare-user".to_string()));
        let bind = args
            .windows(3)
            .find(|w| w[0] == "--bind")
            .expect("a write bind");
        assert_eq!(bind[1], workspace.to_string_lossy());
        assert_eq!(bind[2], workspace.to_string_lossy());
        let separator = args.iter().position(|arg| arg == "--").unwrap();
        assert_eq!(
            &args[separator + 1..],
            &["cargo".to_string(), "test".into()]
        );
        // A read-only root must never be the target of a write bind.
        assert_eq!(
            args.windows(3).filter(|w| w[0] == "--bind").count(),
            1,
            "exactly one write bind"
        );
    }

    #[test]
    fn read_only_policy_has_no_write_binds() {
        let policy = SandboxPolicy::read_only();
        let args = bwrap_args(&policy, "ls", &[]).unwrap();
        assert!(!args.iter().any(|arg| arg == "--bind"));
    }

    #[test]
    fn the_syscall_filter_is_applied_unless_it_is_turned_off() {
        let policy = SandboxPolicy::read_only();
        let args = bwrap_args(&policy, "ls", &[]).unwrap();
        let seccomp = args
            .windows(2)
            .find(|w| w[0] == "--seccomp")
            .expect("the syscall filter");
        assert_eq!(seccomp[1], "10", "the default filter set");

        let mut without = policy.clone();
        without.seccomp = false;
        let args = bwrap_args(&without, "ls", &[]).unwrap();
        assert!(!args.iter().any(|arg| arg == "--seccomp"));
    }

    #[test]
    fn deny_read_files_are_masked_with_dev_null() {
        let deny = root().join("phoenix-bwrap-deny-file-test");
        std::fs::write(&deny, b"secret").unwrap();
        let mut policy = SandboxPolicy::read_only();
        policy.deny_read.push(deny.clone());
        let args = bwrap_args(&policy, "ls", &[]).unwrap();
        std::fs::remove_file(&deny).ok();

        let mask = args
            .windows(3)
            .find(|w| w[0] == "--ro-bind" && w[1] == "/dev/null")
            .expect("a mask bind");
        assert_eq!(mask[1], "/dev/null");
        assert_eq!(mask[2], deny.to_string_lossy());
    }

    #[test]
    fn relative_writable_roots_are_rejected() {
        let policy = SandboxPolicy::workspace_write(vec![PathBuf::from("relative/dir")]);
        let error = bwrap_args(&policy, "ls", &[]).unwrap_err();
        assert!(error.to_string().contains("not an absolute path"));
    }

    #[test]
    fn missing_writable_roots_are_rejected() {
        let missing = root().join("phoenix-bwrap-missing-root-test");
        std::fs::remove_dir_all(&missing).ok();
        let policy = SandboxPolicy::workspace_write(vec![missing]);
        let error = bwrap_args(&policy, "ls", &[]).unwrap_err();
        assert!(error.to_string().contains("does not exist"));
    }
