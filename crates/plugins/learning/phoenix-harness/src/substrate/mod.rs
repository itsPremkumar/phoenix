pub mod codex;
pub mod opencode;
pub mod phoenix;

use std::process::Stdio;

use serde_json::Value;

use crate::error::{HarnessError, Result};

pub use codex::CodexSubstrate;
pub use opencode::OpenCodeSubstrate;
pub use phoenix::PhoenixSubstrate;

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

/// AL-06: `None` means no cost was reported on the stream, not a measured
/// zero-cost run. Only priced `step-finish` parts contribute to the sum.
pub(crate) fn stream_cost(stdout: &str) -> Option<f64> {
    let mut total = 0.0f64;
    let mut observed = false;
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
                observed = true;
            }
        }
    }
    observed.then(|| (total * 1_000_000.0).round() / 1_000_000.0)
}
