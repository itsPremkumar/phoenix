#![forbid(unsafe_code)]

use std::sync::Arc;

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

pub use router::{create_router, create_router_with_service};

/// AUTO-16: the plugin serves honest generation counts only when a host binds
/// a real service. With no service it keeps the 501 stub rather than fabricating
/// zero-valued generation statistics.
#[derive(Default)]
pub struct EvolutionPlugin {
    service: Option<Arc<EvolutionService>>,
}

impl EvolutionPlugin {
    pub const ID: &'static str = "phoenix.evolution.core";

    pub fn new() -> Self {
        Self::default()
    }

    /// Bind the service backing this plugin's namespaced routes.
    pub fn with_service(mut self, service: Arc<EvolutionService>) -> Self {
        self.service = Some(service);
        self
    }

    /// Router registered under `/api/plugins/{ID}/v1`.
    fn route_router(&self) -> axum::Router {
        match &self.service {
            Some(service) => crate::create_router_with_service(service.clone()),
            None => crate::create_router(),
        }
    }
}

#[async_trait::async_trait]
impl phoenix_plugins::PhoenixPlugin for EvolutionPlugin {
    fn manifest(&self) -> phoenix_plugins::PluginManifest {
        let mut manifest =
            phoenix_plugins::PluginManifest::new(Self::ID, env!("CARGO_PKG_VERSION"));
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
            .register_required_route(format!("/api/plugins/{}/v1", Self::ID), self.route_router())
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
pub use candidate::{candidate_digest, select_best, Candidate, CandidateState};
pub use config::{EvolutionConfig, EvolutionTarget, TargetKind};
pub use constraints::{ConstraintResult, ConstraintValidator};
pub use dataset::{
    DatasetSource, EvalDataset, EvalExample, SessionHistoryDataset, SessionHistoryEntry,
};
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
pub use service::{
    ApprovalResult, DecisionActor, EvolutionService, PromotionResult, RejectionResult,
    RollbackResult,
};
pub use skill::{SkillDocument, SkillParseError};
pub use trace::{ExecutionTrace, TraceCollector, TraceEvent};

#[cfg(test)]
mod plugin_tests {
    use super::*;
    use crate::registry::CandidateRegistry;

    /// One isolated database on the external SurrealDB test service, opened on
    /// the test runtime so its connection task outlives this function.
    async fn test_service() -> Arc<EvolutionService> {
        let repositories = phoenix_storage_surrealdb::SurrealRepositories::open_isolated(
            phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE,
        )
        .await
        .expect("the isolated external test store opens");
        Arc::new(EvolutionService::new(
            CandidateRegistry::new(Arc::new(
                repositories.store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE),
            )),
            EvolutionConfig::default(),
            None,
        ))
    }

    #[test]
    fn an_unbound_plugin_keeps_the_fail_closed_router() {
        let plugin = EvolutionPlugin::new();
        assert!(plugin.service.is_none());
        // The unbound router exists and is intentionally not backed by a service.
        let _router = plugin.route_router();
    }

    #[tokio::test]
    async fn with_service_binds_the_router_to_a_real_service() {
        let service = test_service().await;
        let plugin = EvolutionPlugin::new().with_service(service.clone());
        let bound = plugin
            .service
            .as_ref()
            .expect("with_service must bind the supplied service");
        assert!(Arc::ptr_eq(bound, &service));
        let _router = plugin.route_router();
    }
}
