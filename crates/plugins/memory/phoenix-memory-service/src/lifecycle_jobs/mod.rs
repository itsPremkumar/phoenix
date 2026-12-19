use std::sync::Arc;

pub mod changefeed_worker;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

pub use crate::storage_backend::memory_substrate::ReconcileOutcome as SubstrateReconcileOutcome;
pub use crate::storage_backend::recall::{RecallHit, RecallWeights};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubstratePillar {
    Authoritative,
    Experiential,
    Elaboration,
    Reflection,
    Consolidation,
}

impl SubstratePillar {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Authoritative => "authoritative",
            Self::Experiential => "experiential",
            Self::Elaboration => "elaboration",
            Self::Reflection => "reflection",
            Self::Consolidation => "consolidation",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubstrateCategory {
    Episodic,
    Identity,
    Knowledge,
    Context,
    Instructions,
    Uncertainty,
    Procedural,
    Case,
    Summary,
}

impl SubstrateCategory {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Episodic => "episodic",
            Self::Identity => "identity",
            Self::Knowledge => "knowledge",
            Self::Context => "context",
            Self::Instructions => "instructions",
            Self::Uncertainty => "uncertainty",
            Self::Procedural => "procedural",
            Self::Case => "case",
            Self::Summary => "summary",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MemoryRecord {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub memory_type: String,
    #[serde(default)]
    pub content: String,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub pillar: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub about: Option<String>,
    #[serde(default)]
    pub confidence: f64,
    #[serde(default)]
    pub trust: f64,
    #[serde(default)]
    pub salience: f64,
    #[serde(default)]
    pub asserted_at: String,
    #[serde(default)]
    pub valid_from: String,
    #[serde(default)]
    pub valid_until: Option<String>,
    #[serde(default)]
    pub supersedes: Option<String>,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub workspace: String,
    #[serde(default)]
    pub project: String,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub embedding: Option<Vec<f32>>,
    #[serde(default)]
    pub trigger_when: Option<serde_json::Value>,
    #[serde(default)]
    pub success_count: i64,
    #[serde(default)]
    pub fail_count: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RememberRequest {
    #[serde(default)]
    pub owner_id: String,
    #[serde(default)]
    pub workspace: Option<String>,
    #[serde(default)]
    pub project: Option<String>,
    #[serde(default)]
    pub content: String,
    #[serde(default)]
    pub memory_type: Option<String>,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub pillar: Option<SubstratePillar>,
    #[serde(default)]
    pub category: Option<SubstrateCategory>,
    #[serde(default)]
    pub confidence: Option<f64>,
    #[serde(default)]
    pub trust: Option<f64>,
    #[serde(default)]
    pub salience: Option<f64>,
    #[serde(default)]
    pub about: Option<String>,
    #[serde(default)]
    pub source_kind: Option<String>,
    #[serde(default)]
    pub source_ref: Option<String>,
    #[serde(default)]
    pub source_span: Option<String>,
    #[serde(default)]
    pub asserted_at: Option<String>,
    #[serde(default)]
    pub valid_from: Option<String>,
    #[serde(default)]
    pub valid_until: Option<String>,
    #[serde(default)]
    pub supersedes: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub embedding: Option<Vec<f32>>,
    #[serde(default)]
    pub trigger_when: Option<serde_json::Value>,
    #[serde(default)]
    pub steps: Option<Vec<serde_json::Value>>,
    #[serde(default)]
    pub level: Option<i64>,
    #[serde(default)]
    pub covers: Option<String>,
    #[serde(default)]
    pub predicate: Option<String>,
    #[serde(default)]
    pub object: Option<String>,
}

impl RememberRequest {
    pub fn new(owner: &str, workspace: &str, content: &str) -> Self {
        Self {
            owner_id: owner.to_string(),
            workspace: Some(workspace.to_string()),
            content: content.to_string(),
            ..Self::default()
        }
    }
}

use crate::MemoryError;

pub mod consolidator;
pub mod dreamer;
pub mod elaborator;
pub mod forgetter;
pub mod reconciler;
pub mod reflector;
pub mod runner;

pub type JobResult<T> = Result<T, MemoryError>;

pub fn storage_error(message: impl std::fmt::Display) -> MemoryError {
    MemoryError::Storage(message.to_string())
}

pub mod states {
    pub const ACTIVE: &str = "active";
    pub const SUPERSEDED: &str = "superseded";
    pub const FORGOTTEN: &str = "forgotten";
    pub const UNCERTAIN: &str = "uncertain";
    pub const DERIVED: &str = "derived";
}

pub mod link_kinds {
    pub const DERIVES_FROM: &str = "derives_from";
    pub const ELABORATES: &str = "elaborates";
    pub const SUPPORTS: &str = "supports";
    pub const CONTRADICTS: &str = "contradicts";
}

pub const DEFAULT_MIN_OBSERVATIONS: usize = 3;

pub const MAX_EDGES_PER_RECORD: usize = 8;

pub const DEDUPE_COSINE_THRESHOLD: f32 = 0.97;

pub const REFLECTION_TRUST: f64 = 0.3;

pub const JOB_DEFAULT_CONFIDENCE: f64 = 0.6;

pub const CALIBRATION_FLOOR: f64 = 0.35;

pub const SCAN_LIMIT: usize = 512;

pub fn now_rfc3339() -> String {
    phoenix_utils::time::now_rfc3339()
}

pub(crate) fn shift_days(timestamp: &str, days: i64) -> String {
    match chrono::DateTime::parse_from_rfc3339(timestamp) {
        Ok(parsed) => {
            let shifted = parsed.with_timezone(&chrono::Utc) + chrono::Duration::days(days);
            shifted.to_rfc3339()
        }
        Err(_) => timestamp.to_string(),
    }
}

pub(crate) fn age_in_days(timestamp: &str, now: &str) -> f64 {
    let (Ok(past), Ok(present)) = (
        chrono::DateTime::parse_from_rfc3339(timestamp),
        chrono::DateTime::parse_from_rfc3339(now),
    ) else {
        return 0.0;
    };
    let seconds = present
        .signed_duration_since(past.with_timezone(&chrono::Utc))
        .num_seconds();
    (seconds.max(0) as f64) / 86_400.0
}

pub(crate) fn clamp01(value: f64) -> f64 {
    if !value.is_finite() {
        return 0.0;
    }
    value.clamp(0.0, 1.0)
}

pub(crate) fn truncate_chars(text: &str, max_chars: usize) -> String {
    phoenix_utils::text::truncate_chars_plain(text, max_chars)
}

pub(crate) fn newline() -> String {
    (10u8 as char).to_string()
}

pub(crate) fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
    crate::service::cosine(a, b) as f32
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecallSpec {
    #[serde(default)]
    pub owner: String,
    #[serde(default)]
    pub workspace: String,
    #[serde(default)]
    pub project: Option<String>,
    #[serde(default)]
    pub query_text: String,
    #[serde(default)]
    pub query_vector: Option<Vec<f32>>,
    #[serde(default = "default_recall_limit")]
    pub limit: usize,
    #[serde(default)]
    pub weights: Option<RecallWeights>,
}

fn default_recall_limit() -> usize {
    20
}

impl Default for RecallSpec {
    fn default() -> Self {
        Self {
            owner: String::new(),
            workspace: String::new(),
            project: None,
            query_text: String::new(),
            query_vector: None,
            limit: default_recall_limit(),
            weights: None,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RecordSelector {
    #[serde(default)]
    pub owner: String,
    #[serde(default)]
    pub workspace: String,
    #[serde(default)]
    pub project: String,
    #[serde(default)]
    pub pillar: Option<String>,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub about: Option<String>,
    #[serde(default = "default_selector_limit")]
    pub limit: usize,
}

fn default_selector_limit() -> usize {
    64
}

impl RecordSelector {
    pub fn active(owner: &str, workspace: &str) -> Self {
        Self {
            owner: owner.to_string(),
            workspace: workspace.to_string(),
            project: String::new(),
            pillar: None,
            category: None,
            state: Some(states::ACTIVE.to_string()),
            about: None,
            limit: default_selector_limit(),
        }
    }

    pub fn with_pillar(mut self, pillar: SubstratePillar) -> Self {
        self.pillar = Some(pillar.as_str().to_string());
        self
    }

    pub fn with_category(mut self, category: SubstrateCategory) -> Self {
        self.category = Some(category.as_str().to_string());
        self
    }

    pub fn with_about(mut self, about: &str) -> Self {
        self.about = Some(about.to_string());
        self
    }

    pub fn with_limit(mut self, limit: usize) -> Self {
        self.limit = limit;
        self
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LinkEdge {
    #[serde(default)]
    pub from: String,
    #[serde(default)]
    pub to: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub confidence: f64,
    #[serde(default)]
    pub at: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RecallTrace {
    #[serde(default)]
    pub record_id: String,
    #[serde(default)]
    pub query: String,
    #[serde(default)]
    pub rank: u32,
    #[serde(default)]
    pub at: Option<String>,
    #[serde(default)]
    pub session: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct BlackboardRow {
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub payload: serde_json::Value,
    #[serde(default)]
    pub by: String,
    #[serde(default)]
    pub at: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FactRow {
    #[serde(default)]
    pub record_id: String,
    #[serde(default)]
    pub about: String,
    #[serde(default)]
    pub predicate: String,
    #[serde(default)]
    pub object: String,
    #[serde(default)]
    pub asserted_at: Option<String>,
    #[serde(default)]
    pub valid_from: Option<String>,
    #[serde(default)]
    pub valid_until: Option<String>,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub confidence: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FactSelector {
    #[serde(default)]
    pub owner: String,
    #[serde(default)]
    pub workspace: String,
    #[serde(default)]
    pub about: String,
    #[serde(default = "default_selector_limit")]
    pub limit: usize,
}

pub fn is_valid_at(valid_from: Option<&str>, valid_until: Option<&str>, at: &str) -> bool {
    let from_ok = match valid_from {
        Some(from) => instant_le(from, at),
        None => true,
    };
    let until_ok = match valid_until {
        Some(until) => !instant_le(until, at),
        None => true,
    };
    from_ok && until_ok
}

fn instant_le(a: &str, b: &str) -> bool {
    match (
        chrono::DateTime::parse_from_rfc3339(a),
        chrono::DateTime::parse_from_rfc3339(b),
    ) {
        (Ok(x), Ok(y)) => x.with_timezone(&chrono::Utc) <= y.with_timezone(&chrono::Utc),
        _ => a <= b,
    }
}

#[async_trait]
pub trait SubstrateApi: Send + Sync {
    async fn remember(&self, req: &RememberRequest) -> JobResult<String>;

    async fn reconcile(
        &self,
        req: &RememberRequest,
        existing_id: &str,
    ) -> JobResult<SubstrateReconcileOutcome>;

    async fn supersede(&self, old_id: &str, req: &RememberRequest) -> JobResult<String>;

    async fn corroborate(&self, record_id: &str, by_agent: &str) -> JobResult<()>;

    async fn corroboration_count(&self, record_id: &str) -> JobResult<u32>;

    async fn promote_if_corroborated(&self, record_id: &str, threshold: u32) -> JobResult<bool>;

    async fn trace_recall(
        &self,
        record_id: &str,
        session: &str,
        query: &str,
        rank: u32,
    ) -> JobResult<()>;

    async fn reinforcement(&self, record_id: &str, window_days: u32) -> JobResult<u32>;

    async fn forget(&self, record_id: &str) -> JobResult<bool>;

    async fn stale(
        &self,
        owner: &str,
        older_than: &str,
        min_reinforcement: u32,
        limit: usize,
    ) -> JobResult<Vec<MemoryRecord>>;

    async fn recall(&self, spec: &RecallSpec) -> JobResult<Vec<RecallHit>>;

    async fn due_intentions(&self, owner: &str, now: &str) -> JobResult<Vec<MemoryRecord>>;

    async fn mark_intention_done(&self, record_id: &str) -> JobResult<()>;

    async fn record_procedure_outcome(&self, record_id: &str, success: bool) -> JobResult<()>;

    async fn write_summary(
        &self,
        owner: &str,
        workspace: &str,
        level: &str,
        covers: &str,
        content: &str,
        embedding: Option<Vec<f32>>,
    ) -> JobResult<String>;

    async fn blackboard_post(
        &self,
        owner: &str,
        workspace: &str,
        section: &str,
        key: &str,
        payload: serde_json::Value,
        by: &str,
    ) -> JobResult<String>;

    async fn blackboard_read(
        &self,
        owner: &str,
        workspace: &str,
        section: &str,
    ) -> JobResult<Vec<BlackboardRow>>;

    async fn remember_prospective(
        &self,
        req: &RememberRequest,
        trigger_when: &serde_json::Value,
    ) -> JobResult<String>;

    async fn remember_fact(
        &self,
        req: &RememberRequest,
        predicate: &str,
        object: &str,
    ) -> JobResult<String>;

    async fn facts(&self, selector: &FactSelector) -> JobResult<Vec<FactRow>>;

    async fn active_records(&self, selector: &RecordSelector) -> JobResult<Vec<MemoryRecord>>;

    async fn record(&self, record_id: &str) -> JobResult<Option<MemoryRecord>>;

    async fn set_state(&self, record_id: &str, state: &str) -> JobResult<bool>;

    async fn close_record(
        &self,
        record_id: &str,
        successor: Option<&str>,
        at: &str,
    ) -> JobResult<bool>;

    async fn link(
        &self,
        from_id: &str,
        to_id: &str,
        kind: &str,
        confidence: f64,
    ) -> JobResult<String>;

    async fn links_from(&self, record_id: &str, kind: Option<&str>) -> JobResult<Vec<LinkEdge>>;

    async fn recent_traces(&self, record_id: &str, limit: usize) -> JobResult<Vec<RecallTrace>>;

    async fn touch(&self, record_id: &str) -> JobResult<bool>;
}

pub type Substrate = Arc<dyn SubstrateApi>;

pub fn job_request(owner: &str, workspace: &str, content: &str) -> RememberRequest {
    let mut req = RememberRequest::new(owner, workspace, content);
    req.workspace = Some(workspace.to_string());
    req
}

pub mod bridge {

    use crate::storage_backend::memory_substrate::{
        MemoryRecord as EngineRecord, MemorySubstrate, RecallHit as EngineRecallHit,
        RecallQuery as EngineRecallQuery, RecallWeights as EngineRecallWeights,
        RememberRequest as EngineRequest,
    };
    use crate::storage_backend::recall::RecallHit as LegacyRecallHit;
    use async_trait::async_trait;

    use super::{
        BlackboardRow, FactRow, FactSelector, JobResult, LinkEdge, MemoryError, MemoryRecord,
        RecallSpec, RecallTrace, RecordSelector, RememberRequest, SubstrateApi, SubstrateCategory,
        SubstratePillar, SubstrateReconcileOutcome, JOB_DEFAULT_CONFIDENCE,
    };

    pub struct EngineSubstrate {
        inner: MemorySubstrate,
        owner: String,
    }

    impl EngineSubstrate {
        pub fn new(inner: MemorySubstrate, owner: impl Into<String>) -> Self {
            Self {
                inner,
                owner: owner.into(),
            }
        }

        fn owner_of(&self, explicit: &str) -> String {
            if explicit.trim().is_empty() {
                self.owner.clone()
            } else {
                explicit.to_string()
            }
        }

        fn error(error: crate::storage_backend::SurrealError) -> MemoryError {
            MemoryError::Storage(error.to_string())
        }

        fn to_engine(req: &RememberRequest) -> EngineRequest {
            EngineRequest {
                owner: req.owner_id.clone(),
                scope: None,
                workspace: req.workspace.clone(),
                project: req.project.clone(),
                content: req.content.clone(),
                memory_type: req.memory_type.clone(),
                pillar: req
                    .pillar
                    .map(|pillar| pillar.as_str().to_string())
                    .unwrap_or_else(|| SubstratePillar::Experiential.as_str().to_string()),
                category: req
                    .category
                    .map(|category| category.as_str().to_string())
                    .unwrap_or_else(|| SubstrateCategory::Knowledge.as_str().to_string()),
                about: req.about.clone(),
                source_kind: req.source_kind.clone(),
                source_ref: req.source_ref.clone(),
                source_span: req.source_span.clone(),
                summary: req.summary.clone(),
                tags: req.tags.clone(),
                predicate: req.predicate.clone(),
                object: req.object.clone(),
                asserted_at: req.asserted_at.clone(),
                valid_from: req.valid_from.clone(),
                valid_until: req.valid_until.clone(),
                confidence: req.confidence.unwrap_or(JOB_DEFAULT_CONFIDENCE),
                trust: req.trust.unwrap_or(0.5),
                salience: req.salience.unwrap_or(0.5),
                embedding: req.embedding.clone(),
                trigger_when: req.trigger_when.clone(),
                steps: req.steps.clone(),
                level: req.level,
                covers: req.covers.clone(),
                spatial: None,
            }
        }

        fn from_engine(row: EngineRecord) -> MemoryRecord {
            MemoryRecord {
                id: row.id,
                memory_type: row.memory_type,
                content: row.content,
                summary: row.summary,
                pillar: row.pillar,
                category: row.category,
                about: row.about,
                confidence: row.confidence,
                trust: row.trust,
                salience: row.salience,
                asserted_at: row.asserted_at.unwrap_or_default(),
                valid_from: row.valid_from.unwrap_or_default(),
                valid_until: row.valid_until,
                supersedes: row.supersedes,
                state: row.state,
                workspace: row.workspace.unwrap_or_default(),
                project: row.project.unwrap_or_default(),
                created_at: row.created_at.unwrap_or_default(),
                embedding: row.embedding,
                trigger_when: row.trigger_when,
                success_count: row.success_count,
                fail_count: row.fail_count,
            }
        }
    }

    #[async_trait]
    impl SubstrateApi for EngineSubstrate {
        async fn remember(&self, req: &RememberRequest) -> JobResult<String> {
            self.inner
                .remember(&Self::to_engine(req))
                .await
                .map_err(Self::error)
        }

        async fn reconcile(
            &self,
            req: &RememberRequest,
            existing_id: &str,
        ) -> JobResult<SubstrateReconcileOutcome> {
            self.inner
                .reconcile(&Self::to_engine(req), existing_id)
                .await
                .map_err(Self::error)
        }

        async fn supersede(&self, old_id: &str, req: &RememberRequest) -> JobResult<String> {
            self.inner
                .supersede(old_id, &Self::to_engine(req))
                .await
                .map(|outcome| outcome.new_record_id)
                .map_err(Self::error)
        }

        async fn corroborate(&self, record_id: &str, by_agent: &str) -> JobResult<()> {
            self.inner
                .corroborate(&self.owner, record_id, by_agent)
                .await
                .map(|_| ())
                .map_err(Self::error)
        }

        async fn corroboration_count(&self, record_id: &str) -> JobResult<u32> {
            self.inner
                .corroboration_count(&self.owner, record_id)
                .await
                .map(|count| count.max(0) as u32)
                .map_err(Self::error)
        }

        async fn promote_if_corroborated(
            &self,
            record_id: &str,
            threshold: u32,
        ) -> JobResult<bool> {
            self.inner
                .promote_if_corroborated(&self.owner, record_id, i64::from(threshold))
                .await
                .map_err(Self::error)
        }

        async fn trace_recall(
            &self,
            record_id: &str,
            session: &str,
            query: &str,
            rank: u32,
        ) -> JobResult<()> {
            self.inner
                .trace_recall(&self.owner, record_id, Some(session), query, rank as usize)
                .await
                .map(|_| ())
                .map_err(Self::error)
        }

        async fn reinforcement(&self, record_id: &str, window_days: u32) -> JobResult<u32> {
            let window = format!("{}d", window_days.max(1));
            self.inner
                .reinforcement(&self.owner, record_id, &window)
                .await
                .map(|count| count.max(0) as u32)
                .map_err(Self::error)
        }

        async fn forget(&self, record_id: &str) -> JobResult<bool> {
            self.inner
                .forget(&self.owner, record_id)
                .await
                .map_err(Self::error)
        }

        async fn stale(
            &self,
            owner: &str,
            older_than: &str,
            min_reinforcement: u32,
            limit: usize,
        ) -> JobResult<Vec<MemoryRecord>> {
            let owner = self.owner_of(owner);
            self.inner
                .stale_records(&owner, older_than, i64::from(min_reinforcement), limit)
                .await
                .map(|rows| rows.into_iter().map(Self::from_engine).collect())
                .map_err(Self::error)
        }

        async fn recall(&self, spec: &RecallSpec) -> JobResult<Vec<LegacyRecallHit>> {
            let vector = spec.query_vector.clone().unwrap_or_default();
            let mut query =
                EngineRecallQuery::new(&self.owner_of(&spec.owner), &spec.query_text, vector);
            query.workspace = spec.workspace.clone();
            query.project = spec.project.clone().unwrap_or_default();
            query.limit = spec.limit;
            if let Some(weights) = spec.weights {
                query.weights = EngineRecallWeights {
                    vector: weights.vector,
                    text: weights.text,
                    graph: weights.graph,
                };
            }
            let hits: Vec<EngineRecallHit> = self
                .inner
                .recall_hybrid(&query)
                .await
                .map_err(Self::error)?;
            Ok(hits
                .into_iter()
                .map(|hit| LegacyRecallHit {
                    record_id: hit.record_id,
                    text: hit.text,
                    score: hit.score,
                    source: hit.source,
                    at: hit.at,
                    graph_context: hit.associations,
                })
                .collect())
        }

        async fn due_intentions(&self, owner: &str, now: &str) -> JobResult<Vec<MemoryRecord>> {
            let owner = self.owner_of(owner);
            self.inner
                .due_intentions(&owner, now)
                .await
                .map(|rows| rows.into_iter().map(Self::from_engine).collect())
                .map_err(Self::error)
        }

        async fn mark_intention_done(&self, record_id: &str) -> JobResult<()> {
            self.inner
                .mark_intention_done(&self.owner, record_id)
                .await
                .map(|_| ())
                .map_err(Self::error)
        }

        async fn record_procedure_outcome(&self, record_id: &str, success: bool) -> JobResult<()> {
            self.inner
                .record_procedure_outcome(&self.owner, record_id, success)
                .await
                .map(|_| ())
                .map_err(Self::error)
        }

        async fn write_summary(
            &self,
            owner: &str,
            workspace: &str,
            level: &str,
            covers: &str,
            content: &str,
            embedding: Option<Vec<f32>>,
        ) -> JobResult<String> {
            let _ = workspace;
            self.inner
                .write_summary_named(&self.owner_of(owner), level, covers, content, embedding)
                .await
                .map_err(Self::error)
        }

        async fn blackboard_post(
            &self,
            owner: &str,
            workspace: &str,
            section: &str,
            key: &str,
            payload: serde_json::Value,
            by: &str,
        ) -> JobResult<String> {
            let _ = workspace;
            self.inner
                .blackboard_post(&self.owner_of(owner), section, key, payload, by)
                .await
                .map_err(Self::error)
        }

        async fn blackboard_read(
            &self,
            owner: &str,
            workspace: &str,
            section: &str,
        ) -> JobResult<Vec<BlackboardRow>> {
            let _ = workspace;
            self.inner
                .blackboard_read(&self.owner_of(owner), section)
                .await
                .map(|rows| {
                    rows.into_iter()
                        .map(|row| BlackboardRow {
                            key: row.key,
                            payload: row.payload.unwrap_or(serde_json::Value::Null),
                            by: row.written_by,
                            at: row.created_at,
                        })
                        .collect()
                })
                .map_err(Self::error)
        }

        async fn remember_prospective(
            &self,
            req: &RememberRequest,
            trigger_when: &serde_json::Value,
        ) -> JobResult<String> {
            let mut engine_request = Self::to_engine(req);
            engine_request.category = SubstrateCategory::Instructions.as_str().to_string();
            engine_request.trigger_when = Some(trigger_when.clone());
            self.inner
                .remember(&engine_request)
                .await
                .map_err(Self::error)
        }

        async fn remember_fact(
            &self,
            req: &RememberRequest,
            predicate: &str,
            object: &str,
        ) -> JobResult<String> {
            let mut engine_request = Self::to_engine(req);
            engine_request.category = SubstrateCategory::Knowledge.as_str().to_string();
            engine_request.source_kind = Some("temporal_fact".to_string());
            engine_request.predicate = Some(predicate.to_string());
            engine_request.object = Some(object.to_string());
            self.inner
                .remember(&engine_request)
                .await
                .map_err(Self::error)
        }

        async fn facts(&self, selector: &FactSelector) -> JobResult<Vec<FactRow>> {
            let owner = self.owner_of(&selector.owner);
            let rows = self
                .inner
                .list_records(phoenix_storage_surrealdb::memory_substrate::RecordQuery {
                    owner: &owner,
                    workspace: &selector.workspace,
                    project: "",
                    pillar: None,
                    category: Some(SubstrateCategory::Knowledge.as_str()),
                    state: None,
                    about: Some(&selector.about),
                    limit: selector.limit,
                })
                .await
                .map_err(Self::error)?;
            Ok(rows
                .into_iter()
                .filter(|row| row.predicate.is_some() && row.object.is_some())
                .map(|row| FactRow {
                    record_id: row.id,
                    about: row.about.unwrap_or_default(),
                    predicate: row.predicate.unwrap_or_default(),
                    object: row.object.unwrap_or_default(),
                    asserted_at: row.asserted_at,
                    valid_from: row.valid_from,
                    valid_until: row.valid_until,
                    state: row.state,
                    confidence: row.confidence,
                })
                .collect())
        }

        async fn active_records(&self, selector: &RecordSelector) -> JobResult<Vec<MemoryRecord>> {
            let owner = self.owner_of(&selector.owner);
            self.inner
                .list_records(phoenix_storage_surrealdb::memory_substrate::RecordQuery {
                    owner: &owner,
                    workspace: &selector.workspace,
                    project: &selector.project,
                    pillar: selector.pillar.as_deref(),
                    category: selector.category.as_deref(),
                    state: selector.state.as_deref(),
                    about: selector.about.as_deref(),
                    limit: selector.limit,
                })
                .await
                .map(|rows| rows.into_iter().map(Self::from_engine).collect())
                .map_err(Self::error)
        }

        async fn record(&self, record_id: &str) -> JobResult<Option<MemoryRecord>> {
            self.inner
                .get_record(&self.owner, record_id)
                .await
                .map(|row| row.map(Self::from_engine))
                .map_err(Self::error)
        }

        async fn set_state(&self, record_id: &str, state: &str) -> JobResult<bool> {
            self.inner
                .set_state(&self.owner, record_id, state)
                .await
                .map_err(Self::error)
        }

        async fn close_record(
            &self,
            record_id: &str,
            successor: Option<&str>,
            at: &str,
        ) -> JobResult<bool> {
            self.inner
                .close_record(&self.owner, record_id, successor, at)
                .await
                .map_err(Self::error)
        }

        async fn link(
            &self,
            from_id: &str,
            to_id: &str,
            kind: &str,
            confidence: f64,
        ) -> JobResult<String> {
            self.inner
                .link_records(&self.owner, from_id, to_id, kind, confidence)
                .await
                .map_err(Self::error)
        }

        async fn links_from(
            &self,
            record_id: &str,
            kind: Option<&str>,
        ) -> JobResult<Vec<LinkEdge>> {
            self.inner
                .links_from(&self.owner, record_id, kind)
                .await
                .map(|rows| {
                    rows.into_iter()
                        .map(|row| LinkEdge {
                            from: row.from,
                            to: row.to,
                            kind: row.kind,
                            confidence: row.confidence,
                            at: row.at,
                        })
                        .collect()
                })
                .map_err(Self::error)
        }

        async fn recent_traces(
            &self,
            record_id: &str,
            limit: usize,
        ) -> JobResult<Vec<RecallTrace>> {
            self.inner
                .recent_traces(&self.owner, record_id, limit)
                .await
                .map(|rows| {
                    rows.into_iter()
                        .map(|row| RecallTrace {
                            record_id: row.record_id,
                            query: row.query,
                            rank: row.rank.max(0) as u32,
                            at: row.at,
                            session: row.session,
                        })
                        .collect()
                })
                .map_err(Self::error)
        }

        async fn touch(&self, record_id: &str) -> JobResult<bool> {
            self.inner
                .touch(&self.owner, record_id)
                .await
                .map_err(Self::error)
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
pub mod mock {
    use std::collections::{HashMap, HashSet};
    use std::sync::{Mutex, MutexGuard, PoisonError};

    use async_trait::async_trait;

    use super::{
        states, BlackboardRow, FactRow, FactSelector, JobResult, LinkEdge, MemoryRecord,
        RecallSpec, RecallTrace, RecordSelector, RememberRequest, SubstrateApi, SubstrateCategory,
        SubstratePillar, SubstrateReconcileOutcome, CALIBRATION_FLOOR,
    };

    #[derive(Default)]
    pub struct MockState {
        pub records: Vec<MemoryRecord>,
        pub calls: Vec<String>,
        pub recall_hits: Vec<crate::storage_backend::recall::RecallHit>,
        pub reconcile_result: Option<SubstrateReconcileOutcome>,
        pub corroboration_counts: HashMap<String, u32>,
        pub reinforcement_counts: HashMap<String, u32>,
        pub due_rows: Vec<MemoryRecord>,
        pub stale_rows: Vec<MemoryRecord>,
        pub links: Vec<LinkEdge>,
        pub blackboard: HashMap<String, Vec<BlackboardRow>>,
        pub traces: Vec<RecallTrace>,
        pub fact_rows: Vec<FactRow>,
        pub triggers: HashMap<String, serde_json::Value>,
        pub fail_reinforcement: HashSet<String>,
        pub fail_touch: HashSet<String>,
        next_id: usize,
    }

    impl MockState {
        fn next_id(&mut self) -> String {
            self.next_id += 1;
            format!("rec_{:04}", self.next_id)
        }

        fn log(&mut self, entry: impl Into<String>) {
            self.calls.push(entry.into());
        }

        pub fn insert(
            &mut self,
            id: &str,
            content: &str,
            about: Option<&str>,
            pillar: &str,
            category: &str,
            created_at: &str,
        ) -> MemoryRecord {
            let record = MemoryRecord {
                id: id.to_string(),
                memory_type: if category == "episodic" {
                    "episodic".to_string()
                } else {
                    "semantic".to_string()
                },
                content: content.to_string(),
                summary: None,
                trigger_when: None,
                pillar: pillar.to_string(),
                category: category.to_string(),
                about: about.map(|value| value.to_string()),
                confidence: 0.6,
                trust: 0.5,
                salience: 0.5,
                asserted_at: created_at.to_string(),
                valid_from: created_at.to_string(),
                valid_until: None,
                supersedes: None,
                state: states::ACTIVE.to_string(),
                workspace: "test".to_string(),
                project: "test".to_string(),
                created_at: created_at.to_string(),
                embedding: None,
                success_count: 0,
                fail_count: 0,
            };
            self.records.push(record.clone());
            record
        }

        pub fn find(&self, record_id: &str) -> Option<&MemoryRecord> {
            self.records.iter().find(|record| record.id == record_id)
        }

        pub fn state_of(&self, record_id: &str) -> Option<String> {
            self.find(record_id).map(|record| record.state.clone())
        }

        fn mutate<F: FnOnce(&mut MemoryRecord)>(&mut self, record_id: &str, edit: F) -> bool {
            match self
                .records
                .iter_mut()
                .find(|record| record.id == record_id)
            {
                Some(record) => {
                    edit(record);
                    true
                }
                None => false,
            }
        }

        fn write_from_request(&mut self, req: &RememberRequest, kind: &str) -> String {
            let id = self.next_id();
            let confidence = req.confidence.unwrap_or(0.6);
            let gated = confidence < CALIBRATION_FLOOR;
            let category = if gated {
                SubstrateCategory::Uncertainty.as_str().to_string()
            } else {
                req.category
                    .map(|value| value.as_str().to_string())
                    .unwrap_or_else(|| SubstrateCategory::Knowledge.as_str().to_string())
            };
            let pillar = req
                .pillar
                .map(|value| value.as_str().to_string())
                .unwrap_or_else(|| SubstratePillar::Experiential.as_str().to_string());
            let now = super::now_rfc3339();
            let record = MemoryRecord {
                id: id.clone(),
                memory_type: req
                    .memory_type
                    .clone()
                    .unwrap_or_else(|| "semantic".to_string()),
                content: req.content.clone(),
                summary: req.summary.clone(),
                trigger_when: None,
                pillar,
                category,
                about: req.about.clone(),
                confidence,
                trust: req.trust.unwrap_or(0.5),
                salience: 0.5,
                asserted_at: req.asserted_at.clone().unwrap_or_else(|| now.clone()),
                valid_from: req.valid_from.clone().unwrap_or_else(|| now.clone()),
                valid_until: req.valid_until.clone(),
                supersedes: req.supersedes.clone(),
                state: if gated {
                    states::UNCERTAIN.to_string()
                } else {
                    states::ACTIVE.to_string()
                },
                workspace: req.workspace.clone().unwrap_or_else(|| "test".to_string()),
                project: req.project.clone().unwrap_or_default(),
                created_at: now,
                embedding: None,
                success_count: 0,
                fail_count: 0,
            };
            self.records.push(record);
            self.log(format!("{kind}:{id}"));
            id
        }
    }

    #[derive(Default)]
    pub struct MockSubstrate {
        state: Mutex<MockState>,
    }

    impl MockSubstrate {
        pub fn new() -> Self {
            Self::default()
        }

        pub fn lock(&self) -> MutexGuard<'_, MockState> {
            self.state.lock().unwrap_or_else(PoisonError::into_inner)
        }
    }

    #[async_trait]
    impl SubstrateApi for MockSubstrate {
        async fn remember(&self, req: &RememberRequest) -> JobResult<String> {
            let mut state = self.lock();
            Ok(state.write_from_request(req, "remember"))
        }

        async fn reconcile(
            &self,
            req: &RememberRequest,
            existing_id: &str,
        ) -> JobResult<SubstrateReconcileOutcome> {
            let mut state = self.lock();
            state.log(format!("reconcile:{existing_id}"));
            if let Some(outcome) = state.reconcile_result.clone() {
                return Ok(outcome);
            }
            let new_id = state.write_from_request(req, "reconcile_write");
            state.mutate(existing_id, |record| {
                record.state = states::SUPERSEDED.to_string();
                record.valid_until = Some(super::now_rfc3339());
            });
            state.log(format!("supersede:{existing_id}->{new_id}"));
            Ok(SubstrateReconcileOutcome {
                mode: crate::storage_backend::memory_substrate::ReconcileMode::Superseded,
                new_record_id: new_id,
                uncertainty_record_id: None,
                superseded_record_id: Some(existing_id.to_string()),
            })
        }

        async fn supersede(&self, old_id: &str, req: &RememberRequest) -> JobResult<String> {
            let mut state = self.lock();
            let new_id = state.write_from_request(req, "supersede_write");
            state.mutate(old_id, |record| {
                record.state = states::SUPERSEDED.to_string();
                record.valid_until = Some(super::now_rfc3339());
            });
            state.log(format!("supersede:{old_id}->{new_id}"));
            Ok(new_id)
        }

        async fn corroborate(&self, record_id: &str, by_agent: &str) -> JobResult<()> {
            let mut state = self.lock();
            *state
                .corroboration_counts
                .entry(record_id.to_string())
                .or_insert(0) += 1;
            state.log(format!("corroborate:{record_id}:{by_agent}"));
            Ok(())
        }

        async fn corroboration_count(&self, record_id: &str) -> JobResult<u32> {
            Ok(self
                .lock()
                .corroboration_counts
                .get(record_id)
                .copied()
                .unwrap_or(0))
        }

        async fn promote_if_corroborated(
            &self,
            record_id: &str,
            threshold: u32,
        ) -> JobResult<bool> {
            let mut state = self.lock();
            let count = state
                .corroboration_counts
                .get(record_id)
                .copied()
                .unwrap_or(0);
            if count >= threshold {
                state.mutate(record_id, |record| {
                    record.pillar = SubstratePillar::Authoritative.as_str().to_string();
                });
                state.log(format!("promote:{record_id}"));
                Ok(true)
            } else {
                Ok(false)
            }
        }

        async fn trace_recall(
            &self,
            record_id: &str,
            session: &str,
            query: &str,
            rank: u32,
        ) -> JobResult<()> {
            let mut state = self.lock();
            state.traces.push(RecallTrace {
                record_id: record_id.to_string(),
                query: query.to_string(),
                rank,
                at: Some(super::now_rfc3339()),
                session: Some(session.to_string()),
            });
            state.log(format!("trace:{record_id}"));
            Ok(())
        }

        async fn reinforcement(&self, record_id: &str, window_days: u32) -> JobResult<u32> {
            let state = self.lock();
            let _ = window_days;
            if state.fail_reinforcement.contains(record_id) {
                return Err(super::storage_error(format!(
                    "mock reinforcement read failed for {record_id}"
                )));
            }
            if let Some(count) = state.reinforcement_counts.get(record_id) {
                return Ok(*count);
            }
            Ok(state
                .traces
                .iter()
                .filter(|trace| trace.record_id == record_id)
                .count() as u32)
        }

        async fn forget(&self, record_id: &str) -> JobResult<bool> {
            let mut state = self.lock();
            let changed = state.mutate(record_id, |record| {
                record.state = states::FORGOTTEN.to_string();
            });
            state.log(format!("forget:{record_id}"));
            Ok(changed)
        }

        async fn stale(
            &self,
            owner: &str,
            older_than: &str,
            min_reinforcement: u32,
            limit: usize,
        ) -> JobResult<Vec<MemoryRecord>> {
            let mut state = self.lock();
            state.log(format!("stale:{owner}:{older_than}:{min_reinforcement}"));
            Ok(state
                .stale_rows
                .iter()
                .filter(|record| record.state == states::ACTIVE)
                .take(limit)
                .cloned()
                .collect())
        }

        async fn recall(
            &self,
            spec: &RecallSpec,
        ) -> JobResult<Vec<crate::storage_backend::recall::RecallHit>> {
            let mut state = self.lock();
            state.log(format!("recall:{}", spec.query_text));
            Ok(state.recall_hits.clone())
        }

        async fn due_intentions(&self, owner: &str, now: &str) -> JobResult<Vec<MemoryRecord>> {
            let mut state = self.lock();
            state.log(format!("due:{owner}:{now}"));
            Ok(state.due_rows.clone())
        }

        async fn mark_intention_done(&self, record_id: &str) -> JobResult<()> {
            let mut state = self.lock();
            state.mutate(record_id, |record| {
                record.state = "done".to_string();
            });
            state.log(format!("intention_done:{record_id}"));
            Ok(())
        }

        async fn record_procedure_outcome(&self, record_id: &str, success: bool) -> JobResult<()> {
            let mut state = self.lock();
            state.mutate(record_id, |record| {
                if success {
                    record.success_count += 1;
                } else {
                    record.fail_count += 1;
                }
            });
            state.log(format!("procedure_outcome:{record_id}:{success}"));
            Ok(())
        }

        async fn write_summary(
            &self,
            owner: &str,
            workspace: &str,
            level: &str,
            covers: &str,
            content: &str,
            embedding: Option<Vec<f32>>,
        ) -> JobResult<String> {
            let mut state = self.lock();
            let id = state.next_id();
            let now = super::now_rfc3339();
            let record = MemoryRecord {
                id: id.clone(),
                memory_type: "summary".to_string(),
                content: content.to_string(),
                summary: None,
                trigger_when: None,
                pillar: SubstratePillar::Experiential.as_str().to_string(),
                category: "summary".to_string(),
                about: Some(level.to_string()),
                confidence: 0.6,
                trust: 0.5,
                salience: 0.5,
                asserted_at: now.clone(),
                valid_from: now.clone(),
                valid_until: None,
                supersedes: None,
                state: states::ACTIVE.to_string(),
                workspace: workspace.to_string(),
                project: "test".to_string(),
                created_at: now,
                embedding,
                success_count: 0,
                fail_count: 0,
            };
            state.records.push(record);
            state.log(format!("write_summary:{owner}:{level}:{covers}"));
            Ok(id)
        }

        async fn blackboard_post(
            &self,
            owner: &str,
            workspace: &str,
            section: &str,
            key: &str,
            payload: serde_json::Value,
            by: &str,
        ) -> JobResult<String> {
            let mut state = self.lock();
            let id = state.next_id();
            state
                .blackboard
                .entry(section.to_string())
                .or_default()
                .push(BlackboardRow {
                    key: key.to_string(),
                    payload,
                    by: by.to_string(),
                    at: Some(super::now_rfc3339()),
                });
            state.log(format!(
                "bb_post:{owner}:{workspace}:{section}:{key}:{by}:{id}"
            ));
            Ok(id)
        }

        async fn blackboard_read(
            &self,
            owner: &str,
            workspace: &str,
            section: &str,
        ) -> JobResult<Vec<BlackboardRow>> {
            let mut state = self.lock();
            state.log(format!("bb_read:{owner}:{workspace}:{section}"));
            Ok(state.blackboard.get(section).cloned().unwrap_or_default())
        }

        async fn remember_prospective(
            &self,
            req: &RememberRequest,
            trigger_when: &serde_json::Value,
        ) -> JobResult<String> {
            let mut state = self.lock();
            let id = state.write_from_request(req, "remember_prospective");
            state.triggers.insert(id.clone(), trigger_when.clone());
            state.mutate(&id, |record| {
                record.trigger_when = Some(trigger_when.clone());
            });
            Ok(id)
        }

        async fn remember_fact(
            &self,
            req: &RememberRequest,
            predicate: &str,
            object: &str,
        ) -> JobResult<String> {
            let mut state = self.lock();
            let id = state.write_from_request(req, "remember_fact");
            state.fact_rows.push(FactRow {
                record_id: id.clone(),
                about: req.about.clone().unwrap_or_default(),
                predicate: predicate.to_string(),
                object: object.to_string(),
                asserted_at: req.asserted_at.clone(),
                valid_from: req.valid_from.clone(),
                valid_until: None,
                state: states::ACTIVE.to_string(),
                confidence: req.confidence.unwrap_or(0.6),
            });
            Ok(id)
        }

        async fn facts(&self, selector: &FactSelector) -> JobResult<Vec<FactRow>> {
            let mut state = self.lock();
            state.log(format!("facts:{}", selector.about));
            Ok(state
                .fact_rows
                .iter()
                .filter(|fact| fact.about == selector.about)
                .take(selector.limit)
                .cloned()
                .collect())
        }

        async fn active_records(&self, selector: &RecordSelector) -> JobResult<Vec<MemoryRecord>> {
            let mut state = self.lock();
            state.log(format!(
                "active_records:{}:{}",
                selector.owner, selector.workspace
            ));
            let matches = |record: &MemoryRecord| {
                if !selector.workspace.is_empty() && record.workspace != selector.workspace {
                    return false;
                }
                if let Some(pillar) = &selector.pillar {
                    if &record.pillar != pillar {
                        return false;
                    }
                }
                if let Some(category) = &selector.category {
                    if &record.category != category {
                        return false;
                    }
                }
                if let Some(wanted_state) = &selector.state {
                    if &record.state != wanted_state {
                        return false;
                    }
                }
                if let Some(about) = &selector.about {
                    if record.about.as_deref() != Some(about.as_str()) {
                        return false;
                    }
                }
                true
            };
            Ok(state
                .records
                .iter()
                .filter(|record| matches(record))
                .take(selector.limit)
                .cloned()
                .collect())
        }

        async fn record(&self, record_id: &str) -> JobResult<Option<MemoryRecord>> {
            let mut state = self.lock();
            state.log(format!("record:{record_id}"));
            Ok(state.find(record_id).cloned())
        }

        async fn set_state(&self, record_id: &str, state: &str) -> JobResult<bool> {
            let mut guard = self.lock();
            let changed = guard.mutate(record_id, |record| {
                record.state = state.to_string();
            });
            guard.log(format!("set_state:{record_id}={state}"));
            Ok(changed)
        }

        async fn close_record(
            &self,
            record_id: &str,
            successor: Option<&str>,
            at: &str,
        ) -> JobResult<bool> {
            let mut state = self.lock();
            let changed = state.mutate(record_id, |record| {
                record.state = states::SUPERSEDED.to_string();
                record.valid_until = Some(at.to_string());
                record.supersedes = successor.map(|value| value.to_string());
            });
            for fact in state
                .fact_rows
                .iter_mut()
                .filter(|fact| fact.record_id == record_id)
            {
                fact.state = states::SUPERSEDED.to_string();
                fact.valid_until = Some(at.to_string());
            }
            state.log(format!("close:{record_id}->{}", successor.unwrap_or("")));
            Ok(changed)
        }

        async fn link(
            &self,
            from_id: &str,
            to_id: &str,
            kind: &str,
            confidence: f64,
        ) -> JobResult<String> {
            let mut state = self.lock();
            let edge_id = format!("edge_{:04}", state.links.len() + 1);
            state.links.push(LinkEdge {
                from: from_id.to_string(),
                to: to_id.to_string(),
                kind: kind.to_string(),
                confidence,
                at: Some(super::now_rfc3339()),
            });
            state.log(format!("link:{from_id}->{to_id}:{kind}"));
            Ok(edge_id)
        }

        async fn links_from(
            &self,
            record_id: &str,
            kind: Option<&str>,
        ) -> JobResult<Vec<LinkEdge>> {
            let state = self.lock();
            Ok(state
                .links
                .iter()
                .filter(|edge| {
                    edge.from == record_id && kind.map(|wanted| edge.kind == wanted).unwrap_or(true)
                })
                .cloned()
                .collect())
        }

        async fn recent_traces(
            &self,
            record_id: &str,
            limit: usize,
        ) -> JobResult<Vec<RecallTrace>> {
            let state = self.lock();
            Ok(state
                .traces
                .iter()
                .filter(|trace| trace.record_id == record_id)
                .take(limit)
                .cloned()
                .collect())
        }

        async fn touch(&self, record_id: &str) -> JobResult<bool> {
            let mut state = self.lock();
            state.log(format!("touch:{record_id}"));
            if state.fail_touch.contains(record_id) {
                return Err(super::storage_error(format!(
                    "mock touch failed for {record_id}"
                )));
            }
            Ok(state.find(record_id).is_some())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cosine_similarity_handles_boundaries_and_degenerate_vectors() {
        assert!((cosine_similarity(&[1.0, 0.0], &[1.0, 0.0]) - 1.0).abs() < 1e-6);
        assert!((cosine_similarity(&[1.0, 0.0], &[-1.0, 0.0]) + 1.0).abs() < 1e-6);
        assert_eq!(cosine_similarity(&[0.0, 0.0], &[1.0, 0.0]), 0.0);
        assert_eq!(cosine_similarity(&[1.0], &[1.0, 2.0]), 0.0);
        assert_eq!(cosine_similarity(&[], &[]), 0.0);
    }

    #[test]
    fn age_and_shift_are_lenient_over_bad_stamps() {
        let now = "2026-01-10T00:00:00+00:00";
        assert!((age_in_days("2026-01-09T00:00:00+00:00", now) - 1.0).abs() < 1e-6);
        assert_eq!(age_in_days("not-a-date", now), 0.0);
        assert_eq!(age_in_days(now, "not-a-date"), 0.0);
        assert_eq!(age_in_days("2026-01-11T00:00:00+00:00", now), 0.0);
        assert_eq!(shift_days("garbage", -1), "garbage");
    }

    #[test]
    fn truncate_chars_respects_char_boundaries() {
        assert_eq!(truncate_chars("hello", 3), "hel");
        assert_eq!(truncate_chars("hello", 10), "hello");
        assert_eq!(truncate_chars("héllo", 2), "hé");
        assert_eq!(newline(), String::from_utf8(vec![10]).unwrap());
    }

    #[test]
    fn validity_window_is_bi_temporal() {
        let t0 = "2026-01-01T00:00:00+00:00";
        let t1 = "2026-02-01T00:00:00+00:00";
        let t2 = "2026-03-01T00:00:00+00:00";
        assert!(is_valid_at(Some(t0), None, t1));
        assert!(is_valid_at(Some(t0), Some(t1), t0));
        assert!(!is_valid_at(Some(t0), Some(t1), t1));
        assert!(!is_valid_at(Some(t0), Some(t1), t2));
        assert!(is_valid_at(None, Some(t1), t0));
    }

    #[test]
    fn selector_builders_compose() {
        let selector = RecordSelector::active("owner-a", "ws-a")
            .with_pillar(SubstratePillar::Experiential)
            .with_about("atlas")
            .with_limit(8);
        assert_eq!(selector.owner, "owner-a");
        assert_eq!(selector.workspace, "ws-a");
        assert_eq!(selector.state.as_deref(), Some("active"));
        assert_eq!(selector.pillar.as_deref(), Some("experiential"));
        assert_eq!(selector.about.as_deref(), Some("atlas"));
        assert_eq!(selector.limit, 8);
    }

    #[tokio::test]
    async fn mock_records_calls_and_applies_the_calibration_gate() {
        let mock = Arc::new(mock::MockSubstrate::new());
        let substrate: Substrate = mock.clone();

        let mut req = job_request("owner-a", "ws-a", "a confident fact");
        req.confidence = Some(0.8);
        let kept = substrate.remember(&req).await.unwrap();

        let mut low = job_request("owner-a", "ws-a", "a shaky fact");
        low.confidence = Some(0.1);
        let gated = substrate.remember(&low).await.unwrap();

        let state = mock.lock();
        assert_eq!(state.state_of(&kept).as_deref(), Some("active"));
        assert_eq!(state.state_of(&gated).as_deref(), Some("uncertain"));
        assert!(state.calls.iter().any(|call| call.starts_with("remember:")));
    }
}
