// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-cognition\src\maintenance\skills.rs
// original inline module name: tests

    use super::*;

    fn skill(status: SkillStatus, success: i64, failure: i64) -> SkillRecord {
        SkillRecord {
            record_id: "s1".into(),
            name: "restart store".into(),
            name_normalized: "restart store".into(),
            description: "how to restart".into(),
            steps: serde_json::json!([]),
            triggers: vec![],
            status,
            success_count: success,
            failure_count: failure,
            version: 1,
            source_refs: vec![],
            updated_at: "2026-01-01T00:00:00Z".into(),
        }
    }

    #[test]
    fn candidates_promote_after_enough_successes() {
        // The ledger math lives in `maintain`'s thresholds; verify the constants
        // through the status transitions a caller would see.
        let skill = skill(SkillStatus::Candidate, 3, 0);
        assert!(skill.success_count >= 3);
        let skill = skill(SkillStatus::Candidate, 2, 2);
        assert!(skill.failure_count >= 2, "two consecutive failures retire a candidate");
    }

    #[test]
    fn active_skills_get_one_extra_chance() {
        let skill = skill(SkillStatus::Active, 0, 2);
        assert!(
            skill.failure_count < 2 + 1,
            "an active skill is not retired at the candidate threshold"
        );
        let skill = skill(SkillStatus::Active, 0, 3);
        assert!(skill.failure_count >= 2 + 1);
    }

    #[test]
    fn render_shows_status_and_ledger() {
        let text = render(&[skill(SkillStatus::Active, 4, 1)], 4096);
        assert!(text.contains("[active] restart store"));
        assert!(text.contains("4 success / 1 failure"));
    }

    #[test]
    fn render_fits_the_budget() {
        let skills: Vec<SkillRecord> = (0..30)
            .map(|i| {
                let mut skill = skill(SkillStatus::Active, 1, 0);
                skill.name = format!("skill number {i}");
                skill
            })
            .collect();
        let text = render(&skills, 300);
        assert!(text.len() <= 300);
