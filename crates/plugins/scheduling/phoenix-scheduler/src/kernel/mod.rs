//! Additive scheduler kernel surface.
//!
//! Phase 1 of the consolidation (see `DUPLICATION_CONSOLIDATION_MASTER_PLAN.md`
//! section 3.1) introduces type surfaces only. Nothing in this module changes a
//! running scheduler loop; the existing facades remain canonical until a later
//! phase.

/// Serializable trigger surface (`at`, `every`, `cron`).
pub mod schedule;
/// Evaluation data for deciding which occurrences are due.
pub mod evaluate;
/// Dispatch request and receipt data.
pub mod dispatch;
/// Pure retry/backoff data types and constructors.
pub mod retry;
/// Pure terminal/dead-letter data types and constructors.
pub mod terminal;
/// Supervisor state types.
pub mod supervisor;
/// Job descriptor types.
pub mod job;
/// Canonical feature surface and its policy/context types.
pub mod features;
