//! Dead-letter capture and recovery for events that failed downstream processing.
//!
//! A dead letter is a durable record of an event that could not be processed (a failed
//! settlement, a rejected message, a reconciliation action that panicked). Capturing it
//! prevents silent loss: the operator sees it in telemetry and can trigger a recovery
//! action, which re-emits the event as `RecoveryAction`. The actual persistence and
//! in-process journal live on [`crate::telemetry::Telemetry`] (see `metrics.rs`).

use serde::{Deserialize, Serialize};

/// A captured, un-processed event awaiting operator recovery.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeadLetter {
    /// Unique dead-letter id.
    pub id: String,
    /// The original event kind (as a string), for triage.
    pub kind: String,
    /// The original event payload, preserved verbatim.
    pub payload: serde_json::Value,
    /// Why the event was dead-lettered.
    pub reason: String,
    /// RFC3339 capture time.
    pub at: String,
    /// Whether a recovery action has been emitted for this dead letter.
    pub recovered: bool,
}
