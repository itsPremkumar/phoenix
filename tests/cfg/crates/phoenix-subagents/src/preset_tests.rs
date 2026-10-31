// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-subagents\src\preset.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn deep_research_keeps_its_shipped_meaning() {
        let preset = BuiltInPresets::deep_research();
        assert_eq!(preset.id, "deep-research");
        assert_eq!(preset.role, "researcher");
        assert_eq!(preset.max_steps, 150);
        assert_eq!(preset.guidelines.len(), 4);
        assert!(preset.soul.starts_with("You are a research specialist."));
    }

    #[test]
    fn every_preset_has_a_clean_id_role_and_budget() {
        for preset in BuiltInPresets::all() {
            assert!(!preset.id.trim().is_empty(), "{} has an id", preset.id);
            assert_eq!(preset.id, preset.id.trim().to_lowercase());
            assert!(!preset.role.trim().is_empty());
            assert!(preset.max_steps > 0);
            assert_eq!(
                preset.resolved_budget().max_steps,
                Some(preset.max_steps),
                "{} folds its step ceiling into its budget",
                preset.id
            );
        }
