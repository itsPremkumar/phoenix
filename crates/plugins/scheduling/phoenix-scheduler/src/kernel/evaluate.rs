//! Minimal evaluation surface for deciding which occurrences are due.
//!
//! Phase 1 defines data only; due-job selection stays in the existing loops.

use crate::kernel::features::ClaimCtx;

/// Result of evaluating one job during a tick.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Evaluation {
    /// Context that produced this evaluation.
    pub ctx: ClaimCtx,
    /// Whether the job is due at `ctx.now`.
    pub due: bool,
    /// Reason the job was skipped, when it was.
    pub skip_reason: Option<&'static str>,
}

/// Marker trait for components that evaluate due jobs.
pub trait Evaluator: Send + Sync {}
