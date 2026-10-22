//! Periodic nudges.
//!
//! An agent that finishes a task and then forgets everything has no learning loop. Two
//! nudges fix that:
//!
//! - the **memory nudge** reminds the agent, every *n* turns, that something durable may be
//!   worth persisting;
//! - the **skill nudge** reminds it, every *n* turns, that a reusable procedure may be worth
//!   saving as a skill.
//!
//! Both counters hydrate from persisted history. A session that is resumed after an hour must
//! not fire a nudge on its first turn just because its in-memory counter starts at zero — the
//! nudge belongs to the *conversation*, not to the process.

use serde::{Deserialize, Serialize};

/// The default number of turns between nudges.
pub const DEFAULT_NUDGE_INTERVAL: u64 = 10;

/// The nudge settings.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NudgeConfig {
    /// How many turns pass between memory nudges. `0` disables the memory nudge.
    pub memory_interval: u64,
    /// How many turns pass between skill nudges. `0` disables the skill nudge.
    pub skill_interval: u64,
}

impl Default for NudgeConfig {
    fn default() -> Self {
        Self {
            memory_interval: DEFAULT_NUDGE_INTERVAL,
            skill_interval: DEFAULT_NUDGE_INTERVAL,
        }
    }
}

/// The nudge counters for one conversation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NudgeState {
    /// Turns since the last memory nudge.
    pub memory_turns: u64,
    /// Turns since the last skill nudge.
    pub skill_turns: u64,
}

/// What the counters say should happen on this turn.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NudgeDecision {
    /// The agent should be reminded to persist something durable.
    pub memory: bool,
    /// The agent should be reminded to consider saving a skill.
    pub skill: bool,
}

impl NudgeDecision {
    /// Whether anything should be said at all.
    pub fn is_empty(&self) -> bool {
        !self.memory && !self.skill
    }
}

/// Advance the counters by one turn and report what is due.
///
/// The counters are advanced *before* the decision is reported, so a nudge fires exactly
/// once per interval even if the turn is retried.
pub fn tick(state: &mut NudgeState, config: &NudgeConfig) -> NudgeDecision {
    let mut decision = NudgeDecision::default();
    if config.memory_interval > 0 {
        state.memory_turns += 1;
        if state.memory_turns >= config.memory_interval {
            state.memory_turns = 0;
            decision.memory = true;
        }
    }
    if config.skill_interval > 0 {
        state.skill_turns += 1;
        if state.skill_turns >= config.skill_interval {
            state.skill_turns = 0;
            decision.skill = true;
        }
    }
    decision
}

/// Hydrate the counters from the number of turns already in the conversation.
///
/// The counter resumes at the point in the interval it had reached, so a resumed session
/// does not fire a nudge immediately.
pub fn hydrate(prior_turns: u64, config: &NudgeConfig) -> NudgeState {
    NudgeState {
        memory_turns: config
            .memory_interval
            .min(prior_turns % config.memory_interval.max(1))
            % config.memory_interval.max(1),
        skill_turns: config
            .skill_interval
            .min(prior_turns % config.skill_interval.max(1))
            % config.skill_interval.max(1),
    }
}

/// The memory nudge text.
///
/// It rides the *user* message, never the system prompt. A system prompt that changes
/// mid-conversation invalidates the provider's prompt cache for no reason, and the nudge is
/// not a rule — it is a suggestion.
pub fn memory_nudge() -> &'static str {
    "[nudge] If this turn produced something durable — a decision, a preference, a fact about \
     the project that will still be true tomorrow — consider saving it as a memory. Skip anything \
     that is a one-off answer, anything you inferred about the user without them saying so, and \
     anything containing a secret."
}

/// The skill nudge text.
pub fn skill_nudge() -> &'static str {
    "[nudge] If you just worked through a procedure that is likely to recur — a build, a \
     release, a debugging dance, a specific API — consider saving it as a skill so the next \
     occurrence is cheaper. Only save it if the steps are actually reusable, and keep it free of \
     one-off specifics and secrets."
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_nudge_fires_on_the_configured_turn() {
        let config = NudgeConfig {
            memory_interval: 3,
            skill_interval: 5,
        };
        let mut state = NudgeState::default();
        assert!(tick(&mut state, &config).is_empty());
        assert!(tick(&mut state, &config).is_empty());
        let decision = tick(&mut state, &config);
        assert!(decision.memory);
        assert!(!decision.skill);
    }

    #[test]
    fn the_two_nudges_fire_independently() {
        let config = NudgeConfig {
            memory_interval: 2,
            skill_interval: 3,
        };
        let mut state = NudgeState::default();
        assert!(!tick(&mut state, &config).memory);
        assert!(tick(&mut state, &config).memory);
        let decision = tick(&mut state, &config);
        assert!(!decision.memory);
        assert!(decision.skill);
    }

    #[test]
    fn a_disabled_nudge_never_fires() {
        let config = NudgeConfig {
            memory_interval: 0,
            skill_interval: 0,
        };
        let mut state = NudgeState::default();
        for _ in 0..100 {
            assert!(tick(&mut state, &config).is_empty());
        }
    }

    #[test]
    fn a_nudge_fires_exactly_once_per_interval() {
        let config = NudgeConfig {
            memory_interval: 4,
            skill_interval: 0,
        };
        let mut state = NudgeState::default();
        let mut fired = 0;
        for _ in 0..12 {
            if tick(&mut state, &config).memory {
                fired += 1;
            }
        }
        assert_eq!(fired, 3);
    }

    #[test]
    fn a_hydrated_counter_does_not_fire_immediately() {
        let config = NudgeConfig {
            memory_interval: 10,
            skill_interval: 10,
        };
        // A conversation that already had 9 turns: the next turn is the tenth, so the nudge
        // is due now — and only now.
        let mut state = hydrate(9, &config);
        let decision = tick(&mut state, &config);
        assert!(decision.memory);
        // A conversation that already had 3 turns: the counter resumes at 3.
        let mut state = hydrate(3, &config);
        assert!(!tick(&mut state, &config).memory);
    }

    #[test]
    fn hydration_is_idempotent_for_a_fresh_conversation() {
        let config = NudgeConfig::default();
        assert_eq!(hydrate(0, &config), NudgeState::default());
    }

    #[test]
    fn the_nudge_texts_mention_the_boundary() {
        assert!(memory_nudge().contains("durable"));
        assert!(memory_nudge().contains("secret"));
        assert!(skill_nudge().contains("skill"));
    }
}
