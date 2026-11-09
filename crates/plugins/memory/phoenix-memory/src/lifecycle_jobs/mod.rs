//! The lifecycle jobs (plan `docs/MEMORY_TYPES_IMPLEMENTATION_PLAN.md` Wave 4 /
//! milestone M4, and `docs/AGENTIC_MEMORY_SURREALDB_PLAN.md` §2.4): the six
//! background mechanisms that make memory improve over time.
//!
//! Every job is a **pure decision function plus a thin effectful runner**. The
//! decision function is unit-testable without any storage; the runner applies the
//! decisions through the substrate and returns a serde-default report. No job
//! owns durable state of its own: the substrate is the only owner of memory rows
//! (the design rule from the memory plan).
//!
//! | Job | Trigger | Decision | Module |
//! |---|---|---|---|
//! | Consolidator | N new experiential rows about the same `about` | cluster repeated observations into one consolidation-pillar belief | [`consolidator`] |
//! | Elaborator | each new record | association candidates via recall; `linked_to` edges (elaborates / supports / contradicts) | [`elaborator`] |
//! | Reflector | cron / on-demand | assemble windowed records + traces into a reflection draft (the caller's model writes the text) | [`reflector`] |
//! | Dreamer | idle window / daily cron | dedupe near-identical records, rebuild stale summaries, trigger the forgetter | [`dreamer`] |
//! | Forgetter | daily cron | Ebbinghaus: forget un-recalled records past their salience-extended half-life | [`forgetter`] |
//! | Reconciler | each write (bulk pre-screen) | identical / same-stream / authoritative-vs-experiential routing | [`reconciler`] |
//!
//! # The substrate surface
//!
//! The jobs are parameterized over [`SubstrateApi`], a thin local trait, so each
//! job is testable against the in-memory [`mock::MockSubstrate`]. The ONE place
//! the real substrate type is named is the [`bridge`] module below (and the
//! re-exports right here): if the substrate's names drift at integration, only
//! that module and the re-exports change — the job logic does not.
//!
//! The trait carries the documented substrate contract **plus a small set of
//! documented extensions** the Wave-4 job specs require (listing records,
//! writing `linked_to` edges, closing records, reading traces, and the
//! type-specific writers for prospective intents and temporal facts). Each is
//! marked in the trait's rustdoc; [`bridge`] maps each one to the substrate.

use std::sync::Arc;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// The substrate contract, imported in ONE place
// ---------------------------------------------------------------------------
//
// These re-exports are the single integration point with
// `storage_backend::memory_substrate`. If a name drifts, fix it here
// and in `bridge` — nowhere else in this crate.

/// The substrate's own reconciliation outcome (its `reconcile` writer's result).
/// Aliased so the reconciler job's [`reconciler::ReconcileOutcome`] stays distinct.
pub use crate::storage_backend::memory_substrate::ReconcileOutcome as SubstrateReconcileOutcome;
/// The hybrid recall types (`docs/AGENTIC_MEMORY_SURREALDB_PLAN.md` §3), as
/// implemented by the substrate's recall path.
pub use crate::storage_backend::recall::{RecallHit, RecallWeights};

// ---------------------------------------------------------------------------
// The job-facing contract (thin, in-memory projection)
// ---------------------------------------------------------------------------
//
// The substrate owns the durable rows; these are the shapes the jobs' PURE
// decision functions and the in-memory test double need. Keeping them local is
// what makes every job unit-testable without a database. `bridge` is the single
// place that translates them to/from `crate::storage_backend::memory_substrate`
// — no job file names the storage types.

/// The five trust streams of the canonical record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubstratePillar {
    /// Uploaded documents and other ground truth.
    Authoritative,
    /// What the agent observed in conversation.
    Experiential,
    /// Background enrichment of an existing record.
    Elaboration,
    /// A synthesized insight.
    Reflection,
    /// A belief distilled from repeated observations.
    Consolidation,
}

impl SubstratePillar {
    /// The schema string the canonical `pillar` column stores.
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

/// The canonical memory categories.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubstrateCategory {
    /// A verbatim experience.
    Episodic,
    /// Who the user/agent is.
    Identity,
    /// A distilled fact.
    Knowledge,
    /// The active task context.
    Context,
    /// An intention with a trigger.
    Instructions,
    /// A stored conflict or below-floor assertion.
    Uncertainty,
    /// An executable skill / playbook.
    Procedural,
    /// A past problem and its resolution.
    Case,
    /// A hierarchical summary node.
    Summary,
}

impl SubstrateCategory {
    /// The schema string the canonical `category` column stores.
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

/// One canonical memory row, in the shape the job decision functions read.
/// All timestamps are RFC3339 strings so the pure logic never parses a DB type.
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

/// One write request, in the shape the job writers build. Optional fields map
/// onto the substrate's defaults at the bridge boundary.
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
    /// A request bound to an owner and workspace.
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

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

/// The result type every job and structure returns. Job failures are storage
/// failures: the substrate owns the rows, so anything that goes wrong writing or
/// reading them surfaces as [`MemoryError::Storage`].
pub type JobResult<T> = Result<T, MemoryError>;

/// Build the storage error a job or structure raises.
pub(crate) fn storage_error(message: impl std::fmt::Display) -> MemoryError {
    MemoryError::Storage(message.to_string())
}

// ---------------------------------------------------------------------------
// Constants shared by the jobs
// ---------------------------------------------------------------------------

/// Record lifecycle states the jobs write.
pub mod states {
    /// The record is live and recallable.
    pub const ACTIVE: &str = "active";
    /// The record was replaced by a newer assertion in its chain.
    pub const SUPERSEDED: &str = "superseded";
    /// The record was dropped by the forgetter (soft delete: the audit trail survives).
    pub const FORGOTTEN: &str = "forgotten";
    /// The record is an explicit conflict or below-floor assertion.
    pub const UNCERTAIN: &str = "uncertain";
    /// The record was folded into a consolidation belief (the consolidator's stamp).
    pub const DERIVED: &str = "derived";
}

/// `linked_to` edge kinds (plan §2.2).
pub mod link_kinds {
    /// The belief was derived from these source observations.
    pub const DERIVES_FROM: &str = "derives_from";
    /// The record elaborates the target (same subject, additive detail).
    pub const ELABORATES: &str = "elaborates";
    /// The record supports the target (strong overlap, same polarity).
    pub const SUPPORTS: &str = "supports";
    /// The record contradicts the target (same subject, opposing polarity).
    pub const CONTRADICTS: &str = "contradicts";
}

/// The consolidator's default cluster size: three observations become one belief.
pub const DEFAULT_MIN_OBSERVATIONS: usize = 3;

/// The elaborator's per-record edge budget (bounded background work).
pub const MAX_EDGES_PER_RECORD: usize = 8;

/// The dreamer's duplicate threshold: cosine similarity at or above this merges
/// two active records into one.
pub const DEDUPE_COSINE_THRESHOLD: f32 = 0.97;

/// Reflections carry LOW trust (plan §2.4: synthesized insights are never
/// ground truth).
pub const REFLECTION_TRUST: f64 = 0.3;

/// The default calibration confidence a job-written belief carries.
pub const JOB_DEFAULT_CONFIDENCE: f64 = 0.6;

/// The calibration floor the substrate's remember gate enforces (mirrored by the
/// test mock so job tests can observe the gate's effect).
pub const CALIBRATION_FLOOR: f64 = 0.35;

/// Upper bound for any single listing scan a job performs.
pub const SCAN_LIMIT: usize = 512;

// ---------------------------------------------------------------------------
// Time helpers
// ---------------------------------------------------------------------------

/// The current instant, RFC3339, in the format the substrate API layer speaks.
pub(crate) fn now_rfc3339() -> String {
    chrono::Utc::now().to_rfc3339()
}

/// Shift an RFC3339 instant by `days` (negative moves into the past). An
/// unparsable input yields the input unchanged: the caller's stale-scan simply
/// sees a very old or very new cutoff, never a panic.
pub(crate) fn shift_days(timestamp: &str, days: i64) -> String {
    match chrono::DateTime::parse_from_rfc3339(timestamp) {
        Ok(parsed) => {
            let shifted = parsed.with_timezone(&chrono::Utc) + chrono::Duration::days(days);
            shifted.to_rfc3339()
        }
        Err(_) => timestamp.to_string(),
    }
}

/// How many days ago an RFC3339 instant was. A malformed or future instant is
/// treated as "no age" (`0.0`) — the same lenient anchor [`crate::decay`] uses.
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

/// Clamp into `[0, 1]`, mapping NaN to `0.0` (a non-finite weight never boosts).
pub(crate) fn clamp01(value: f64) -> f64 {
    if !value.is_finite() {
        return 0.0;
    }
    value.clamp(0.0, 1.0)
}

/// Truncate to at most `max_chars` characters on a char boundary.
pub(crate) fn truncate_chars(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    text.chars().take(max_chars).collect()
}

/// The line feed as a string, built without escape sequences (this
/// environment's file pipeline strips backslash characters, so generated text
/// joins on this helper instead of an escape).
pub(crate) fn newline() -> String {
    (10u8 as char).to_string()
}

/// Cosine similarity between two vectors in `[-1, 1]`. Zero-norm or
/// length-mismatched vectors score `0.0` (never merged, never linked).
pub(crate) fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let mut dot = 0.0_f32;
    let mut norm_a = 0.0_f32;
    let mut norm_b = 0.0_f32;
    for (x, y) in a.iter().zip(b.iter()) {
        dot += x * y;
        norm_a += x * x;
        norm_b += y * y;
    }
    if norm_a <= 0.0 || norm_b <= 0.0 {
        return 0.0;
    }
    (dot / (norm_a.sqrt() * norm_b.sqrt())).clamp(-1.0, 1.0)
}

// ---------------------------------------------------------------------------
// Shared DTOs
// ---------------------------------------------------------------------------

/// A recall request, in the jobs' own shape (plan §3's hybrid query, minus the
/// parts no job needs). The bridge translates this into the substrate's
/// `RecallQuery`; an absent vector degrades to a zero vector so a text-only
/// recall still passes the substrate's dimension check.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecallSpec {
    /// The owner whose records may be returned. Empty means the substrate's
    /// bound owner (the engine-backed substrate is owner-scoped).
    #[serde(default)]
    pub owner: String,
    /// The workspace whose records may be returned. Empty means unfiltered.
    #[serde(default)]
    pub workspace: String,
    /// The project whose records may be returned. `None` means unfiltered.
    #[serde(default)]
    pub project: Option<String>,
    /// The text the BM25 half searches for.
    #[serde(default)]
    pub query_text: String,
    /// The embedding for the HNSW half, when the caller has one.
    #[serde(default)]
    pub query_vector: Option<Vec<f32>>,
    /// How many hits to return.
    #[serde(default = "default_recall_limit")]
    pub limit: usize,
    /// Signal weights; `None` uses the substrate's defaults.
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

/// A listing filter over the owner's records. Every field is an AND; `None` /
/// empty means "no filter on this axis".
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RecordSelector {
    /// The owner. Empty means the substrate's bound owner.
    #[serde(default)]
    pub owner: String,
    /// The workspace. Empty means unfiltered.
    #[serde(default)]
    pub workspace: String,
    /// The project. Empty means unfiltered.
    #[serde(default)]
    pub project: String,
    /// The pillar, as its schema string (`experiential`, `consolidation`, ...).
    #[serde(default)]
    pub pillar: Option<String>,
    /// The category, as its schema string (`knowledge`, `instructions`, ...).
    #[serde(default)]
    pub category: Option<String>,
    /// The lifecycle state. `None` means any state (the bi-temporal reads need
    /// superseded rows too); [`states::ACTIVE`] is the usual value.
    #[serde(default)]
    pub state: Option<String>,
    /// The subject key.
    #[serde(default)]
    pub about: Option<String>,
    /// Maximum rows returned.
    #[serde(default = "default_selector_limit")]
    pub limit: usize,
}

fn default_selector_limit() -> usize {
    64
}

impl RecordSelector {
    /// A selector for the owner's active records in one workspace, any pillar
    /// or category.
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

    /// Set the pillar filter (schema string form).
    pub fn with_pillar(mut self, pillar: SubstratePillar) -> Self {
        self.pillar = Some(pillar.as_str().to_string());
        self
    }

    /// Set the category filter (schema string form).
    pub fn with_category(mut self, category: SubstrateCategory) -> Self {
        self.category = Some(category.as_str().to_string());
        self
    }

    /// Set the subject-key filter.
    pub fn with_about(mut self, about: &str) -> Self {
        self.about = Some(about.to_string());
        self
    }

    /// Set the row limit.
    pub fn with_limit(mut self, limit: usize) -> Self {
        self.limit = limit;
        self
    }
}

/// One `linked_to` edge, as the association jobs write and read it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LinkEdge {
    /// The source record (`from ->linked_to-> to`).
    #[serde(default)]
    pub from: String,
    /// The target record.
    #[serde(default)]
    pub to: String,
    /// The edge kind (`elaborates` | `supports` | `contradicts` | `derives_from`).
    #[serde(default)]
    pub kind: String,
    /// The association's confidence in `[0, 1]`.
    #[serde(default)]
    pub confidence: f64,
    /// When the edge was written (RFC3339), when the substrate stamps it.
    #[serde(default)]
    pub at: Option<String>,
}

/// One recall-trace entry (`session ->recalled-> record`: the trace layer).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RecallTrace {
    /// The record the trace reached.
    #[serde(default)]
    pub record_id: String,
    /// The query the record was recalled for.
    #[serde(default)]
    pub query: String,
    /// The hit's rank in that recall (0 = best).
    #[serde(default)]
    pub rank: u32,
    /// When the recall happened (RFC3339), when available.
    #[serde(default)]
    pub at: Option<String>,
    /// The session the recall belonged to, when available.
    #[serde(default)]
    pub session: Option<String>,
}

/// One blackboard row, as the substrate returns it (the contract's
/// `(key, payload, by)` triple, plus the write instant when stamped).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct BlackboardRow {
    /// The entry key inside its section.
    #[serde(default)]
    pub key: String,
    /// The entry payload.
    #[serde(default)]
    pub payload: serde_json::Value,
    /// The agent that wrote the entry.
    #[serde(default)]
    pub by: String,
    /// When the entry was written (RFC3339), when the substrate stamps it.
    #[serde(default)]
    pub at: Option<String>,
}

/// One temporal-KG fact, as the temporal structure reads it back.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FactRow {
    /// The record carrying the fact.
    #[serde(default)]
    pub record_id: String,
    /// The subject key (`about`).
    #[serde(default)]
    pub about: String,
    /// The predicate (`uses`, `runs_on`, `reports_to`, ...).
    #[serde(default)]
    pub predicate: String,
    /// The object value.
    #[serde(default)]
    pub object: String,
    /// What was said, when (RFC3339).
    #[serde(default)]
    pub asserted_at: Option<String>,
    /// What is true, from (RFC3339).
    #[serde(default)]
    pub valid_from: Option<String>,
    /// What used to be true, until (RFC3339).
    #[serde(default)]
    pub valid_until: Option<String>,
    /// The lifecycle state (`active` | `superseded` | ...).
    #[serde(default)]
    pub state: String,
    /// The assertion's confidence.
    #[serde(default)]
    pub confidence: f64,
}

/// A fact listing filter for [`SubstrateApi::facts`].
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FactSelector {
    /// The owner. Empty means the substrate's bound owner.
    #[serde(default)]
    pub owner: String,
    /// The workspace. Empty means unfiltered.
    #[serde(default)]
    pub workspace: String,
    /// The subject key (`about`).
    #[serde(default)]
    pub about: String,
    /// Maximum rows returned.
    #[serde(default = "default_selector_limit")]
    pub limit: usize,
}

/// Whether a record's validity window covers `at` (bi-temporal as-of test):
/// `valid_from <= at` and (`valid_until` open or `at < valid_until`). An
/// unparsable stamp falls back to RFC3339 string comparison, which is correct
/// for same-format UTC stamps; a record with no `valid_from` counts as valid
/// from the beginning of time.
pub(crate) fn is_valid_at(valid_from: Option<&str>, valid_until: Option<&str>, at: &str) -> bool {
    let from_ok = match valid_from {
        Some(from) => instant_le(from, at),
        None => true,
    };
    let until_ok = match valid_until {
        // Half-open window: valid_until is the instant the fact stopped being
        // true, so the record is valid only while `at < valid_until`.
        Some(until) => !instant_le(until, at),
        None => true,
    };
    from_ok && until_ok
}

/// `a <= b` over RFC3339 instants, falling back to string order.
fn instant_le(a: &str, b: &str) -> bool {
    match (
        chrono::DateTime::parse_from_rfc3339(a),
        chrono::DateTime::parse_from_rfc3339(b),
    ) {
        (Ok(x), Ok(y)) => x.with_timezone(&chrono::Utc) <= y.with_timezone(&chrono::Utc),
        _ => a <= b,
    }
}

// ---------------------------------------------------------------------------
// The SubstrateApi trait
// ---------------------------------------------------------------------------

/// The substrate surface the lifecycle jobs and structural types are written
/// against.
///
/// The first block mirrors the documented substrate contract one-to-one; the
/// second block ("job extensions") is the small read/write surface the Wave-4
/// job specs require on top of it (edge writes, listing, record closing, trace
/// reads, and the type-specific writers for prospective intents and temporal
/// facts). [`bridge::EngineSubstrate`] maps both blocks onto the engine-backed
/// substrate and is the only place that names it.
#[async_trait]
pub trait SubstrateApi: Send + Sync {
    // -- the documented substrate contract --------------------------------

    /// Write one assertion. The substrate enforces the calibration gate
    /// (below-floor confidence lands as uncertainty, never as a belief) and
    /// returns the new record's id.
    async fn remember(&self, req: &RememberRequest) -> JobResult<String>;

    /// Reconcile a new assertion against an existing same-subject record:
    /// uncertainty (both sides stand, linked) or superseded (same stream, new
    /// replaces old). Below-floor assertions are gated by the substrate.
    async fn reconcile(
        &self,
        req: &RememberRequest,
        existing_id: &str,
    ) -> JobResult<SubstrateReconcileOutcome>;

    /// The explicit tri-temporal chain writer: write `req` as the successor of
    /// `old_id`, closing the old record. Returns the new record's id.
    async fn supersede(&self, old_id: &str, req: &RememberRequest) -> JobResult<String>;

    /// Record one distinct-agent corroboration of a record (separate provenance).
    async fn corroborate(&self, record_id: &str, by_agent: &str) -> JobResult<()>;

    /// How many distinct agents corroborated the record.
    async fn corroboration_count(&self, record_id: &str) -> JobResult<u32>;

    /// Flip the record's pillar to `authoritative` when distinct corroboration
    /// crosses `threshold`. Returns whether it promoted.
    async fn promote_if_corroborated(&self, record_id: &str, threshold: u32) -> JobResult<bool>;

    /// Write one recall-trace edge (the metamemory signal).
    async fn trace_recall(
        &self,
        record_id: &str,
        session: &str,
        query: &str,
        rank: u32,
    ) -> JobResult<()>;

    /// How many recall traces reached the record inside the window (days).
    async fn reinforcement(&self, record_id: &str, window_days: u32) -> JobResult<u32>;

    /// Soft-delete: `state = 'forgotten'`, never a row delete. Returns whether
    /// the record was forgotten now.
    async fn forget(&self, record_id: &str) -> JobResult<bool>;

    /// The decay candidates: active records older than `older_than` (RFC3339)
    /// whose reinforcement is below `min_reinforcement`.
    async fn stale(
        &self,
        owner: &str,
        older_than: &str,
        min_reinforcement: u32,
        limit: usize,
    ) -> JobResult<Vec<MemoryRecord>>;

    /// The hybrid recall (vector + BM25 + graph in one query).
    async fn recall(&self, spec: &RecallSpec) -> JobResult<Vec<RecallHit>>;

    /// The intentions whose trigger has fired (plan W2.1's prospective surface).
    async fn due_intentions(&self, owner: &str, now: &str) -> JobResult<Vec<MemoryRecord>>;

    /// Mark an intention done (fires exactly once).
    async fn mark_intention_done(&self, record_id: &str) -> JobResult<()>;

    /// Update a procedural record's success/fail counters.
    async fn record_procedure_outcome(&self, record_id: &str, success: bool) -> JobResult<()>;

    /// Write one hierarchical summary (plan W3.4); `level` is
    /// `turn-set` / `session` / `week` / `project`, `covers` the range it
    /// summarizes.
    async fn write_summary(
        &self,
        owner: &str,
        workspace: &str,
        level: &str,
        covers: &str,
        content: &str,
        embedding: Option<Vec<f32>>,
    ) -> JobResult<String>;

    /// Post one blackboard entry (plan W3.6).
    async fn blackboard_post(
        &self,
        owner: &str,
        workspace: &str,
        section: &str,
        key: &str,
        payload: serde_json::Value,
        by: &str,
    ) -> JobResult<String>;

    /// Read a blackboard section, oldest entry first.
    async fn blackboard_read(
        &self,
        owner: &str,
        workspace: &str,
        section: &str,
    ) -> JobResult<Vec<BlackboardRow>>;

    // -- documented job extensions (see the trait's module docs) -----------

    /// Write a prospective intention with its trigger condition stored
    /// alongside it (plan W2.1's `trigger_when` JSON). The bridge maps the
    /// trigger onto the substrate's trigger field; the substrate's
    /// [`SubstrateApi::due_intentions`] evaluates it.
    async fn remember_prospective(
        &self,
        req: &RememberRequest,
        trigger_when: &serde_json::Value,
    ) -> JobResult<String>;

    /// Write one temporal-KG fact (plan W3.2) with its predicate and object
    /// stored structurally alongside the record.
    async fn remember_fact(
        &self,
        req: &RememberRequest,
        predicate: &str,
        object: &str,
    ) -> JobResult<String>;

    /// List the owner's facts for one subject key, oldest assertion first.
    async fn facts(&self, selector: &FactSelector) -> JobResult<Vec<FactRow>>;

    /// List records matching the selector (the jobs' one generic listing).
    async fn active_records(&self, selector: &RecordSelector) -> JobResult<Vec<MemoryRecord>>;

    /// Fetch one record by id, if it exists in the substrate's scope.
    async fn record(&self, record_id: &str) -> JobResult<Option<MemoryRecord>>;

    /// Stamp a record's lifecycle state (the consolidator's `derived` mark).
    /// Returns whether a row was updated.
    async fn set_state(&self, record_id: &str, state: &str) -> JobResult<bool>;

    /// Close a record tri-temporally: `state = 'superseded'`,
    /// `valid_until = at`, and `supersedes = successor` when one is given.
    /// This is retire-without-replacement; [`SubstrateApi::supersede`] is the
    /// chain writer that also creates the replacement. Returns whether a row
    /// was updated.
    async fn close_record(
        &self,
        record_id: &str,
        successor: Option<&str>,
        at: &str,
    ) -> JobResult<bool>;

    /// Write one `linked_to` edge; returns the edge id.
    async fn link(
        &self,
        from_id: &str,
        to_id: &str,
        kind: &str,
        confidence: f64,
    ) -> JobResult<String>;

    /// The edges leaving one record, optionally filtered by kind.
    async fn links_from(&self, record_id: &str, kind: Option<&str>) -> JobResult<Vec<LinkEdge>>;

    /// A record's recent recall traces, newest first (the reflector's inputs).
    async fn recent_traces(&self, record_id: &str, limit: usize) -> JobResult<Vec<RecallTrace>>;

    /// Refresh a record's decay anchor (the forgetter's "keep + refresh").
    /// Returns whether a row was updated.
    async fn touch(&self, record_id: &str) -> JobResult<bool>;
}

/// The shared handle the jobs take: any substrate implementation behind an arc.
pub type Substrate = Arc<dyn SubstrateApi>;

// ---------------------------------------------------------------------------
// Request-building helpers
// ---------------------------------------------------------------------------

/// Start a job-authored write request: the workspace doubles as the read
/// partition (`scope`) for job-written records so the substrate's scope-keyed
/// listings find them.
pub(crate) fn job_request(owner: &str, workspace: &str, content: &str) -> RememberRequest {
    let mut req = RememberRequest::new(owner, workspace, content);
    req.workspace = Some(workspace.to_string());
    req
}

// ---------------------------------------------------------------------------
// The engine-backed adapter — the ONE reconciliation point
// ---------------------------------------------------------------------------
//
// Maps `SubstrateApi` onto `crate::storage_backend::memory_substrate`'s
// `MemorySubstrate`. Contract methods call their documented counterpart 1:1.
// The extension methods call the substrate's same-named capability; where the
// substrate instance is owner-scoped, the jobs' explicit owner/workspace
// arguments ride the trait for testability and are forwarded as soon as the
// substrate's signatures grow tenancy parameters (marked per method below).

/// Bridge module documenting each mapping (kept separate so the diff surface
/// stays obvious at integration).
pub mod bridge {
    //! The ONE integration point with the durable substrate.
    //!
    //! The jobs speak the local, testable contract above; the storage crate owns
    //! the rows. Everything below is translation: request shapes, record shapes,
    //! owner scoping, and the handful of extension operations the Wave-4 jobs
    //! need. No other module may name `phoenix_storage_surrealdb` types.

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

    /// The engine-backed substrate adapter, bound to one owner partition.
    pub struct EngineSubstrate {
        inner: MemorySubstrate,
        owner: String,
    }

    impl EngineSubstrate {
        /// Wrap the engine-backed substrate for one owner.
        pub fn new(inner: MemorySubstrate, owner: impl Into<String>) -> Self {
            Self {
                inner,
                owner: owner.into(),
            }
        }

        /// The owner a trait call applies to: an explicit owner wins, otherwise
        /// the bound partition. Jobs pass one explicitly when they have it.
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

        /// Translate a job write request into the substrate's own request. The
        /// substrate's defaults are applied here so the calibration gate sees
        /// exactly what the job intended.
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

        /// Translate a durable row into the job-facing record projection.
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
        // -- the documented substrate contract --------------------------------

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

        // -- the documented job extensions ------------------------------------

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
                .list_records(
                    &owner,
                    &selector.workspace,
                    "",
                    None,
                    Some(SubstrateCategory::Knowledge.as_str()),
                    None,
                    Some(&selector.about),
                    selector.limit,
                )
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
                .list_records(
                    &owner,
                    &selector.workspace,
                    &selector.project,
                    selector.pillar.as_deref(),
                    selector.category.as_deref(),
                    selector.state.as_deref(),
                    selector.about.as_deref(),
                    selector.limit,
                )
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

// ---------------------------------------------------------------------------
// Test mock
// ---------------------------------------------------------------------------

/// Test-only mock implementing [`SubstrateApi`] with a recorded call log, so
/// every job's and structure's `#[cfg(test)]` module can exercise its decision
/// logic end to end without storage.
#[cfg(test)]
pub(crate) mod mock {
    use std::collections::HashMap;
    use std::sync::{Mutex, MutexGuard, PoisonError};

    use async_trait::async_trait;

    use super::{
        states, BlackboardRow, FactRow, FactSelector, JobResult, LinkEdge, MemoryRecord,
        RecallSpec, RecallTrace, RecordSelector, RememberRequest, SubstrateApi, SubstrateCategory,
        SubstratePillar, SubstrateReconcileOutcome, CALIBRATION_FLOOR,
    };

    /// All mutable mock state, behind one mutex. The fields are public: tests
    /// seed canned rows and assert on the call log through
    /// [`MockSubstrate::lock`].
    #[derive(Default)]
    pub struct MockState {
        /// The record store.
        pub records: Vec<MemoryRecord>,
        /// Every call, in order, as `method:arg` strings.
        pub calls: Vec<String>,
        /// Canned recall results.
        pub recall_hits: Vec<crate::storage_backend::recall::RecallHit>,
        /// Canned reconcile outcome (defaults to same-stream supersession).
        pub reconcile_result: Option<SubstrateReconcileOutcome>,
        /// Distinct-agent corroboration counters.
        pub corroboration_counts: HashMap<String, u32>,
        /// Reinforcement counters (fall back to counting traces).
        pub reinforcement_counts: HashMap<String, u32>,
        /// Canned due-intention rows.
        pub due_rows: Vec<MemoryRecord>,
        /// Canned decay-candidate rows.
        pub stale_rows: Vec<MemoryRecord>,
        /// Written edges.
        pub links: Vec<LinkEdge>,
        /// Blackboard rows per section.
        pub blackboard: HashMap<String, Vec<BlackboardRow>>,
        /// Recall traces.
        pub traces: Vec<RecallTrace>,
        /// Temporal-KG fact rows.
        pub fact_rows: Vec<FactRow>,
        /// Stored prospective triggers, keyed by record id.
        pub triggers: HashMap<String, serde_json::Value>,
        next_id: usize,
    }

    impl MockState {
        /// The next synthetic record id.
        fn next_id(&mut self) -> String {
            self.next_id += 1;
            format!("rec_{:04}", self.next_id)
        }

        /// Log one call.
        fn log(&mut self, entry: impl Into<String>) {
            self.calls.push(entry.into());
        }

        /// Insert a contract-shaped record and return its clone.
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

        /// Look one record up by id.
        pub fn find(&self, record_id: &str) -> Option<&MemoryRecord> {
            self.records.iter().find(|record| record.id == record_id)
        }

        /// The record's state, or `None` when it does not exist.
        pub fn state_of(&self, record_id: &str) -> Option<String> {
            self.find(record_id).map(|record| record.state.clone())
        }

        /// Mutate the record with `id` in place; returns whether it existed.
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

        /// Write a record from a request, applying the calibration gate the way
        /// the substrate does (below-floor confidence becomes uncertainty).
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

    /// The in-memory substrate double: real-enough write behavior (ids,
    /// supersession, the calibration gate), canned reads, and a `calls` log.
    #[derive(Default)]
    pub struct MockSubstrate {
        state: Mutex<MockState>,
    }

    impl MockSubstrate {
        /// An empty mock.
        pub fn new() -> Self {
            Self::default()
        }

        /// Lock the mock state: seed canned rows, inspect records, assert on
        /// [`MockState::calls`].
        pub fn lock(&self) -> MutexGuard<'_, MockState> {
            self.state.lock().unwrap_or_else(PoisonError::into_inner)
        }
    }

    #[async_trait]
    impl SubstrateApi for MockSubstrate {
        // -- contract ------------------------------------------------------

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
            // Default: same-stream supersession, mirroring the substrate.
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

        // -- extensions ----------------------------------------------------

        async fn remember_prospective(
            &self,
            req: &RememberRequest,
            trigger_when: &serde_json::Value,
        ) -> JobResult<String> {
            let mut state = self.lock();
            let id = state.write_from_request(req, "remember_prospective");
            state.triggers.insert(id.clone(), trigger_when.clone());
            // The record projection carries its own trigger (plan W2.1's
            // `trigger_when` field).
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
            // The fact projection mirrors the record: closing the record must
            // close its fact row too, or `facts` keeps reporting it as open.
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
            let exists = state.find(record_id).is_some();
            state.log(format!("touch:{record_id}"));
            Ok(exists)
        }
    }
}

// ---------------------------------------------------------------------------
// Shared mock re-export + internal tests
// ---------------------------------------------------------------------------

#[cfg(test)]
pub(crate) use mock::MockSubstrate;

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
        // Future stamps have no age.
        assert_eq!(age_in_days("2026-01-11T00:00:00+00:00", now), 0.0);
        // Unparsable input to shift_days comes back unchanged.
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
        // Open fact valid from t0: still true later.
        assert!(is_valid_at(Some(t0), None, t1));
        // Closed window from t0 until t1: true at t0, false at t1 and t2.
        assert!(is_valid_at(Some(t0), Some(t1), t0));
        assert!(!is_valid_at(Some(t0), Some(t1), t1));
        assert!(!is_valid_at(Some(t0), Some(t1), t2));
        // No valid_from: valid from the beginning of time.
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
