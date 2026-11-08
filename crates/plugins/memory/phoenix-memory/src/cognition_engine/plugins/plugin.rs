//! Plugin-host boundary for Phoenix's cognition superstructure.
//!
//! The cognition modules remain one coherent service over the shared SurrealDB engine.
//! A root plugin publishes the compatibility facade, and operation-focused plugins expose
//! typed retrieval, context, capture, graph, maintenance, coordination, working-memory,
//! and tool interfaces. Every capability shares the same repository and agent-local state;
//! none opens another database or creates a parallel memory authority.

use async_trait::async_trait;
use serde_json::Value;

use phoenix_plugins::{
    PhoenixPlugin, PluginCategory, PluginContext, PluginManifest, SharedServicePlugin,
};

use crate::cognition_engine::CognitionService;

fn profile_memory_type(
    kind: crate::cognition_engine::ProfileKind,
) -> crate::cognition_engine::MemoryType {
    match kind {
        crate::cognition_engine::ProfileKind::User => {
            crate::cognition_engine::MemoryType::Preference
        }
        _ => crate::cognition_engine::MemoryType::Parametric,
    }
}

pub struct CognitionPlugin {
    manifest: PluginManifest,
    service: CognitionService,
}

impl CognitionPlugin {
    pub const ID: &'static str = "phoenix.memory.cognition";
    pub const SERVICE: &'static str = "phoenix.cognition.service";

    pub const CONTEXT_PLUGIN: &'static str = "phoenix.memory.cognition.context";
    pub const CONTEXT_SERVICE: &'static str = "phoenix.cognition.context";
    pub const CAPTURE_PLUGIN: &'static str = "phoenix.memory.cognition.capture";
    pub const CAPTURE_SERVICE: &'static str = "phoenix.cognition.capture";
    pub const DREAM_PLUGIN: &'static str = "phoenix.memory.cognition.dream";
    pub const DREAM_SERVICE: &'static str = "phoenix.cognition.dream";
    pub const WORKING_PLUGIN: &'static str = "phoenix.memory.cognition.working";
    pub const WORKING_SERVICE: &'static str = "phoenix.cognition.working";
    pub const SEARCH_PLUGIN: &'static str = "phoenix.memory.cognition.search";
    pub const SEARCH_SERVICE: &'static str = "phoenix.cognition.search";
    pub const GRAPH_PLUGIN: &'static str = "phoenix.memory.cognition.graph";
    pub const GRAPH_SERVICE: &'static str = "phoenix.cognition.graph";
    pub const PROSPECTIVE_PLUGIN: &'static str = "phoenix.memory.cognition.prospective";
    pub const PROSPECTIVE_SERVICE: &'static str = "phoenix.cognition.prospective";
    pub const BLACKBOARD_PLUGIN: &'static str = "phoenix.memory.cognition.blackboard";
    pub const BLACKBOARD_SERVICE: &'static str = "phoenix.cognition.blackboard";
    pub const HANDOFF_PLUGIN: &'static str = "phoenix.memory.cognition.handoff";
    pub const HANDOFF_SERVICE: &'static str = "phoenix.cognition.handoff";
    pub const PROFILE_PLUGIN: &'static str = "phoenix.memory.cognition.profile";
    pub const PROFILE_SERVICE: &'static str = "phoenix.cognition.profile";
    pub const METAMEMORY_PLUGIN: &'static str = "phoenix.memory.cognition.metamemory";
    pub const METAMEMORY_SERVICE: &'static str = "phoenix.cognition.metamemory";
    pub const AFFECT_PLUGIN: &'static str = "phoenix.memory.cognition.affect";
    pub const AFFECT_SERVICE: &'static str = "phoenix.cognition.affect";
    pub const BANDIT_PLUGIN: &'static str = "phoenix.memory.cognition.bandit";
    pub const BANDIT_SERVICE: &'static str = "phoenix.cognition.bandit";
    pub const HIPPO_PLUGIN: &'static str = "phoenix.memory.cognition.hippo";
    pub const HIPPO_SERVICE: &'static str = "phoenix.cognition.hippo";
    pub const COMMUNITIES_PLUGIN: &'static str = "phoenix.memory.cognition.communities";
    pub const COMMUNITIES_SERVICE: &'static str = "phoenix.cognition.communities";
    pub const HIERARCHY_PLUGIN: &'static str = "phoenix.memory.cognition.hierarchy";
    pub const HIERARCHY_SERVICE: &'static str = "phoenix.cognition.hierarchy";
    pub const REFLECTION_PLUGIN: &'static str = "phoenix.memory.cognition.reflection";
    pub const REFLECTION_SERVICE: &'static str = "phoenix.cognition.reflection";
    pub const FORGETTING_PLUGIN: &'static str = "phoenix.memory.cognition.forgetting";
    pub const FORGETTING_SERVICE: &'static str = "phoenix.cognition.forgetting";
    pub const SKILLS_PLUGIN: &'static str = "phoenix.memory.cognition.skills";
    pub const SKILLS_SERVICE: &'static str = "phoenix.cognition.skills";
    pub const MEMORY_OS_PLUGIN: &'static str = "phoenix.memory.cognition.memory_os";
    pub const MEMORY_OS_SERVICE: &'static str = "phoenix.cognition.memory_os";
    pub const CAUSALITY_PLUGIN: &'static str = "phoenix.memory.cognition.causality";
    pub const CAUSALITY_SERVICE: &'static str = "phoenix.cognition.causality";
    pub const ZETTEL_PLUGIN: &'static str = "phoenix.memory.cognition.zettelkasten";
    pub const ZETTEL_SERVICE: &'static str = "phoenix.cognition.zettelkasten";
    pub const COMPRESSION_PLUGIN: &'static str = "phoenix.memory.cognition.compression";
    pub const COMPRESSION_SERVICE: &'static str = "phoenix.cognition.compression";
    pub const PORTABLE_PLUGIN: &'static str = "phoenix.memory.cognition.portable";
    pub const PORTABLE_SERVICE: &'static str = "phoenix.cognition.portable";
    pub const TOOLS_PLUGIN: &'static str = "phoenix.memory.cognition.tools";
    pub const TOOLS_SERVICE: &'static str = "phoenix.cognition.tools";
    pub const TOMIND_PLUGIN: &'static str = "phoenix.memory.cognition.theory_of_mind";
    pub const TOMIND_SERVICE: &'static str = "phoenix.cognition.theory_of_mind";

    pub fn new(service: CognitionService) -> Self {
        let mut manifest = PluginManifest::new(Self::ID, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(PluginCategory::new("memory", "cognition"));
        manifest.capabilities.extend([
            "memory.knowledge_graph".into(),
            "memory.hippocampal_retrieval".into(),
            "memory.reflection".into(),
            "memory.forgetting".into(),
            "memory.retrieval_bandit".into(),
            "memory.affect".into(),
            "memory.metamemory".into(),
            "memory.prospective_cues".into(),
            "memory.shared_blackboard".into(),
            "memory.working_set".into(),
        ]);
        manifest
            .requested_permissions
            .insert("services.register".into());
        Self { manifest, service }
    }

    pub fn service(&self) -> &CognitionService {
        &self.service
    }

    /// Compose the cognition facade and operation-focused capabilities over one shared
    /// service, repository, SurrealDB engine, and in-process agent state.
    pub fn builtin_plugins(
        service: CognitionService,
    ) -> Result<Vec<std::sync::Arc<dyn PhoenixPlugin>>, phoenix_plugins::PluginError> {
        let shared = std::sync::Arc::new(service);
        let mut plugins: Vec<std::sync::Arc<dyn PhoenixPlugin>> =
            vec![std::sync::Arc::new(Self::new((*shared).clone()))];
        macro_rules! capability {
            ($id:expr, $category:literal, $subcategory:literal, $service_name:expr, $capability:literal, $service:expr) => {{
                let plugin = SharedServicePlugin::new(
                    $id,
                    env!("CARGO_PKG_VERSION"),
                    $category,
                    $subcategory,
                    $service_name,
                    std::sync::Arc::new($service),
                )?
                .depends_on(Self::ID)
                .provides($capability);
                plugins.push(std::sync::Arc::new(plugin));
            }};
        }

        capability!(
            Self::CONTEXT_PLUGIN,
            "memory",
            "cognition_context",
            Self::CONTEXT_SERVICE,
            "memory.cognition.context",
            CognitionContextCapability((*shared).clone())
        );
        capability!(
            Self::CAPTURE_PLUGIN,
            "memory",
            "cognition_capture",
            Self::CAPTURE_SERVICE,
            "memory.cognition.turn_capture",
            CognitionCaptureCapability((*shared).clone())
        );
        capability!(
            Self::DREAM_PLUGIN,
            "memory",
            "cognition_maintenance",
            Self::DREAM_SERVICE,
            "memory.cognition.dream",
            CognitionDreamCapability((*shared).clone())
        );
        capability!(
            Self::WORKING_PLUGIN,
            "memory",
            "working_memory",
            Self::WORKING_SERVICE,
            "memory.cognition.working_set",
            CognitionWorkingCapability((*shared).clone())
        );
        capability!(
            Self::SEARCH_PLUGIN,
            "memory",
            "cognition_retrieval",
            Self::SEARCH_SERVICE,
            "memory.cognition.tool_search",
            CognitionSearchCapability((*shared).clone())
        );
        capability!(
            Self::GRAPH_PLUGIN,
            "memory",
            "knowledge_graph",
            Self::GRAPH_SERVICE,
            "memory.cognition.knowledge_graph",
            CognitionGraphCapability((*shared).clone())
        );
        capability!(
            Self::PROSPECTIVE_PLUGIN,
            "memory",
            "prospective",
            Self::PROSPECTIVE_SERVICE,
            "memory.cognition.prospective_cues",
            CognitionProspectiveCapability((*shared).clone())
        );
        capability!(
            Self::BLACKBOARD_PLUGIN,
            "memory",
            "swarm_blackboard",
            Self::BLACKBOARD_SERVICE,
            "memory.cognition.shared_blackboard",
            CognitionBlackboardCapability((*shared).clone())
        );
        capability!(
            Self::HANDOFF_PLUGIN,
            "memory",
            "agent_handoff",
            Self::HANDOFF_SERVICE,
            "memory.cognition.agent_handoff",
            CognitionHandoffCapability((*shared).clone())
        );
        capability!(
            Self::PROFILE_PLUGIN,
            "memory",
            "profiles",
            Self::PROFILE_SERVICE,
            "memory.cognition.profiles",
            CognitionProfileCapability((*shared).clone())
        );
        capability!(
            Self::METAMEMORY_PLUGIN,
            "memory",
            "metamemory",
            Self::METAMEMORY_SERVICE,
            "memory.cognition.metamemory",
            CognitionMetamemoryCapability((*shared).clone())
        );
        capability!(
            Self::AFFECT_PLUGIN,
            "memory",
            "affect",
            Self::AFFECT_SERVICE,
            "memory.cognition.affect",
            CognitionAffectCapability((*shared).clone())
        );
        capability!(
            Self::BANDIT_PLUGIN,
            "memory",
            "retrieval_bandit",
            Self::BANDIT_SERVICE,
            "memory.cognition.retrieval_bandit",
            CognitionBanditCapability((*shared).clone())
        );
        capability!(
            Self::HIPPO_PLUGIN,
            "memory",
            "hippocampal_retrieval",
            Self::HIPPO_SERVICE,
            "memory.cognition.hippocampal_retrieval",
            CognitionHippoCapability((*shared).clone())
        );
        capability!(
            Self::COMMUNITIES_PLUGIN,
            "memory",
            "graph_communities",
            Self::COMMUNITIES_SERVICE,
            "memory.cognition.graph_communities",
            CognitionCommunitiesCapability((*shared).clone())
        );
        capability!(
            Self::HIERARCHY_PLUGIN,
            "memory",
            "hierarchical_memory",
            Self::HIERARCHY_SERVICE,
            "memory.cognition.hierarchy",
            CognitionHierarchyCapability((*shared).clone())
        );
        capability!(
            Self::REFLECTION_PLUGIN,
            "memory",
            "reflection",
            Self::REFLECTION_SERVICE,
            "memory.cognition.reflection",
            CognitionReflectionCapability((*shared).clone())
        );
        capability!(
            Self::FORGETTING_PLUGIN,
            "memory",
            "forgetting",
            Self::FORGETTING_SERVICE,
            "memory.cognition.forgetting",
            CognitionForgettingCapability((*shared).clone())
        );
        capability!(
            Self::SKILLS_PLUGIN,
            "memory",
            "procedural_skills",
            Self::SKILLS_SERVICE,
            "memory.cognition.procedural_skills",
            CognitionSkillsCapability((*shared).clone())
        );
        capability!(
            Self::MEMORY_OS_PLUGIN,
            "memory",
            "memory_os",
            Self::MEMORY_OS_SERVICE,
            "memory.cognition.memory_os",
            CognitionMemoryOsCapability((*shared).clone())
        );
        capability!(
            Self::CAUSALITY_PLUGIN,
            "memory",
            "causal_reasoning",
            Self::CAUSALITY_SERVICE,
            "memory.cognition.causality",
            CognitionCausalityCapability((*shared).clone())
        );
        capability!(
            Self::ZETTEL_PLUGIN,
            "memory",
            "zettelkasten",
            Self::ZETTEL_SERVICE,
            "memory.cognition.zettelkasten",
            CognitionZettelCapability((*shared).clone())
        );
        capability!(
            Self::COMPRESSION_PLUGIN,
            "memory",
            "compression",
            Self::COMPRESSION_SERVICE,
            "memory.cognition.compression",
            CognitionCompressionCapability((*shared).clone())
        );
        capability!(
            Self::PORTABLE_PLUGIN,
            "memory",
            "portable_backup",
            Self::PORTABLE_SERVICE,
            "memory.cognition.portable_bundle",
            CognitionPortableCapability((*shared).clone())
        );
        capability!(
            Self::TOOLS_PLUGIN,
            "memory",
            "tool_dispatch",
            Self::TOOLS_SERVICE,
            "memory.cognition.tool_dispatch",
            CognitionToolsCapability((*shared).clone())
        );
        capability!(
            Self::TOMIND_PLUGIN,
            "memory",
            "theory_of_mind",
            Self::TOMIND_SERVICE,
            "memory.cognition.theory_of_mind",
            CognitionToMindCapability((*shared).clone())
        );
        Ok(plugins)
    }
}

/// Read-only context assembly operation exposed as a typed plugin service.
#[derive(Clone)]
pub struct CognitionContextCapability(CognitionService);

impl CognitionContextCapability {
    pub fn from_service(service: CognitionService) -> Self {
        Self(service)
    }

    pub fn bind_service(&self, service: CognitionService) -> Self {
        Self(service)
    }

    pub async fn assemble(
        &self,
        query: &str,
        budget_bytes: usize,
    ) -> crate::cognition_engine::CognitionResult<String> {
        self.0.cognition_context(query, budget_bytes).await
    }
}

/// Explicit completed-turn ingestion capability.
#[derive(Clone)]
pub struct CognitionCaptureCapability(CognitionService);

impl CognitionCaptureCapability {
    pub fn from_service(service: CognitionService) -> Self {
        Self(service)
    }

    pub fn bind_service(&self, service: CognitionService) -> Self {
        Self(service)
    }

    pub async fn on_turn_end(
        &self,
        turn_ok: bool,
        tool_errors: i64,
        episode_text: &str,
        source_ref: Option<String>,
    ) -> crate::cognition_engine::CognitionResult<()> {
        self.0
            .on_turn_end(turn_ok, tool_errors, episode_text, source_ref)
            .await
    }
}

/// Sleep-time consolidation and cognition maintenance capability.
#[derive(Clone)]
pub struct CognitionDreamCapability(CognitionService);

impl CognitionDreamCapability {
    pub fn from_service(service: CognitionService) -> Self {
        Self(service)
    }

    pub fn bind_service(&self, service: CognitionService) -> Self {
        Self(service)
    }

    pub async fn run(
        &self,
        episodes: &[(String, String)],
    ) -> crate::cognition_engine::CognitionResult<crate::cognition_engine::dream::DreamReport> {
        self.0.dream(episodes).await
    }
}

/// Agent-local sensory and working-memory operations sharing one cognition state.
#[derive(Clone)]
pub struct CognitionWorkingCapability(CognitionService);

impl CognitionWorkingCapability {
    pub async fn sense(&self, text: &str, modality: &str, source: &str) {
        self.0.sense(text, modality, source).await
    }

    pub async fn promote(
        &self,
        query_terms: &[String],
    ) -> Vec<crate::cognition_engine::SensoryEntry> {
        self.0.promote_sensory(query_terms).await
    }

    pub async fn push(
        &self,
        key: &str,
        text: &str,
        pinned: bool,
    ) -> Vec<crate::cognition_engine::WorkingEntry> {
        self.0.work_push(key, text, pinned).await
    }

    pub async fn render(&self, budget_bytes: usize) -> String {
        self.0.work_render(budget_bytes).await
    }

    pub async fn save(&self) -> crate::cognition_engine::CognitionResult<()> {
        self.0.work_save().await
    }

    pub async fn sensory_stats(&self) -> (usize, i64) {
        self.0.sensory_stats().await
    }
}

/// Memory-stream search capability intended for tools and agent harnesses.
#[derive(Clone)]
pub struct CognitionSearchCapability(CognitionService);

impl CognitionSearchCapability {
    pub async fn search(
        &self,
        query: &str,
        limit: usize,
    ) -> crate::cognition_engine::CognitionResult<String> {
        self.0.search_candidates_for_tools(query, limit).await
    }
}

/// Bi-temporal knowledge-graph ingestion and retrieval operations.
#[derive(Clone)]
pub struct CognitionGraphCapability(CognitionService);

impl CognitionGraphCapability {
    pub async fn ingest(
        &self,
        text: &str,
        source_ref: Option<String>,
    ) -> crate::cognition_engine::CognitionResult<Vec<crate::cognition_engine::FactRecord>> {
        if !self
            .0
            .capture_enabled(crate::cognition_engine::MemoryType::Semantic)
        {
            return Err(crate::cognition_engine::types::CognitionError::Record(
                "capture is disabled for semantic memory by policy".into(),
            ));
        }
        let llm = self.0.llm().await;
        crate::cognition_engine::graph::ingest_text(
            self.0.repo(),
            self.0.owner(),
            text,
            source_ref,
            llm.as_deref(),
        )
        .await
    }

    pub async fn find_entity(
        &self,
        name: &str,
        threshold: f32,
    ) -> crate::cognition_engine::CognitionResult<Option<crate::cognition_engine::EntityRecord>>
    {
        if !self
            .0
            .retrieval_enabled(crate::cognition_engine::MemoryType::Semantic)
        {
            return Ok(None);
        }
        crate::cognition_engine::graph::fuzzy_find_entity(
            self.0.repo(),
            self.0.owner(),
            name,
            threshold,
        )
        .await
    }

    pub async fn neighborhood(
        &self,
        entity_id: &str,
        limit: usize,
    ) -> crate::cognition_engine::CognitionResult<
        Vec<(
            crate::cognition_engine::FactRecord,
            crate::cognition_engine::EntityRecord,
        )>,
    > {
        if !self
            .0
            .retrieval_enabled(crate::cognition_engine::MemoryType::Semantic)
        {
            return Ok(Vec::new());
        }
        crate::cognition_engine::graph::entity_neighborhood(
            self.0.repo(),
            self.0.owner(),
            entity_id,
            limit,
        )
        .await
    }
}

/// Cue-triggered prospective memory operations.
#[derive(Clone)]
pub struct CognitionProspectiveCapability(CognitionService);

impl CognitionProspectiveCapability {
    pub async fn fire_due(
        &self,
        now: chrono::DateTime<chrono::Utc>,
        turn_text: &str,
        cooldown_seconds: i64,
    ) -> crate::cognition_engine::CognitionResult<
        crate::cognition_engine::prospective::CueEngineReport,
    > {
        if !self
            .0
            .retrieval_enabled(crate::cognition_engine::MemoryType::Prospective)
        {
            return Ok(crate::cognition_engine::prospective::CueEngineReport::default());
        }
        crate::cognition_engine::prospective::fire_due(
            self.0.repo(),
            self.0.owner(),
            now,
            turn_text,
            cooldown_seconds,
        )
        .await
    }
}

/// Scoped, revisioned swarm-blackboard access.
#[derive(Clone)]
pub struct CognitionBlackboardCapability(CognitionService);

impl CognitionBlackboardCapability {
    pub async fn write(
        &self,
        swarm_id: &str,
        topic: &str,
        key: &str,
        content: &str,
        kind: crate::cognition_engine::BlackboardKind,
        written_by: &str,
    ) -> crate::cognition_engine::CognitionResult<crate::cognition_engine::BlackboardRecord> {
        if !self
            .0
            .capture_enabled(crate::cognition_engine::MemoryType::Shared)
        {
            return Err(crate::cognition_engine::types::CognitionError::Record(
                "capture is disabled for shared memory by policy".into(),
            ));
        }
        crate::cognition_engine::blackboard::write(
            self.0.repo(),
            self.0.owner(),
            swarm_id,
            topic,
            key,
            content,
            kind,
            written_by,
        )
        .await
    }

    pub async fn read(
        &self,
        swarm_id: &str,
        topic: Option<&str>,
        limit: usize,
    ) -> crate::cognition_engine::CognitionResult<Vec<crate::cognition_engine::BlackboardRecord>>
    {
        if !self
            .0
            .retrieval_enabled(crate::cognition_engine::MemoryType::Shared)
        {
            return Ok(Vec::new());
        }
        crate::cognition_engine::blackboard::read_board(
            self.0.repo(),
            self.0.owner(),
            swarm_id,
            topic,
            limit,
        )
        .await
    }

    pub async fn search(
        &self,
        swarm_id: &str,
        query: &str,
        limit: usize,
    ) -> crate::cognition_engine::CognitionResult<Vec<crate::cognition_engine::BlackboardRecord>>
    {
        if !self
            .0
            .retrieval_enabled(crate::cognition_engine::MemoryType::Shared)
        {
            return Ok(Vec::new());
        }
        crate::cognition_engine::blackboard::search(
            self.0.repo(),
            self.0.owner(),
            swarm_id,
            query,
            limit,
        )
        .await
    }
}

/// Durable snapshots exchanged between parent and child agents.
#[derive(Clone)]
pub struct CognitionHandoffCapability(CognitionService);

impl CognitionHandoffCapability {
    pub async fn create(
        &self,
        from_agent: &str,
        to_agent: &str,
        summary: &str,
        payload: serde_json::Value,
    ) -> crate::cognition_engine::CognitionResult<crate::cognition_engine::HandoffRecord> {
        if !self
            .0
            .capture_enabled(crate::cognition_engine::MemoryType::Shared)
        {
            return Err(crate::cognition_engine::types::CognitionError::Record(
                "capture is disabled for shared memory by policy".into(),
            ));
        }
        crate::cognition_engine::handoff::create(
            self.0.repo(),
            self.0.owner(),
            from_agent,
            to_agent,
            summary,
            payload,
        )
        .await
    }

    pub async fn pending(
        &self,
        to_agent: &str,
    ) -> crate::cognition_engine::CognitionResult<Vec<crate::cognition_engine::HandoffRecord>> {
        if !self
            .0
            .retrieval_enabled(crate::cognition_engine::MemoryType::Shared)
        {
            return Ok(Vec::new());
        }
        crate::cognition_engine::handoff::pending(self.0.repo(), self.0.owner(), to_agent).await
    }

    pub async fn consume(
        &self,
        handoff_id: &str,
    ) -> crate::cognition_engine::CognitionResult<Option<crate::cognition_engine::HandoffRecord>>
    {
        if !self
            .0
            .retrieval_enabled(crate::cognition_engine::MemoryType::Shared)
        {
            return Ok(None);
        }
        crate::cognition_engine::handoff::consume(self.0.repo(), self.0.owner(), handoff_id).await
    }
}

/// Subject-profile distillation and retrieval.
#[derive(Clone)]
pub struct CognitionProfileCapability(CognitionService);

impl CognitionProfileCapability {
    pub async fn load(
        &self,
        subject: &str,
        kind: crate::cognition_engine::ProfileKind,
    ) -> crate::cognition_engine::CognitionResult<crate::cognition_engine::ProfileRecord> {
        if !self.0.retrieval_enabled(profile_memory_type(kind)) {
            return Err(crate::cognition_engine::types::CognitionError::Record(
                "retrieval is disabled for this profile memory type by policy".into(),
            ));
        }
        crate::cognition_engine::profiles::load(self.0.repo(), self.0.owner(), subject, kind).await
    }

    pub async fn distill_text(
        &self,
        subject: &str,
        kind: crate::cognition_engine::ProfileKind,
        text: &str,
        source_ref: Option<String>,
    ) -> crate::cognition_engine::CognitionResult<crate::cognition_engine::ProfileRecord> {
        if !self.0.capture_enabled(profile_memory_type(kind)) {
            return Err(crate::cognition_engine::types::CognitionError::Record(
                "capture is disabled for this profile memory type by policy".into(),
            ));
        }
        crate::cognition_engine::profiles::distill_from_text(
            self.0.repo(),
            self.0.owner(),
            subject,
            kind,
            text,
            source_ref,
        )
        .await
    }

    pub async fn summarize(
        &self,
        subject: &str,
        kind: crate::cognition_engine::ProfileKind,
    ) -> crate::cognition_engine::CognitionResult<crate::cognition_engine::ProfileRecord> {
        if !self.0.capture_enabled(profile_memory_type(kind)) {
            return Err(crate::cognition_engine::types::CognitionError::Record(
                "capture is disabled for this profile memory type by policy".into(),
            ));
        }
        let llm = self.0.llm().await;
        crate::cognition_engine::profiles::summarize(
            self.0.repo(),
            self.0.owner(),
            subject,
            kind,
            llm.as_deref(),
        )
        .await
    }
}

/// Known-unknown tracking and memory self-health reporting.
#[derive(Clone)]
pub struct CognitionMetamemoryCapability(CognitionService);

impl CognitionMetamemoryCapability {
    pub async fn remember_unknown(
        &self,
        question: &str,
        why: Option<String>,
        salience: f64,
    ) -> crate::cognition_engine::CognitionResult<crate::cognition_engine::UnknownRecord> {
        if !self
            .0
            .capture_enabled(crate::cognition_engine::MemoryType::Reflective)
        {
            return Err(crate::cognition_engine::types::CognitionError::Record(
                "capture is disabled for reflective memory by policy".into(),
            ));
        }
        crate::cognition_engine::metamemory::remember_unknown(
            self.0.repo(),
            self.0.owner(),
            question,
            why,
            salience,
        )
        .await
    }

    pub async fn resolve_unknown(
        &self,
        record_id: &str,
        answer: &str,
    ) -> crate::cognition_engine::CognitionResult<()> {
        if !self
            .0
            .capture_enabled(crate::cognition_engine::MemoryType::Reflective)
        {
            return Err(crate::cognition_engine::types::CognitionError::Record(
                "capture is disabled for reflective memory by policy".into(),
            ));
        }
        crate::cognition_engine::metamemory::resolve_unknown(
            self.0.repo(),
            self.0.owner(),
            record_id,
            answer,
        )
        .await
    }

    pub async fn health_report(
        &self,
    ) -> crate::cognition_engine::CognitionResult<crate::cognition_engine::MemoryHealthReport> {
        crate::cognition_engine::metamemory::health_report(self.0.repo(), self.0.owner()).await
    }
}

/// Persisted affect state and mood update operations.
#[derive(Clone)]
pub struct CognitionAffectCapability(CognitionService);

impl CognitionAffectCapability {
    pub async fn current(
        &self,
    ) -> crate::cognition_engine::CognitionResult<Option<crate::cognition_engine::AffectState>>
    {
        self.0.affect().await
    }

    pub async fn apply(
        &self,
        state: &crate::cognition_engine::AffectState,
    ) -> crate::cognition_engine::CognitionResult<()> {
        crate::cognition_engine::affect::apply(
            self.0.repo(),
            &self.0.owner().owner_id,
            self.0.agent_id(),
            state,
        )
        .await
    }
}

/// Adaptive retrieval-arm selection and outcome feedback.
#[derive(Clone)]
pub struct CognitionBanditCapability(CognitionService);

impl CognitionBanditCapability {
    pub async fn select(
        &self,
        exploration: f64,
    ) -> crate::cognition_engine::CognitionResult<(
        crate::cognition_engine::Strategy,
        Vec<crate::cognition_engine::StrategyStats>,
    )> {
        if !self
            .0
            .retrieval_enabled(crate::cognition_engine::MemoryType::Reflective)
        {
            return Err(crate::cognition_engine::types::CognitionError::Record(
                "retrieval is disabled for reflective memory by policy".into(),
            ));
        }
        crate::cognition_engine::bandit::select_strategy(self.0.repo(), self.0.owner(), exploration)
            .await
    }

    pub async fn reward(
        &self,
        strategy: crate::cognition_engine::Strategy,
        useful: bool,
        hit_count: usize,
        trace_id: &str,
        note: Option<String>,
    ) -> crate::cognition_engine::CognitionResult<()> {
        if !self
            .0
            .capture_enabled(crate::cognition_engine::MemoryType::Reflective)
        {
            return Err(crate::cognition_engine::types::CognitionError::Record(
                "capture is disabled for reflective memory by policy".into(),
            ));
        }
        crate::cognition_engine::bandit::record_reward(
            self.0.repo(),
            self.0.owner(),
            strategy,
            useful,
            hit_count,
            trace_id,
            note,
        )
        .await
    }
}

/// Personalized PageRank expansion over the owner's graph.
#[derive(Clone)]
pub struct CognitionHippoCapability(CognitionService);

impl CognitionHippoCapability {
    pub async fn expand(
        &self,
        seeds: &[String],
        config: &crate::cognition_engine::hippo::PprConfig,
    ) -> crate::cognition_engine::CognitionResult<crate::cognition_engine::hippo::PprResult> {
        if !self
            .0
            .retrieval_enabled(crate::cognition_engine::MemoryType::Semantic)
        {
            return Err(crate::cognition_engine::types::CognitionError::Record(
                "retrieval is disabled for semantic memory by policy".into(),
            ));
        }
        crate::cognition_engine::hippo::expand(self.0.repo(), self.0.owner(), seeds, config).await
    }
}

/// Label-propagation community detection and persistence.
#[derive(Clone)]
pub struct CognitionCommunitiesCapability(CognitionService);

impl CognitionCommunitiesCapability {
    pub async fn detect(
        &self,
        config: &crate::cognition_engine::communities::CommunityConfig,
    ) -> crate::cognition_engine::CognitionResult<Vec<crate::cognition_engine::CommunityRecord>>
    {
        if !self
            .0
            .retrieval_enabled(crate::cognition_engine::MemoryType::Semantic)
            || !self
                .0
                .capture_enabled(crate::cognition_engine::MemoryType::Semantic)
        {
            return Ok(Vec::new());
        }
        crate::cognition_engine::communities::detect_and_store(
            self.0.repo(),
            self.0.owner(),
            config,
        )
        .await
    }
}

/// Search and roll-up operations for hierarchical memory summaries.
#[derive(Clone)]
pub struct CognitionHierarchyCapability(CognitionService);

impl CognitionHierarchyCapability {
    pub async fn search(
        &self,
        query: &str,
        limit: usize,
    ) -> crate::cognition_engine::CognitionResult<Vec<crate::cognition_engine::HierarchyNode>> {
        if !self
            .0
            .retrieval_enabled(crate::cognition_engine::MemoryType::Summary)
        {
            return Ok(Vec::new());
        }
        crate::cognition_engine::hierarchy::search(self.0.repo(), self.0.owner(), query, limit)
            .await
    }

    pub async fn distill(
        &self,
    ) -> crate::cognition_engine::CognitionResult<Option<crate::cognition_engine::HierarchyNode>>
    {
        if !self
            .0
            .capture_enabled(crate::cognition_engine::MemoryType::Summary)
        {
            return Ok(None);
        }
        let llm = self.0.llm().await;
        crate::cognition_engine::hierarchy::distill(self.0.repo(), self.0.owner(), llm.as_deref())
            .await
    }
}

/// Model-assisted reflection-tree growth over supplied episode summaries.
#[derive(Clone)]
pub struct CognitionReflectionCapability(CognitionService);

impl CognitionReflectionCapability {
    pub async fn maybe_reflect(
        &self,
        episode_summaries: &[String],
    ) -> crate::cognition_engine::CognitionResult<Option<crate::cognition_engine::ReflectionRecord>>
    {
        if !self
            .0
            .capture_enabled(crate::cognition_engine::MemoryType::Reflective)
        {
            return Ok(None);
        }
        let llm = self.0.llm().await;
        crate::cognition_engine::reflection::maybe_reflect(
            self.0.repo(),
            self.0.owner(),
            self.0.config(),
            episode_summaries,
            llm.as_deref(),
        )
        .await
    }
}

/// Ebbinghaus forgetting sweep for the owner's active memory records.
#[derive(Clone)]
pub struct CognitionForgettingCapability(CognitionService);

impl CognitionForgettingCapability {
    pub async fn sweep_decay(
        &self,
        stability_days: f64,
        max_scan: u32,
    ) -> crate::cognition_engine::CognitionResult<crate::cognition_engine::forgetting::DecayReport>
    {
        crate::cognition_engine::forgetting::sweep_decay(
            self.0.repo(),
            self.0.owner(),
            stability_days,
            max_scan,
        )
        .await
    }
}

/// Procedural-skill learning, lookup, and outcome-driven lifecycle management.
#[derive(Clone)]
pub struct CognitionSkillsCapability(CognitionService);

impl CognitionSkillsCapability {
    pub async fn lookup(
        &self,
        query: &str,
        include_candidates: bool,
        limit: usize,
    ) -> crate::cognition_engine::CognitionResult<Vec<crate::cognition_engine::SkillRecord>> {
        if !self
            .0
            .retrieval_enabled(crate::cognition_engine::MemoryType::Procedural)
        {
            return Ok(Vec::new());
        }
        crate::cognition_engine::skills::lookup(
            self.0.repo(),
            self.0.owner(),
            query,
            include_candidates,
            limit,
        )
        .await
    }

    pub async fn learn(
        &self,
        name: &str,
        description: &str,
        steps: serde_json::Value,
        triggers: Vec<String>,
        source_ref: Option<String>,
    ) -> crate::cognition_engine::CognitionResult<crate::cognition_engine::SkillRecord> {
        if !self
            .0
            .capture_enabled(crate::cognition_engine::MemoryType::Procedural)
        {
            return Err(crate::cognition_engine::types::CognitionError::Record(
                "capture is disabled for procedural memory by policy".into(),
            ));
        }
        crate::cognition_engine::skills::learn(
            self.0.repo(),
            self.0.owner(),
            name,
            description,
            steps,
            triggers,
            source_ref,
        )
        .await
    }

    pub async fn record_outcome(
        &self,
        skill_id: &str,
        ok: bool,
        promote_successes: usize,
        retire_failures: usize,
    ) -> crate::cognition_engine::CognitionResult<crate::cognition_engine::SkillStatus> {
        if !self
            .0
            .capture_enabled(crate::cognition_engine::MemoryType::Procedural)
        {
            return Err(crate::cognition_engine::types::CognitionError::Record(
                "capture is disabled for procedural memory by policy".into(),
            ));
        }
        crate::cognition_engine::skills::record_outcome(
            self.0.repo(),
            self.0.owner(),
            skill_id,
            ok,
            promote_successes,
            retire_failures,
        )
        .await
    }
}

/// One-step coordinator for sensory promotion, working-set residency and durable spill.
#[derive(Clone)]
pub struct CognitionMemoryOsCapability(CognitionService);

impl CognitionMemoryOsCapability {
    pub async fn tick(
        &self,
        query_terms: &[String],
    ) -> crate::cognition_engine::CognitionResult<crate::cognition_engine::os::Residency> {
        if !self
            .0
            .capture_enabled(crate::cognition_engine::MemoryType::Summary)
        {
            return Err(crate::cognition_engine::types::CognitionError::Record(
                "capture is disabled for summary memory by policy".into(),
            ));
        }
        let coordinator = crate::cognition_engine::os::MemoryOs::from_config(self.0.config());
        coordinator
            .tick(&self.0, self.0.repo(), self.0.owner(), query_terms)
            .await
    }
}

/// Bounded causal-graph traversal over the current owner's knowledge graph.
#[derive(Clone)]
pub struct CognitionCausalityCapability(CognitionService);

impl CognitionCausalityCapability {
    pub async fn causes_of(
        &self,
        entity_id: &str,
    ) -> crate::cognition_engine::CognitionResult<Vec<crate::cognition_engine::FactRecord>> {
        if !self
            .0
            .retrieval_enabled(crate::cognition_engine::MemoryType::Semantic)
        {
            return Ok(Vec::new());
        }
        crate::cognition_engine::causality::causes_of(self.0.repo(), self.0.owner(), entity_id)
            .await
    }

    pub async fn effects_of(
        &self,
        entity_id: &str,
    ) -> crate::cognition_engine::CognitionResult<Vec<crate::cognition_engine::FactRecord>> {
        if !self
            .0
            .retrieval_enabled(crate::cognition_engine::MemoryType::Semantic)
        {
            return Ok(Vec::new());
        }
        crate::cognition_engine::causality::effects_of(self.0.repo(), self.0.owner(), entity_id)
            .await
    }

    pub async fn chains_forward(
        &self,
        entity_id: &str,
        max_chains: usize,
    ) -> crate::cognition_engine::CognitionResult<
        Vec<crate::cognition_engine::causality::CausalChain>,
    > {
        if !self
            .0
            .retrieval_enabled(crate::cognition_engine::MemoryType::Semantic)
        {
            return Ok(Vec::new());
        }
        crate::cognition_engine::causality::chains_forward(
            self.0.repo(),
            self.0.owner(),
            entity_id,
            max_chains,
        )
        .await
    }

    pub async fn root_causes(
        &self,
        entity_id: &str,
    ) -> crate::cognition_engine::CognitionResult<
        Vec<crate::cognition_engine::causality::CausalChain>,
    > {
        if !self
            .0
            .retrieval_enabled(crate::cognition_engine::MemoryType::Semantic)
        {
            return Ok(Vec::new());
        }
        crate::cognition_engine::causality::root_causes(self.0.repo(), self.0.owner(), entity_id)
            .await
    }
}

/// A-MEM/Zettelkasten note linking and neighbor evolution.
#[derive(Clone)]
pub struct CognitionZettelCapability(CognitionService);

impl CognitionZettelCapability {
    pub async fn link_new_note(
        &self,
        note_id: &str,
        text: &str,
        max_links: usize,
    ) -> crate::cognition_engine::CognitionResult<Vec<String>> {
        if !self
            .0
            .retrieval_enabled(crate::cognition_engine::MemoryType::Note)
        {
            return Ok(Vec::new());
        }
        crate::cognition_engine::zettel::link_new_note(
            self.0.repo(),
            self.0.owner(),
            note_id,
            text,
            max_links,
        )
        .await
    }

    pub async fn evolve_neighbors(
        &self,
        note_id: &str,
    ) -> crate::cognition_engine::CognitionResult<usize> {
        if !self
            .0
            .capture_enabled(crate::cognition_engine::MemoryType::Note)
        {
            return Err(crate::cognition_engine::types::CognitionError::Record(
                "capture is disabled for note memory by policy".into(),
            ));
        }
        crate::cognition_engine::zettel::evolve_neighbors(self.0.repo(), self.0.owner(), note_id)
            .await
    }
}

/// Query-aware context compression with the configured model adapter when available.
#[derive(Clone)]
pub struct CognitionCompressionCapability(CognitionService);

impl CognitionCompressionCapability {
    pub async fn compress(&self, text: &str, query: &str, budget_bytes: usize) -> String {
        let llm = self.0.llm().await;
        crate::cognition_engine::compress::compress(text, query, budget_bytes, llm.as_deref()).await
    }
}

/// Versioned import/export of the durable cognition subset.
#[derive(Clone)]
pub struct CognitionPortableCapability(CognitionService);

impl CognitionPortableCapability {
    pub async fn export(&self) -> crate::cognition_engine::CognitionResult<String> {
        crate::cognition_engine::portable::export(self.0.repo(), self.0.owner()).await
    }

    pub async fn import(
        &self,
        bundle_json: &str,
    ) -> crate::cognition_engine::CognitionResult<crate::cognition_engine::portable::ImportReport>
    {
        crate::cognition_engine::portable::import(self.0.repo(), self.0.owner(), bundle_json).await
    }
}

/// Model-callable memory operations bound to the service's owner scope.
#[derive(Clone)]
pub struct CognitionToolsCapability(CognitionService);

impl CognitionToolsCapability {
    pub async fn dispatch(
        &self,
        call: &crate::cognition_engine::tools::MemoryToolCall,
    ) -> crate::cognition_engine::CognitionResult<String> {
        crate::cognition_engine::tools::dispatch(&self.0, self.0.owner(), call).await
    }

    pub fn tool_names(&self) -> Vec<&'static str> {
        crate::cognition_engine::tools::tool_names()
    }
}

/// Owner-scoped collaborator models and trust/reliability observations.
#[derive(Clone)]
pub struct CognitionToMindCapability(CognitionService);

impl CognitionToMindCapability {
    pub async fn model_of(
        &self,
        subject_agent: &str,
    ) -> crate::cognition_engine::CognitionResult<crate::cognition_engine::AgentModel> {
        if !self
            .0
            .retrieval_enabled(crate::cognition_engine::MemoryType::Agent)
        {
            return Err(crate::cognition_engine::types::CognitionError::Record(
                "retrieval is disabled for agent memory by policy".into(),
            ));
        }
        crate::cognition_engine::tomind::model_of(
            self.0.repo(),
            self.0.owner(),
            subject_agent,
            self.0.agent_id(),
        )
        .await
    }

    pub async fn record_interaction(
        &self,
        subject_agent: &str,
        ok: bool,
        skill_tag: Option<&str>,
        note: Option<&str>,
    ) -> crate::cognition_engine::CognitionResult<crate::cognition_engine::AgentModel> {
        if !self
            .0
            .capture_enabled(crate::cognition_engine::MemoryType::Agent)
        {
            return Err(crate::cognition_engine::types::CognitionError::Record(
                "capture is disabled for agent memory by policy".into(),
            ));
        }
        crate::cognition_engine::tomind::record(
            self.0.repo(),
            self.0.owner(),
            subject_agent,
            self.0.agent_id(),
            &crate::cognition_engine::tomind::Interaction {
                ok,
                skill_tag,
                note,
            },
        )
        .await
    }

    pub async fn routing_table(
        &self,
        limit: usize,
    ) -> crate::cognition_engine::CognitionResult<Vec<crate::cognition_engine::AgentModel>> {
        if !self
            .0
            .retrieval_enabled(crate::cognition_engine::MemoryType::Agent)
        {
            return Ok(Vec::new());
        }
        crate::cognition_engine::tomind::routing_table(
            self.0.repo(),
            self.0.owner(),
            self.0.agent_id(),
            limit,
        )
        .await
    }
}

#[async_trait]
impl PhoenixPlugin for CognitionPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    fn validate_settings(&self, settings: &Value) -> Result<(), String> {
        match settings {
            Value::Null => Ok(()),
            Value::Object(values) if values.is_empty() => Ok(()),
            Value::Object(_) => {
                Err("cognition settings are supplied by the shared Phoenix configuration".into())
            }
            _ => Err("cognition plugin settings must be a JSON object".into()),
        }
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        context
            .register_service(Self::SERVICE, std::sync::Arc::new(self.service.clone()))
            .map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use phoenix_plugins::{PluginActivation, PluginHost, PluginSet};

    use super::*;

    #[tokio::test]
    async fn mounts_the_cognition_service_without_opening_a_second_engine() {
        let engine = phoenix_storage_surrealdb::engine::SurrealEngine::open_in_memory()
            .await
            .unwrap();
        let service = CognitionService::new(
            engine.clone(),
            phoenix_config::CognitionConfig::default(),
            crate::cognition_engine::OwnerScope {
                owner_id: "owner-a".into(),
                scope: "workspace".into(),
            },
            "agent-a",
        );
        let family = CognitionPlugin::builtin_plugins(service).unwrap();
        let mut plugins = PluginSet::new();
        for plugin in family {
            let id = plugin.manifest().id;
            plugins.register(plugin).unwrap();
            let mut activation = PluginActivation::default();
            activation.grants.insert("services.register".into());
            plugins.configure(&id, activation).unwrap();
        }

        let mut host = PluginHost::new();
        plugins.mount(&mut host).await.unwrap();
        let hosted = host
            .service::<CognitionService>(CognitionPlugin::SERVICE)
            .unwrap();
        assert!(hosted.config().enabled);
        assert_eq!(hosted.repo().engine().namespace(), engine.namespace());
        assert!(host
            .service::<CognitionContextCapability>(CognitionPlugin::CONTEXT_SERVICE)
            .is_ok());
        assert!(host
            .service::<CognitionCaptureCapability>(CognitionPlugin::CAPTURE_SERVICE)
            .is_ok());
        assert!(host
            .service::<CognitionDreamCapability>(CognitionPlugin::DREAM_SERVICE)
            .is_ok());
        let working = host
            .service::<CognitionWorkingCapability>(CognitionPlugin::WORKING_SERVICE)
            .unwrap();
        working
            .push("plugin-test", "working memory capability is active", true)
            .await;
        assert!(working
            .render(256)
            .await
            .contains("working memory capability is active"));
        assert!(host
            .service::<CognitionSearchCapability>(CognitionPlugin::SEARCH_SERVICE)
            .is_ok());
        assert!(host
            .service::<CognitionGraphCapability>(CognitionPlugin::GRAPH_SERVICE)
            .is_ok());
        assert!(host
            .service::<CognitionProspectiveCapability>(CognitionPlugin::PROSPECTIVE_SERVICE)
            .is_ok());
        assert!(host
            .service::<CognitionBlackboardCapability>(CognitionPlugin::BLACKBOARD_SERVICE)
            .is_ok());
        assert!(host
            .service::<CognitionHandoffCapability>(CognitionPlugin::HANDOFF_SERVICE)
            .is_ok());
        assert!(host
            .service::<CognitionProfileCapability>(CognitionPlugin::PROFILE_SERVICE)
            .is_ok());
        assert!(host
            .service::<CognitionMetamemoryCapability>(CognitionPlugin::METAMEMORY_SERVICE)
            .is_ok());
        assert!(host
            .service::<CognitionAffectCapability>(CognitionPlugin::AFFECT_SERVICE)
            .is_ok());
        assert!(host
            .service::<CognitionBanditCapability>(CognitionPlugin::BANDIT_SERVICE)
            .is_ok());
        assert!(host
            .service::<CognitionHippoCapability>(CognitionPlugin::HIPPO_SERVICE)
            .is_ok());
        assert!(host
            .service::<CognitionCommunitiesCapability>(CognitionPlugin::COMMUNITIES_SERVICE)
            .is_ok());
        assert!(host
            .service::<CognitionHierarchyCapability>(CognitionPlugin::HIERARCHY_SERVICE)
            .is_ok());
        assert!(host
            .service::<CognitionReflectionCapability>(CognitionPlugin::REFLECTION_SERVICE)
            .is_ok());
        assert!(host
            .service::<CognitionForgettingCapability>(CognitionPlugin::FORGETTING_SERVICE)
            .is_ok());
        assert!(host
            .service::<CognitionSkillsCapability>(CognitionPlugin::SKILLS_SERVICE)
            .is_ok());
        assert!(host
            .service::<CognitionMemoryOsCapability>(CognitionPlugin::MEMORY_OS_SERVICE)
            .is_ok());
        assert!(host
            .service::<CognitionCausalityCapability>(CognitionPlugin::CAUSALITY_SERVICE)
            .is_ok());
        assert!(host
            .service::<CognitionZettelCapability>(CognitionPlugin::ZETTEL_SERVICE)
            .is_ok());
        assert!(host
            .service::<CognitionCompressionCapability>(CognitionPlugin::COMPRESSION_SERVICE)
            .is_ok());
        assert!(host
            .service::<CognitionPortableCapability>(CognitionPlugin::PORTABLE_SERVICE)
            .is_ok());
        assert!(host
            .service::<CognitionToolsCapability>(CognitionPlugin::TOOLS_SERVICE)
            .is_ok());
        assert!(host
            .service::<CognitionToMindCapability>(CognitionPlugin::TOMIND_SERVICE)
            .is_ok());
        host.shutdown().await.unwrap();
    }
}
