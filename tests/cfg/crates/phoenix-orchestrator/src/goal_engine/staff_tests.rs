// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-orchestrator\src\goal_engine\staff.rs
// original inline module name: tests

    use super::*;

    fn required(entries: &[(&str, usize)]) -> HashMap<String, usize> {
        entries
            .iter()
            .map(|(role, count)| (role.to_string(), *count))
            .collect()
    }

    #[test]
    fn deficits_spread_a_tight_budget_across_roles() {
        let demand = required(&[("coder", 5), ("reviewer", 5)]);
        let deficits = staffing_deficits(&demand, &[], 3);
        let coder = deficits.iter().find(|(role, _)| role == "coder").unwrap();
        let reviewer = deficits.iter().find(|(role, _)| role == "reviewer").unwrap();
        assert_eq!(coder.1 + reviewer.1, 3);
        assert_eq!(coder.1, 2, "the larger demand gets the larger share");
    }

    #[test]
    fn bot_names_are_stable_and_namespaced() {
        let name = autopilot_bot_name("coder", "0195c2a7-1b2c-7334-9f2e-deadbeef0001", 0);
        assert_eq!(name, "ap-coder-0195c2a7-0");
        let again = autopilot_bot_name("coder", "0195c2a7-1b2c-7334-9f2e-deadbeef0001", 0);
        assert_eq!(name, again);
    }

    #[test]
    fn swarm_names_are_bounded() {
        let name = autopilot_swarm_name(&"x".repeat(200));
        assert!(name.chars().count() < 64);
        assert!(name.starts_with("autopilot: "));
    }
