//! Self-organizing planning module for the swarm subsystem.
//!
//! This module owns the lifecycle of a bounded task decomposition:
//! * [`validate`] — pure, store-free structural/policy checks on a [`PlanProposal`].
//! * [`proposals`] — [`PlanningService`], the entry point for proposing, decomposing,
//!   listing, and fetching plans.
//! * [`activate`] — validation-marking, activation, and rejection of proposals.

pub mod activate;
pub mod proposals;
pub mod validate;

pub use proposals::PlanningService;
pub use validate::validate_proposal;
