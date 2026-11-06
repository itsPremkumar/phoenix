//! Narrow, prompt-preserving worker execution context. The host still owns
//! agent sessions, tool policy, sandboxing, budgets, and cancellation. This
//! interface does not implement a second model/agent loop.

use serde::{Deserialize, Serialize};

use crate::mandate::Mandate;
use crate::sources::Trust;
use crate::storage::repository::WorkerInputRecord;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WorkerContext {
    #[serde(default)]
    pub original_request: String,
    #[serde(default)]
    pub request_from_trigger: bool,
    #[serde(default)]
    pub request_trust: Trust,
    #[serde(default)]
    pub system_prompt: String,
    #[serde(default)]
    pub mandate: Mandate,
    #[serde(default)]
    pub pending_inputs: Vec<WorkerInputRecord>,
    #[serde(default)]
    pub recalled_context: String,
    #[serde(default)]
    pub scope: super::runtime::RuntimeScope,
    /// Process-local host cancellation, never persisted as authority.
    #[serde(skip)]
    pub cancellation: tokio_util::sync::CancellationToken,
}

/// A host delivery adapter must distinguish transport delivery from the
/// message actually entering model history. Only Taken permits consumption.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputDelivery {
    Taken,
    Queued,
    Unavailable,
}
