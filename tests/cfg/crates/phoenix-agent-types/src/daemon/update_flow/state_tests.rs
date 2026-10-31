// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-agent-types\src\daemon\update_flow\state.rs
// original inline module name: tests

    use super::*;

    /// The spec §4 state diagram as an explicit adjacency list: every
    /// listed edge must be legal, every other pair not.
    const SPEC_EDGES: &[(UpdateState, UpdateState)] = &[
        (UpdateState::Acquire, UpdateState::Join),
        (UpdateState::Acquire, UpdateState::Planning),
        (UpdateState::Planning, UpdateState::Downloading),
        (UpdateState::Planning, UpdateState::Skipped),
        (UpdateState::Planning, UpdateState::Rollback),
        (UpdateState::Downloading, UpdateState::Staged),
        (UpdateState::Downloading, UpdateState::Aborted),
        (UpdateState::Staged, UpdateState::Preparing),
        (UpdateState::Staged, UpdateState::Aborted),
        (UpdateState::Preparing, UpdateState::Prepared),
        (UpdateState::Preparing, UpdateState::Aborted),
        (UpdateState::Prepared, UpdateState::Stopping),
        (UpdateState::Prepared, UpdateState::Aborted),
        (UpdateState::Stopping, UpdateState::Stopped),
        (UpdateState::Stopping, UpdateState::Aborted),
        (UpdateState::Stopped, UpdateState::Activating),
        (UpdateState::Stopped, UpdateState::Rollback),
        (UpdateState::Activating, UpdateState::Booting),
        (UpdateState::Activating, UpdateState::Rollback),
        (UpdateState::Booting, UpdateState::Restoring),
        (UpdateState::Booting, UpdateState::Rollback),
        (UpdateState::Rollback, UpdateState::Booting),
        (UpdateState::Rollback, UpdateState::Failed),
        (UpdateState::Restoring, UpdateState::Complete),
    ];

    const ALL: &[UpdateState] = &[
        UpdateState::Acquire,
        UpdateState::Join,
        UpdateState::Planning,
        UpdateState::Downloading,
        UpdateState::Staged,
        UpdateState::Preparing,
        UpdateState::Prepared,
        UpdateState::Stopping,
        UpdateState::Stopped,
        UpdateState::Activating,
        UpdateState::Booting,
        UpdateState::Restoring,
        UpdateState::Rollback,
        UpdateState::Complete,
        UpdateState::Skipped,
        UpdateState::Aborted,
        UpdateState::Failed,
    ];

    #[test]
    fn transition_table_matches_spec_exactly() {
        for from in ALL {
            for to in ALL {
                let allowed = update_transition_allowed(*from, *to);
                let expected = SPEC_EDGES.contains(&(*from, *to));
                assert_eq!(
                    allowed, expected,
                    "transition {from:?} -> {to:?}: allowed={allowed}, spec={expected}"
                );
            }
