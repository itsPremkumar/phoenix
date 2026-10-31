// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-sandbox\src\policy.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn validate_rejects_weakened_policies() {
        let mut policy = SandboxPolicy::workspace_write(Vec::new());
        assert!(policy.validate().is_err());

        policy = SandboxPolicy::workspace_write(vec![PathBuf::from("C:\\work")]);
        policy.validate().unwrap();

        policy.allowed_hosts.push("example.com".into());
        assert!(policy.validate().is_err());
        policy.proxy = Some(ProxySettings {
            http_url: "http://127.0.0.1:3128".into(),
            socks_url: None,
            allow_local_binding: false,
        });
        policy.validate().unwrap();

        let read_only = SandboxPolicy::read_only();
        read_only.clone().validate().unwrap();
        let mut broken = read_only;
        broken.writable_roots.push(PathBuf::from("/tmp"));
        assert!(broken.validate().is_err());
    }

    #[test]
    fn scope_round_trips_through_kebab_case() {
        for scope in [
            SandboxScope::ReadOnly,
            SandboxScope::WorkspaceWrite,
            SandboxScope::DangerFullAccess,
        ] {
            let encoded = serde_json::to_string(&scope).unwrap();
            assert_eq!(
                SandboxScope::parse(encoded.trim_matches('"')).unwrap(),
                scope
            );
        }
        assert_eq!(SandboxScope::parse("nonsense"), None);
    }

    #[test]
    fn workspace_write_deduplicates_roots() {
        let policy = SandboxPolicy::workspace_write(vec![
            PathBuf::from("/a"),
            PathBuf::from("/a"),
            PathBuf::from("/b"),
        ]);
        assert_eq!(policy.writable_roots.len(), 2);
        assert!(policy.allows_write(std::path::Path::new("/a")));
        assert!(!policy.allows_write(std::path::Path::new("/c")));
        assert!(!SandboxPolicy::read_only().allows_write(std::path::Path::new("/a")));
    }
