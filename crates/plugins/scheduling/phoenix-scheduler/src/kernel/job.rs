//! Minimal job descriptor surface.
//!
//! Phase 1 defines host-independent data only; the durable repository types stay
//! the source of truth for persisted jobs.

/// Lifecycle phase of a scheduled job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobPhase {
    /// The job is eligible for claiming.
    Active,
    /// The job is paused by an operator.
    Paused,
    /// The job has been removed.
    Removed,
}

/// Host-independent description of a scheduled job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobDescriptor {
    /// Stable job id.
    pub id: String,
    /// Human-readable name.
    pub name: String,
    /// Owner scope, when scoped.
    pub owner_id: Option<String>,
    /// Current lifecycle phase.
    pub phase: JobPhase,
}
