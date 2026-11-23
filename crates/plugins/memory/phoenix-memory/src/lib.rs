#![recursion_limit = "256"]
#![allow(unused_imports, dead_code)]

use std::sync::Arc;

pub use phoenix_storage_surrealdb as storage_backend;
use phoenix_storage_surrealdb::MemoryRepository;
use serde::{Deserialize, Serialize};

#[path = "operations/backup.rs"]
pub mod backup;
#[path = "retrieval/benchmark.rs"]
pub mod benchmark;
#[path = "cognition/consensus.rs"]
pub mod consensus;
#[path = "cognition/consequence.rs"]
pub mod consequence;
#[path = "lifecycle/consolidation.rs"]
pub mod consolidation;
#[path = "context/context.rs"]
pub mod context;
#[path = "lifecycle/decay.rs"]
pub mod decay;
#[path = "cognition/epistemic.rs"]
pub mod epistemic;
#[path = "cognition/failure.rs"]
pub mod failure;
#[path = "cognition/grounding.rs"]
pub mod grounding;
#[path = "operations/health.rs"]
pub mod health;
pub mod memory_tools;
#[path = "plugins/plugin.rs"]
pub mod plugin;
#[path = "core/policy.rs"]
pub mod policy;
#[path = "cognition/preferences.rs"]
pub mod preferences;
#[path = "retrieval/retrieval.rs"]
pub mod retrieval;
#[path = "retrieval/agentic_router.rs"]
pub mod agentic_router;
pub mod router;
#[path = "lifecycle/sentinel.rs"]
pub mod sentinel;
#[path = "core/service.rs"]
pub mod service;
pub mod strategies;
#[path = "cognition/summarize.rs"]
pub mod summarize;
#[path = "core/types.rs"]
pub mod types;

pub use phoenix_memory_brain::brain;
pub mod cognition_engine;
pub use phoenix_memory_brain::epistemics;
pub mod letta;
pub mod lifecycle_jobs;
pub mod structures;

pub use backup::{
    export, export_substrate_bundle, import, import_substrate_bundle, parse_backup, MemoryBackup,
    RestoreReport, SubstrateBundle, SubstrateImportReport, BACKUP_VERSION,
    SUBSTRATE_BUNDLE_VERSION,
};
pub use benchmark::{
    run_benchmark, run_strategy_benchmark, BenchmarkCase, BenchmarkOptions, RetrievalBenchmark,
    StrategyBenchmarkEntry, StrategyBenchmarkReport,
};
pub use consensus::{ConsensusService, DivergentStatement, SubjectConsensus};
pub use consequence::{Consequence, ConsequenceSimulator, Consequences};
pub use consolidation::{
    ApplyReport, Conflict, ConflictVerdict, ConsolidationPlan, ConsolidationPolicy,
    ConsolidationProposal, ConsolidationReport, ConsolidationService, DreamReport,
    ModelConflictDetector, PlannedFact, Promotion, Supersede,
};
pub use context::{compress, items_of, ContextAssembler, PARAMETRIC_PREFIX, UNTRUSTED_PREFIX};
pub use decay::{daily_decay_rate, decay_factor, decayed_importance, decayed_salience};
pub use epistemic::{
    Belief, BeliefClaim, BeliefRevision, BeliefStatus, EpistemicService, Experience,
    ExperienceRecord,
};
pub use failure::FailureRecoveryService;
pub use grounding::{ClaimGrounder, Evidence, EvidenceRef, GroundReport, Grounding};
pub use health::{report, CaptureProfile, DecayProfile, MemoryHealth, TypeCount};
pub use plugin::{
    MemoryBackupService, MemoryBenchmarkService, MemoryDecayAssessment, MemoryDecayService,
    MemoryHealthService, MemoryPlugin, MemoryRerankerPlugin, MemoryRerankerRegistry,
    MemoryRerankerRegistryPlugin, MemoryRetrievalPlugin, MemoryServiceBinding,
    FAILURE_RECOVERY_PLUGIN, FAILURE_RECOVERY_SERVICE, MEMORY_RERANKER_REGISTRY_PLUGIN,
    MEMORY_RERANKER_REGISTRY_SERVICE, TRUST_RERANKER_PLUGIN,
};
pub use policy::{
    Affect, Consent, MemoryState, Provenance, ProvenanceSource, RelationKind, RetentionPolicy,
    Sensitivity,
};
pub use preferences::{MemoryPreference, PreferenceService};
pub use retrieval::{
    embedder_for, match_expression, HashingEmbedder, HybridHit, HybridRetriever, NoReranker,
    NullEmbedder, Reranker, RetrievalOptions, TrustReranker,
};
pub use sentinel::{RepairReport, Sentinel};
#[allow(deprecated)]
pub use service::{
    cosine, render_tree, row_to_item, truncate_utf8, try_row_to_item, Embedder, MemoryContext,
    MemoryItem, MemoryKind, MemoryRelation, MemoryService, MemorySummary, MemorySummaryWrite,
    MemoryTreeNode, MemoryWrite, PendingMemoryProposal, SearchHit, TreeLevel, MAX_TREE_DEPTH,
    MAX_TREE_ITEMS,
};
pub use summarize::{ExtractiveSummarizer, ModelSummarizer, Summarizer, SummaryService, Turn};
pub use types::MemoryType;

#[derive(Debug, thiserror::Error)]
pub enum MemoryError {
    #[error("storage error: {0}")]
    Storage(String),
    #[error("invalid scope: {0}")]
    InvalidScope(String),
}

impl From<phoenix_core::PhoenixError> for MemoryError {
    fn from(e: phoenix_core::PhoenixError) -> Self {
        MemoryError::Storage(e.to_string())
    }
}

pub fn content_hash(content: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(content.as_bytes());
    format!("{:x}", hasher.finalize())
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct MemoryConfig {
    #[serde(default)]
    pub retention_days: u64,
}

pub fn memory_service(store: Arc<dyn MemoryRepository>) -> MemoryService {
    MemoryService::new(store)
}

pub fn memory_service_with_repository(repository: Arc<dyn MemoryRepository>) -> MemoryService {
    MemoryService::with_repository(repository)
}

#[derive(Clone)]
pub struct AgentMemory {
    service: MemoryService,
}

impl AgentMemory {
    pub fn new(store: Arc<dyn MemoryRepository>) -> Self {
        AgentMemory {
            service: MemoryService::new(store),
        }
    }

    pub fn with_repository(repository: Arc<dyn MemoryRepository>) -> Self {
        AgentMemory {
            service: MemoryService::with_repository(repository),
        }
    }

    pub fn with_defaults(store: Arc<dyn MemoryRepository>, retention_days: u64) -> Self {
        AgentMemory {
            service: MemoryService::new(store)
                .with_retention_days(retention_days)
                .with_embedder(Arc::new(HashingEmbedder::default())),
        }
    }

    pub fn service(&self) -> &MemoryService {
        &self.service
    }

    pub fn retriever(&self) -> HybridRetriever {
        HybridRetriever::new(self.service.clone())
    }

    pub fn assembler(&self) -> ContextAssembler {
        ContextAssembler::new(self.service.clone())
    }

    pub fn consolidation(&self) -> ConsolidationService {
        ConsolidationService::new(self.service.clone())
    }
}

#[cfg(test)]
mod agent_memory_tests {
    use super::*;
    use tempfile::tempdir;

    async fn svc() -> MemoryService {
        let dir = tempdir().unwrap();
        let store =
            Arc::new(phoenix_storage_surrealdb::Store::new(&dir.path().join("m.db")).unwrap());
        MemoryService::new(store)
    }

    #[tokio::test]
    async fn rejects_invalid_memory_values_before_persistence() {
        let service = svc().await;
        let error = service
            .add(
                "semantic",
                "workspace",
                "bad",
                None::<String>,
                &[],
                2.0,
                0.5,
            )
            .await
            .unwrap_err();
        assert!(matches!(error, phoenix_core::PhoenixError::Invalid(_)));
        assert!(service.list("workspace", 10).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn configured_retention_assigns_expiry_to_new_records() {
        let service = svc().await.with_retention_days(30);
        let id = service
            .add(
                "semantic",
                "workspace",
                "expires according to local policy",
                None::<String>,
                &[],
                0.5,
                0.5,
            )
            .await
            .unwrap();
        let item = service.get(&id).await.unwrap().unwrap();
        let remaining = chrono::DateTime::parse_from_rfc3339(item.expires_at.as_deref().unwrap())
            .unwrap()
            .with_timezone(&chrono::Utc)
            - chrono::Utc::now();
        assert!(remaining.num_days() >= 29);
        assert!(remaining.num_days() <= 30);
    }

    #[tokio::test]
    async fn the_tree_groups_by_scope_kind_and_tag() {
        let s = svc().await;
        s.add(
            "semantic",
            "workspace",
            "a note about the router",
            None::<String>,
            &["router"],
            0.5,
            0.5,
        )
        .await
        .unwrap();
        s.add(
            "episodic",
            "workspace",
            "a second note about the router",
            None::<String>,
            &["router"],
            0.5,
            0.5,
        )
        .await
        .unwrap();
        s.add(
            "semantic",
            "private",
            "a note elsewhere",
            None::<String>,
            &[],
            0.5,
            0.5,
        )
        .await
        .unwrap();

        let tree = s.tree(None, 3, 100).await.unwrap();
        assert_eq!(tree.count, 3);
        let scopes: Vec<&str> = tree
            .children
            .iter()
            .map(|node| node.label.as_str())
            .collect();
        assert!(scopes.contains(&"workspace"));
        assert!(scopes.contains(&"private"));

        let workspace = tree
            .children
            .iter()
            .find(|node| node.label == "workspace")
            .unwrap();
        assert_eq!(workspace.count, 2);
        assert_eq!(workspace.children.len(), 2, "one node per kind");

        let rendered = render_tree(&tree, 3);
        assert!(rendered.contains("workspace (2)"));
        assert!(rendered.contains("semantic (1)"));
        assert!(rendered.contains("router (1)"));
        assert!(!rendered.contains("untagged") || !rendered.contains("item"));
    }

    #[tokio::test]
    async fn the_tree_is_bounded_by_depth() {
        let s = svc().await;
        s.add("semantic", "workspace", "x", None::<String>, &[], 0.5, 0.5)
            .await
            .unwrap();
        let tree = s.tree(None, 1, 10).await.unwrap();
        assert!(tree.children.iter().all(|node| node.children.is_empty()));
    }

    #[test]
    fn cosine_rejects_non_finite_or_oversized_vectors() {
        assert_eq!(service::cosine(&[1.0, f32::NAN], &[1.0, 2.0]), 0.0);
        assert_eq!(service::cosine(&vec![1.0; 8193], &vec![1.0; 8193]), 0.0);
        assert!((service::cosine(&[1.0, 1.0], &[1.0, 1.0]) - 1.0).abs() < 1e-12);
    }

    #[tokio::test]
    async fn context_for_assembles_prompt() {
        let s = svc().await;
        s.add(
            "semantic",
            "workspace",
            "Detail A about the project",
            None::<String>,
            &["a"],
            0.5,
            1.0,
        )
        .await
        .unwrap();
        s.add(
            "semantic",
            "workspace",
            "Detail B about the project",
            None::<String>,
            &["b"],
            0.8,
            1.0,
        )
        .await
        .unwrap();
        let ctx = s.context_for("project", 5).await.unwrap();
        assert!(ctx.contains("Detail A"));
        assert!(ctx.contains("Detail B"));
    }

    #[tokio::test]
    async fn forget_removes_item() {
        let s = svc().await;
        let id = s
            .add(
                "semantic",
                "workspace",
                "ephemeral",
                None::<String>,
                &[],
                0.5,
                1.0,
            )
            .await
            .unwrap();
        s.forget(&id).await.unwrap();
        let hits = s.search("ephemeral", None, 5).await.unwrap();
        assert!(hits.is_empty());
    }
}
