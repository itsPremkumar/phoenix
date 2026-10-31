// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-letta\src\dreaming.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_dream_is_not_due_while_it_is_off() {
        let mut settings = DreamSettings::default();
        settings.enabled = false;
        let counter = DreamCounter { steps: 1_000 };
        assert!(!counter.is_due(&settings, false));
    }

    #[test]
    fn a_dream_is_due_after_the_step_interval() {
        let mut settings = DreamSettings::default();
        settings.enabled = true;
        settings.trigger = DreamTrigger::Steps;
        settings.interval_steps = 3;
        let mut counter = DreamCounter::default();
        assert!(!counter.is_due(&settings, false));
        counter.record_step();
        assert!(!counter.is_due(&settings, false));
        counter.record_step();
        counter.record_step();
        assert!(counter.is_due(&settings, false));
    }

    #[test]
    fn a_compaction_triggers_a_dream_when_it_is_asked_for() {
        let mut settings = DreamSettings::default();
        settings.enabled = true;
        settings.on_compaction = true;
        let counter = DreamCounter::default();
        assert!(counter.is_due(&settings, true));

        settings.on_compaction = false;
        assert!(!counter.is_due(&settings, true));
    }

    #[test]
    fn a_finished_dream_resets_the_counter() {
        let mut counter = DreamCounter::default();
        counter.record_step();
        counter.record_step();
        assert_eq!(counter.steps(), 2);
        counter.reset();
        assert_eq!(counter.steps(), 0);
    }

    #[test]
    fn a_trigger_round_trips() {
        for trigger in [
            DreamTrigger::Steps,
            DreamTrigger::Compaction,
            DreamTrigger::Scheduled,
            DreamTrigger::Manual,
        ] {
            assert_eq!(DreamTrigger::parse(trigger.as_str()), Some(trigger));
        }
        assert_eq!(DreamTrigger::parse("nonsense"), None);
    }
