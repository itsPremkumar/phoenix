//! Persistent run recovery.
//!
//! An interrupted run is restored from its last checkpoint, and any tool
//! outcome that finished but was not acknowledged ("ambiguous") is reconciled
//! before work resumes. Recovery state is durable so a crash mid-recovery does
//! not lose progress.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Status of a recovery attempt.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum RecoveryStatus {
    /// Recovery has not started.
    Pending,
    /// Checkpoint restored, reconciling.
    Restoring,
    /// Ambiguous outcomes reconciled, ready to resume.
    Ready,
    /// Recovery failed.
    Failed,
}

impl RecoveryStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Restoring => "restoring",
            Self::Ready => "ready",
            Self::Failed => "failed",
        }
    }
    pub fn from_str(value: &str) -> Self {
        match value {
            "restoring" => Self::Restoring,
            "ready" => Self::Ready,
            "failed" => Self::Failed,
            _ => Self::Pending,
        }
    }
}

/// A durable recovery record for an interrupted run.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunRecovery {
    /// Phoenix record id (`run_recovery:<uuid>`).
    pub record_id: String,
    /// The run being recovered.
    pub run_id: String,
    /// Last checkpoint id restored from.
    pub checkpoint_id: Option<String>,
    /// Recovery status.
    pub status: String,
    /// Number of ambiguous tool outcomes found.
    pub ambiguous: i64,
    /// Number of ambiguous outcomes reconciled.
    pub reconciled: i64,
    /// Human-readable recovery note.
    pub note: Option<String>,
    /// ISO timestamp.
    pub created_at: String,
}

/// An ambiguous tool outcome that completed but was not acknowledged.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AmbiguousOutcome {
    /// Phoenix record id (`ambiguous_outcome:<uuid>`).
    pub record_id: String,
    /// Owning run id.
    pub run_id: String,
    /// Tool that produced the outcome.
    pub tool: String,
    /// Tool call id being reconciled.
    pub call_id: String,
    /// Serialised observed outcome (JSON).
    pub observed: String,
    /// `pending` | `applied` | `discarded`.
    pub resolution: String,
    /// ISO timestamp.
    pub created_at: String,
}

/// Owner-bound run recovery and reconciliation.
#[async_trait]
pub trait RunRecoveryRepository: Send + Sync {
    /// Return an owner-scoped view of this repository.
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn RunRecoveryRepository>;

    /// Begin recovery for a run from a checkpoint.
    async fn begin(
        &self,
        run_id: &str,
        checkpoint_id: Option<&str>,
    ) -> Result<RunRecovery>;

    /// Advance recovery status.
    async fn set_status(
        &self,
        recovery_id: &str,
        status: RecoveryStatus,
        note: Option<&str>,
    ) -> Result<RunRecovery>;

    /// Record an ambiguous tool outcome discovered during reconciliation.
    async fn record_ambiguous(
        &self,
        run_id: &str,
        tool: &str,
        call_id: &str,
        observed: &str,
    ) -> Result<AmbiguousOutcome>;

    /// Resolve an ambiguous outcome (`applied` | `discarded`).
    async fn resolve_ambiguous(
        &self,
        outcome_id: &str,
        resolution: &str,
    ) -> Result<AmbiguousOutcome>;

    /// Fetch the latest recovery record for a run.
    async fn latest(&self, run_id: &str) -> Result<Option<RunRecovery>>;

    /// List ambiguous outcomes for a run still pending resolution.
    async fn pending_ambiguous(&self, run_id: &str) -> Result<Vec<AmbiguousOutcome>>;
}

/// Validate a checkpoint reference.
pub fn validate_checkpoint(checkpoint_id: Option<&str>) -> Result<()> {
    if let Some(id) = checkpoint_id {
        if id.trim().is_empty() {
            return Err(PhoenixError::Invalid(
                "checkpoint id must be non-empty when provided".into(),
            ));
        }
    }
    Ok(())
}

/// Validate an ambiguous-outcome resolution.
pub fn is_valid_resolution(resolution: &str) -> bool {
    matches!(resolution, "applied" | "discarded")
}

/// Compute how many ambiguous outcomes remain unresolved.
pub fn remaining_ambiguous(reconciled: i64, total: i64) -> i64 {
    (total - reconciled).max(0)
}

/// Guard used before recording an ambiguous outcome.
pub fn validate_ambiguous(run_id: &str, tool: &str, call_id: &str) -> Result<()> {
    if run_id.trim().is_empty() || tool.trim().is_empty() || call_id.trim().is_empty() {
        return Err(PhoenixError::Invalid(
            "ambiguous outcome requires run_id, tool and call_id".into(),
        ));
    }
    Ok(())
}
