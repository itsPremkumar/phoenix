#![forbid(unsafe_code)]
use std::io::{Read, Write};
use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HookEvent {
    SessionStart,
    SessionEnd,
    Setup,

    UserPromptSubmit,
    UserPromptExpansion,
    Stop,
    StopFailure,
    SubagentStart,
    SubagentStop,
    TeammateIdle,
    TaskCreated,
    TaskCompleted,

    PreToolUse,
    PostToolUse,
    PostToolUseFailure,
    PostToolBatch,
    PermissionRequest,
    PermissionDenied,

    PreModelRequest,
    PostModelRequest,
    PreModelSwitch,
    PostModelSwitch,

    PreCompact,
    PostCompact,

    Notification,
    ConfigChange,
    CwdChanged,
    FileChanged,
    WorktreeCreate,
    WorktreeRemove,
    InstructionsLoaded,
    MessageDisplay,
    Elicitation,
    ElicitationResult,
    PostTurn,
}

impl HookEvent {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            HookEvent::SessionStart => "session_start",
            HookEvent::SessionEnd => "session_end",
            HookEvent::Setup => "setup",
            HookEvent::UserPromptSubmit => "user_prompt_submit",
            HookEvent::UserPromptExpansion => "user_prompt_expansion",
            HookEvent::Stop => "stop",
            HookEvent::StopFailure => "stop_failure",
            HookEvent::SubagentStart => "subagent_start",
            HookEvent::SubagentStop => "subagent_stop",
            HookEvent::TeammateIdle => "teammate_idle",
            HookEvent::TaskCreated => "task_created",
            HookEvent::TaskCompleted => "task_completed",
            HookEvent::PreToolUse => "pre_tool_use",
            HookEvent::PostToolUse => "post_tool_use",
            HookEvent::PostToolUseFailure => "post_tool_use_failure",
            HookEvent::PostToolBatch => "post_tool_batch",
            HookEvent::PermissionRequest => "permission_request",
            HookEvent::PermissionDenied => "permission_denied",
            HookEvent::PreModelRequest => "pre_model_request",
            HookEvent::PostModelRequest => "post_model_request",
            HookEvent::PreModelSwitch => "pre_model_switch",
            HookEvent::PostModelSwitch => "post_model_switch",
            HookEvent::PreCompact => "pre_compact",
            HookEvent::PostCompact => "post_compact",
            HookEvent::Notification => "notification",
            HookEvent::ConfigChange => "config_change",
            HookEvent::CwdChanged => "cwd_changed",
            HookEvent::FileChanged => "file_changed",
            HookEvent::WorktreeCreate => "worktree_create",
            HookEvent::WorktreeRemove => "worktree_remove",
            HookEvent::InstructionsLoaded => "instructions_loaded",
            HookEvent::MessageDisplay => "message_display",
            HookEvent::Elicitation => "elicitation",
            HookEvent::ElicitationResult => "elicitation_result",
            HookEvent::PostTurn => "post_turn",
        }
    }

    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        let normalized = value.trim().to_ascii_lowercase().replace(['-', ' '], "_");
        Some(match normalized.as_str() {
            "session_start" | "sessionstart" => HookEvent::SessionStart,
            "session_end" | "sessionend" => HookEvent::SessionEnd,
            "setup" => HookEvent::Setup,
            "user_prompt_submit" | "userpromptsubmit" => HookEvent::UserPromptSubmit,
            "user_prompt_expansion" | "userpromptexpansion" => HookEvent::UserPromptExpansion,
            "stop" => HookEvent::Stop,
            "stop_failure" | "stopfailure" => HookEvent::StopFailure,
            "subagent_start" | "subagentstart" => HookEvent::SubagentStart,
            "subagent_stop" | "subagentstop" => HookEvent::SubagentStop,
            "teammate_idle" | "teammateidle" => HookEvent::TeammateIdle,
            "task_created" | "taskcreated" => HookEvent::TaskCreated,
            "task_completed" | "taskcompleted" => HookEvent::TaskCompleted,
            "pre_tool_use" | "pretooluse" => HookEvent::PreToolUse,
            "post_tool_use" | "posttooluse" => HookEvent::PostToolUse,
            "post_tool_use_failure" | "posttoolusefailure" => HookEvent::PostToolUseFailure,
            "post_tool_batch" | "posttoolbatch" => HookEvent::PostToolBatch,
            "permission_request" | "permissionrequest" => HookEvent::PermissionRequest,
            "permission_denied" | "permissiondenied" => HookEvent::PermissionDenied,
            "pre_model_request" | "premodelrequest" => HookEvent::PreModelRequest,
            "post_model_request" | "postmodelrequest" => HookEvent::PostModelRequest,
            "pre_model_switch" | "premodelswitch" => HookEvent::PreModelSwitch,
            "post_model_switch" | "postmodelswitch" => HookEvent::PostModelSwitch,
            "pre_compact" | "precompact" => HookEvent::PreCompact,
            "post_compact" | "postcompact" => HookEvent::PostCompact,
            "notification" => HookEvent::Notification,
            "config_change" | "configchange" => HookEvent::ConfigChange,
            "cwd_changed" | "cwdchanged" => HookEvent::CwdChanged,
            "file_changed" | "filechanged" => HookEvent::FileChanged,
            "worktree_create" | "worktreecreate" => HookEvent::WorktreeCreate,
            "worktree_remove" | "worktreeremove" => HookEvent::WorktreeRemove,
            "instructions_loaded" | "instructionsloaded" => HookEvent::InstructionsLoaded,
            "message_display" | "messagedisplay" => HookEvent::MessageDisplay,
            "elicitation" => HookEvent::Elicitation,
            "elicitation_result" | "elicitationresult" => HookEvent::ElicitationResult,
            "post_turn" | "postturn" => HookEvent::PostTurn,
            _ => return None,
        })
    }

    #[must_use]
    pub fn is_blocking(self) -> bool {
        matches!(
            self,
            HookEvent::PreToolUse
                | HookEvent::UserPromptSubmit
                | HookEvent::Stop
                | HookEvent::SubagentStop
                | HookEvent::PreCompact
        )
    }

    #[must_use]
    pub fn default_timeout_ms(self) -> u64 {
        match self {
            HookEvent::UserPromptSubmit
            | HookEvent::UserPromptExpansion
            | HookEvent::PreModelSwitch
            | HookEvent::PostModelSwitch => 30_000,
            HookEvent::MessageDisplay => 10_000,
            HookEvent::SessionEnd => 1_500,
            _ => 600_000,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HookConfig {
    pub event: HookEvent,
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub tools: Vec<String>,
    #[serde(default)]
    pub blocking: bool,
    #[serde(default = "default_timeout_ms")]
    pub timeout_ms: u64,
}

fn default_timeout_ms() -> u64 {
    5_000
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HookDecision {
    Allow,
    Deny(String),
    Context(String),
    Failed(String),
}

impl HookDecision {
    #[must_use]
    pub fn denial(&self) -> Option<&str> {
        match self {
            HookDecision::Deny(reason) => Some(reason),
            _ => None,
        }
    }

    #[must_use]
    pub fn additional_context(&self) -> Option<&str> {
        match self {
            HookDecision::Context(context) => Some(context),
            _ => None,
        }
    }
}

#[derive(Debug, Error)]
pub enum HookError {
    #[error("hook command must be allowlisted")]
    NotAllowlisted,
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("hook payload could not be serialized: {0}")]
    Payload(String),
    #[error("hook timed out")]
    Timeout,
}

/// Execute an allowlisted hook command with a JSON payload on stdin.
///
/// # Errors
/// Returns [`HookError::NotAllowlisted`] if `hook.command` is not in `allowlist`,
/// [`HookError::Payload`] if `payload` cannot be serialized, [`HookError::Io`] on
/// spawn or pipe errors, or [`HookError::Timeout`] if the hook exceeds `hook.timeout_ms`.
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
        .stderr(Stdio::piped())
        .spawn()?;
    let stdout_reader = spawn_reader(child.stdout.take());
    let stderr_reader = spawn_reader(child.stderr.take());
    let payload_result = match child.stdin.as_mut() {
        Some(stdin) => write_payload(stdin, payload),
        None => Ok(()),
    };
    drop(child.stdin.take());
    if let Err(error) = payload_result {
        if let Err(kill_error) = child.kill() {
            tracing::warn!(%kill_error, "hook child could not be killed after a stdin failure");
        }
        if let Err(wait_error) = child.wait() {
            tracing::warn!(%wait_error, "hook child could not be waited on after a stdin failure");
        }
        return Err(error);
    }
    let status = wait_with_timeout(&mut child, hook.timeout_ms)?;
    let output = std::process::Output {
        status,
        stdout: join_reader(stdout_reader, "stdout"),
        stderr: join_reader(stderr_reader, "stderr"),
    };
    if !output.status.success() {
        let code = output.status.code().unwrap_or(-1);
        let stderr = String::from_utf8_lossy(&output.stderr);
        let trimmed_stderr = stderr.trim();
        let message = if trimmed_stderr.is_empty() {
            format!("hook `{}` exited with {code}", hook.command)
        } else {
            format!(
                "hook `{}` exited with {code}: {trimmed_stderr}",
                hook.command
            )
        };
        return Ok(HookDecision::Failed(message));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let trimmed = stdout.trim();
    if trimmed.is_empty() {
        return Ok(HookDecision::Allow);
    }
    match serde_json::from_str::<serde_json::Value>(trimmed) {
        Ok(value) => Ok(interpret(&value)),
        Err(_) => Ok(HookDecision::Allow),
    }
}

/// A thread draining one child pipe: it returns the bytes read and the read
/// result.
type PipeReader = std::thread::JoinHandle<(Vec<u8>, std::io::Result<usize>)>;

/// Starts draining a child pipe on its own thread, so a child that fills the
/// pipe never blocks on it while the parent waits for the child to exit.
fn spawn_reader<R>(pipe: Option<R>) -> Option<PipeReader>
where
    R: Read + Send + 'static,
{
    pipe.map(|mut pipe| {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            let result = pipe.read_to_end(&mut bytes);
            (bytes, result)
        })
    })
}

/// Collects one drained pipe. A read error keeps the bytes read so far and is
/// logged, matching the previous lossy handling.
fn join_reader(reader: Option<PipeReader>, stream: &str) -> Vec<u8> {
    let Some(reader) = reader else {
        return Vec::new();
    };
    match reader.join() {
        Ok((bytes, Ok(_))) => bytes,
        Ok((bytes, Err(error))) => {
            tracing::warn!(%error, stream, "hook pipe could not be read");
            bytes
        }
        Err(_) => {
            tracing::warn!(stream, "the hook pipe reader panicked");
            Vec::new()
        }
    }
}

fn write_payload(stdin: &mut impl Write, payload: &serde_json::Value) -> Result<(), HookError> {
    let body =
        serde_json::to_vec(payload).map_err(|error| HookError::Payload(error.to_string()))?;
    stdin.write_all(&body)?;
    stdin.flush()?;
    Ok(())
}

fn interpret(value: &serde_json::Value) -> HookDecision {
    let decision = value
        .get("decision")
        .and_then(|decision| decision.as_str())
        .unwrap_or("allow");
    if decision.eq_ignore_ascii_case("deny")
        || decision.eq_ignore_ascii_case("block")
        || decision.eq_ignore_ascii_case("reject")
    {
        let reason = value
            .get("reason")
            .and_then(|reason| reason.as_str())
            .unwrap_or("blocked by hook")
            .to_string();
        return HookDecision::Deny(reason);
    }
    let context = value
        .get("hookSpecificOutput")
        .and_then(|specific| specific.get("additionalContext"))
        .and_then(|context| context.as_str())
        .map(str::to_string)
        .or_else(|| {
            value
                .get("additionalContext")
                .and_then(|context| context.as_str())
                .map(str::to_string)
        });
    match context {
        Some(context) if !context.trim().is_empty() => HookDecision::Context(context),
        _ => HookDecision::Allow,
    }
}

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
                    if let Err(kill_error) = child.kill() {
                        tracing::warn!(%kill_error, "timed-out hook child could not be killed");
                    }
                    if let Err(wait_error) = child.wait() {
                        tracing::warn!(%wait_error, "timed-out hook child could not be waited on");
                    }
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
        let result = run_hook(&hook, &["git".to_string()], &json!({}));
        assert!(matches!(result, Err(HookError::NotAllowlisted)));
    }

    #[test]
    fn a_failing_hook_is_reported_but_never_fatal() -> Result<(), HookError> {
        let hook = HookConfig {
            event: HookEvent::PreToolUse,
            command: "cmd".into(),
            args: vec!["/C".into(), "exit".into(), "3".into()],
            tools: vec![],
            blocking: false,
            timeout_ms: 5_000,
        };
        let decision = run_hook(&hook, &["cmd".to_string()], &json!({}))?;
        assert!(matches!(decision, HookDecision::Failed(_)));
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn a_failing_hook_reports_its_stderr() {
        let hook = HookConfig {
            event: HookEvent::PreToolUse,
            command: "cmd".into(),
            args: vec!["/C".into(), "echo boom 1>&2 & exit 1".into()],
            tools: Vec::new(),
            blocking: false,
            timeout_ms: 5_000,
        };
        let decision = run_hook(&hook, &["cmd".to_string()], &json!({}));
        assert!(
            matches!(decision, Ok(HookDecision::Failed(ref message)) if message.contains("boom"))
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_failing_hook_reports_its_stderr() {
        let hook = HookConfig {
            event: HookEvent::PreToolUse,
            command: "sh".into(),
            args: vec!["-c".into(), "echo boom >&2; exit 1".into()],
            tools: Vec::new(),
            blocking: false,
            timeout_ms: 5_000,
        };
        let decision = run_hook(&hook, &["sh".to_string()], &json!({}));
        assert!(
            matches!(decision, Ok(HookDecision::Failed(ref message)) if message.contains("boom"))
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_full_stderr_pipe_is_drained_while_the_hook_runs() {
        let hook = HookConfig {
            event: HookEvent::PreToolUse,
            command: "cmd".into(),
            args: vec![
                "/C".into(),
                concat!(
                    "for /L %i in (1,1,2000) do @echo ",
                    "xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx 1>&2 & exit 1"
                )
                .into(),
            ],
            tools: Vec::new(),
            blocking: false,
            timeout_ms: 5_000,
        };
        let decision = run_hook(&hook, &["cmd".to_string()], &json!({}));
        assert!(
            matches!(decision, Ok(HookDecision::Failed(ref message)) if message.contains("xxxx")),
            "a hook that fills stderr must be drained, not time out"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_full_stderr_pipe_is_drained_while_the_hook_runs() {
        let hook = HookConfig {
            event: HookEvent::PreToolUse,
            command: "sh".into(),
            args: vec![
                "-c".into(),
                concat!(
                    "i=0; while [ $i -lt 2000 ]; do ",
                    "echo xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx >&2; ",
                    "i=$((i + 1)); done; exit 1"
                )
                .into(),
            ],
            tools: Vec::new(),
            blocking: false,
            timeout_ms: 5_000,
        };
        let decision = run_hook(&hook, &["sh".to_string()], &json!({}));
        assert!(
            matches!(decision, Ok(HookDecision::Failed(ref message)) if message.contains("xxxx")),
            "a hook that fills stderr must be drained, not time out"
        );
    }

    #[test]
    fn the_event_names_are_the_ones_operators_know() {
        assert_eq!(HookEvent::PreToolUse.as_str(), "pre_tool_use");
        assert_eq!(HookEvent::UserPromptSubmit.as_str(), "user_prompt_submit");
        assert_eq!(HookEvent::SessionStart.as_str(), "session_start");
        assert_eq!(HookEvent::parse("PreToolUse"), Some(HookEvent::PreToolUse));
        assert_eq!(
            HookEvent::parse("pre-tool-use"),
            Some(HookEvent::PreToolUse)
        );
        assert_eq!(HookEvent::parse("nonsense"), None);
    }

    #[test]
    fn only_the_events_where_blocking_means_something_block() {
        assert!(HookEvent::PreToolUse.is_blocking());
        assert!(HookEvent::UserPromptSubmit.is_blocking());
        assert!(HookEvent::Stop.is_blocking());
        assert!(HookEvent::SubagentStop.is_blocking());
        assert!(HookEvent::PreCompact.is_blocking());
        assert!(!HookEvent::PostToolUse.is_blocking());
        assert!(!HookEvent::PostModelRequest.is_blocking());
        assert!(!HookEvent::Notification.is_blocking());
    }

    #[test]
    fn a_block_decision_carries_its_reason() {
        let decision = interpret(&json!({"decision": "block", "reason": "the tests are failing"}));
        assert_eq!(decision.denial(), Some("the tests are failing"));
    }

    #[test]
    fn a_hook_may_add_context_without_deciding_anything() {
        let decision = interpret(&json!({
            "hookSpecificOutput": {"additionalContext": "the migration is done"}
        }));
        assert_eq!(decision.additional_context(), Some("the migration is done"));
        assert!(decision.denial().is_none());
    }

    #[test]
    fn a_hook_that_says_nothing_allows() {
        assert_eq!(interpret(&json!({})), HookDecision::Allow);
        assert_eq!(
            interpret(&json!({"decision": "allow"})),
            HookDecision::Allow
        );
    }

    #[test]
    fn the_timeouts_match_the_lifecycle_the_events_belong_to() {
        assert_eq!(HookEvent::UserPromptSubmit.default_timeout_ms(), 30_000);
        assert_eq!(HookEvent::SessionEnd.default_timeout_ms(), 1_500);
        assert_eq!(HookEvent::PreToolUse.default_timeout_ms(), 600_000);
    }

    struct FailingWriter;

    impl Write for FailingWriter {
        fn write(&mut self, _buffer: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "closed",
            ))
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_closed_pipe_is_reported() {
        let result = write_payload(&mut FailingWriter, &json!({"event": "pre_tool_use"}));
        assert!(matches!(result, Err(HookError::Io(_))));
    }
}
