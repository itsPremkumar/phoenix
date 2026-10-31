// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-cognition\src\coordination\tomind.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn trust_moves_toward_the_outcome_not_to_it() {
        // From the 0.5 start, one success lands at 0.6, not 1.0 — the EMA is the
        // point: a single lucky interaction does not make a reputation.
        let after_one = 0.5 * TRUST_PREVIOUS_WEIGHT + trust_signal(true) * (1.0 - TRUST_PREVIOUS_WEIGHT);
        assert!((after_one - 0.6).abs() < 1e-9);
        let after_two = after_one * TRUST_PREVIOUS_WEIGHT + trust_signal(true) * (1.0 - TRUST_PREVIOUS_WEIGHT);
        assert!((after_two - 0.68).abs() < 1e-9);
    }

    #[test]
    fn failures_pull_trust_down_symmetrically() {
        let after_one = 0.5 * TRUST_PREVIOUS_WEIGHT + trust_signal(false) * (1.0 - TRUST_PREVIOUS_WEIGHT);
        assert!((after_one - 0.4).abs() < 1e-9);
    }

    #[test]
    fn render_shows_trust_counts_and_skills() {
        let model = AgentModel {
            subject_agent: "bot-db".into(),
            observer_agent: "bot-main".into(),
            trust: 0.72,
            skill_tags: vec!["surrealdb".into(), "migrations".into()],
            reliability_events: serde_json::Value::Array(Vec::new()),
            collaboration_count: 9,
            updated_at: "2026-01-01T00:00:00Z".into(),
            notes: None,
        };
        let text = render(&[model], 4096);
        assert!(text.contains("- bot-db (trust 0.72, 9 collaborations; skills: surrealdb, migrations)"));
    }

    #[test]
    fn render_fits_the_budget() {
        let models: Vec<AgentModel> = (0..20)
            .map(|i| AgentModel {
                subject_agent: format!("agent-{i}"),
                observer_agent: "observer".into(),
                trust: 0.5,
                skill_tags: vec![],
                reliability_events: serde_json::Value::Array(Vec::new()),
                collaboration_count: i,
                updated_at: String::new(),
                notes: None,
            })
            .collect();
        let text = render(&models, 200);
        assert!(text.len() <= 200);
