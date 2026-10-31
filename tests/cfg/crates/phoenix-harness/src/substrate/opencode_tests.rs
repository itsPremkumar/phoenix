// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-harness\src\substrate\opencode.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn the_jinja_contract_is_enforced() {
        // Exactly one placeholder, at the end.
        assert!(assert_jinja_safe("always on\n\n{{ instruction }}").is_ok());
        // Two placeholders.
        assert!(assert_jinja_safe("{{ instruction }}\n{{ instruction }}").is_err());
        // A stray brace pair.
        assert!(assert_jinja_safe("a {{ other }} thing\n\n{{ instruction }}").is_err());
        // A brace-percent statement.
        assert!(assert_jinja_safe("{% if x %}\n\n{{ instruction }}").is_err());
        // The placeholder is not at the end.
        assert!(assert_jinja_safe("{{ instruction }}\n\nmore text").is_err());
