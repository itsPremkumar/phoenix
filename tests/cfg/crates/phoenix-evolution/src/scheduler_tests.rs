// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-evolution\src\scheduler.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_target_can_only_be_held_by_one_job() {
        let scheduler = EvolutionScheduler::new(4);
        let _first = scheduler.claim("job-1", "skill:release").unwrap();
        let error = scheduler.claim("job-2", "skill:release").unwrap_err();
        assert!(matches!(error, EvolutionError::TargetBusy { .. }));
    }

    #[test]
    fn a_different_target_is_allowed() {
        let scheduler = EvolutionScheduler::new(4);
        let _first = scheduler.claim("job-1", "skill:release").unwrap();
        assert!(scheduler.claim("job-2", "skill:other").is_ok());
    }

    #[test]
    fn the_concurrency_limit_is_enforced() {
        let scheduler = EvolutionScheduler::new(1);
        let _first = scheduler.claim("job-1", "skill:release").unwrap();
        let error = scheduler.claim("job-2", "skill:other").unwrap_err();
        assert!(matches!(error, EvolutionError::BudgetExhausted(_)));
    }

    #[test]
    fn finishing_a_job_releases_its_target() {
        let scheduler = EvolutionScheduler::new(1);
        let _first = scheduler.claim("job-1", "skill:release").unwrap();
        scheduler.finish("job-1", "skill:release", JobState::Completed, None);
        assert_eq!(scheduler.running(), 0);
        assert!(scheduler.claim("job-2", "skill:release").is_ok());
    }

    #[test]
    fn a_job_can_be_cancelled_while_it_runs() {
        let scheduler = EvolutionScheduler::new(2);
        let handle = scheduler.claim("job-1", "skill:release").unwrap();
        assert!(!handle.is_cancelled());
        handle.cancel();
        assert!(handle.is_cancelled());
        scheduler.finish("job-1", "skill:release", JobState::Cancelled, None);
        assert_eq!(scheduler.job("job-1").unwrap().state, JobState::Cancelled);
    }

    #[test]
    fn cancelling_a_finished_job_is_refused() {
        let scheduler = EvolutionScheduler::new(2);
        let _handle = scheduler.claim("job-1", "skill:release").unwrap();
        scheduler.finish("job-1", "skill:release", JobState::Completed, None);
        assert!(scheduler.cancel("job-1").is_err());
    }
