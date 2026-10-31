//! The metacognitive supervisor and the execution modes.
//!
//! A run that is going wrong usually says so in its own event stream: it calls the same
//! tool with the same arguments again and again, it tries and fails over and over, or it
//! wanders away from what it was asked to do. The supervisor reads the stream and names
//! those patterns.
//!
//! Every finding names the rule that produced it and the evidence it was read from, so an
//! operator can check it rather than take it on faith. The supervisor never stops a run and
//! never acts on its own: it reports.
//!
//! The **execution modes** are the paradigms the backend declares. A run records the mode
//! it runs in, and the operator surface lists the modes with what each one means.

use std::collections::BTreeMap;

use phoenix_core::EventKind;
use serde::{Deserialize, Serialize};

/// The paradigms a Phoenix run can be in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionMode {
    /// A person is in the loop and answers every prompt.
    Interactive,
    /// A person gives one prompt and the run finishes on its own.
    NonInteractive,
    /// The run works towards a goal without a person present.
    Autonomous,
    /// The run executes a persisted workflow.
    Workflow,
    /// The run is a swarm of specialists.
    Swarm,
    /// The run is a scheduled or background job.
    Background,
    /// The run produces an artifact for someone else to review.
    Review,
}

impl ExecutionMode {
    /// The stable wire name.
    pub fn as_str(self) -> &'static str {
        match self {
            ExecutionMode::Interactive => "interactive",
            ExecutionMode::NonInteractive => "non_interactive",
            ExecutionMode::Autonomous => "autonomous",
            ExecutionMode::Workflow => "workflow",
            ExecutionMode::Swarm => "swarm",
            ExecutionMode::Background => "background",
            ExecutionMode::Review => "review",
        }
    }

    /// What the mode means.
    pub fn meaning(self) -> &'static str {
        match self {
            ExecutionMode::Interactive => "a person is present and answers every prompt",
            ExecutionMode::NonInteractive => "one prompt, and the run finishes on its own",
            ExecutionMode::Autonomous => "the run works towards a goal with nobody present",
            ExecutionMode::Workflow => "the run executes a persisted workflow",
            ExecutionMode::Swarm => "the run is a swarm of specialists",
            ExecutionMode::Background => "the run is a scheduled or background job",
            ExecutionMode::Review => "the run produces an artifact for someone to review",
        }
    }

    /// Parse a mode name.
    pub fn parse(raw: &str) -> Option<ExecutionMode> {
        match raw.trim() {
            "interactive" => Some(ExecutionMode::Interactive),
            "non_interactive" | "non-interactive" => Some(ExecutionMode::NonInteractive),
            "autonomous" => Some(ExecutionMode::Autonomous),
            "workflow" => Some(ExecutionMode::Workflow),
            "swarm" => Some(ExecutionMode::Swarm),
            "background" => Some(ExecutionMode::Background),
            "review" => Some(ExecutionMode::Review),
            _ => None,
        }
    }

    /// Every mode.
    pub fn all() -> [ExecutionMode; 7] {
        [
            ExecutionMode::Interactive,
            ExecutionMode::NonInteractive,
            ExecutionMode::Autonomous,
            ExecutionMode::Workflow,
            ExecutionMode::Swarm,
            ExecutionMode::Background,
            ExecutionMode::Review,
        ]
    }
}

/// A pattern the supervisor found in a run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Supervision {
    /// The kind of pattern: `loop`, `thrash` or `drift`.
    pub kind: &'static str,
    /// What the supervisor saw.
    pub detail: String,
    /// The rule that produced the finding.
    pub rule: String,
}

/// One observed call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObservedCall {
    /// The tool that was called.
    pub tool: String,
    /// A digest of the arguments.
    pub argument_digest: String,
    /// Whether the call failed.
    pub failed: bool,
    /// Whether the call was refused.
    pub denied: bool,
}

/// Read a run's events and name the patterns in them.
///
/// The thresholds are fixed: a run is not judged by a model, and the same events always
/// produce the same findings.
pub fn supervise(calls: &[ObservedCall], drift: Option<f64>) -> Vec<Supervision> {
    let mut findings = Vec::new();

    // A loop: the same call made again and again.
    let mut repeats: BTreeMap<(String, String), usize> = BTreeMap::new();
    for call in calls {
        *repeats
            .entry((call.tool.clone(), call.argument_digest.clone()))
            .or_default() += 1;
    }
    for ((tool, digest), count) in &repeats {
        if *count >= 3 {
            findings.push(Supervision {
                kind: "loop",
                detail: format!("`{tool}` was called {count} times with the same arguments"),
                rule: "the same call three times over is a loop, not progress".into(),
            });
            let _ = digest;
        }
    }

    // Thrash: many calls, and most of them failed or were refused.
    if calls.len() >= 5 {
        let unproductive = calls
            .iter()
            .filter(|call| call.failed || call.denied)
            .count();
        if unproductive * 2 >= calls.len() {
            findings.push(Supervision {
                kind: "thrash",
                detail: format!(
                    "{unproductive} of {} call(s) failed or were refused",
                    calls.len()
                ),
                rule: "half of the calls failing is thrashing, not work".into(),
            });
        }
    }

    // Drift: the run wandered away from what it was asked to do.
    if let Some(drift) = drift {
        if drift >= 0.6 {
            findings.push(Supervision {
                kind: "drift",
                detail: format!("the run's subject drifted by {drift:.0}%"),
                rule: "a run whose subject changed by more than half has wandered".into(),
            });
        }
    }

    findings
}

/// The tool calls of a run, read from its events.
pub fn calls_from_events(events: &[phoenix_storage_surrealdb::EventRow]) -> Vec<ObservedCall> {
    let mut calls = Vec::new();
    for event in events {
        let kind = EventKind::parse(&event.kind);
        let payload: serde_json::Value = serde_json::from_str(&event.payload).unwrap_or_default();
        match kind {
            Some(EventKind::ToolCallCompleted) | Some(EventKind::ToolCallFailed) => {
                let tool = payload
                    .get("tool_name")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let failed = kind == Some(EventKind::ToolCallFailed)
                    || payload
                        .get("is_error")
                        .and_then(serde_json::Value::as_bool)
                        .unwrap_or(false);
                calls.push(ObservedCall {
                    tool,
                    argument_digest: payload
                        .get("argument_digest")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                    failed,
                    denied: false,
                });
            }
            Some(EventKind::ToolCallDenied) => {
                calls.push(ObservedCall {
                    tool: payload
                        .get("tool_name")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                    argument_digest: payload
                        .get("argument_digest")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                    failed: false,
                    denied: true,
                });
            }
            _ => {}
        }
    }
    calls
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(tool: &str, digest: &str, failed: bool) -> ObservedCall {
        ObservedCall {
            tool: tool.to_string(),
            argument_digest: digest.to_string(),
            failed,
            denied: false,
        }
    }

    #[test]
    fn the_same_call_three_times_is_a_loop() {
        let findings = supervise(
            &[
                call("fs_read", "a", false),
                call("fs_read", "a", false),
                call("fs_read", "a", false),
            ],
            None,
        );
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].kind, "loop");
    }

    #[test]
    fn half_of_the_calls_failing_is_thrash() {
        let findings = supervise(
            &[
                call("a", "1", true),
                call("b", "2", true),
                call("c", "3", true),
                call("d", "4", false),
                call("e", "5", false),
            ],
            None,
        );
        assert!(findings.iter().any(|finding| finding.kind == "thrash"));
    }

    #[test]
    fn a_run_that_wandered_is_reported() {
        let findings = supervise(&[], Some(0.8));
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].kind, "drift");
    }

    #[test]
    fn a_healthy_run_has_no_findings() {
        let findings = supervise(
            &[
                call("a", "1", false),
                call("b", "2", false),
                call("c", "3", false),
                call("d", "4", false),
            ],
            Some(0.1),
        );
        assert!(findings.is_empty());
    }

    #[test]
    fn there_are_seven_execution_modes() {
        assert_eq!(ExecutionMode::all().len(), 7);
        for mode in ExecutionMode::all() {
            assert!(ExecutionMode::parse(mode.as_str()).is_some());
            assert!(!mode.meaning().is_empty());
        }
    }
}
