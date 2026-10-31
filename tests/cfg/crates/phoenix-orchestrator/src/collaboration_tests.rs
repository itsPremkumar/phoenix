// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-orchestrator\src\collaboration.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn modes_round_trip_and_reject_unknown_names() {
        for mode in [
            CollaborationMode::Single,
            CollaborationMode::Pair,
            CollaborationMode::Swarm,
        ] {
            assert_eq!(CollaborationMode::parse(mode.as_str()).unwrap(), mode);
        }
        assert!(CollaborationMode::parse("nonsense").is_err());
    }

    #[test]
    fn only_the_pair_mode_needs_a_reviewer() {
        assert!(!CollaborationMode::Single.needs_reviewer());
        assert!(CollaborationMode::Pair.needs_reviewer());
        assert!(!CollaborationMode::Swarm.needs_reviewer());
    }
