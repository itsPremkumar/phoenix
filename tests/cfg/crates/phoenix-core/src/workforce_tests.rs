// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-core\src\workforce.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn bot_state_machine_is_explicit() {
        assert!(BotState::Active.can_transition_to(BotState::Sleeping));
        assert!(BotState::Sleeping.can_transition_to(BotState::Active));
        assert!(BotState::Suspended.can_transition_to(BotState::Active));
        assert!(BotState::Active.can_transition_to(BotState::Archived));
        assert!(!BotState::Archived.can_transition_to(BotState::Active));
        assert!(BotState::Archived.is_terminal());
        assert!(BotState::Active.is_dispatchable());
        assert!(BotState::Sleeping.is_dispatchable());
        assert!(!BotState::Suspended.is_dispatchable());
        assert!(!BotState::Archived.is_dispatchable());
        assert!(BotState::parse("archived") == Some(BotState::Archived));
        assert!(BotState::parse("paused").is_none());
    }

    #[test]
    fn bot_transition_errors_name_both_states() {
        let error = BotState::Archived
            .transition_to(BotState::Active)
            .unwrap_err();
        let message = error.to_string();
        assert!(message.contains("archived"), "{message}");
        assert!(message.contains("active"), "{message}");
    }

    #[test]
    fn swarm_terminal_states_are_sealed() {
        for state in [
            SwarmState::Planning,
            SwarmState::Running,
            SwarmState::Paused,
            SwarmState::Aggregating,
        ] {
            assert!(!state.is_terminal(), "{}", state.as_str());
        }
        for state in [
            SwarmState::Completed,
            SwarmState::Failed,
            SwarmState::PartialSuccess,
            SwarmState::Cancelled,
            SwarmState::BudgetExhausted,
            SwarmState::Stalled,
        ] {
            assert!(state.is_terminal(), "{}", state.as_str());
            assert!(state.allowed_targets().is_empty());
        }
        assert!(SwarmState::Planning.can_transition_to(SwarmState::Running));
        assert!(SwarmState::Running.can_transition_to(SwarmState::Paused));
        assert!(SwarmState::Paused.can_transition_to(SwarmState::Running));
        assert!(SwarmState::Running.can_transition_to(SwarmState::PartialSuccess));
        assert!(!SwarmState::Planning.can_transition_to(SwarmState::Paused));
        assert!(!SwarmState::Completed.can_transition_to(SwarmState::Running));
