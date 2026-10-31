// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-cognition\src\maintenance\prospective.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn parse_trigger_reads_keywords_and_due_at() {
        let trigger = parse_trigger(r#"{"keywords": ["Release", "ship"], "due_at": "2026-01-02T03:04:05Z"}"#);
        assert_eq!(trigger.keywords, vec!["release", "ship"]);
        assert_eq!(trigger.due_at.as_deref(), Some("2026-01-02T03:04:05Z"));
    }

    #[test]
    fn parse_trigger_is_tolerant_of_garbage() {
        let trigger = parse_trigger("not json at all");
        assert!(trigger.keywords.is_empty());
        assert!(trigger.due_at.is_none());
        let trigger = parse_trigger("{}");
        assert!(trigger.keywords.is_empty());
    }

    #[test]
    fn keyword_matches_finds_the_earliest_match_case_insensitively() {
        let (keyword, at) = keyword_matches(
            "The Release notes mention SHIP day",
            &["ship".to_string(), "release".to_string()],
        )
        .expect("a match");
        assert_eq!(keyword, "release");
        assert_eq!(at, 4);
    }

    #[test]
    fn keyword_matches_returns_none_without_a_hit() {
        assert!(keyword_matches("nothing here", &["ship".to_string()]).is_none());
        assert!(keyword_matches("ship here", &[]).is_none());
    }

    #[test]
    fn render_names_the_intention_and_the_cue() {
        let hits = vec![CueHit {
            prospective_id: "p1".into(),
            cue: "release".into(),
            cue_kind: CueKind::Keyword,
            context_snippet: None,
        }];
        let text = render(&hits);
        assert_eq!(text, "* prospective p1 fired on keyword cue 'release'");
    }
