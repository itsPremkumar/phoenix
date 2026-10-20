//! Safe, evidence-driven skill optimization for Phoenix.
//!
//! This is a Rust implementation inspired by the implemented Phase 1 of Hermes Agent
//! Self-Evolution. It uses reflective mutation and measured selection, not DSPy/GEPA itself;
//! see `docs/architecture/self-evolution.md` for the verified algorithm boundary.

mod pipeline;
mod agent_executor;
mod promotion;
mod registry;
mod safety;

pub use pipeline::{
    run_skill_evolution, run_skill_evolution_with_executor, EvaluationExample, EvolutionConfig, EvolutionError, EvolutionReport,
    IterationReport, MetricScore, SkillTaskExecutor, TaskExecution,
};
pub use agent_executor::PhoenixAgentExecutor;
pub use promotion::{approve_candidate, promote_candidate, rollback_promotion, PromotionError};
pub use registry::{CandidateRecord, EvolutionRegistry, RunRecord};
pub use safety::{resolve_skill_file, validate_skill_candidate, SkillConstraints};
