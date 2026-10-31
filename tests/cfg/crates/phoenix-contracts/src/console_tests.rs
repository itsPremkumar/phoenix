// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-contracts\src\console.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_cost_in_micros_reads_as_the_console_s_currency() {
        assert_eq!(cost_in_currency(0), Some(0.0));
        assert_eq!(cost_in_currency(1_500_000), Some(1.5));
        assert_eq!(cost_in_currency(250), Some(0.00025));
    }

    #[test]
    fn an_unreadable_roster_is_absent_with_its_reason() {
        let stats = ConsoleStats {
            runs: 3,
            threads: 2,
            agents: None,
            total_agents_reason: Some("the roster could not be read".to_string()),
            tokens: 10,
            total_cost: None,
            currency: None,
        };
        let value = serde_json::to_value(&stats).unwrap();
        assert!(value["agents"].is_null());
        assert_eq!(value["total_agents_reason"], "the roster could not be read");
        assert!(value["total_cost"].is_null());
    }

    #[test]
    fn a_measured_roster_is_a_number() {
        let stats = ConsoleStats {
            agents: Some(4),
            ..ConsoleStats::default()
        };
        let value = serde_json::to_value(&stats).unwrap();
        assert_eq!(value["agents"], 4);
    }
