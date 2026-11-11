//! Typed tool lifecycle: one [`ToolInvocation`] in, one [`ToolOutcome`] out.
//!
//! The registry still owns authorization (a call must clear policy before its body runs) and
//! execution bounds, but the *flow* around a call — parking for approval, recording a denial,
//! surfacing an abort — belongs to the caller, which reads it off the typed outcome instead of
//! matching on output strings. Call id, policy decision, approval state, bounded output and
//! cancellation therefore travel in one record.

use std::collections::BTreeMap;
use std::time::Instant;

use phoenix_apply_patch::AppliedPatch;
use phoenix_core::{ToolDecision, ToolOutput};
use serde_json::Value;
use tokio_util::sync::CancellationToken;

/// Where a tool call came from.
///
/// The origin decides how a capability is gated. A shell command inside an interactive
/// loop run and the same command inside a scheduled automation are different risks, and
/// the gate matrix is what tells them apart.
pub use phoenix_security::trust::Origin;

/// The permission mode a session runs under.
///
/// The mode is the baseline a call is judged against. It is re-exported here so a
/// caller that already reaches the trust layer through the tool lifecycle does not
/// need a second edge to it.
pub use phoenix_security::trust::SessionMode;

/// Authorization state carried into an invocation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalState {
    /// No human decision applies; policy alone decides whether the call may run.
    NotRequired,
    /// An operator approved this exact call once. The approval is single-use.
    ApprovedOnce,
    /// An operator denied this exact call. It must never run, even if policy would allow it.
    Denied,
}

/// One typed tool invocation.
#[derive(Debug, Clone)]
pub struct ToolInvocation {
    /// Provider call id this invocation answers; the outcome echoes it back.
    pub call_id: String,
    pub tool: String,
    pub arguments: Value,
    pub approval: ApprovalState,
    /// Cancelling this token aborts the call: the body future is dropped, any child process
    /// dies with it, and the outcome carries the structured aborted output.
    pub cancellation: CancellationToken,
    /// The thread the invocation belongs to. It is recorded with the artifacts a tool
    /// produces, so a file can be traced back to the conversation that wrote it.
    pub thread_id: Option<phoenix_core::ThreadId>,
    /// The run the invocation belongs to.
    pub run_id: Option<phoenix_core::RunId>,
    /// Trusted authenticated owner stamped by the API/runtime, never tool arguments.
    pub owner_id: Option<String>,
    /// Where the call came from. It decides how the capability is gated.
    pub origin: Origin,
    /// The permission mode the session runs under.
    ///
    /// The mode is the baseline the call is judged against: it may approve what the
    /// policy only asked about, and it may refuse what the policy allowed. It may never
    /// approve what the policy refused.
    pub mode: phoenix_security::trust::SessionMode,
    /// Trusted process environment overrides supplied by an authenticated host-job API caller.
    /// Kept out of the tool argument payload so secrets do not enter model transcripts.
    pub environment_overrides: BTreeMap<String, String>,
    /// Return a managed process session immediately instead of waiting for initial output.
    pub process_start_only: bool,
}

/// The context an invocation runs in.
///
/// The context is recorded with the artifacts a tool produces, so a file can be traced back
/// to the thread and the run that wrote it.
#[derive(Debug, Clone, Default)]
pub struct InvocationContext {
    /// The thread the invocation belongs to.
    pub thread_id: Option<phoenix_core::ThreadId>,
    /// The run the invocation belongs to.
    pub run_id: Option<phoenix_core::RunId>,
    /// Trusted authenticated owner for owner-scoped durable capabilities.
    pub owner_id: Option<String>,
    /// Provider call id used to correlate an external task submission.
    pub call_id: Option<String>,
}

impl ToolInvocation {
    /// A fresh, uncancelled invocation with no human decision attached.
    pub fn new(call_id: impl Into<String>, tool: impl Into<String>, arguments: Value) -> Self {
        Self {
            call_id: call_id.into(),
            tool: tool.into(),
            arguments,
            approval: ApprovalState::NotRequired,
            cancellation: CancellationToken::new(),
            thread_id: None,
            run_id: None,
            owner_id: None,
            // An interactive call is the common case, and it is the least restricted
            // origin. A caller that is not one must say so.
            origin: Origin::LoopRun,
            // A call that does not say which mode it runs under runs under the
            // conservative one: every gated call waits for a human.
            mode: phoenix_security::trust::SessionMode::Default,
            environment_overrides: BTreeMap::new(),
            process_start_only: false,
        }
    }

    /// Record where the call came from.
    pub fn with_origin(mut self, origin: Origin) -> Self {
        self.origin = origin;
        self
    }

    /// Attribute the invocation to a thread and a run.
    pub fn with_context(
        mut self,
        thread_id: Option<phoenix_core::ThreadId>,
        run_id: Option<phoenix_core::RunId>,
    ) -> Self {
        self.thread_id = thread_id;
        self.run_id = run_id;
        self
    }

    /// Attach a trusted owner supplied by the authenticated runtime.
    pub fn with_owner_id(mut self, owner_id: Option<String>) -> Self {
        self.owner_id = owner_id;
        self
    }

    pub fn with_approval(mut self, approval: ApprovalState) -> Self {
        self.approval = approval;
        self
    }

    /// Record the permission mode the session runs under.
    pub fn with_mode(mut self, mode: phoenix_security::trust::SessionMode) -> Self {
        self.mode = mode;
        self
    }

    pub fn with_cancellation(mut self, cancellation: CancellationToken) -> Self {
        self.cancellation = cancellation;
        self
    }

    /// Attach request-scoped process variables outside the JSON tool arguments and transcript.
    pub fn with_environment_overrides(mut self, environment: BTreeMap<String, String>) -> Self {
        self.environment_overrides = environment;
        self
    }

    /// Start a managed child and return its session handle immediately.
    pub fn with_process_start_only(mut self, start_only: bool) -> Self {
        self.process_start_only = start_only;
        self
    }
}

/// Terminal state of one invocation.
#[derive(Debug, Clone)]
pub enum ToolCallResult {
    /// The tool body ran. Tool-level failures and timeouts land here too.
    Output {
        output: ToolOutput,
        /// Committed `apply_patch` delta, when the tool produced one.
        patch_delta: Option<AppliedPatch>,
    },
    /// The body was dropped because the invocation was cancelled before it finished.
    Aborted { output: ToolOutput },
    /// Policy denied the call; the body never ran.
    Denied { reason: String },
    /// Policy requires approval and the invocation carried none; the body never ran.
    ApprovalRequired { reason: String },
    /// The operator denied this exact call; the body never ran.
    ApprovalDenied,
}

impl ToolCallResult {
    /// The terminal text this result is recorded as in transcripts and events.
    pub fn recorded_output(&self) -> ToolOutput {
        match self {
            ToolCallResult::Output { output, .. } | ToolCallResult::Aborted { output } => {
                output.clone()
            }
            ToolCallResult::Denied { reason } => {
                ToolOutput::error(format!("tool denied: {reason}"))
            }
            ToolCallResult::ApprovalRequired { reason } => ToolOutput::error(format!(
                "approval required but no approval workflow is available: {reason}"
            )),
            ToolCallResult::ApprovalDenied => {
                ToolOutput::error("tool call was denied by the operator")
            }
        }
    }
}

/// Outcome of one invocation: what policy decided, what approval applied, and what the call
/// produced (or why it produced nothing).
#[derive(Debug, Clone)]
pub struct ToolOutcome {
    /// Provider call id this outcome answers.
    pub call_id: String,
    pub tool: String,
    /// Effective policy decision for this invocation.
    pub decision: ToolDecision,
    /// Approval state the invocation carried.
    pub approval: ApprovalState,
    pub result: ToolCallResult,
}

impl ToolOutcome {
    /// The output to record for this call, whichever terminal state it reached.
    pub fn output(&self) -> ToolOutput {
        self.result.recorded_output()
    }

    /// The committed `apply_patch` delta, when the body produced one.
    pub fn patch_delta(&self) -> Option<&AppliedPatch> {
        match &self.result {
            ToolCallResult::Output { patch_delta, .. } => patch_delta.as_ref(),
            _ => None,
        }
    }

    /// Whether cancellation aborted the call.
    pub fn is_aborted(&self) -> bool {
        matches!(self.result, ToolCallResult::Aborted { .. })
    }

    /// Split into the recorded output and any committed patch delta.
    pub fn into_parts(self) -> (ToolOutput, Option<AppliedPatch>) {
        match self.result {
            ToolCallResult::Output {
                output,
                patch_delta,
            } => (output, patch_delta),
            ToolCallResult::Aborted { output } => (output, None),
            other => (other.recorded_output(), None),
        }
    }
}

/// Codex parity: an aborted call reports its elapsed time floored at 0.1 s with one decimal
/// place. `exec_command` uses the unified-exec wording
/// (`Wall time: {secs} seconds\naborted by user`); every other tool uses
/// `aborted by user after {secs}s`.
pub(crate) fn aborted_output(started: Instant, tool: &str) -> ToolOutput {
    let secs = started.elapsed().as_secs_f32().max(0.1);
    if tool == "exec_command" {
        ToolOutput::error(format!("Wall time: {secs:.1} seconds\naborted by user"))
    } else {
        ToolOutput::error(format!("aborted by user after {secs:.1}s"))
    }
}
