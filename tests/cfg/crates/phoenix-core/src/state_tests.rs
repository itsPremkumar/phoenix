// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-core\src\state.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn terminal_run_states_are_frozen() {
        for state in [RunState::Completed, RunState::Failed, RunState::Cancelled] {
            assert!(state.is_terminal());
            assert!(state.allowed_targets().is_empty());
            assert!(state.transition_to(RunState::Running).is_err());
        }
    }

    #[test]
    fn completed_requires_verification_path() {
        // Running cannot jump straight to Completed from Created.
        assert!(RunState::Created
            .transition_to(RunState::Completed)
            .is_err());
        assert!(RunState::Running.transition_to(RunState::Verifying).is_ok());
        assert!(RunState::Verifying
            .transition_to(RunState::Completed)
            .is_ok());
    }

    #[test]
    fn every_non_terminal_state_has_a_way_out() {
        for state in [
            RunState::Created,
            RunState::Planning,
            RunState::AwaitingApproval,
            RunState::Ready,
            RunState::Running,
            RunState::WaitingDependency,
            RunState::WaitingTool,
            RunState::Verifying,
            RunState::Retrying,
            RunState::Paused,
        ] {
            assert!(
                !state.allowed_targets().is_empty(),
                "{} must not be a dead end",
                state.as_str()
            );
        }
