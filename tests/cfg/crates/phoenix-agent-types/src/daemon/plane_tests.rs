// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-agent-types\src\daemon\plane.rs
// original inline module name: tests

    use super::*;

    /// The plane assignments the direct-attach path depends on.
    #[test]
    fn planes_match_ts() {
        for session in [
            "attach",
            "detach",
            "prompt",
            "prompt_and_wait",
            "get_state",
            "get_last_assistant_text",
            "start_side_question",
        ] {
            assert!(is_session_plane_daemon_command(session), "{session}");
        }
        for control in [
            "list",
            "get_direct_worker_transport",
            "create",
            "kill",
            "rename",
            "set_session_name",
            "shutdown",
            "restart",
            "retry_worker",
        ] {
            assert!(!is_session_plane_daemon_command(control), "{control}");
        }
        // Unknown commands never ride a peer link.
        assert!(!is_session_plane_daemon_command("not_a_command"));
