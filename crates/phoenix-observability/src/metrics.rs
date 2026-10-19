//! Process metrics with a Prometheus-compatible renderer.
//!
//! Metrics are collected with atomics so that hot paths never contend on a lock. Gauges are
//! write-mostly (task state counters) and are safe to read from an HTTP handler.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::Mutex;

use serde::Serialize;

/// Counter/gauge registry. Cheap to share behind an `Arc`.
#[derive(Debug, Default)]
pub struct Metrics {
    counters: Mutex<HashMap<&'static str, AtomicU64>>,
    gauges: Mutex<HashMap<&'static str, AtomicI64>>,
}

impl Metrics {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn incr(&self, name: &'static str, by: u64) {
        let mut counters = self.counters.lock().unwrap();
        counters
            .entry(name)
            .or_default()
            .fetch_add(by, Ordering::Relaxed);
    }

    pub fn incr_by_1(&self, name: &'static str) {
        self.incr(name, 1);
    }

    pub fn gauge_set(&self, name: &'static str, value: i64) {
        let mut gauges = self.gauges.lock().unwrap();
        gauges
            .entry(name)
            .or_default()
            .store(value, Ordering::Relaxed);
    }

    pub fn gauge_add(&self, name: &'static str, delta: i64) {
        let mut gauges = self.gauges.lock().unwrap();
        gauges
            .entry(name)
            .or_default()
            .fetch_add(delta, Ordering::Relaxed);
    }

    pub fn gauge_get(&self, name: &str) -> i64 {
        self.gauges
            .lock()
            .unwrap()
            .get(name)
            .map(|g| g.load(Ordering::Relaxed))
            .unwrap_or(0)
    }

    pub fn counter_get(&self, name: &str) -> u64 {
        self.counters
            .lock()
            .unwrap()
            .get(name)
            .map(|c| c.load(Ordering::Relaxed))
            .unwrap_or(0)
    }

    /// Snapshot suitable for the `/vitals` API.
    pub fn snapshot(&self) -> MetricsSnapshot {
        let mut counters = self
            .counters
            .lock()
            .unwrap()
            .iter()
            .map(|(k, v)| (k.to_string(), v.load(Ordering::Relaxed)))
            .collect::<Vec<_>>();
        counters.sort();
        let mut gauges = self
            .gauges
            .lock()
            .unwrap()
            .iter()
            .map(|(k, v)| (k.to_string(), v.load(Ordering::Relaxed)))
            .collect::<Vec<_>>();
        gauges.sort();
        MetricsSnapshot { counters, gauges }
    }

    /// Prometheus text exposition format.
    pub fn render_prometheus(&self) -> String {
        let mut out = String::new();
        let snap = self.snapshot();
        for (name, value) in &snap.counters {
            let _ = writeln!(out, "# TYPE phoenix_{name} counter\nphoenix_{name} {value}");
        }
        for (name, value) in &snap.gauges {
            let _ = writeln!(out, "# TYPE phoenix_{name} gauge\nphoenix_{name} {value}");
        }
        out
    }
}

/// Serializable metrics snapshot.
#[derive(Debug, Clone, Serialize)]
pub struct MetricsSnapshot {
    pub counters: Vec<(String, u64)>,
    pub gauges: Vec<(String, i64)>,
}

/// Metric names used by Phoenix. Keeping them in one place avoids typos and gives a stable
/// contract for dashboards.
pub mod names {
    pub const MODEL_REQUESTS: &str = "model_requests_total";
    pub const MODEL_FAILURES: &str = "model_failures_total";
    pub const MODEL_RETRIES: &str = "model_retries_total";
    pub const MODEL_FALLBACKS: &str = "model_fallbacks_total";
    pub const MODEL_INPUT_TOKENS: &str = "model_input_tokens_total";
    pub const MODEL_OUTPUT_TOKENS: &str = "model_output_tokens_total";
    pub const MODEL_COST_MICROS: &str = "model_cost_micros_total";
    pub const TOOL_CALLS: &str = "tool_calls_total";
    pub const TOOL_FAILURES: &str = "tool_failures_total";
    pub const TOOL_DENIED: &str = "tool_denied_total";
    pub const RUNS_STARTED: &str = "runs_started_total";
    pub const RUNS_COMPLETED: &str = "runs_completed_total";
    pub const RUNS_FAILED: &str = "runs_failed_total";
    pub const EVENTS_EMITTED: &str = "events_emitted_total";
    pub const MEMORY_WRITES: &str = "memory_writes_total";
    pub const MEMORY_RETRIEVALS: &str = "memory_retrievals_total";
    pub const PYTHON_SIDECAR_CALLS: &str = "python_sidecar_calls_total";
    pub const ACTIVE_RUNS: &str = "active_runs";
    pub const ACTIVE_TASKS: &str = "active_tasks";
    pub const QUEUED_TASKS: &str = "queued_tasks";
    pub const RECOVERED_RUNS: &str = "recovered_runs_total";
}

#[cfg(test)]
mod tests {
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
    }

    #[test]
    fn unknown_names_report_zero() {
        let m = Metrics::new();
        assert_eq!(m.counter_get("nope"), 0);
        assert_eq!(m.gauge_get("nope"), 0);
    }
}
