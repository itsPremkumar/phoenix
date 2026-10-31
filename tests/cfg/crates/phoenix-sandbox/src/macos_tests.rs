// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-sandbox\src\macos.rs
// original inline module name: tests

    use super::*;
    use std::path::PathBuf;

    #[test]
    fn workspace_write_grants_only_the_roots() {
        let policy = SandboxPolicy::workspace_write(vec![PathBuf::from("/Users/dev/project")]);
        let profile = seatbelt_profile(&policy);
        assert!(profile.starts_with("(version 1)\n(deny default)\n"));
        assert!(profile.contains("(allow file-read*)"));
        assert!(profile.contains("(allow file-write* (subpath \"/Users/dev/project\"))"));
        assert!(!profile.contains("(allow file-write*)\n"));
        assert!(profile.contains("(allow network-outbound)\n"));
    }

    #[test]
    fn read_only_grants_no_writes() {
        let policy = SandboxPolicy::read_only();
        let profile = seatbelt_profile(&policy);
        assert!(!profile.contains("(allow file-write* (subpath"));
    }

    #[test]
    fn deny_read_and_proxy_ports_render() {
        let mut policy = SandboxPolicy::read_only();
        policy.deny_read.push(PathBuf::from("/Users/dev/.secrets"));
        policy.allowed_hosts.push("example.com".into());
        policy.proxy = Some(crate::policy::ProxySettings {
            http_url: "http://127.0.0.1:3128".into(),
            socks_url: None,
            allow_local_binding: false,
        });
        policy.network_access = false;
        let profile = seatbelt_profile(&policy);
        assert!(profile.contains("(deny file-read* (subpath \"/Users/dev/.secrets\"))"));
        assert!(profile.contains("(allow network-outbound (remote ip \"localhost:3128\"))"));
        assert!(!profile.contains("(allow network-outbound)\n"));
    }

    #[test]
    fn args_place_the_profile_before_the_command() {
        let policy = SandboxPolicy::read_only();
        let args = seatbelt_args(&policy, "/bin/ls", &["-la".into()]);
        assert_eq!(args[0], "-p");
        assert_eq!(args[2], "--");
        assert_eq!(args[3], "/bin/ls");
        assert_eq!(args[4], "-la");
        assert_eq!(args.len(), 5);
    }
