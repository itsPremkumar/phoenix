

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
pub use safety::{
    resolve_skill_file, validate_skill_baseline, validate_skill_candidate, SkillConstraints,
};
