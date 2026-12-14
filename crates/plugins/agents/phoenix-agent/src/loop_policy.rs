//! Resolved execution limits for one agent turn.
//!
//! The agent loop used to read bare literals (`32` goal turns, `3` self-heal
//! retries, `500` history messages). Those are policy, not algorithm: an
//! operator must be able to tune them per deployment without a rebuild, and a
//! directly constructed [`phoenix_config::AgentConfig`] must never be able to
//! produce a zero-iteration loop or an unbounded history read.

use phoenix_config::AgentConfig;

/// The limits one agent turn resolves from configuration.
///
/// Constructed once per turn from [`AgentConfig`]; the clamps are the last
/// line of defence for callers that build a config directly instead of loading
/// and validating it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AgentLoopPolicy {
    /// Model calls allowed in one turn (steps `0..=max_steps`).
    pub max_steps: usize,
    /// Turns the post-turn self-review goal loop may run.
    pub goal_loop_max_turns: usize,
    /// Self-heal retries allowed in one turn.
    pub self_heal_max_retries: usize,
    /// Messages loaded from the thread before compaction.
    pub history_message_limit: usize,
}

impl AgentLoopPolicy {
    /// Hard ceiling on model calls in one turn; matches `agent.max_steps`
    /// validation in `phoenix-config`.
    pub const MAX_STEPS_CEILING: usize = 200;

    #[must_use]
    pub fn from_config(config: &AgentConfig) -> Self {
        Self {
            max_steps: usize::try_from(config.max_steps)
                .unwrap_or(Self::MAX_STEPS_CEILING)
                .clamp(1, Self::MAX_STEPS_CEILING),
            goal_loop_max_turns: config.goal_loop_max_turns.max(1),
            self_heal_max_retries: config.self_heal_max_retries,
            history_message_limit: config.history_message_limit.max(1),
        }
    }
}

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
        let config = AgentConfig {
            goal_loop_max_turns: 7,
            self_heal_max_retries: 1,
            history_message_limit: 42,
            ..AgentConfig::default()
        };
        let policy = AgentLoopPolicy::from_config(&config);
        assert_eq!(policy.goal_loop_max_turns, 7);
        assert_eq!(policy.self_heal_max_retries, 1);
        assert_eq!(policy.history_message_limit, 42);
    }

    #[test]
    fn direct_construction_cannot_produce_a_zero_loop_or_unbounded_history() {
        let config = AgentConfig {
            max_steps: 0,
            goal_loop_max_turns: 0,
            history_message_limit: 0,
            ..AgentConfig::default()
        };
        let policy = AgentLoopPolicy::from_config(&config);
        assert_eq!(policy.max_steps, 1);
        assert_eq!(policy.goal_loop_max_turns, 1);
        assert_eq!(policy.history_message_limit, 1);
    }
}
