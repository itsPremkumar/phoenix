//! Hooks executed around tool calls, turns and the session.
//!
//! A hook is a bounded allowlisted command that receives a JSON payload on stdin and may
//! return a JSON decision on stdout. Hook failures are reported, never fatal: a broken hook
//! must not take a run down.
//!
//! The event catalogue matches the one Claude Code exposes, so a hook an operator has
//! already written keeps working. The names are the contract: `PreToolUse`,
//! `PostToolUse`, `UserPromptSubmit`, `Stop`, `SessionStart` and the rest.
//!
//! Two rules shape the whole module:
//!
//! * A hook may *block* the thing it observes, but only at the points where blocking
//!   means something. A `PostToolUse` hook that says "no" cannot un-run the tool.
//! * A hook that fails is reported. The run continues, because a broken hook is a
//!   configuration problem and not a reason to lose the work.

use std::io::Write;
use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// The lifecycle point a hook reacts to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HookEvent {
    // ---- once per session --------------------------------------------------
    /// The session is starting or resuming.
    SessionStart,
    /// The session is ending.
    SessionEnd,
    /// The runtime is preparing itself (`--init`, `--maintenance`).
    Setup,

    // ---- once per turn -----------------------------------------------------
    /// The user submitted a prompt.
    UserPromptSubmit,
    /// The prompt was expanded before it was sent.
    UserPromptExpansion,
    /// The agent is about to finish its turn.
    Stop,
    /// The turn ended in failure.
    StopFailure,
    /// A delegated child started.
    SubagentStart,
    /// A delegated child stopped.
    SubagentStop,
    /// A teammate went idle.
    TeammateIdle,
    /// A task was created.
    TaskCreated,
    /// A task was completed.
    TaskCompleted,

    // ---- around a tool call ------------------------------------------------
    /// A tool is about to run.
    PreToolUse,
    /// A tool ran and succeeded.
    PostToolUse,
    /// A tool ran and failed.
    PostToolUseFailure,
    /// A batch of tool calls finished.
    PostToolBatch,
    /// A tool call needs a human decision.
    PermissionRequest,
    /// A tool call was refused.
    PermissionDenied,

    // ---- around the model --------------------------------------------------
    /// The model is about to be called.
    PreModelRequest,
    /// The model answered.
    PostModelRequest,
    /// The model is about to be swapped.
    PreModelSwitch,
    /// The model was swapped.
    PostModelSwitch,

    // ---- around the context ------------------------------------------------
    /// The context is about to be compacted.
    PreCompact,
    /// The context was compacted.
    PostCompact,

    // ---- the rest ----------------------------------------------------------
    /// The runtime wants the operator's attention.
    Notification,
    /// The configuration changed.
    ConfigChange,
    /// The working directory changed.
    CwdChanged,
    /// A file changed.
    FileChanged,
    /// A worktree was created.
    WorktreeCreate,
    /// A worktree was removed.
    WorktreeRemove,
    /// Instructions were loaded into the context.
    InstructionsLoaded,
    /// A message is about to be shown to the operator.
    MessageDisplay,
    /// The runtime asked the operator something.
    Elicitation,
    /// The operator answered.
    ElicitationResult,
    /// The turn ended.
    ///
    /// Phoenix's own name for the end of a turn, kept so a configuration written for the
    /// older catalogue still fires.
    PostTurn,
}

impl HookEvent {
    /// The wire name. It is the name written in a settings file.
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

    /// Parse an event name.
    ///
    /// The comparison is case-insensitive and ignores the separators, so a name written
    /// `PreToolUse`, `pre_tool_use` and `pre-tool-use` are the same event.
    pub fn parse(value: &str) -> Option<Self> {
        let normalized = value
            .trim()
            .to_ascii_lowercase()
            .replace(['-', ' '], "_");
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

    /// Whether the event may block the action it observes.
    ///
    /// Blocking only means something where the action has not happened yet, or where the
    /// action is "finish the turn" and the agent may be told to carry on.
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

    /// The default time the event's callbacks may run.
    ///
    /// The bounds are the ones Claude Code uses: most events get ten minutes, the
    /// interactive ones get half a minute, and the shutdown one gets a second and a half
    /// because the process is on its way out.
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
    /// Continue, with extra context for the agent.
    ///
    /// The context is not a decision: it rides the next model request without changing
    /// what the agent is allowed to do.
    Context(String),
    /// The hook failed; the run continues but the failure is reported.
    Failed(String),
}

impl HookDecision {
    /// The reason the hook blocked, when it blocked.
    pub fn denial(&self) -> Option<&str> {
        match self {
            HookDecision::Deny(reason) => Some(reason),
            _ => None,
        }
    }

    /// The extra context the hook supplied, when it supplied any.
    pub fn additional_context(&self) -> Option<&str> {
        match self {
            HookDecision::Context(context) => Some(context),
            _ => None,
        }
    }
}

/// What a hook returned.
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
/// A hook exits 0 to allow, and may print `{"decision":"block","reason":"..."}` to
/// block. It may also print
/// `{"hookSpecificOutput":{"additionalContext":"..."}}` to add context without deciding
/// anything. Any other failure is reported as [`HookDecision::Failed`] so the caller can
/// log it and continue.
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
        Ok(value) => Ok(interpret(value)),
        // A hook that prints something that is not JSON does not block.
        Err(_) => Ok(HookDecision::Allow),
    }
}

/// Interpret what a hook printed.
fn interpret(value: serde_json::Value) -> HookDecision {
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
    // The context is additive: it never turns into a decision, so a hook that only
    // supplies context is allowed to say so.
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

    #[test]
    fn the_event_names_are_the_ones_operators_know() {
        assert_eq!(HookEvent::PreToolUse.as_str(), "pre_tool_use");
        assert_eq!(HookEvent::UserPromptSubmit.as_str(), "user_prompt_submit");
        assert_eq!(HookEvent::SessionStart.as_str(), "session_start");
        assert_eq!(HookEvent::parse("PreToolUse"), Some(HookEvent::PreToolUse));
        assert_eq!(HookEvent::parse("pre-tool-use"), Some(HookEvent::PreToolUse));
        assert_eq!(HookEvent::parse("nonsense"), None);
    }

    #[test]
    fn only_the_events_where_blocking_means_something_block() {
        assert!(HookEvent::PreToolUse.is_blocking());
        assert!(HookEvent::UserPromptSubmit.is_blocking());
        assert!(HookEvent::Stop.is_blocking());
        assert!(HookEvent::SubagentStop.is_blocking());
        assert!(HookEvent::PreCompact.is_blocking());
        // A hook that runs after the fact cannot un-run it.
        assert!(!HookEvent::PostToolUse.is_blocking());
        assert!(!HookEvent::PostModelRequest.is_blocking());
        assert!(!HookEvent::Notification.is_blocking());
    }

    #[test]
    fn a_block_decision_carries_its_reason() {
        let decision = interpret(json!({"decision": "block", "reason": "the tests are failing"}));
        assert_eq!(decision.denial(), Some("the tests are failing"));
    }

    #[test]
    fn a_hook_may_add_context_without_deciding_anything() {
        let decision = interpret(json!({
            "hookSpecificOutput": {"additionalContext": "the migration is done"}
        }));
        assert_eq!(
            decision.additional_context(),
            Some("the migration is done")
        );
        assert!(decision.denial().is_none());
    }

    #[test]
    fn a_hook_that_says_nothing_allows() {
        assert_eq!(interpret(json!({})), HookDecision::Allow);
        assert_eq!(interpret(json!({"decision": "allow"})), HookDecision::Allow);
    }

    #[test]
    fn the_timeouts_match_the_lifecycle_the_events_belong_to() {
        assert_eq!(HookEvent::UserPromptSubmit.default_timeout_ms(), 30_000);
        assert_eq!(HookEvent::SessionEnd.default_timeout_ms(), 1_500);
        assert_eq!(HookEvent::PreToolUse.default_timeout_ms(), 600_000);
    }
}
