// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-orchestrator\src\goal_engine\mod.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn staffing_deficits_respect_existing_bots_and_caps() {
        // Two coder tasks, one active coder bot: deficit one.
        let required = [("coder".to_string(), 2usize)].into_iter().collect();
        let active = vec![("bot-1", "coder"), ("bot-2", "reviewer")];
        let deficits = staff::staffing_deficits(&required, &active, 8);
        assert_eq!(deficits, vec![("coder".to_string(), 1)]);

        // No active bots at all: deficit equals demand.
        let deficits = staff::staffing_deficits(&required, &[], 8);
        assert_eq!(deficits, vec![("coder".to_string(), 2)]);

        // Surplus bots: nothing to create.
        let active = vec![("bot-1", "coder"), ("bot-2", "coder"), ("bot-3", "coder")];
        let deficits = staff::staffing_deficits(&required, &active, 8);
        assert!(deficits.is_empty());

        // The per-goal creation cap bounds the deficit.
        let deficits = staff::staffing_deficits(&required, &[], 1);
        assert_eq!(deficits, vec![("coder".to_string(), 1)]);
    }

    #[test]
    fn role_rotation_changes_discipline() {
        assert_eq!(staff::rotate_role("coder"), "architect");
        assert_eq!(staff::rotate_role("architect"), "coder");
        assert_eq!(staff::rotate_role("researcher"), "planner");
        assert_eq!(staff::rotate_role("wizard"), "general");
    }

    #[tokio::test]
    async fn status_roundtrip_defaults() {
        // The pure-status path without a store: engine internals only.
        let status = EngineStatus {
            running: true,
            ticks: 0,
            last_tick_at: None,
            last_tick_note: None,
            goals: Vec::new(),
        };
        assert!(status.goals.is_empty());
    }
