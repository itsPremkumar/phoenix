// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-subagents\src\role.rs
// original inline module name: tests

    use super::*;

    fn set(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_panel_has_exactly_the_platform_roles() {
        let roles = BuiltInRoles::all();
        let ids: Vec<&str> = roles.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(
            ids,
            vec![
                "general",
                "researcher",
                "planner",
                "architect",
                "coder",
                "reviewer",
                "tester"
            ]
        );
    }

    #[test]
    fn roles_carry_unique_ids_and_a_focus() {
        let mut ids: Vec<String> = BuiltInRoles::all().into_iter().map(|r| r.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), 7);
        for role in BuiltInRoles::all() {
            assert!(!role.prompt_focus.trim().is_empty(), "{} has a focus", role.id);
        }
