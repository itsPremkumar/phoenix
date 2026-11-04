//! Shared context: the swarm blackboard.
//!
//! Workers record observations, interim results, and evidence on an append-only
//! [`BlackboardNote`] that carries provenance (author, task, run, evidence, confidence, and
//! trust class). Notes are never edited; a correction posts a *new* note that references the
//! one it supersedes, which is what makes conflicts detectable and replayable. See
//! [`blackboard`] for the service and [`retrieve`] for scoped retrieval and conflict logic.

pub mod blackboard;
pub mod retrieve;

pub use blackboard::Blackboard;
pub use retrieve::{detect_conflicts, revision_chain, scoped, suggest_trust};
