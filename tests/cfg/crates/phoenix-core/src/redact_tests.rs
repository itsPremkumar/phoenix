// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-core\src\redact.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_secret_is_redacted_and_only_its_kind_is_reported() {
        let (text, kinds) = redact("the key is sk-abcdefghijklmnop");
        assert!(!text.contains("sk-abcdefghijklmnop"));
        assert!(text.contains("redacted"));
        assert_eq!(kinds, vec!["an API key".to_string()]);
    }

    #[test]
    fn an_answer_without_a_secret_is_untouched() {
        let (text, kinds) = redact("the parser reads the file twice");
        assert_eq!(text, "the parser reads the file twice");
        assert!(kinds.is_empty());
    }
