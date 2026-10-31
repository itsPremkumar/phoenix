// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-evolution\src\trace.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_trace_records_its_errors_and_tools() {
        let mut trace = ExecutionTrace::new("ex-1", "cut a release", "follow the steps");
        trace.events.push(TraceEvent::failure(
            "tool.error",
            Some("shell_exec"),
            "boom",
        ));
        trace
            .events
            .push(TraceEvent::ok("tool.ok", Some("shell_exec"), 12));
        trace.success = false;
        assert_eq!(trace.errors(), vec!["boom"]);
        assert_eq!(trace.tools_used(), vec!["shell_exec".to_string()]);
    }

    #[test]
    fn the_collector_clusters_failures_by_error() {
        let collector = TraceCollector::new();
        for index in 0..3 {
            let mut trace = ExecutionTrace::new(&format!("ex-{index}"), "task", "skill");
            trace.events.push(TraceEvent::failure(
                "tool.error",
                Some("shell_exec"),
                "permission denied",
            ));
            trace.success = false;
            collector.record(trace);
        }
        let clusters = collector.failure_clusters();
        assert_eq!(clusters.len(), 1);
        assert_eq!(clusters.get("permission denied").unwrap().len(), 3);
