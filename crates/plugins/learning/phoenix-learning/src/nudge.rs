use serde::{Deserialize, Serialize};

pub const DEFAULT_NUDGE_INTERVAL: u64 = 10;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NudgeConfig {
    pub memory_interval: u64,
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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NudgeState {
    pub memory_turns: u64,
    pub skill_turns: u64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NudgeDecision {
    pub memory: bool,
    pub skill: bool,
}

impl NudgeDecision {
    pub fn is_empty(&self) -> bool {
        !self.memory && !self.skill
    }
}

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

pub fn memory_nudge() -> &'static str {
    "[nudge] If this turn produced something durable — a decision, a preference, a fact about \
     the project that will still be true tomorrow — consider saving it as a memory. Skip anything \
     that is a one-off answer, anything you inferred about the user without them saying so, and \
     anything containing a secret."
}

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
        let mut state = hydrate(9, &config);
        let decision = tick(&mut state, &config);
        assert!(decision.memory);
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
