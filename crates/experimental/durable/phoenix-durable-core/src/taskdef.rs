//! Task definitions: durable state machines with a checkpoint at every step.
//! A phase is a *resumable step* — it does a bounded unit of work and returns
//! where the machine is; the scheduler persists before the next dispatch.

use std::sync::Arc;

use futures_util::future::BoxFuture;
use serde_json::Value;

use crate::clock::Clock;
use crate::registry::{DurableRuntime, ServiceMap};
use crate::task::{TaskOutcome, TaskRecord};
use crate::Ctx;

/// One phase of a task state machine.
#[derive(Clone)]
pub struct Phase {
    pub name: &'static str,
    #[allow(clippy::type_complexity)]
    pub run: PhaseFn,
}

pub type PhaseFn = Arc<
    dyn Fn(TaskCtx) -> BoxFuture<'static, Result<PhaseResult, TaskFailure>> + Send + Sync,
>;

/// A task definition. `version` must match the checkpoint's `kind_version`;
/// on mismatch the task fails with a migration report rather than guessing.
#[derive(Clone)]
pub struct TaskSpec {
    pub name: String,
    pub version: u32,
    /// Initial checkpoint when a task is created without one.
    pub initial: Value,
    pub phases: Vec<Phase>,
    /// Cleanup handler; runs when the task is aborted (even after a crash).
    pub abort: Option<AbortFn>,
}

pub type AbortFn = Arc<dyn Fn(TaskCtx) -> BoxFuture<'static, ()> + Send + Sync>;

/// What a phase returns — the checkpoint contract.
#[derive(Debug, Clone)]
pub enum PhaseResult {
    /// More work now: persist the checkpoint and move to the next phase.
    Continue { checkpoint: Value },
    /// Done forever; the outcome is committed with the task.
    Terminal(TaskOutcome),
    /// Persist a sleep; the scheduler resumes this phase at/after `until`.
    Sleep { until: i64, checkpoint: Value },
    /// Persist a wait; the scheduler resumes when all `on` tasks are terminal.
    Wait { on: Vec<String>, checkpoint: Value },
}

#[derive(Debug, Clone)]
pub struct TaskFailure {
    pub message: String,
}

/// The sentinel message the scheduler treats as "cancelled, run the abort
/// handler" rather than "failed".
pub const CANCEL_SENTINEL: &str = "__px_cancelled__";

impl TaskFailure {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    /// Report cancellation from inside a phase (e.g. a cancelled model call).
    pub fn cancelled() -> Self {
        Self {
            message: CANCEL_SENTINEL.to_string(),
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.message == CANCEL_SENTINEL
    }
}

/// Context handed to a phase (and to tools via the runtime).
#[derive(Clone)]
pub struct TaskCtx {
    /// Commit / nested-tool / progress surface into the harness.
    pub runtime: Arc<dyn DurableRuntime>,
    /// Snapshot of the task record at claim time.
    pub task: TaskRecord,
    /// Cancels when the task is aborted. Cancelling the wait never cancels
    /// committed work.
    pub cancel: tokio_util::sync::CancellationToken,
    pub checkpoint: Value,
    pub clock: Arc<dyn Clock>,
    pub services: ServiceMap,
    /// Interrupted-output marker: set when the harness resumed this task after
    /// a crash and the task was cut off mid-phase.
    pub resumed_after_restart: bool,
}
