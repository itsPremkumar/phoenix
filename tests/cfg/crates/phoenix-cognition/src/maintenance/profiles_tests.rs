// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-cognition\src\maintenance\profiles.rs
// original inline module name: tests

    use super::*;

    fn fact(text: &str) -> ProfileFact {
        ProfileFact {
            text: text.into(),
            source_ref: None,
            confidence: 0.6,
            observed_at: "2026-01-01T00:00:00Z".into(),
        }
    }

    fn profile(facts: Vec<ProfileFact>, summary: &str) -> ProfileRecord {
        ProfileRecord {
            record_id: "p".into(),
            subject: "alice".into(),
            kind: ProfileKind::User,
            display_name: None,
            summary: summary.into(),
            facts,
            version: 1,
            source_refs: Vec::new(),
            updated_at: "2026-01-01T00:00:00Z".into(),
        }
    }

    #[test]
    fn extractive_summary_counts_the_rest() {
        let text = extractive_summary(&profile(vec![fact("a"), fact("b"), fact("c")], ""));
        assert_eq!(text, "a (+2 more facts)");
        assert_eq!(extractive_summary(&profile(vec![fact("only")], "")), "only");
    }

    #[test]
    fn render_shows_subject_kind_summary_and_facts() {
        let record = profile(vec![fact("prefers tabs")], "A careful engineer.");
        let text = render(&[record], 4096);
        assert!(text.contains("## alice (user)"));
        assert!(text.contains("A careful engineer."));
        assert!(text.contains("- prefers tabs"));
    }

    #[test]
    fn render_trims_to_the_budget() {
        let long: Vec<ProfileFact> = (0..50).map(|i| fact(&format!("fact number {i}"))).collect();
        let text = render(&[profile(long, "")], 200);
        assert!(text.len() <= 200, "got {} bytes", text.len());
    }
