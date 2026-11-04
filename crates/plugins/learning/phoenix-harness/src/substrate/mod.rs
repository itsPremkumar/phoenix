//! The substrates: the agent frameworks a solver rollout can run under.
//!
//! Three are implemented: Phoenix (the runtime this project ships), OpenCode and Codex. The
//! last two are the frameworks the published method was defined against, and they are carried
//! because a deployment that drives one of them should be able to use the method unchanged.
//!
//! Every substrate does the same four things:
//!
//! 1. **Materialise** an editable tree into the framework's own files.
//! 2. **Execute** one rollout under them.
//! 3. **Render** the rollout's event stream into the shared trajectory grammar, so the
//!    evidence a proposer reads is the same shape whichever substrate produced it.
//! 4. **Preflight**, so a missing runtime is reported before money is spent.

pub mod codex;
pub mod opencode;
pub mod phoenix;

use std::process::Stdio;

use serde_json::Value;

use crate::error::{HarnessError, Result};

pub use codex::CodexSubstrate;
pub use opencode::OpenCodeSubstrate;
pub use phoenix::PhoenixSubstrate;

/// Run one external agent process under its wall-clock budget.
///
/// `kill_on_drop` is the cancellation contract: when the deadline elapses the future is
/// dropped, the child dies with it, and the caller gets a deadline error instead of an
/// orphaned session that keeps burning tokens in the background.
pub(crate) async fn run_with_deadline(
    command: &mut tokio::process::Command,
    timeout_s: u64,
    name: &str,
) -> Result<std::process::Output> {
    let child = command
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|error| HarnessError::Substrate(format!("could not start {name}: {error}")))?;
    let budget = std::time::Duration::from_secs(timeout_s.max(1));
    match tokio::time::timeout(budget, child.wait_with_output()).await {
        Ok(output) => output.map_err(|error| {
            HarnessError::Substrate(format!("{name} failed while running: {error}"))
        }),
        Err(_) => Err(HarnessError::Substrate(format!(
            "{name} exceeded its wall-clock budget of {}s and was stopped",
            timeout_s.max(1)
        ))),
    }
}

/// Sum the per-step costs an OpenCode JSON stream reports.
///
/// The stream carries a `cost` on each step-finish event; a rollout's real spend is their sum,
/// and a stream without cost events means the deployment did not price its calls.
pub(crate) fn stream_cost(stdout: &str) -> f64 {
    let mut total = 0.0f64;
    for line in stdout.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with('{') {
            continue;
        }
        let Ok(event) = serde_json::from_str::<serde_json::Value>(trimmed) else {
            continue;
        };
        let part_type = event
            .get("part")
            .and_then(|part| part.get("type"))
            .and_then(Value::as_str)
            .or_else(|| event.get("type").and_then(Value::as_str));
        if matches!(part_type, Some("step-finish") | Some("step_finish")) {
            if let Some(cost) = event
                .get("part")
                .and_then(|part| part.get("cost"))
                .and_then(Value::as_f64)
            {
                total += cost;
            }
        }
    }
    (total * 1_000_000.0).round() / 1_000_000.0
}
