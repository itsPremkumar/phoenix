// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-contracts\src\capabilities.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_capability_publishes_its_state() {
        let value = serde_json::to_value(Capability { enabled: true }).unwrap();
        assert_eq!(value["enabled"], true);
    }

    #[test]
    fn the_report_publishes_the_four_capabilities() {
        let report = CapabilityReport {
            agents_api: Capability { enabled: true },
            browser_control: Capability { enabled: false },
            mcp_tasks: Capability { enabled: false },
            subagent_batches: SubagentBatches {
                worker_running: false,
                enabled: true,
            },
        };
        let value = serde_json::to_value(&report).unwrap();
        assert_eq!(value["agents_api"]["enabled"], true);
        assert_eq!(value["browser_control"]["enabled"], false);
        assert_eq!(value["mcp_tasks"]["enabled"], false);
        assert_eq!(value["subagent_batches"]["worker_running"], false);
