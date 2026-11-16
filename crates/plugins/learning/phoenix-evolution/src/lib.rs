#![allow(unused_mut, dead_code)]

pub mod avo;
pub mod bundles;
pub mod candidate;
pub mod config;
pub mod constraints;
pub mod dataset;
pub mod engine;
pub mod error;
pub mod evaluator;
pub mod fitness;
pub mod generator;
pub mod metacompiler;
pub mod promotion;
pub mod recursion;
pub mod reflection;
pub mod registry;
pub mod router;
pub mod scheduler;
pub mod self_tuning;
pub mod service;
pub mod skill;
pub mod skill_evolution;
pub mod trace;

pub use router::create_router;

#[derive(Default)]
pub struct EvolutionPlugin;

impl EvolutionPlugin {
    pub const ID: &'static str = "phoenix.evolution.core";

    pub fn new() -> Self {
        Self
    }
}

#[async_trait::async_trait]
impl phoenix_plugins::PhoenixPlugin for EvolutionPlugin {
    fn manifest(&self) -> phoenix_plugins::PluginManifest {
        let mut manifest = phoenix_plugins::PluginManifest::new(Self::ID, "0.1.0");
        manifest.category = Some(phoenix_plugins::PluginCategory::new(
            "cognition",
            "evolution",
        ));
        manifest.capabilities.extend([
            "evolution.optimization".into(),
            "evolution.skills".into(),
            "evolution.reflection".into(),
        ]);
        manifest
            .requested_permissions
            .insert("cognition.evolution".into());
        manifest
            .requested_permissions
            .insert("routes.register".into());
        manifest
    }

    async fn activate(
        &self,
        context: phoenix_plugins::PluginContext,
    ) -> std::result::Result<(), String> {
        context
            .register_required_route(
                format!("/api/plugins/{}/v1", Self::ID),
                crate::create_router(),
            )
            .map_err(|error| error.to_string())?;
        tracing::info!(plugin = Self::ID, "evolution plugin activated");
        Ok(())
    }

    async fn deactivate(&self) -> std::result::Result<(), String> {
        tracing::info!(plugin = Self::ID, "evolution plugin deactivated");
        Ok(())
    }

    async fn health_check(&self) -> std::result::Result<(), String> {
        Ok(())
    }
}

pub use avo::{choose_operator, mutate, CompilerFeedback, Diagnostic, Mutation, Operator};
pub use bundles::{digest_of, Bundle, BundleFile};
pub use candidate::{select_best, Candidate, CandidateState};
pub use config::{EvolutionConfig, EvolutionTarget, TargetKind};
pub use constraints::{ConstraintResult, ConstraintValidator};
pub use dataset::{DatasetSource, EvalDataset, EvalExample};
pub use engine::{build_dataset, EvolutionEngine, EvolutionOutcome, EvolutionStage};
pub use error::{EvolutionError, Result};
pub use evaluator::{EvaluationEngine, EvaluationReport, Metrics};
pub use fitness::{FitnessScore, HeuristicJudge, Judge, LlmJudge};
pub use generator::{CandidateGenerator, CandidateSource, Proposal};
pub use metacompiler::{
    apply as apply_plan, compile as compile_task, verify as verify_plan, MetaEdit, MetaPlan,
    MetaTask,
};
pub use promotion::{PromotionDecision, PromotionGate, RollbackManager};
pub use recursion::{
    decide as decide_recursion, estimate_complexity, marginal_improvement, RecursionAction,
    RecursionDecision, RecursionState,
};
pub use reflection::{Reflection, ReflectionEngine};
pub use registry::{CandidateRegistry, DecisionRecord, ExperimentRecord, StoredVersion};
pub use scheduler::EvolutionScheduler;
pub use self_tuning::{
    decide as decide_tuning, Observation, TuningAction, TuningDecision, TuningInputs, TuningPolicy,
};
pub use service::{ApprovalResult, EvolutionService, PromotionResult, RollbackResult};
pub use skill::{SkillDocument, SkillParseError};
pub use trace::{ExecutionTrace, TraceCollector, TraceEvent};
