// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-web\src\browser.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_port_is_found() {
        assert!(free_port().is_some());
    }

    #[test]
    fn the_browser_search_does_not_panic() {
        let _ = find_browser();
    }
