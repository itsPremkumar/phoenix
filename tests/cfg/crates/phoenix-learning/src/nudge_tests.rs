// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-learning\src\nudge.rs
// original inline module name: tests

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
