use std::collections::BTreeMap;

use phoenix_core::EventKind;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionMode {
    Interactive,
    NonInteractive,
    Autonomous,
    Workflow,
    Swarm,
    Background,
    Review,
}

impl ExecutionMode {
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Supervision {
    pub kind: &'static str,
    pub detail: String,
    pub rule: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObservedCall {
    pub tool: String,
    pub argument_digest: String,
    pub failed: bool,
    pub denied: bool,
}

pub fn supervise(calls: &[ObservedCall], drift: Option<f64>) -> Vec<Supervision> {
    let mut findings = Vec::new();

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
