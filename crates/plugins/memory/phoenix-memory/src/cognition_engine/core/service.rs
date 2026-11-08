//! The cognition service: the runtime's one handle on the superstructure.
//!
//! The subsystems in this crate are small, focused engines. The agent loop must
//! not know their names — it knows three moments:
//!
//! * **before a step**, [`Self::cognition_context`] assembles the fenced
//!   `<cognition-memory>` block: stream-scored records, graph expansion, profiles,
//!   due cues, the mood note and the open unknowns, inside a byte budget;
//! * **after a turn**, [`Self::on_turn_end`] ingests the episode — facts into the
//!   graph, Zettel links, profile facts, cue checks, the affect update — and pays
//!   the retrieval bandit for the lane the step actually used;
//! * **at sleep**, [`Self::dream`] runs the maintenance sequence.
//!
//! Everything else (the sensory ring, the working set) hangs off the service as
//! in-process state, keyed by agent, because a buffer is not a table and a table
//! is not a buffer.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use surrealdb::types::SurrealValue;
use tokio::sync::Mutex;

use phoenix_models::Embedder;

use crate::cognition_engine::graph::CognitionLlm;
use crate::cognition_engine::repo::CognitionRepo;
use crate::cognition_engine::sensory::SensoryBuffer;
use crate::cognition_engine::types::{
    AffectState, CognitionResult, OwnerScope, ProfileKind, Strategy, WorkingEntry,
};
use crate::cognition_engine::working::WorkingSet;
use crate::MemoryType;

#[derive(Debug, Clone, Default)]
struct MemoryTypeAccessPolicy {
    capture_enabled: BTreeMap<String, bool>,
    retrieval_enabled: BTreeMap<String, bool>,
}

fn validate_memory_type_switches(policies: &BTreeMap<String, bool>) -> CognitionResult<()> {
    for memory_type in policies.keys() {
        if MemoryType::parse(memory_type).is_none() {
            return Err(crate::cognition_engine::types::CognitionError::Record(
                format!("unknown memory type access policy: {memory_type}"),
            ));
        }
    }
    Ok(())
}

/// The per-agent in-process state the service carries.
#[derive(Default)]
struct AgentState {
    sensory: HashMap<String, SensoryBuffer>,
    working: HashMap<String, WorkingSet>,
}

/// The cognition facade the runtime wires into the agent loop.
#[derive(Clone)]
pub struct CognitionService {
    repo: CognitionRepo,
    config: phoenix_config::CognitionConfig,
    owner: OwnerScope,
    agent_id: String,
    embedder: Option<Arc<dyn Embedder>>,
    llm: Option<Arc<dyn CognitionLlm>>,
    state: Arc<Mutex<AgentState>>,
    memory_type_access: Arc<std::sync::RwLock<MemoryTypeAccessPolicy>>,
}

impl CognitionService {
    /// Build the service over an open engine.
    ///
    /// The engine is shared with the rest of the SurrealDB backend; the cognition
    /// tables were applied when the engine opened.
    pub fn new(
        engine: phoenix_storage_surrealdb::engine::SurrealEngine,
        config: phoenix_config::CognitionConfig,
        owner: OwnerScope,
        agent_id: impl Into<String>,
    ) -> Self {
        Self {
            repo: CognitionRepo::new(engine),
            config,
            owner,
            agent_id: agent_id.into(),
            embedder: None,
            llm: None,
            state: Arc::new(Mutex::new(AgentState::default())),
            memory_type_access: Arc::new(std::sync::RwLock::new(MemoryTypeAccessPolicy::default())),
        }
    }

    /// Apply the host's validated per-memory-type capture and retrieval controls.
    /// Empty maps retain the historical enabled behavior for every type.
    pub fn with_memory_type_access_policies(
        self,
        capture_enabled: BTreeMap<String, bool>,
        retrieval_enabled: BTreeMap<String, bool>,
    ) -> CognitionResult<Self> {
        validate_memory_type_switches(&capture_enabled)?;
        validate_memory_type_switches(&retrieval_enabled)?;
        self.update_memory_type_access_policies(capture_enabled, retrieval_enabled)?;
        Ok(self)
    }

    /// Update the access switches observed by this service and all its clones.
    pub fn update_memory_type_access_policies(
        &self,
        capture_enabled: BTreeMap<String, bool>,
        retrieval_enabled: BTreeMap<String, bool>,
    ) -> CognitionResult<()> {
        validate_memory_type_switches(&capture_enabled)?;
        validate_memory_type_switches(&retrieval_enabled)?;
        let mut policy = self
            .memory_type_access
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        policy.capture_enabled = capture_enabled;
        policy.retrieval_enabled = retrieval_enabled;
        Ok(())
    }

    pub(crate) fn capture_enabled(&self, memory_type: MemoryType) -> bool {
        self.memory_type_access
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .capture_enabled
            .get(memory_type.as_str())
            .copied()
            .unwrap_or(true)
    }

    pub(crate) fn retrieval_enabled(&self, memory_type: MemoryType) -> bool {
        self.memory_type_access
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .retrieval_enabled
            .get(memory_type.as_str())
            .copied()
            .unwrap_or(true)
    }

    /// Attach an embedder, for the relevance half of stream scoring.
    pub fn with_embedder(mut self, embedder: Option<Arc<dyn Embedder>>) -> Self {
        self.embedder = embedder;
        self
    }

    /// Attach the LLM adapter the extraction/reflection/profile paths use.
    pub fn with_llm(mut self, llm: Option<Arc<dyn CognitionLlm>>) -> Self {
        self.llm = llm;
        self
    }

    /// Whether the superstructure is switched on at all.
    pub fn enabled(&self) -> bool {
        self.config.enabled
    }

    /// The cognition configuration in force.
    pub fn config(&self) -> &phoenix_config::CognitionConfig {
        &self.config
    }

    /// The LLM adapter, when the runner left one.
    pub async fn llm(&self) -> Option<std::sync::Arc<dyn CognitionLlm>> {
        self.llm.clone()
    }

    /// The tool-facing search: stream-scored durable records for one query,
    /// rendered as a string. This is the body of the `memory_search` verb.
    pub async fn search_candidates_for_tools(
        &self,
        query: &str,
        limit: usize,
    ) -> CognitionResult<String> {
        let candidates = self.stream_candidates(query, 128).await?;
        let query_embedding = self.query_embedding(query).await?;
        let weights = crate::cognition_engine::stream::StreamWeights::from_config(&self.config);
        let scored = crate::cognition_engine::stream::rank(
            candidates,
            query_embedding.as_deref(),
            &weights,
            self.config.recency_half_life_days,
            limit.max(1),
        );
        Ok(render_scored(&scored))
    }

    /// The sensory ring's current stats: (waiting, dropped-since-creation).
    pub async fn sensory_stats(&self) -> (usize, i64) {
        let state = self.state.lock().await;
        match state.sensory.get(&self.agent_id) {
            Some(buffer) => (buffer.len(), buffer.dropped()),
            None => (0, 0),
        }
    }

    /// Embed a non-empty query when an embedder is configured. An unconfigured
    /// embedder is a supported lexical/importance-only mode; a configured but
    /// failing embedder is an explicit error and is never represented as a
    /// successful query with no semantic signal.
    async fn query_embedding(&self, query: &str) -> CognitionResult<Option<Vec<f32>>> {
        let Some(embedder) = self.embedder.as_ref() else {
            return Ok(None);
        };
        if query.trim().is_empty() {
            return Ok(None);
        }
        embedder.embed(query).await.map(Some).map_err(|error| {
            crate::cognition_engine::types::CognitionError::Embedding(error.to_string())
        })
    }

    /// The owner scope every statement is bound to.
    pub fn owner(&self) -> &OwnerScope {
        &self.owner
    }

    /// The agent identifier used to scope in-process buffers and affect state.
    pub fn agent_id(&self) -> &str {
        &self.agent_id
    }

    // ------------------------------------------------------------- the reader

    /// Assemble the `<cognition-memory>` block for one step.
    ///
    /// The lanes are budgeted in a fixed order — graph expansion first (it is the
    /// rarest signal), then the stream, then the thin standing blocks. Optional
    /// profile, known-unknown, PPR and embedding enrichments are logged and skipped
    /// on failure; failures in the primary stream query, graph neighborhood query,
    /// or affect read are returned to the caller. Anything beyond the byte budget
    /// is absent by design.
    pub async fn cognition_context(
        &self,
        query: &str,
        budget_bytes: usize,
    ) -> CognitionResult<String> {
        if !self.config.enabled {
            return Ok(String::new());
        }
        let mut used = 0usize;
        let mut blocks: Vec<String> = Vec::new();

        // The bandit picks this step's graph lane: one-hop, PPR, or none. The
        // lexical/vector/hybrid arms describe the main retriever's own mode and are
        // honored by skipping expansion here, so the bandit still learns which lane
        // pays without the service duplicating the record store's retrieval.
        let mut lane = Strategy::Hybrid;
        if self.config.bandit {
            match crate::cognition_engine::bandit::select_strategy(
                &self.repo,
                &self.owner,
                self.config.bandit_c,
            )
            .await
            {
                Ok((strategy, _)) => lane = strategy,
                Err(error) => tracing::debug!(%error, "the bandit fell back to hybrid"),
            }
        }
        if self.config.knowledge_graph
            && self.retrieval_enabled(MemoryType::Semantic)
            && matches!(lane, Strategy::Graph | Strategy::Ppr)
            && !query.trim().is_empty()
        {
            let seeds: Vec<String> = crate::cognition_engine::zettel::keywords(query, 3);
            if !seeds.is_empty() {
                let text = if lane == Strategy::Ppr && self.config.ppr_retrieval {
                    match crate::cognition_engine::hippo::expand(
                        &self.repo,
                        &self.owner,
                        &seeds,
                        &crate::cognition_engine::hippo::PprConfig::default(),
                    )
                    .await
                    {
                        Ok(result) => crate::cognition_engine::hippo::render(&result, 8, 12),
                        Err(error) => {
                            tracing::warn!(%error, "cognition HippoRAG context lane skipped");
                            String::new()
                        }
                    }
                } else {
                    let mut facts = Vec::new();
                    for seed in &seeds {
                        if let Some(entity) = crate::cognition_engine::graph::fuzzy_find_entity(
                            &self.repo,
                            &self.owner,
                            seed,
                            0.45,
                        )
                        .await?
                        {
                            facts.extend(
                                crate::cognition_engine::graph::entity_neighborhood(
                                    &self.repo,
                                    &self.owner,
                                    &entity.record_id,
                                    6,
                                )
                                .await?,
                            );
                        }
                    }
                    crate::cognition_engine::graph::render_neighborhood(&facts, 8)
                };
                if !text.is_empty() {
                    used += text.len();
                    blocks.push(text);
                }
            }
        }

        // The memory stream: the recency x importance x relevance rerank.
        if self.config.stream_scoring {
            let candidates = self.stream_candidates(query, 64).await?;
            let query_embedding = match self.query_embedding(query).await {
                Ok(embedding) => embedding,
                Err(error) => {
                    tracing::warn!(%error, "memory-stream relevance signal omitted from context");
                    None
                }
            };
            let weights = crate::cognition_engine::stream::StreamWeights::from_config(&self.config);
            let mut scored = crate::cognition_engine::stream::rank(
                candidates,
                query_embedding.as_deref(),
                &weights,
                self.config.recency_half_life_days,
                6,
            );
            // Mood-congruent biasing: a light touch, and only when a mood exists.
            if self.config.affect {
                if let Some(mood) = self.affect().await? {
                    let valences = HashMap::new();
                    crate::cognition_engine::affect::bias_scores(
                        &mut scored,
                        &valences,
                        mood.valence,
                        self.config.affect_bias,
                    );
                }
            }
            let text = render_scored(&scored);
            if !text.is_empty() {
                used += text.len();
                blocks.push(text);
            }
        }

        // The thin standing blocks: profile, cues, unknowns, mood.
        if self.config.profiles
            && self.retrieval_enabled(MemoryType::Parametric)
            && used + 256 < budget_bytes
        {
            let profile = crate::cognition_engine::profiles::load(
                &self.repo,
                &self.owner,
                &self.agent_id,
                ProfileKind::Agent,
            )
            .await;
            match profile {
                Ok(profile) => {
                    let text = crate::cognition_engine::profiles::render(
                        &[profile],
                        (budget_bytes - used).min(512),
                    );
                    if !text.trim().is_empty() {
                        used += text.len();
                        blocks.push(text);
                    }
                }
                Err(error) => tracing::warn!(%error, "cognition profile context lane skipped"),
            }
        }
        if self.config.metamemory
            && self.retrieval_enabled(MemoryType::Reflective)
            && used + 128 < budget_bytes
        {
            let unknowns = self
                .repo
                .list_unknowns(
                    &self.owner,
                    Some(crate::cognition_engine::types::UnknownState::Open),
                    3,
                )
                .await;
            match unknowns {
                Ok(unknowns) if !unknowns.is_empty() => {
                    let text = unknowns
                        .iter()
                        .map(|unknown| format!("? {}", unknown.question))
                        .collect::<Vec<_>>()
                        .join("\n");
                    used += text.len();
                    blocks.push(text);
                }
                Ok(_) => {}
                Err(error) => {
                    tracing::warn!(%error, "cognition known-unknown context lane skipped")
                }
            }
        }
        if self.config.affect && used + 64 < budget_bytes {
            if let Some(mood) = self.affect().await? {
                let text = format!("mood: {}", mood.label.as_str());
                used += text.len();
                blocks.push(text);
            }
        }

        let mut out = String::new();
        for block in &blocks {
            if out.len() + block.len() + 1 > budget_bytes {
                break;
            }
            out.push_str(block);
            out.push('\n');
        }
        Ok(out)
    }

    async fn stream_candidates(
        &self,
        _query: &str,
        limit: usize,
    ) -> CognitionResult<Vec<crate::cognition_engine::stream::StreamCandidate>> {
        #[derive(SurrealValue, serde::Deserialize)]
        struct Row {
            record_id: String,
            content: String,
            summary: Option<String>,
            memory_type: String,
            importance: f64,
            salience: f64,
            last_reinforced_at: Option<surrealdb::types::Datetime>,
            created_at: surrealdb::types::Datetime,
        }
        let rows: Vec<Row> = self
            .repo
            .engine()
            .query_with(
                "SELECT record_id, content, summary, memory_type, importance, salience, \
                 last_reinforced_at, created_at FROM memory_item \
                 WHERE owner_id = $owner AND scope = $scope AND state = 'active' \
                 ORDER BY created_at DESC LIMIT $limit;",
                vec![
                    (
                        "owner",
                        phoenix_storage_surrealdb::engine::value(self.owner.owner_id.clone()),
                    ),
                    (
                        "scope",
                        phoenix_storage_surrealdb::engine::value(self.owner.scope.clone()),
                    ),
                    (
                        "limit",
                        phoenix_storage_surrealdb::engine::value(limit as u32),
                    ),
                ],
            )
            .await
            .map_err(|error| {
                crate::cognition_engine::types::CognitionError::Storage(error.to_string())
            })?;
        Ok(rows
            .into_iter()
            .filter(|row| {
                MemoryType::parse(&row.memory_type)
                    .is_some_and(|memory_type| self.retrieval_enabled(memory_type))
            })
            .map(|row| crate::cognition_engine::stream::StreamCandidate {
                record_id: row.record_id,
                content: row.content,
                summary: row.summary,
                memory_type: row.memory_type,
                importance: row.importance,
                salience: row.salience,
                last_touched_at: row
                    .last_reinforced_at
                    .map(|stamp| stamp.to_string())
                    .unwrap_or_else(|| row.created_at.to_string()),
                affect_valence: None,
                embedding: None,
            })
            .collect())
    }

    /// The agent's current affect state, if any.
    pub async fn affect(&self) -> CognitionResult<Option<AffectState>> {
        crate::cognition_engine::affect::load(&self.repo, &self.owner.owner_id, &self.agent_id)
            .await
    }

    // ------------------------------------------------------------- the writer

    /// Ingest a completed turn.
    ///
    /// The episode text is distilled into every configured sink. Each sink is
    /// fallible in isolation and logs rather than raising, because a turn that
    /// succeeded must not be reported as failed because a memory subsystem hiccuped.
    pub async fn on_turn_end(
        &self,
        turn_ok: bool,
        tool_errors: i64,
        episode_text: &str,
        source_ref: Option<String>,
    ) -> CognitionResult<()> {
        if !self.config.enabled {
            return Ok(());
        }
        if self.config.knowledge_graph
            && self.capture_enabled(MemoryType::Semantic)
            && episode_text.trim().len() >= 24
        {
            if let Err(error) = crate::cognition_engine::graph::ingest_text(
                &self.repo,
                &self.owner,
                episode_text,
                source_ref.clone(),
                self.llm.as_deref(),
            )
            .await
            {
                tracing::debug!(%error, "cognition graph ingest skipped");
            }
        }
        if self.config.affect {
            let previous = self.affect().await?;
            let next = crate::cognition_engine::affect::from_turn_outcome(
                previous.as_ref(),
                turn_ok,
                tool_errors,
                0.0,
            );
            if let Err(error) = crate::cognition_engine::affect::apply(
                &self.repo,
                &self.owner.owner_id,
                &self.agent_id,
                &next,
            )
            .await
            {
                tracing::debug!(%error, "the affect update was skipped");
            }
        }
        if self.config.prospective && self.retrieval_enabled(MemoryType::Prospective) {
            let now = chrono::Utc::now();
            match crate::cognition_engine::prospective::fire_due(
                &self.repo,
                &self.owner,
                now,
                episode_text,
                900,
            )
            .await
            {
                Ok(report) if !report.fired.is_empty() => {
                    tracing::info!(cues = report.fired.len(), "prospective cues fired");
                }
                Ok(_) => {}
                Err(error) => tracing::debug!(%error, "the cue engine was skipped"),
            }
        }
        Ok(())
    }

    /// Pay the bandit for the strategy the step used.
    ///
    /// The reward is coarse — "the turn went well and the lane had hits" — and it
    /// is coarse on purpose: the bandit's job is to steer the rare lane choice, not
    /// to grade retrieval quality, and a signal the runtime cannot honestly produce
    /// would be worse than a coarse one it can.
    pub async fn reward_strategy(
        &self,
        strategy: Strategy,
        useful: bool,
        hit_count: usize,
        trace_id: &str,
    ) -> CognitionResult<()> {
        if !self.config.bandit {
            return Ok(());
        }
        crate::cognition_engine::bandit::record_reward(
            &self.repo,
            &self.owner,
            strategy,
            useful,
            hit_count,
            trace_id,
            None,
        )
        .await
    }

    // ------------------------------------------------------------- the sleeper

    /// Run one dream (the sleep-time maintenance sequence).
    pub async fn dream(
        &self,
        episode_texts: &[(String, String)],
    ) -> CognitionResult<crate::cognition_engine::dream::DreamReport> {
        let mut config = self.config.clone();
        config.knowledge_graph &= self.capture_enabled(MemoryType::Semantic);
        config.reflection &= self.capture_enabled(MemoryType::Reflective);
        config.communities &= self.capture_enabled(MemoryType::Semantic)
            && self.retrieval_enabled(MemoryType::Semantic);
        config.profiles &= self.capture_enabled(MemoryType::Parametric);
        config.skills &= self.capture_enabled(MemoryType::Procedural);
        config.hierarchy &= self.capture_enabled(MemoryType::Summary);
        crate::cognition_engine::dream::run(
            &self.repo,
            &self.owner,
            &config,
            episode_texts,
            self.llm.as_deref(),
        )
        .await
    }

    // ------------------------------------------------------------- the buffers

    /// Push a raw perception into this agent's sensory ring.
    pub async fn sense(&self, text: &str, modality: &str, source: &str) {
        if !self.config.enabled
            || !self.config.sensory
            || !self.capture_enabled(MemoryType::Sensory)
        {
            return;
        }
        let now_ms = chrono::Utc::now().timestamp_millis();
        self.state
            .lock()
            .await
            .sensory
            .entry(self.agent_id.clone())
            .or_insert_with(|| SensoryBuffer::new(self.config.sensory_capacity))
            .push(text, modality, source, now_ms, 0.3);
    }

    /// Promote attended perceptions into the working set.
    pub async fn promote_sensory(
        &self,
        query_terms: &[String],
    ) -> Vec<crate::cognition_engine::types::SensoryEntry> {
        if !self.retrieval_enabled(MemoryType::Sensory)
            || !self.capture_enabled(MemoryType::Working)
        {
            return Vec::new();
        }
        let now_ms = chrono::Utc::now().timestamp_millis();
        let promoted = {
            let mut state = self.state.lock().await;
            match state.sensory.get_mut(&self.agent_id) {
                Some(buffer) => buffer.promote(query_terms, self.config.sensory_top_k, now_ms),
                None => Vec::new(),
            }
        };
        if !promoted.is_empty() {
            let mut state = self.state.lock().await;
            let working = state
                .working
                .entry(self.agent_id.clone())
                .or_insert_with(|| WorkingSet::new(&self.agent_id, "current"));
            for entry in &promoted {
                working.push(
                    &format!("sensory:{}", entry.source),
                    &entry.text,
                    false,
                    self.config.working_budget_bytes,
                );
            }
        }
        promoted
    }

    /// Snapshot this agent's sensory ring durably.
    pub async fn snapshot_sensory(&self) -> CognitionResult<()> {
        if !self.capture_enabled(MemoryType::Sensory) {
            return Err(crate::cognition_engine::types::CognitionError::Record(
                "capture is disabled for sensory memory by policy".into(),
            ));
        }
        let state = self.state.lock().await;
        if let Some(buffer) = state.sensory.get(&self.agent_id) {
            buffer
                .snapshot(&self.repo, &self.owner.owner_id, &self.agent_id)
                .await?;
        }
        Ok(())
    }

    /// Push one entry into this agent's working set, returning what was evicted.
    pub async fn work_push(&self, key: &str, text: &str, pinned: bool) -> Vec<WorkingEntry> {
        if !self.capture_enabled(MemoryType::Working) {
            return Vec::new();
        }
        let mut state = self.state.lock().await;
        let working = state
            .working
            .entry(self.agent_id.clone())
            .or_insert_with(|| WorkingSet::new(&self.agent_id, "current"));
        working.push(key, text, pinned, self.config.working_budget_bytes)
    }

    /// Render this agent's working set for a prompt.
    pub async fn work_render(&self, budget_bytes: usize) -> String {
        if !self.retrieval_enabled(MemoryType::Working) {
            return String::new();
        }
        let state = self.state.lock().await;
        match state.working.get(&self.agent_id) {
            Some(working) => working.render(budget_bytes),
            None => String::new(),
        }
    }

    /// Persist this agent's working set.
    pub async fn work_save(&self) -> CognitionResult<()> {
        if !self.capture_enabled(MemoryType::Working) {
            return Err(crate::cognition_engine::types::CognitionError::Record(
                "capture is disabled for working memory by policy".into(),
            ));
        }
        let state = self.state.lock().await;
        match state.working.get(&self.agent_id) {
            Some(working) => {
                crate::cognition_engine::working::save(&self.repo, &self.owner.owner_id, working)
                    .await
            }
            None => Ok(()),
        }
    }

    // ------------------------------------------------------------- the social

    /// The swarm board facade, exposed for the orchestrator's tools.
    pub fn repo(&self) -> &CognitionRepo {
        &self.repo
    }

    /// A copy of this service bound to another owner.
    ///
    /// The API builds one runner per request; the in-process buffers move with the
    /// copy, so a scoped runner sees what the shared one buffered. The engine and
    /// the configuration are shared, not reopened.
    pub fn scoped_to(&self, owner_id: &str) -> CognitionService {
        let mut copy = self.clone();
        copy.owner = OwnerScope {
            owner_id: owner_id.to_string(),
            scope: self.owner.scope.clone(),
        };
        copy
    }
}

/// Open a cognition service from the process configuration.
///
/// Returns `Ok(None)` when the superstructure is off. The engine is the same
/// SurrealDB datastore the rest of the backend selected, opened once per process;
/// the embedder is whatever the memory configuration already resolved, so semantic
/// scoring works out of the box with the local hashing embedder.
pub async fn service_from_config(
    config: &phoenix_config::Config,
    owner_id: &str,
    agent_id: &str,
) -> CognitionResult<Option<CognitionService>> {
    if !config.memory.cognition.enabled {
        return Ok(None);
    }
    let surreal = phoenix_storage_surrealdb::SurrealConfig::from_settings(&config.database.surreal)
        .map_err(crate::cognition_engine::types::CognitionError::Storage)?;
    let engine = phoenix_storage_surrealdb::engine::SurrealEngine::open(&surreal)
        .await
        .map_err(|error| {
            crate::cognition_engine::types::CognitionError::Storage(error.to_string())
        })?;
    let embedder = crate::embedder_for(config);
    let service = CognitionService::new(
        engine,
        config.memory.cognition.clone(),
        OwnerScope {
            owner_id: owner_id.to_string(),
            scope: config.memory.scope_name(),
        },
        agent_id,
    )
    .with_memory_type_access_policies(
        config.memory.type_capture_enabled.clone(),
        config.memory.type_retrieval_enabled.clone(),
    )?
    .with_embedder(Some(embedder));
    Ok(Some(service))
}

fn render_scored(scored: &[crate::cognition_engine::types::ScoredMemory]) -> String {
    scored
        .iter()
        .map(|memory| {
            let text = memory
                .summary
                .as_deref()
                .filter(|summary| !summary.is_empty())
                .unwrap_or(&memory.content);
            format!(
                "* [{}, score {:.2}] {}",
                memory.memory_type, memory.score, text
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod memory_type_policy_tests {
    use super::*;
    use crate::{MemoryService, MemoryType, MemoryWrite, Provenance, ProvenanceSource};
    use phoenix_storage_surrealdb::MemoryRepository;
    use phoenix_storage_surrealdb::SurrealMemoryStore;

    #[tokio::test]
    async fn cognition_search_observes_type_policies_and_live_updates() {
        let engine = phoenix_storage_surrealdb::engine::SurrealEngine::open_in_memory()
            .await
            .unwrap();
        let repository = std::sync::Arc::new(SurrealMemoryStore::new(engine.clone()))
            .scoped_to("memory-policy-owner");
        let memory = MemoryService::with_repository(repository);
        memory
            .write(
                MemoryWrite::new(MemoryType::Semantic, "private semantic memory")
                    .in_scope("workspace")
                    .with_provenance(Provenance::single(ProvenanceSource::new("test"))),
            )
            .await
            .unwrap();
        memory
            .write(
                MemoryWrite::new(MemoryType::Event, "visible execution event")
                    .in_scope("workspace"),
            )
            .await
            .unwrap();

        let cognition = CognitionService::new(
            engine,
            phoenix_config::CognitionConfig::default(),
            OwnerScope {
                owner_id: "memory-policy-owner".into(),
                scope: "workspace".into(),
            },
            "agent-policy-test",
        )
        .with_memory_type_access_policies(
            BTreeMap::new(),
            BTreeMap::from([("semantic".into(), false)]),
        )
        .unwrap();
        let existing_plugin_view = cognition.clone();

        let filtered = existing_plugin_view
            .search_candidates_for_tools("memory", 10)
            .await
            .unwrap();
        assert!(!filtered.contains("private semantic memory"));
        assert!(filtered.contains("visible execution event"));

        cognition
            .update_memory_type_access_policies(BTreeMap::new(), BTreeMap::new())
            .unwrap();
        let refreshed = existing_plugin_view
            .search_candidates_for_tools("memory", 10)
            .await
            .unwrap();
        assert!(refreshed.contains("private semantic memory"));
    }
}
