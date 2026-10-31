// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-models\src\mixture.rs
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

    #[test]
    fn the_report_names_the_models_that_failed() {
        let mixture = Mixture {
            question: "why?".into(),
            perspectives: vec![
                Perspective {
                    model: "a".into(),
                    content: "because".into(),
                    ok: true,
                    error: None,
                    tokens: Some(10),
                    duration_ms: 1,
                },
                Perspective {
                    model: "b".into(),
                    content: String::new(),
                    ok: false,
                    error: Some("rate limited".into()),
                    tokens: None,
                    duration_ms: 1,
                },
            ],
            answered: 1,
            failed: 1,
            redactions: Vec::new(),
            total_duration_ms: 2,
        };
        let text = mixture.to_text();
        assert!(text.contains("[a]"));
        assert!(text.contains("[b] failed: rate limited"));
        assert!(text.contains("not a consensus"));
