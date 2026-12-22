use std::sync::Arc;

use futures_util::future::BoxFuture;
use serde_json::Value;

use crate::clock::Clock;
use crate::registry::{DurableRuntime, ServiceMap};
use crate::task::{TaskOutcome, TaskRecord};

#[derive(Clone)]
pub struct Phase {
    pub name: &'static str,
    pub run: PhaseFn,
}

impl std::fmt::Debug for Phase {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Phase")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

pub type PhaseFn =
    Arc<dyn Fn(TaskCtx) -> BoxFuture<'static, Result<PhaseResult, TaskFailure>> + Send + Sync>;

#[derive(Clone)]
pub struct TaskSpec {
    pub name: String,
    pub version: u32,
    pub initial: Value,
    pub phases: Vec<Phase>,
    pub abort: Option<AbortFn>,
}

impl std::fmt::Debug for TaskSpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TaskSpec")
            .field("name", &self.name)
            .field("version", &self.version)
            .field("initial", &self.initial)
            .field("phases", &self.phases)
            .finish_non_exhaustive()
    }
}

pub type AbortFn = Arc<dyn Fn(TaskCtx) -> BoxFuture<'static, ()> + Send + Sync>;

#[derive(Debug, Clone)]
pub enum PhaseResult {
    Continue { checkpoint: Value },
    Terminal(TaskOutcome),
    Sleep { until: i64, checkpoint: Value },
    Wait { on: Vec<String>, checkpoint: Value },
}

#[derive(Debug, Clone)]
pub struct TaskFailure {
    pub message: String,
}

pub const CANCEL_SENTINEL: &str = "__px_cancelled__";

impl TaskFailure {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    #[must_use]
    pub fn cancelled() -> Self {
        Self {
            message: CANCEL_SENTINEL.to_string(),
        }
    }

    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.message == CANCEL_SENTINEL
    }
}

#[derive(Clone)]
pub struct TaskCtx {
    pub runtime: Arc<dyn DurableRuntime>,
    pub task: TaskRecord,
    pub cancel: tokio_util::sync::CancellationToken,
    pub checkpoint: Value,
    pub clock: Arc<dyn Clock>,
    pub services: ServiceMap,
    pub resumed_after_restart: bool,
}

impl std::fmt::Debug for TaskCtx {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TaskCtx")
            .field("task", &self.task)
            .field("checkpoint", &self.checkpoint)
            .field("services", &self.services)
            .field("resumed_after_restart", &self.resumed_after_restart)
            .finish_non_exhaustive()
    }
}
