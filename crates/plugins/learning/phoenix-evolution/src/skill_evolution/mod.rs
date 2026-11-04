//! Safe, evidence-driven skill optimization for Phoenix.
//!
//! This is a Rust implementation inspired by the implemented Phase 1 of Hermes Agent
//! Self-Evolution. It uses reflective mutation and measured selection, not DSPy/GEPA itself;
//! see `docs/architecture/self-evolution.md` for the verified algorithm boundary.
//!
//! # Two self-evolution crates
//!
//! Phoenix carries two self-evolution subsystems, and they are deliberately separate:
//!
//! * `phoenix-evolution` is the native subsystem. Its candidates live in the database, its
//!   promotion gate reads the same config the rest of Phoenix reads, and its scheduler can
//!   run an experiment unattended. It is the one the operator drives.
//! * `phoenix-skill-evolution` is this crate: the port of the Hermes algorithm, with its own
//!   file-backed registry, its own constraint checks and its own executor. It is the
//!   reference the native subsystem was written against, and it is kept so the two can be
//!   compared on the same problem.
//!
//! The split exists because the two implementations have the same names for different
//! things. Merging them into one crate would mean one `EvolutionConfig`, one
//! `PromotionError` and one registry, and the port would have to be rewritten against the
//! native types. Keeping them apart keeps both readable and lets either one be replaced.

mod agent_executor;
mod pipeline;
mod promotion;
mod registry;
mod safety;

pub use agent_executor::PhoenixAgentExecutor;
pub use pipeline::{
    run_skill_evolution, run_skill_evolution_with_executor, EvaluationExample, EvolutionConfig,
    EvolutionError, EvolutionReport, IterationReport, MetricScore, SkillTaskExecutor,
    TaskExecution,
};
pub use promotion::{approve_candidate, promote_candidate, rollback_promotion, PromotionError};
pub use registry::{CandidateRecord, EvolutionRegistry, RunRecord};
pub use safety::{resolve_skill_file, validate_skill_candidate, SkillConstraints};
