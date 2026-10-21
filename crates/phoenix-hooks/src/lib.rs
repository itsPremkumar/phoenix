//! Hooks executed around tool calls and turns.
//!
//! A hook is a bounded allowlisted command that receives a JSON payload on stdin and may
//! return a JSON decision on stdout. Hook failures are reported, never fatal: a broken hook
//! must not take a run down.

use std::io::Write;
use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HookEvent {
    PreToolUse,
    PostToolUse,
    PostTurn,
    /// Observation-only: runs before a model request is sent.
    PreModelRequest,
    /// Observation-only: runs after a model request completed.
    PostModelRequest,
}

impl HookEvent {
    pub fn as_str(self) -> &'static str {
        match self {
            HookEvent::PreToolUse => "pre_tool_use",
            HookEvent::PostToolUse => "post_tool_use",
            HookEvent::PostTurn => "post_turn",
            HookEvent::PreModelRequest => "pre_model_request",
            HookEvent::PostModelRequest => "post_model_request",
        }
    }

    /// Whether the event may block the action it observes.
    ///
    /// The model-request events are observation-only: their output is logged, never
    /// interpreted as control flow.
    pub fn is_blocking(self) -> bool {
        matches!(self, HookEvent::PreToolUse)
    }
}

/// One configured hook.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HookConfig {
    /// Event this hook reacts to.
    pub event: HookEvent,
    /// Allowlisted executable name.
    pub command: String,
    /// Literal arguments.
    #[serde(default)]
    pub args: Vec<String>,
    /// Only these tool names may trigger the hook (empty means every tool).
    #[serde(default)]
    pub tools: Vec<String>,
    /// Whether a non-zero exit code blocks the call (pre-tool hooks only).
    #[serde(default)]
    pub blocking: bool,
    /// Milliseconds the hook may run.
    #[serde(default = "default_timeout_ms")]
    pub timeout_ms: u64,
}

fn default_timeout_ms() -> u64 {
    5_000
}

/// What a hook decided.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HookDecision {
    /// Continue.
    Allow,
    /// Block the call (pre-tool hooks only).
    Deny(String),
    /// The hook failed; the run continues but the failure is reported.
    Failed(String),
}

#[derive(Debug, Error)]
pub enum HookError {
    #[error("hook command must be allowlisted")]
    NotAllowlisted,
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("hook timed out")]
    Timeout,
}

/// Run one hook with the given JSON payload and interpret its decision.
///
/// A hook exits 0 to allow, and may print `{"decision":"deny","reason":"..."}` to block. Any
/// other failure is reported as [`HookDecision::Failed`] so the caller can log it and continue.
pub fn run_hook(
    hook: &HookConfig,
    allowlist: &[String],
    payload: &serde_json::Value,
) -> Result<HookDecision, HookError> {
    if !allowlist.iter().any(|entry| entry == &hook.command) {
        return Err(HookError::NotAllowlisted);
    }
    let mut child = Command::new(&hook.command)
        .args(&hook.args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut stdout_pipe = child.stdout.take();
    if let Some(stdin) = child.stdin.as_mut() {
        let body = serde_json::to_vec(payload).unwrap_or_default();
        // A hook that does not read stdin must not fail the hook.
        let _ = stdin.write_all(&body);
        let _ = stdin.flush();
    }
    drop(child.stdin.take());
    let status = wait_with_timeout(&mut child, hook.timeout_ms)?;
    let mut stdout_bytes = Vec::new();
    if let Some(mut pipe) = stdout_pipe.take() {
        use std::io::Read;
        let _ = pipe.read_to_end(&mut stdout_bytes);
    }
    let output = std::process::Output {
        status,
        stdout: stdout_bytes,
        stderr: Vec::new(),
    };
    if !output.status.success() {
        return Ok(HookDecision::Failed(format!(
            "hook `{}` exited with {}",
            hook.command,
            output.status.code().unwrap_or(-1)
        )));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let trimmed = stdout.trim();
    if trimmed.is_empty() {
        return Ok(HookDecision::Allow);
    }
    match serde_json::from_str::<serde_json::Value>(trimmed) {
        Ok(value) => {
            let decision = value
                .get("decision")
                .and_then(|decision| decision.as_str())
                .unwrap_or("allow");
            if decision.eq_ignore_ascii_case("deny") || decision.eq_ignore_ascii_case("block") {
                let reason = value
                    .get("reason")
                    .and_then(|reason| reason.as_str())
                    .unwrap_or("blocked by hook")
                    .to_string();
                Ok(HookDecision::Deny(reason))
            } else {
                Ok(HookDecision::Allow)
            }
        }
        // A hook that prints something that is not JSON does not block.
        Err(_) => Ok(HookDecision::Allow),
    }
}

#[cfg(windows)]
fn wait_with_timeout(
    child: &mut std::process::Child,
    timeout_ms: u64,
) -> Result<std::process::ExitStatus, HookError> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(timeout_ms.max(1));
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(HookError::Timeout);
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(error) => return Err(HookError::Io(error)),
        }
    }
}

#[cfg(not(windows))]
fn wait_with_timeout(
    child: &mut std::process::Child,
    timeout_ms: u64,
) -> Result<std::process::ExitStatus, HookError> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(timeout_ms.max(1));
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(HookError::Timeout);
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(error) => return Err(HookError::Io(error)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_command_outside_the_allowlist_is_refused() {
        let hook = HookConfig {
            event: HookEvent::PreToolUse,
            command: "echo".into(),
            args: vec![],
            tools: vec![],
            blocking: false,
            timeout_ms: 1000,
        };
        let error = run_hook(&hook, &["git".to_string()], &json!({})).unwrap_err();
        assert!(matches!(error, HookError::NotAllowlisted));
    }

    #[test]
    fn a_failing_hook_is_reported_but_never_fatal() {
        let hook = HookConfig {
            event: HookEvent::PreToolUse,
            command: "cmd".into(),
            args: vec!["/C".into(), "exit".into(), "3".into()],
            tools: vec![],
            blocking: false,
            timeout_ms: 5_000,
        };
        let decision = run_hook(&hook, &["cmd".to_string()], &json!({})).unwrap();
        assert!(matches!(decision, HookDecision::Failed(_)));
    }
}
