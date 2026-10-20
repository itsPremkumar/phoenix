//! Execution traces: the evidence a reflection acts on.
//!
//! The reference implementation's key insight is that GEPA reads *why* things fail, not just
//! *that* they failed. A trace is the record of one attempt at one example: the prompt that was
//! sent, the tool calls that ran, what they returned, the errors, the retries and the final
//! answer.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

/// One event inside a trace.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TraceEvent {
    /// What kind of event this is.
    pub kind: String,
    /// The tool the event concerns, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    /// Whether the event was a success.
    #[serde(default)]
    pub ok: bool,
    /// The error, if the event failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// How long the event took, in milliseconds.
    #[serde(default)]
    pub duration_ms: u64,
    /// Free-form detail.
    #[serde(default)]
    pub payload: serde_json::Value,
}

impl TraceEvent {
    /// A successful event.
    pub fn ok(kind: &str, tool: Option<&str>, duration_ms: u64) -> Self {
        Self {
            kind: kind.to_string(),
            tool: tool.map(str::to_string),
            ok: true,
            error: None,
            duration_ms,
            payload: serde_json::Value::Null,
        }
    }

    /// A failed event.
    pub fn failure(kind: &str, tool: Option<&str>, error: &str) -> Self {
        Self {
            kind: kind.to_string(),
            tool: tool.map(str::to_string),
            ok: false,
            error: Some(error.to_string()),
            duration_ms: 0,
            payload: serde_json::Value::Null,
        }
    }
}

/// The record of one attempt at one example.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExecutionTrace {
    /// The example the attempt belongs to.
    pub example_id: String,
    /// The candidate that produced the attempt.
    pub candidate_id: Option<String>,
    /// The task that was attempted.
    pub task_input: String,
    /// The instructions the attempt followed.
    pub skill_text: String,
    /// The answer the attempt produced.
    pub output: String,
    /// The score the attempt earned.
    pub score: f64,
    /// Whether the attempt succeeded.
    pub success: bool,
    /// The events that make up the attempt.
    pub events: Vec<TraceEvent>,
    /// How many times the attempt was retried.
    pub retries: u32,
    /// The total time the attempt took, in milliseconds.
    pub duration_ms: u64,
}

impl ExecutionTrace {
    /// A new, empty trace for an example.
    pub fn new(example_id: &str, task_input: &str, skill_text: &str) -> Self {
        Self {
            example_id: example_id.to_string(),
            candidate_id: None,
            task_input: task_input.to_string(),
            skill_text: skill_text.to_string(),
            output: String::new(),
            score: 0.0,
            success: false,
            events: Vec::new(),
            retries: 0,
            duration_ms: 0,
        }
    }

    /// The errors the trace recorded.
    pub fn errors(&self) -> Vec<&str> {
        self.events
            .iter()
            .filter_map(|event| event.error.as_deref())
            .collect()
    }

    /// The tools the trace called.
    pub fn tools_used(&self) -> Vec<String> {
        let mut tools: Vec<String> = self
            .events
            .iter()
            .filter_map(|event| event.tool.clone())
            .collect();
        tools.sort();
        tools.dedup();
        tools
    }

    /// A short, human-readable summary used in a reflection prompt.
    pub fn summary(&self) -> String {
        let mut lines = vec![format!("task: {}", truncate(&self.task_input, 400))];
        if !self.output.is_empty() {
            lines.push(format!("output: {}", truncate(&self.output, 400)));
        }
        lines.push(format!("score: {:.3}", self.score));
        if !self.success {
            lines.push("outcome: failed".to_string());
        }
        for error in self.errors() {
            lines.push(format!("error: {}", truncate(error, 200)));
        }
        let tools = self.tools_used();
        if !tools.is_empty() {
            lines.push(format!("tools: {}", tools.join(", ")));
        }
        lines.join("\n")
    }
}

fn truncate(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_string();
    }
    let head: String = text.chars().take(limit).collect();
    format!("{head}…")
}

/// Collects traces for a run.
///
/// The collector is cheap and shared: a run may hold many traces at once, and the collector is
/// cloned into the tasks that produce them.
#[derive(Clone, Default)]
pub struct TraceCollector {
    traces: Arc<Mutex<Vec<ExecutionTrace>>>,
}

impl TraceCollector {
    /// Build an empty collector.
    pub fn new() -> Self {
        Self::default()
    }

    /// Record a completed trace.
    pub fn record(&self, trace: ExecutionTrace) {
        if let Ok(mut traces) = self.traces.lock() {
            traces.push(trace);
        }
    }

    /// Every recorded trace.
    pub fn traces(&self) -> Vec<ExecutionTrace> {
        self.traces
            .lock()
            .map(|traces| traces.clone())
            .unwrap_or_default()
    }

    /// The traces that failed.
    pub fn failures(&self) -> Vec<ExecutionTrace> {
        self.traces()
            .into_iter()
            .filter(|trace| !trace.success)
            .collect()
    }

    /// The number of recorded traces.
    pub fn len(&self) -> usize {
        self.traces.lock().map(|traces| traces.len()).unwrap_or(0)
    }

    /// Whether any trace was recorded.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Summarise the failures by the error they share.
    ///
    /// This is the raw material for a reflection: the same error across several examples is a
    /// systematic weakness rather than a one-off.
    pub fn failure_clusters(&self) -> BTreeMap<String, Vec<ExecutionTrace>> {
        let mut clusters: BTreeMap<String, Vec<ExecutionTrace>> = BTreeMap::new();
        for trace in self.failures() {
            let key = trace
                .errors()
                .first()
                .map(|error| truncate(error, 120))
                .unwrap_or_else(|| "no error recorded".to_string());
            clusters.entry(key).or_default().push(trace);
        }
        clusters
    }
}

#[cfg(test)]
mod tests {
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
    }

    #[test]
    fn a_successful_trace_is_not_a_failure() {
        let collector = TraceCollector::new();
        let mut trace = ExecutionTrace::new("ex-1", "task", "skill");
        trace.success = true;
        collector.record(trace);
        assert!(collector.failures().is_empty());
        assert_eq!(collector.len(), 1);
    }

    #[test]
    fn the_summary_mentions_the_failure() {
        let mut trace = ExecutionTrace::new("ex-1", "cut a release", "skill");
        trace.events.push(TraceEvent::failure(
            "tool.error",
            Some("shell_exec"),
            "permission denied",
        ));
        let summary = trace.summary();
        assert!(summary.contains("failed"));
        assert!(summary.contains("permission denied"));
    }
}
