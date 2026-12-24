use std::collections::BTreeMap;
use std::time::Instant;

use phoenix_apply_patch::AppliedPatch;
use phoenix_core::{ToolDecision, ToolOutput};
use serde_json::Value;
use tokio_util::sync::CancellationToken;

pub use phoenix_security::trust::Origin;

pub use phoenix_security::trust::SessionMode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalState {
    NotRequired,
    ApprovedOnce,
    Denied,
}

#[derive(Debug, Clone)]
pub struct ToolInvocation {
    pub call_id: String,
    pub tool: String,
    pub arguments: Value,
    pub approval: ApprovalState,
    pub cancellation: CancellationToken,
    pub thread_id: Option<phoenix_core::ThreadId>,
    pub run_id: Option<phoenix_core::RunId>,
    pub owner_id: Option<String>,
    pub origin: Origin,
    pub mode: phoenix_security::trust::SessionMode,
    pub environment_overrides: BTreeMap<String, String>,
    pub process_start_only: bool,
}

#[derive(Debug, Clone, Default)]
pub struct InvocationContext {
    pub thread_id: Option<phoenix_core::ThreadId>,
    pub run_id: Option<phoenix_core::RunId>,
    pub owner_id: Option<String>,
    pub call_id: Option<String>,
}

impl ToolInvocation {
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
            origin: Origin::LoopRun,
            mode: phoenix_security::trust::SessionMode::Default,
            environment_overrides: BTreeMap::new(),
            process_start_only: false,
        }
    }

    pub fn with_origin(mut self, origin: Origin) -> Self {
        self.origin = origin;
        self
    }

    pub fn with_context(
        mut self,
        thread_id: Option<phoenix_core::ThreadId>,
        run_id: Option<phoenix_core::RunId>,
    ) -> Self {
        self.thread_id = thread_id;
        self.run_id = run_id;
        self
    }

    pub fn with_owner_id(mut self, owner_id: Option<String>) -> Self {
        self.owner_id = owner_id;
        self
    }

    pub fn with_approval(mut self, approval: ApprovalState) -> Self {
        self.approval = approval;
        self
    }

    pub fn with_mode(mut self, mode: phoenix_security::trust::SessionMode) -> Self {
        self.mode = mode;
        self
    }

    pub fn with_cancellation(mut self, cancellation: CancellationToken) -> Self {
        self.cancellation = cancellation;
        self
    }

    pub fn with_environment_overrides(mut self, environment: BTreeMap<String, String>) -> Self {
        self.environment_overrides = environment;
        self
    }

    pub fn with_process_start_only(mut self, start_only: bool) -> Self {
        self.process_start_only = start_only;
        self
    }
}

#[derive(Debug, Clone)]
pub enum ToolCallResult {
    Output {
        output: ToolOutput,
        patch_delta: Option<AppliedPatch>,
    },
    Aborted {
        output: ToolOutput,
    },
    Denied {
        reason: String,
    },
    ApprovalRequired {
        reason: String,
    },
    ApprovalDenied,
}

impl ToolCallResult {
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

#[derive(Debug, Clone)]
pub struct ToolOutcome {
    pub call_id: String,
    pub tool: String,
    pub decision: ToolDecision,
    pub approval: ApprovalState,
    pub result: ToolCallResult,
}

impl ToolOutcome {
    pub fn output(&self) -> ToolOutput {
        self.result.recorded_output()
    }

    pub fn patch_delta(&self) -> Option<&AppliedPatch> {
        match &self.result {
            ToolCallResult::Output { patch_delta, .. } => patch_delta.as_ref(),
            _ => None,
        }
    }

    pub fn is_aborted(&self) -> bool {
        matches!(self.result, ToolCallResult::Aborted { .. })
    }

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

pub(crate) fn aborted_output(started: Instant, tool: &str) -> ToolOutput {
    let secs = started.elapsed().as_secs_f32().max(0.1);
    if tool == "exec_command" {
        ToolOutput::error(format!("Wall time: {secs:.1} seconds\naborted by user"))
    } else {
        ToolOutput::error(format!("aborted by user after {secs:.1}s"))
    }
}
