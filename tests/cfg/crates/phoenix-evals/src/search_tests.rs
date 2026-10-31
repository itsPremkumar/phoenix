// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-evals\src\search.rs
// original inline module name: tests

    use super::*;

    fn healthy() -> IndexFacts {
        IndexFacts {
            index_exists: true,
            insert_trigger: true,
            delete_trigger: true,
            update_trigger: true,
            finds_new_rows: true,
            forgets_deleted_rows: true,
        }
    }

    #[test]
    fn a_healthy_index_passes_every_check() {
        let report = check(&healthy());
        assert!(report.ok());
        assert!(report.failures().is_empty());
    }

    #[test]
    fn a_missing_delete_trigger_is_reported() {
        let mut facts = healthy();
        facts.delete_trigger = false;
        let report = check(&facts);
        assert!(!report.ok());
        let failures = report.failures();
        assert_eq!(failures.len(), 1);
        assert!(failures[0]
            .detail
            .as_deref()
            .unwrap()
            .contains("deleted row"));
    }

    #[test]
    fn a_missing_index_is_reported() {
        let mut facts = healthy();
        facts.index_exists = false;
        let report = check(&facts);
        assert!(!report.ok());
    }

    #[test]
    fn an_index_that_forgets_deletions_is_reported() {
        let mut facts = healthy();
        facts.forgets_deleted_rows = false;
        let report = check(&facts);
        assert!(!report.ok());
        assert!(report
            .failures()
            .iter()
            .any(|check| check.name.contains("deleted row is forgotten")));
    }

    #[test]
    fn every_failure_is_reported_not_just_the_first() {
        let facts = IndexFacts::default();
        let report = check(&facts);
        assert_eq!(report.failures().len(), 6);
    }
