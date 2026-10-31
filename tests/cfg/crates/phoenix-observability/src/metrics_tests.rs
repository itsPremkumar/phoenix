// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-observability\src\metrics.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn counters_and_gauges_accumulate() {
        let m = Metrics::new();
        m.incr(names::MODEL_REQUESTS, 2);
        m.incr_by_1(names::MODEL_REQUESTS);
        assert_eq!(m.counter_get(names::MODEL_REQUESTS), 3);

        m.gauge_add(names::ACTIVE_RUNS, 1);
        m.gauge_add(names::ACTIVE_RUNS, 1);
        m.gauge_add(names::ACTIVE_RUNS, -1);
        assert_eq!(m.gauge_get(names::ACTIVE_RUNS), 1);
        m.gauge_set(names::ACTIVE_TASKS, 7);
        assert_eq!(m.gauge_get(names::ACTIVE_TASKS), 7);
    }

    #[test]
    fn snapshot_is_sorted_and_stable() {
        let m = Metrics::new();
        m.incr(names::TOOL_CALLS, 1);
        m.incr(names::MODEL_REQUESTS, 1);
        let snap = m.snapshot();
        assert_eq!(snap.counters.len(), 2);
        assert!(snap.counters[0].0 < snap.counters[1].0);
    }

    #[test]
    fn prometheus_render_is_parseable() {
        let m = Metrics::new();
        m.incr(names::MODEL_REQUESTS, 4);
        m.gauge_set(names::ACTIVE_RUNS, 2);
        let text = m.render_prometheus();
        assert!(text.contains("phoenix_model_requests_total 4"));
        assert!(text.contains("phoenix_active_runs 2"));
        for line in text.lines().filter(|l| !l.starts_with('#')) {
            assert!(line.split_whitespace().count() == 2, "bad line: {line}");
        }
