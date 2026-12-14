//! Resolved execution limits for one agent turn.
//!
//! The agent loop used to read bare literals (`32` goal turns, `3` self-heal
//! retries, `500` history messages). Those are policy, not algorithm: an
//! operator must be able to tune them per deployment without a rebuild, and a
//! directly constructed [`phoenix_config::AgentConfig`] must never be able to
//! produce a zero-iteration loop or an unbounded history read.

#[cfg(test)]
mod tests {
    use phoenix_config::AgentConfig;

    use super::AgentLoopPolicy;

    #[test]
    fn defaults_match_the_previous_constants() {
        let config = AgentConfig::default();
        let policy = AgentLoopPolicy::from_config(&config);
        assert_eq!(policy.goal_loop_max_turns, 32);
        assert_eq!(policy.self_heal_max_retries, 3);
        assert_eq!(policy.history_message_limit, 500);
        assert_eq!(
            policy.max_steps,
            usize::try_from(config.max_steps).unwrap().clamp(1, 200)
        );
    }

    #[test]
    fn configured_values_are_used() {
        let mut config = AgentConfig::default();
        config.goal_loop_max_turns = 7;
        config.self_heal_max_retries = 1;
        config.history_message_limit = 42;
        let policy = AgentLoopPolicy::from_config(&config);
        assert_eq!(policy.goal_loop_max_turns, 7);
        assert_eq!(policy.self_heal_max_retries, 1);
        assert_eq!(policy.history_message_limit, 42);
    }

    #[test]
    fn direct_construction_cannot_produce_a_zero_loop_or_unbounded_history() {
        let mut config = AgentConfig::default();
        config.max_steps = 0;
        config.goal_loop_max_turns = 0;
        config.history_message_limit = 0;
        let policy = AgentLoopPolicy::from_config(&config);
        assert_eq!(policy.max_steps, 1);
        assert_eq!(policy.goal_loop_max_turns, 1);
        assert_eq!(policy.history_message_limit, 1);
    }
}
