//! `process_manage` — the background-process control surface.
//!
//! Hermes keeps a process registry next to the terminal tool: a long-running command is
//! started in the background, and the agent can list it, read its output and end it.
//! Phoenix's managed sessions are the same thing, so this tool is the control plane for
//! them: list the sessions, poll one, terminate one, or end them all.
//!
//! The tool only ever talks to sessions Phoenix itself started. It cannot start a process
//! on its own — that stays with the shell tools, which carry the allowlist and the
//! approval flow.

use phoenix_core::{RiskLevel, ToolOutput, ToolSpec};
use serde_json::{json, Value};

use crate::ToolRegistry;

/// The name the model calls.
pub const PROCESS_MANAGE_TOOL: &str = "process_manage";

/// The spec of the process-management tool.
pub fn spec() -> ToolSpec {
    ToolSpec::new(
        PROCESS_MANAGE_TOOL,
        "Manage the background processes this session started: list them, read a session's \
         output, terminate one, or end them all.",
        json!({
            "type": "object",
            "properties": {
                "action": {
                    "type": "string",
                    "enum": ["list", "poll", "terminate", "terminate_all"],
                    "description": "What to do"
                },
                "session_id": {
                    "type": "integer",
                    "description": "The session to poll or terminate"
                },
                "yield_time_ms": {
                    "type": "integer",
                    "description": "How long to wait for output when polling; defaults to 5000"
                }
            },
            "required": ["action"],
            "additionalProperties": false
        }),
        RiskLevel::Destructive,
    )
    .with_timeout_ms(30_000)
    .with_max_output_bytes(32 * 1024)
    .with_categories(&["shell", "process"])
}

/// Run one process-management action.
pub async fn execute(registry: &ToolRegistry, arguments: &Value) -> ToolOutput {
    let manager = registry.unified_exec.clone();
    let action = arguments
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_string();
    let session_id = arguments
        .get("session_id")
        .and_then(Value::as_u64)
        .map(|value| value as u32);
    let yield_time_ms = arguments
        .get("yield_time_ms")
        .and_then(Value::as_u64)
        .unwrap_or(5_000)
        .clamp(0, 30_000);
    match action.as_str() {
        "list" => {
            let sessions = manager.session_ids();
            ToolOutput::ok(format!("{} process session(s)", sessions.len()))
                .with_structured(json!({"sessions": sessions, "count": sessions.len()}))
        }
        "poll" => {
            let Some(session_id) = session_id else {
                return ToolOutput::error("`session_id` is required to poll a process");
            };
            match manager.write_stdin(session_id, "", yield_time_ms).await {
                Ok(poll) => {
                    let text = String::from_utf8_lossy(&poll.output).to_string();
                    ToolOutput::ok(text).with_structured(json!({
                        "session_id": poll.session_id,
                        "running": poll.running,
                        "exit_code": poll.exit_code,
                        "wall_time_seconds": poll.wall_time.as_secs_f64(),
                        "omitted_bytes": poll.omitted_bytes,
                    }))
                }
                Err(error) => {
                    ToolOutput::error(format!("the process could not be polled: {error}"))
                }
            }
        }
        "terminate" => {
            let Some(session_id) = session_id else {
                return ToolOutput::error("`session_id` is required to terminate a process");
            };
            if manager.terminate(session_id).await {
                ToolOutput::ok(format!("terminated process session {session_id}"))
                    .with_structured(json!({"session_id": session_id, "terminated": true}))
            } else {
                ToolOutput::error(format!("no process session {session_id} is running"))
            }
        }
        "terminate_all" => {
            manager.terminate_all().await;
            ToolOutput::ok("terminated every process session")
                .with_structured(json!({"terminated": true}))
        }
        other => ToolOutput::error(format!(
            "`{other}` is not a process action; use list, poll, terminate or terminate_all"
        )),
    }
}
