// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-core\src\invariants.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_registry_with_no_checks_is_healthy() {
        let report = InvariantRegistry::new().check_all();
        assert!(report.healthy);
        assert!(report.failures.is_empty());
    }

    #[test]
    fn a_failing_check_is_named() {
        let mut registry = InvariantRegistry::new();
        registry.register(InvariantCheck::new(
            "core.taxonomy",
            "the taxonomy is complete",
            || Err("a class has no rule".to_string()),
        ));
        let report = registry.check_all();
        assert!(!report.healthy);
        assert_eq!(report.failures.len(), 1);
        assert!(report.failures[0].starts_with("core.taxonomy:"));
    }

    #[test]
    fn a_panicking_check_is_a_failure_rather_than_an_absence_of_one() {
        let mut registry = InvariantRegistry::new();
        registry.register(InvariantCheck::new(
            "core.broken",
            "a check that cannot be read",
            || panic!("the check is broken"),
        ));
        let report = registry.check_all();
        assert!(!report.healthy);
        assert!(report.failures[0].contains("panicked"));
    }

    #[test]
    fn a_name_that_is_registered_twice_is_one_check() {
        let mut registry = InvariantRegistry::new();
        registry.register(InvariantCheck::new("a", "the first", || Ok(())));
        registry.register(InvariantCheck::new("a", "the second", || Ok(())));
        assert_eq!(registry.len(), 1);
        assert_eq!(registry.names(), vec!["a".to_string()]);
    }
