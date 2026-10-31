// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-subagents\src\state.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn the_happy_path_walks_created_to_closed() {
        let mut state = SubagentState::Created;
        for next in [
            SubagentState::Routed,
            SubagentState::Authorized,
            SubagentState::Ready,
            SubagentState::Running,
            SubagentState::Verifying,
            SubagentState::Completed,
            SubagentState::Closed,
        ] {
            state = state.transition(next).expect("the happy path is legal");
        }
        assert_eq!(state, SubagentState::Closed);
        assert!(state.is_terminal());
        assert!(state.allowed_targets().is_empty());
    }

    #[test]
    fn closed_refuses_everything() {
        for next in [
            SubagentState::Running,
            SubagentState::Resumed,
            SubagentState::Completed,
            SubagentState::Closed,
        ] {
            let error = SubagentState::Closed
                .transition(next)
                .expect_err("closed is immutable history");
            assert!(error.to_string().contains("illegal transition"), "{error}");
        }
