// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-cognition\src\maintenance\dream.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn truncate_respects_char_boundaries() {
        let text = "héllo wörld";
        let cut = truncate_for_rollup(text, 3);
        assert!(text.starts_with(&cut) && cut.len() <= 3);
        assert_eq!(truncate_for_rollup("short", 100), "short");
    }

    #[test]
    fn render_names_every_stage() {
        let report = DreamReport {
            facts_extracted: 4,
            reflections: 1,
            communities: 2,
            forgotten: 7,
            profiles_updated: 3,
            notes: vec!["extracted 4 facts".into()],
        };
        let text = render(&report);
        assert!(text.contains("4 facts"));
        assert!(text.contains("7 forgotten"));
        assert!(text.contains("extracted 4 facts"));
    }
