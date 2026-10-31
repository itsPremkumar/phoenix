// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-sandbox\src\wrap.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn full_access_policies_are_never_wrapped() {
        let error = wrap_command(&SandboxPolicy::unrestricted(), "ls", &[]).unwrap_err();
        assert!(error.to_string().contains("nothing to contain"));
    }

    #[cfg(windows)]
    #[test]
    fn deny_read_is_refused_on_windows() {
        let mut policy = SandboxPolicy::read_only();
        policy
            .deny_read
            .push(PathBuf::from("C:\\Users\\Public\\secrets"));
        let error = wrap_command(&policy, "cmd", &[]).unwrap_err();
        assert!(error.to_string().contains("deny-read"));
        assert!(error.to_string().contains("refusing to run unsandboxed"));
    }

    #[cfg(windows)]
    #[test]
    fn deny_network_is_refused_on_windows() {
        let mut policy = SandboxPolicy::workspace_write(vec![PathBuf::from("C:\\work")]);
        policy.network_access = false;
        let error = wrap_command(&policy, "cmd.exe", &[]).unwrap_err();
        assert!(error.to_string().contains("cannot enforce deny-network"));
        assert!(error.to_string().contains("refusing to run"));
    }

    #[cfg(windows)]
    #[test]
    fn windows_wrap_targets_the_helper_and_ships_the_policy() {
        let policy = SandboxPolicy::read_only();
        let Ok(command) = wrap_command(&policy, "cmd.exe", &["/c".into(), "echo hi".into()]) else {
            // Without a built helper binary the wrap must fail closed, never pass through.
            return;
        };
        assert!(command.program.ends_with("phoenix-sandbox-run.exe"));
        assert_eq!(command.args[0], "--");
        assert_eq!(command.args[1], "cmd.exe");
        let payload = command
            .env
            .iter()
            .find(|(key, _)| key == SANDBOX_POLICY_ENV)
            .map(|(_, value)| value)
            .expect("policy payload");
        let decoded: SandboxPolicy = serde_json::from_str(payload).unwrap();
        assert_eq!(decoded.scope, policy.scope);
    }
