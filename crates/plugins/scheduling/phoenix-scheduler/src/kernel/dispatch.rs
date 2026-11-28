//! Minimal dispatch surface.
//!
//! Phase 1 defines data only; the existing scheduler and automation loops remain
//! the owners of dispatch behaviour.

/// A claimed occurrence handed to the dispatcher.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DispatchRequest {
    /// Job that owns the occurrence.
    pub job_id: String,
    /// Unique run id reserved for this occurrence.
    pub run_id: String,
    /// Owner scope, when the caller is scoped.
    pub owner_id: Option<String>,
    /// Prompt assembled for the run.
    pub prompt: String,
    /// Trigger label (`"schedule"` or `"manual"`).
    pub trigger: String,
}

/// Acknowledgement returned once an occurrence is dispatched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DispatchReceipt {
    /// Job that owns the occurrence.
    pub job_id: String,
    /// Run id that was accepted.
    pub run_id: String,
    /// Whether the dispatch was accepted.
    pub accepted: bool,
}

/// Marker trait for a component that can dispatch a [`DispatchRequest`].
pub trait Dispatcher: Send + Sync {}
