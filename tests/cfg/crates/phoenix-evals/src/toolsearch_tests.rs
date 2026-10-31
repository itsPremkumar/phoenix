// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-evals\src\toolsearch.rs
// original inline module name: tests

    use super::*;

    fn names(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    #[test]
    fn a_tool_that_is_visible_needs_no_bridge() {
        let report = check(
            &names(&["fs_read", "fs_write", "web_search"]),
            &names(&["fs_read", "fs_write"]),
            &names(&["web_search"]),
        );
        assert!(report.ok());
        assert_eq!(report.visible, 2);
        assert_eq!(report.deferred, 1);
        assert_eq!(report.visible_ratio(), 2.0 / 3.0);
    }

    #[test]
    fn a_tool_that_is_behind_the_bridge_is_still_reachable() {
        let report = check(
            &names(&["fs_read", "web_search"]),
            &names(&["fs_read"]),
            &names(&["web_search"]),
        );
        assert!(report.ok());
        assert!(report.lost.is_empty());
    }

    #[test]
    fn a_tool_that_is_neither_visible_nor_findable_is_lost() {
        let report = check(
            &names(&["fs_read", "web_search"]),
            &names(&["fs_read"]),
            &names(&["fs_read"]),
        );
        assert!(!report.ok());
        assert_eq!(report.lost, vec!["web_search".to_string()]);
    }

    #[test]
    fn an_empty_catalogue_is_fine() {
        let report = check(&[], &[], &[]);
        assert!(report.ok());
        assert_eq!(report.visible_ratio(), 1.0);
    }

    #[test]
    fn the_catalogue_counts_each_tool_once() {
        let report = check(
            &names(&["fs_read"]),
            &names(&["fs_read"]),
            &names(&["fs_read"]),
        );
        assert_eq!(report.catalogue, 1);
        assert_eq!(report.visible, 1);
        assert_eq!(report.deferred, 0);
    }
