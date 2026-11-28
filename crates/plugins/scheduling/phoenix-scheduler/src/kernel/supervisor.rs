//! Minimal supervisor surface for reconciling stale and running jobs.
//!
//! Phase 1 defines data only; reconciliation stays in the existing loops.

use chrono::{DateTime, Utc};

/// Observed state of a supervised run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SupervisedState {
    /// The run is waiting to start.
    Pending,
    /// The run is active and within its lease.
    Running,
    /// The run finished successfully.
    Succeeded,
    /// The run failed and awaits retry or dead-lettering.
    Failed,
}

/// One run observed by the supervisor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SupervisedRun {
    /// Unique run identifier.
    pub run_id: String,
    /// Job that owns the run.
    pub job_id: String,
    /// Observed state.
    pub state: SupervisedState,
    /// Last time the run was seen, when known.
    pub last_seen_at: Option<DateTime<Utc>>,
}

/// Marker trait for a supervisor that reconciles runs.
pub trait Supervisor: Send + Sync {}
