//! The canonical agent-memory substrate: one graph, two streams, tri-temporal
//! (`docs/AGENTIC_MEMORY_SURREALDB_PLAN.md` §2-§3, milestone M1).
//!
//! The substrate is the **one canonical record owner** the memory plan demands:
//! every memory lands in the EXISTING `memory_item` table — extended in place by
//! [`crate::schema::SUBSTRATE_SCHEMA`] with the pillar/category/tri-temporal
//! model — never in a parallel table. Plugins become read/write *strategies* over
//! [`MemorySubstrate`]; nothing else in the workspace writes the substrate
//! columns (plan §5's arch rule).
//!
//! # The record model (plan §2.1, adapted)
//!
//! | Field | Meaning |
//! |---|---|
//! | `pillar` | the trust stream: `authoritative \| experiential \| elaboration \| reflection \| consolidation` |
//! | `category` | `episodic \| identity \| knowledge \| context \| instructions \| uncertainty \| procedural \| case \| summary` |
//! | `confidence` / `trust` / `salience` | the calibration, stream-trust and relevance weights |
//! | `asserted_at` | what was said, when |
//! | `valid_from` / `valid_until` | what is true now / what used to be true |
//! | `supersedes` | the forward tri-temporal chain (new -> replaced) |
//! | `about` | the optional subject key reconciliation matches on |
//! | `trigger_when` / `steps` | the prospective trigger / procedural steps |
//! | `level` / `covers` | hierarchical summary nodes |
//! | `state` | `active \| uncertain \| superseded \| forgotten \| ...` (lifecycle) |
//!
//! The graph-native parts of the model are relations, not columns:
//! `session -> recalled -> memory_item` is **the trace layer** (plan §2.2 —
//! retrievals are countable edges, the metamemory signal),
//! `memory_item -> uncertain_about -> memory_item` links an **uncertainty
//! record** to each of the conflicting assertions it preserves (plan §2.3),
//! `memory_item -> linked_to -> memory_item` carries the associations the
//! recall walks as its graph signal, and `memory_item -> corroborated_by ->
//! memory_item` carries the per-agent corroboration provenance.
//!
//! # The three missing trust pillars, as writers
//!
//! * **Calibration gate** — [`MemorySubstrate::remember`] routes any assertion
//!   below the calibration floor ([`CALIBRATION_FLOOR`], `0.35`) into
//!   `category = 'uncertainty'`, `state = 'uncertain'` instead of recording a
//!   belief. Nothing below the floor ever replaces an existing record through
//!   any writer here, and every write is a fresh record id, so `remember`
//!   never overwrites.
//! * **Reconciliation** — [`MemorySubstrate::reconcile`] never blends silently.
//!   When the existing record is `authoritative` and the new assertion is
//!   `experiential`, BOTH stand and a separate uncertainty record links them
//!   through `uncertain_about` edges; when both sides belong to the same trust
//!   stream, the new record supersedes the old one and the old record is closed
//!   tri-temporally (`valid_until = now`, `state = 'superseded'`).
//! * **Collective corroboration** — [`MemorySubstrate::corroborate`] writes a
//!   SEPARATE provenance record per corroborating agent (never a merge, never a
//!   confidence average) linked by a `corroborated_by` edge;
//!   [`MemorySubstrate::promote_if_corroborated`] flips a record's pillar to
//!   `authoritative` only when DISTINCT-agent corroboration crosses a policy
//!   threshold.
//!
//! # Retrieval — the one-query recall (plan §3)
//!
//! [`MemorySubstrate::recall_hybrid`] is the plan's single recall: semantic
//! (HNSW KNN) + lexical (BM25) + graph (`linked_to` + `memory_rel` edges) +
//! reinforcement (the trace layer) + trust/confidence, scoped by
//! owner/workspace/project, `state = 'active'`, `valid_until`-checked, with
//! uncertainty excluded unless the caller asks for it.
//!
//! ## v4 cosine semantics (the re-signed open item from plan §3)
//!
//! On SurrealDB 4, `vector::similarity::cosine(a, b)` returns a **similarity**:
//! `1` for identical vectors, `-1` for opposite ones. This is the OPPOSITE sign
//! convention of the cosine *distance* (`1 - similarity`) that the U2 hybrid
//! recall in [`crate::recall`] consumes through `vector::distance::knn()` — the
//! re-sign the plan flags as an open item. This module consumes the similarity
//! DIRECTLY (no re-signing): the statement projects
//! `vector::similarity::cosine(embedding, $qv) AS similarity`, and the blend
//! clamps it into `[0, 1]` (the clamp floors the negative similarities two
//! anti-aligned embeddings produce; "semantically opposed" and "unrelated" both
//! score `0`). The `vector::distance::knn()` projection is kept as a fallback
//! and stays equivalent, because the engine's cosine distance is exactly
//! `1 - vector::similarity::cosine`.
//!
//! # Forgetting (the M4 primitives)
//!
//! [`MemorySubstrate::forget`] soft-deletes (`state = 'forgotten'` — a record is
//! never removed, so the audit trail survives); the recall excludes forgotten
//! records through its `state` filter, and [`MemorySubstrate::stale`] lists the
//! unreinforced candidates the decay job would forget next.
//!
//! # A note on the timestamps
//!
//! The API layer speaks RFC3339 strings (the plan sketch's `option<string>`); the
//! table stores the tri-temporal stamps in the engine's native `datetime` type —
//! like the pre-existing `valid_from`/`valid_to` on `memory_item` — so
//! `valid_until > time::now()` compares datetimes natively instead of relying on
//! string ordering. RFC3339 strings are parsed at this boundary and rejected
//! early when malformed.
//!
//! # A note on permissions
//!
//! The plan's `PERMISSIONS ... WHERE owner_id = $auth.owner` fence is WRITTEN
//! into [`crate::schema::SUBSTRATE_SCHEMA`] as a documented, commented-out block:
//! `$auth` binding is verified server-mode only (plan §7's open item), and the
//! embedded SurrealKV datastore Phoenix opens by default has no authenticated
//! user context. Until that audit lands, every query here fences the owner
//! partition explicitly with an `owner_id = $owner` predicate, and every method
//! takes `owner` as its first argument.

use std::collections::HashMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use surrealdb::types::{Datetime, Duration, Object, RecordId, SurrealValue, Value};

use crate::engine::{optional, value, SurrealEngine};
use crate::error::{SurrealError, SurrealResult};
use crate::schema::{
    EMBEDDING_DIMENSION, MEMORY_BLACKBOARD_TABLE, MEMORY_PARAMETRIC_REGISTRY_TABLE,
    MEMORY_RECALLED_EDGE_TABLE, MEMORY_TABLE, SESSION_TABLE, SUBSTRATE_SCHEMA,
};

// ---------------------------------------------------------------------------
// Policy constants
// ---------------------------------------------------------------------------

/// The calibration floor. An assertion whose `confidence` is below it is written
/// as `category = 'uncertainty'`, `state = 'uncertain'` instead of as a belief —
/// plan §2.3's write-floor refusal, the pillar Phoenix lacked entirely.
pub const CALIBRATION_FLOOR: f64 = 0.35;

/// The default calibration confidence of a substrate assertion (plan §2.1's
/// `confidence DEFAULT 0.6`).
pub const DEFAULT_CONFIDENCE: f64 = 0.6;

/// The default stream-trust weight of a substrate record (plan §2.1's
/// `trust DEFAULT 0.5`).
pub const DEFAULT_TRUST: f64 = 0.5;

/// The default salience of a substrate record.
pub const DEFAULT_SALIENCE: f64 = 0.5;

/// The default reinforcement window, as a SurrealQL duration string (plan §3's
/// metamemory signal: a record recalled in the last 30 days is "reinforced").
pub const DEFAULT_REINFORCEMENT_WINDOW: &str = "30d";

/// The trust streams a record can belong to (SurrealDB Agent Memory's five
/// pillars). Mirrors the `pillar` ASSERT in
/// [`crate::schema::SUBSTRATE_SCHEMA`]'s sibling block; validated in Rust so
/// callers get a precise error instead of a database assertion failure.
pub const PILLARS: &[&str] = &[
    "authoritative",
    "experiential",
    "elaboration",
    "reflection",
    "consolidation",
];

/// The canonical memory categories (plan §2.1 plus the substrate's `procedural`,
/// `case` and `summary`). Mirrors the `category` ASSERT in the schema.
pub const CATEGORIES: &[&str] = &[
    "episodic",
    "identity",
    "knowledge",
    "context",
    "instructions",
    "uncertainty",
    "procedural",
    "case",
    "summary",
];

/// The `linked_to` association kinds (plan §2.2).
pub const ASSOCIATION_KINDS: &[&str] = &["elaborates", "contradicts", "supports", "derives_from"];

/// The `kind` stamp every corroboration provenance record carries. The hybrid
/// recall excludes these rows by default: they are support evidence for an
/// assertion, not assertions to surface.
pub const CORROBORATION_KIND: &str = "corroboration";

/// The `source_kind` stamp of the uncertainty record reconciliation writes.
pub const RECONCILIATION_SOURCE: &str = "reconciliation";

/// The `source_kind` stamp of a corroboration provenance record.
pub const CORROBORATION_SOURCE: &str = "corroboration";

/// The `swarm_id` partition the substrate's blackboard posts land in, so they
/// share the existing `memory_blackboard` table with the swarm posts without
/// colliding with any swarm's id.
pub const BLACKBOARD_PARTITION: &str = "substrate";

/// The KNN shape of the substrate recall's vector half: candidate count and
/// search breadth, as literals (the engine requires the `<|K,EF|>` operands to
/// be literals). Same budget as [`crate::recall`], so both recalls traverse
/// their HNSW indexes with the same shape.
const KNN_CANDIDATES: usize = 128;
const KNN_EF: usize = 256;

/// How many graph neighbours count as "fully connected" for the graph term of
/// the blend (one hub record must not dominate a recall through degree alone).
const GRAPH_SCORE_SATURATION: usize = 3;

/// How many recent recall traces the reinforcement scan reads at most, and how
/// many candidates the stale/decay listings return at most.
const SCAN_LIMIT: i64 = 1024;

// ---------------------------------------------------------------------------
// The record
// ---------------------------------------------------------------------------

/// One canonical substrate record, as the read helpers return it.
///
/// Every field is serde-defaulted: rows written before the substrate block was
/// added carry `NONE` in the substrate columns, and the read path treats that
/// as "unclassified" rather than as a decode miss.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MemoryRecord {
    /// Phoenix's own identifier for the record (the key of
    /// `memory_item:<id>`).
    #[serde(default)]
    pub id: String,
    /// Fine-grained taxonomy discriminator, independent of the retrieval category.
    #[serde(default)]
    pub memory_type: String,
    /// The owner the record belongs to.
    #[serde(default)]
    pub owner: String,
    /// The workspace tenancy stamp; `None` keeps the record unfiltered.
    #[serde(default)]
    pub workspace: Option<String>,
    #[serde(default)]
    pub scope: String,
    #[serde(default)]
    pub key: Option<String>,
    /// The project tenancy stamp; `None` keeps the record unfiltered.
    #[serde(default)]
    pub project: Option<String>,
    /// The fact or experience, verbatim.
    #[serde(default)]
    pub content: String,
    /// A short form of the content, when one was written.
    #[serde(default)]
    pub summary: Option<String>,
    /// The trust stream (`authoritative | experiential | elaboration |
    /// reflection | consolidation`).
    #[serde(default = "default_pillar")]
    pub pillar: String,
    /// The canonical category (`episodic | identity | knowledge | context |
    /// instructions | uncertainty | procedural | case | summary`).
    #[serde(default = "default_category")]
    pub category: String,
    /// The subject key reconciliation matches on, when the record carries one.
    #[serde(default)]
    pub about: Option<String>,
    /// The calibration confidence in `[0, 1]`.
    #[serde(default = "default_confidence")]
    pub confidence: f64,
    /// The stream trust weight in `[0, 1]`.
    #[serde(default = "default_trust")]
    pub trust: f64,
    /// The relevance weight in `[0, 1]`.
    #[serde(default = "default_salience")]
    pub salience: f64,
    /// Where the record came from.
    #[serde(default)]
    pub source_kind: Option<String>,
    /// The specific thing it came from.
    #[serde(default)]
    pub source_ref: Option<String>,
    #[serde(default)]
    pub provenance: Vec<serde_json::Value>,
    /// The verbatim episodic span.
    #[serde(default)]
    pub source_span: Option<String>,
    /// Free-form tags stamped by the job writers.
    #[serde(default)]
    pub tags: Vec<String>,
    /// The temporal-KG predicate, when the record carries a graph fact.
    #[serde(default)]
    pub predicate: Option<String>,
    /// The temporal-KG object, when the record carries a graph fact.
    #[serde(default)]
    pub object: Option<String>,
    /// What was said, when (RFC3339).
    #[serde(default)]
    pub asserted_at: Option<String>,
    /// What is true now, from (RFC3339).
    #[serde(default)]
    pub valid_from: Option<String>,
    /// What used to be true, until (RFC3339); `None` means still true.
    #[serde(default)]
    pub valid_until: Option<String>,
    /// When the record expires (RFC3339).
    ///
    /// This is the retention expiry, and it is a different thing from
    /// `valid_until`: a fact can stop being true while the record that holds it
    /// lives on, and a record can expire while the fact it holds is still true.
    /// The substrate stores both, so a reader that wants the expiry must be able
    /// to ask for it — dropping it here made every retained record look like it
    /// had no expiry at all.
    #[serde(default)]
    pub expires_at: Option<String>,
    /// The record this one replaced (its Phoenix record id), when the
    /// tri-temporal chain is set.
    #[serde(default)]
    pub supersedes: Option<String>,
    /// The lifecycle state (`active | uncertain | superseded | forgotten | ...`).
    #[serde(default = "default_state")]
    pub state: String,
    /// The prospective trigger object, when the record is an intention.
    #[serde(default)]
    pub trigger_when: Option<serde_json::Value>,
    /// The procedural steps, when the record carries any.
    #[serde(default)]
    pub steps: Option<Vec<serde_json::Value>>,
    /// How many times the procedure succeeded.
    #[serde(default)]
    pub success_count: i64,
    /// How many times the procedure failed.
    #[serde(default)]
    pub fail_count: i64,
    /// The hierarchical summary level, when the record is a summary node.
    #[serde(default)]
    pub level: Option<i64>,
    /// The time range a summary node covers.
    #[serde(default)]
    pub covers: Option<String>,
    /// An optional typed spatial payload (point / region / path) with frame and
    /// units (roadmap §4.4). Validated in Rust before it is written.
    #[serde(default)]
    pub spatial: Option<SpatialPayload>,
    /// The record's own embedding (the substrate's HNSW column).
    #[serde(default)]
    pub embedding: Option<Vec<f32>>,
    /// When the record was created (RFC3339).
    #[serde(default)]
    pub created_at: Option<String>,
}

fn default_pillar() -> String {
    "experiential".to_string()
}

fn default_category() -> String {
    "knowledge".to_string()
}

fn default_confidence() -> f64 {
    DEFAULT_CONFIDENCE
}

fn default_trust() -> f64 {
    DEFAULT_TRUST
}

fn default_salience() -> f64 {
    DEFAULT_SALIENCE
}

fn default_state() -> String {
    "active".to_string()
}

impl Default for MemoryRecord {
    fn default() -> Self {
        Self {
            id: String::new(),
            memory_type: String::new(),
            owner: String::new(),
            workspace: None,
            scope: "global".to_string(),
            key: None,
            project: None,
            content: String::new(),
            summary: None,
            pillar: default_pillar(),
            category: default_category(),
            about: None,
            confidence: default_confidence(),
            trust: default_trust(),
            salience: default_salience(),
            source_kind: None,
            source_ref: None,
            provenance: Vec::new(),
            state: default_state(),
            created_at: None,
            source_span: None,
            tags: Vec::new(),
            predicate: None,
            object: None,
            asserted_at: None,
            valid_from: None,
            valid_until: None,
            expires_at: None,
            supersedes: None,
            trigger_when: None,
            steps: None,
            success_count: 0,
            fail_count: 0,
            level: None,
            covers: None,
            spatial: None,
            embedding: None,
        }
    }
}

// ---------------------------------------------------------------------------
// Requests and outcomes
// ---------------------------------------------------------------------------

/// One substrate assertion to remember.
///
/// Everything except `owner` and `content` is optional and falls back to the
/// plan's defaults (`pillar` experiential, `category` knowledge, `confidence`
/// 0.6, `trust` 0.5, `salience` 0.5, validity starting now). Every field is
/// serde-defaulted, so the request deserializes from a partial JSON object.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RememberRequest {
    /// The fact or experience, verbatim. Required (non-blank).
    #[serde(default)]
    pub content: String,
    /// Legacy Phoenix scope, independent of workspace tenancy.
    #[serde(default)]
    pub scope: Option<String>,
    /// Optional fine-grained type from Phoenix's memory taxonomy. Older callers
    /// omit it and retain category-derived behavior.
    #[serde(default)]
    pub memory_type: Option<String>,
    /// The trust stream. Defaults to `experiential`.
    #[serde(default = "default_pillar")]
    pub pillar: String,
    /// The canonical category. Defaults to `knowledge`.
    #[serde(default = "default_category")]
    pub category: String,
    /// The optional subject key reconciliation matches on ("same subject,
    /// different content").
    #[serde(default)]
    pub about: Option<String>,
    /// Where the record came from (the `source_kind` stamp).
    #[serde(default)]
    pub source_kind: Option<String>,
    /// The specific thing it came from (the `source_ref` pointer).
    #[serde(default)]
    pub source_ref: Option<String>,
    /// The verbatim episodic span (plan §2.1's `source_span`).
    #[serde(default)]
    pub source_span: Option<String>,
    /// A short summary of the record (the house `summary` column).
    #[serde(default)]
    pub summary: Option<String>,
    /// Free-form tags (the house `tags` column), used by the job writers to
    /// classify their outputs without a second table.
    #[serde(default)]
    pub tags: Vec<String>,
    /// The temporal-KG predicate (plan W3.2: `entity --predicate--> object`).
    #[serde(default)]
    pub predicate: Option<String>,
    /// The temporal-KG object (plan W3.2).
    #[serde(default)]
    pub object: Option<String>,
    /// Tri-temporal: when the assertion was made (defaults to write time).
    #[serde(default)]
    pub asserted_at: Option<String>,
    /// Tri-temporal: when the assertion became true (defaults to write time).
    #[serde(default)]
    pub valid_from: Option<String>,
    /// Tri-temporal: when the assertion stopped being true (open-ended when
    /// absent).
    #[serde(default)]
    pub valid_until: Option<String>,
    /// The calibration confidence in `[0, 1]`. Defaults to
    /// [`DEFAULT_CONFIDENCE`]; below [`CALIBRATION_FLOOR`] the gate fires.
    #[serde(default = "default_confidence")]
    pub confidence: f64,
    /// The stream trust weight in `[0, 1]`. Defaults to [`DEFAULT_TRUST`].
    #[serde(default = "default_trust")]
    pub trust: f64,
    /// The relevance weight in `[0, 1]`. Defaults to [`DEFAULT_SALIENCE`].
    #[serde(default = "default_salience")]
    pub salience: f64,
    /// The record's own embedding. When `None`, the crate's deterministic local
    /// embedder derives one, so a remembered record is immediately recallable.
    /// When `Some`, it must carry exactly [`EMBEDDING_DIMENSION`] finite values.
    #[serde(default)]
    pub embedding: Option<Vec<f32>>,
    /// The prospective trigger object (for `category = 'instructions'`). An
    /// object field named `at` holding an RFC3339 string is stored as a native
    /// datetime, so [`MemorySubstrate::due_intentions`] can compare it against
    /// `time::now()` inside the database.
    #[serde(default)]
    pub trigger_when: Option<serde_json::Value>,
    /// The procedural steps (for `category = 'procedural'`).
    #[serde(default)]
    pub steps: Option<Vec<serde_json::Value>>,
    /// The hierarchical summary level (for `category = 'summary'`).
    #[serde(default)]
    pub level: Option<i64>,
    /// The time range a summary node covers.
    #[serde(default)]
    pub covers: Option<String>,
    /// An optional typed spatial payload carried by the record (roadmap §4.4).
    #[serde(default)]
    pub spatial: Option<SpatialPayload>,
    /// The workspace tenancy stamp. Unset keeps the record unfiltered.
    #[serde(default)]
    pub workspace: Option<String>,
    /// The project tenancy stamp. Unset keeps the record unfiltered.
    #[serde(default)]
    pub project: Option<String>,
    /// The owner the record belongs to. Always applied.
    #[serde(default)]
    pub owner: String,
}

impl Default for RememberRequest {
    fn default() -> Self {
        Self {
            content: String::new(),
            scope: None,
            memory_type: None,
            pillar: default_pillar(),
            category: default_category(),
            about: None,
            source_kind: None,
            source_ref: None,
            source_span: None,
            summary: None,
            tags: Vec::new(),
            predicate: None,
            object: None,
            asserted_at: None,
            valid_from: None,
            valid_until: None,
            confidence: default_confidence(),
            trust: default_trust(),
            salience: default_salience(),
            embedding: None,
            trigger_when: None,
            steps: None,
            level: None,
            covers: None,
            spatial: None,
            workspace: None,
            project: None,
            owner: String::new(),
        }
    }
}

impl RememberRequest {
    /// An assertion with the plan's defaults.
    pub fn new(owner: &str, content: &str) -> Self {
        Self {
            owner: owner.to_string(),
            content: content.to_string(),
            ..Self::default()
        }
    }

    /// Attach a typed spatial payload to the request.
    pub fn with_spatial(mut self, spatial: SpatialPayload) -> Self {
        self.spatial = Some(spatial);
        self
    }
}

/// A typed spatial payload (roadmap §4.4): a point, region, or path with an
/// explicit coordinate frame and units, and an optional positional uncertainty.
/// It is stored as a FLEXIBLE object column on the canonical record and
/// validated in Rust so malformed geometry never reaches the database.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SpatialPayload {
    /// The geometry kind (`point` | `region` | `path`).
    #[serde(default = "default_spatial_kind")]
    pub kind: String,
    /// The coordinate reference system / frame (e.g. `wgs84`, `utm33n`,
    /// `local`).
    #[serde(default)]
    pub frame: Option<String>,
    /// The units the coordinates are expressed in (e.g. `degrees`, `meters`).
    #[serde(default)]
    pub units: Option<String>,
    /// The flattened coordinate list. A `point` carries `[x, y]`; a `region` a
    /// closed polygon ring as `[x0, y0, x1, y1, ...]`; a `path` its vertices
    /// the same way. Every value must be finite.
    #[serde(default)]
    pub coordinates: Vec<f64>,
    /// Optional positional uncertainty in the same units as `coordinates`.
    #[serde(default)]
    pub uncertainty: Option<f64>,
}

fn default_spatial_kind() -> String {
    "point".to_string()
}

/// Validate a spatial payload before it reaches the database.
fn validate_spatial(spatial: &SpatialPayload) -> SurrealResult<()> {
    if !matches!(spatial.kind.as_str(), "point" | "region" | "path") {
        return Err(SurrealError::Record(format!(
            "unknown spatial kind `{}` (expected one of point, region, path)",
            spatial.kind
        )));
    }
    if spatial.coordinates.len() < 2 || spatial.coordinates.len() % 2 != 0 {
        return Err(SurrealError::Record(
            "spatial coordinates must be a non-empty even-length list of [x, y] pairs".into(),
        ));
    }
    if spatial.kind == "region" && spatial.coordinates.len() < 6 {
        return Err(SurrealError::Record(
            "a spatial region needs at least three [x, y] vertices".into(),
        ));
    }
    if spatial.coordinates.iter().any(|value| !value.is_finite()) {
        return Err(SurrealError::Record(
            "spatial coordinates must all be finite".into(),
        ));
    }
    if let Some(uncertainty) = spatial.uncertainty {
        if !uncertainty.is_finite() || uncertainty < 0.0 {
            return Err(SurrealError::Record(
                "spatial uncertainty must be a finite non-negative number".into(),
            ));
        }
    }
    Ok(())
}

impl Default for SpatialPayload {
    fn default() -> Self {
        Self {
            kind: default_spatial_kind(),
            frame: None,
            units: None,
            coordinates: Vec::new(),
            uncertainty: None,
        }
    }
}

/// How [`MemorySubstrate::reconcile`] resolved a new assertion against an
/// existing one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ReconcileMode {
    /// The new assertion was below the calibration floor and was written as
    /// uncertainty; the existing record was not touched.
    #[default]
    Gated,
    /// The existing record is authoritative and the new one experiential: both
    /// assertions stand and a separate uncertainty record links them through
    /// `uncertain_about` edges.
    Uncertainty,
    /// Both sides belong to the same trust stream: the new record supersedes
    /// the old one and the old record is closed tri-temporally.
    Superseded,
}

/// What [`MemorySubstrate::reconcile`] did.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ReconcileOutcome {
    /// How the conflict was resolved.
    #[serde(default)]
    pub mode: ReconcileMode,
    /// The Phoenix record id of the new assertion.
    #[serde(default)]
    pub new_record_id: String,
    /// The uncertainty record linking both assertions, for
    /// [`ReconcileMode::Uncertainty`].
    #[serde(default)]
    pub uncertainty_record_id: Option<String>,
    /// The record that was superseded, for [`ReconcileMode::Superseded`].
    #[serde(default)]
    pub superseded_record_id: Option<String>,
}

/// What [`MemorySubstrate::supersede`] did.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct SupersedeOutcome {
    /// The Phoenix record id of the new record.
    #[serde(default)]
    pub new_record_id: String,
    /// Whether the calibration gate fired (then nothing was chained: a
    /// below-floor assertion never replaces anything).
    #[serde(default)]
    pub gated: bool,
    /// Whether the old record was closed (`state = 'superseded'`,
    /// `valid_until = now`, `superseded_by` = the new record).
    #[serde(default)]
    pub chained: bool,
}

/// One stale candidate the decay job would consider forgetting.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StaleRecord {
    /// Phoenix's own identifier for the record.
    #[serde(default)]
    pub record_id: String,
    /// The record's pillar (defaulted like [`MemoryRecord::pillar`]).
    #[serde(default = "default_pillar")]
    pub pillar: String,
    /// The record's category (defaulted like [`MemoryRecord::category`]).
    #[serde(default = "default_category")]
    pub category: String,
    /// The calibration confidence.
    #[serde(default = "default_confidence")]
    pub confidence: f64,
    /// When the record was created (RFC3339).
    #[serde(default)]
    pub created_at: Option<String>,
    /// How many recall traces reached the record inside the reinforcement
    /// window.
    #[serde(default)]
    pub reinforcements: i64,
}

/// One blackboard post, as [`MemorySubstrate::blackboard_read`] returns it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BlackboardEntry {
    /// Phoenix's own identifier for the post.
    #[serde(default)]
    pub id: String,
    /// The section the post was written into (the table's `topic` column).
    #[serde(default)]
    pub topic: String,
    /// The post's key inside the section, when it carries one.
    #[serde(default)]
    pub key: String,
    /// The structured payload.
    #[serde(default)]
    pub payload: Option<serde_json::Value>,
    /// The agent that wrote the post.
    #[serde(default)]
    pub written_by: String,
    /// When the post was written (RFC3339).
    #[serde(default)]
    pub created_at: Option<String>,
    /// When the post was last changed (RFC3339).
    #[serde(default)]
    pub updated_at: Option<String>,
}

/// One `linked_to` association, as the lifecycle jobs read it back.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AssociationRow {
    /// The source record id.
    #[serde(default)]
    pub from: String,
    /// The target record id.
    #[serde(default)]
    pub to: String,
    /// The edge kind (`elaborates` | `supports` | `contradicts` | `derives_from`).
    #[serde(default)]
    pub kind: String,
    /// The association's confidence in `[0, 1]`.
    #[serde(default)]
    pub confidence: f64,
    /// When the edge was written (RFC3339), when stamped.
    #[serde(default)]
    pub at: Option<String>,
}

/// One `recalled` trace edge, as the reflector and the metamemory job read it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RecallTraceRow {
    /// The record the trace reached.
    #[serde(default)]
    pub record_id: String,
    /// The query the record was recalled for.
    #[serde(default)]
    pub query: String,
    /// The hit's rank in that recall (0 = best).
    #[serde(default)]
    pub rank: i64,
    /// When the recall happened (RFC3339).
    #[serde(default)]
    pub at: Option<String>,
    /// The session the recall belonged to.
    #[serde(default)]
    pub session: Option<String>,
}

/// One row of the owner-scoped parametric registry: a model/version/training
/// provenance entry kept explicitly apart from retrievable records (roadmap
/// §4.3 — Phoenix never queries learned weights as if they were ordinary rows).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ParametricRegistryRow {
    /// Phoenix's own identifier for the row.
    #[serde(default)]
    pub record_id: String,
    /// The owner the row belongs to.
    #[serde(default)]
    pub owner: String,
    /// The workspace tenancy stamp; `None` keeps the row unfiltered.
    #[serde(default)]
    pub workspace: Option<String>,
    /// The project tenancy stamp; `None` keeps the row unfiltered.
    #[serde(default)]
    pub project: Option<String>,
    /// The stable model identifier (required).
    #[serde(default)]
    pub model_id: String,
    /// The human-readable model name.
    #[serde(default)]
    pub model_name: Option<String>,
    /// The provider / training lab.
    #[serde(default)]
    pub provider: Option<String>,
    /// The model version/tag.
    #[serde(default)]
    pub version: Option<String>,
    /// The base model the entry was fine-tuned from, when applicable.
    #[serde(default)]
    pub base_model: Option<String>,
    /// How the weights were produced (e.g. `pretrained`, `sft`, `dpo`).
    #[serde(default)]
    pub training_method: Option<String>,
    /// A reference to the training/validation corpus, when known.
    #[serde(default)]
    pub dataset_ref: Option<String>,
    /// When the weights were trained / released (RFC3339).
    #[serde(default)]
    pub trained_at: Option<String>,
    /// A repository / artifact reference for the weights.
    #[serde(default)]
    pub repo_ref: Option<String>,
    /// Free-form provenance notes.
    #[serde(default)]
    pub notes: Option<String>,
    /// When the row was created (RFC3339).
    #[serde(default)]
    pub created_at: Option<String>,
    /// When the row was last changed (RFC3339).
    #[serde(default)]
    pub updated_at: Option<String>,
}

// ---------------------------------------------------------------------------
// The one-query recall types (plan §3)
// ---------------------------------------------------------------------------

/// How much each signal contributes to a substrate recall hit's blended score.
///
/// The defaults put semantics first (vector), ranked text second, and graph
/// connectivity as a light tie-breaker, and sum to `1.0`. Weights are normalized
/// before blending, so any non-negative weights produce a base score in `[0, 1]`;
/// an all-zero weight set falls back to equal thirds. The trust/confidence prior
/// and the reinforcement boost are NOT weighted here — they fold into the score
/// as bounded multipliers (see [`MemorySubstrate::recall_hybrid`]), so these
/// three weights keep exactly the meaning plan §3 gave them.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RecallWeights {
    /// Weight of the HNSW cosine-similarity signal.
    #[serde(default = "default_vector_weight")]
    pub vector: f32,
    /// Weight of the BM25 full-text signal.
    #[serde(default = "default_text_weight")]
    pub text: f32,
    /// Weight of the `linked_to` + `memory_rel` connectivity signal.
    #[serde(default = "default_graph_weight")]
    pub graph: f32,
}

fn default_vector_weight() -> f32 {
    0.6
}

fn default_text_weight() -> f32 {
    0.3
}

fn default_graph_weight() -> f32 {
    0.1
}

impl Default for RecallWeights {
    fn default() -> Self {
        Self {
            vector: default_vector_weight(),
            text: default_text_weight(),
            graph: default_graph_weight(),
        }
    }
}

/// One substrate recall request (plan §3's query shape).
///
/// `owner` is always applied; `workspace`/`project` are applied when non-empty.
/// `query_text` drives the BM25 half (skipped when blank); `query_vector` drives
/// the HNSW half (skipped when empty). The two halves can describe different
/// intents — that is what makes the weights meaningful.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecallQuery {
    /// The owner whose records may be returned. Always applied.
    #[serde(default)]
    pub owner: String,
    /// The workspace whose records may be returned. Empty means unfiltered.
    #[serde(default)]
    pub workspace: String,
    /// Optional legacy Phoenix scope. When absent, workspace is also used as scope.
    #[serde(default)]
    pub scope: Option<String>,
    /// The project whose records may be returned. Empty means unfiltered.
    #[serde(default)]
    pub project: String,
    /// The text the BM25 half searches for. Blank disables the full-text half.
    #[serde(default)]
    pub query_text: String,
    /// The embedding the HNSW half searches with. When non-empty it must carry
    /// exactly [`EMBEDDING_DIMENSION`] finite values; empty disables the
    /// semantic half.
    #[serde(default)]
    pub query_vector: Vec<f32>,
    /// How many hits to return.
    #[serde(default = "default_limit")]
    pub limit: usize,
    /// How much each signal counts.
    #[serde(default)]
    pub weights: RecallWeights,
    /// How many `linked_to`/`memory_rel` hops the graph context walks (1..=3).
    #[serde(default = "default_graph_depth")]
    pub graph_depth: u8,
    /// Whether uncertainty records are included. Default `false`: plan §2.3
    /// stores conflicts, it does not surface them as beliefs.
    #[serde(default)]
    pub include_uncertain: bool,
    /// Optional canonical category filter, applied before candidate ranking.
    #[serde(default)]
    pub category: Option<String>,
    /// Optional subject/about key filter.
    #[serde(default)]
    pub about: Option<String>,
    /// Optional lower bound on the record validity range.
    #[serde(default)]
    pub valid_from: Option<String>,
    /// Optional upper bound on the record validity range.
    #[serde(default)]
    pub valid_until: Option<String>,
}

fn default_limit() -> usize {
    20
}

fn default_graph_depth() -> u8 {
    1
}

impl Default for RecallQuery {
    fn default() -> Self {
        Self {
            owner: String::new(),
            workspace: String::new(),
            scope: None,
            project: String::new(),
            query_text: String::new(),
            query_vector: Vec::new(),
            limit: default_limit(),
            weights: RecallWeights::default(),
            graph_depth: default_graph_depth(),
            include_uncertain: false,
            category: None,
            about: None,
            valid_from: None,
            valid_until: None,
        }
    }
}

impl RecallQuery {
    /// A recall with the default weights, limit, and graph depth.
    pub fn new(owner: &str, query_text: &str, query_vector: Vec<f32>) -> Self {
        Self {
            owner: owner.to_string(),
            query_text: query_text.to_string(),
            query_vector,
            ..Self::default()
        }
    }
}

/// One recalled record, best first in the caller's result vector.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecallHit {
    /// Phoenix's own identifier for the memory record.
    #[serde(default)]
    pub record_id: String,
    /// The record's text.
    #[serde(default)]
    pub text: String,
    /// The blended score in `[0, 1]`. Higher is better.
    #[serde(default)]
    pub score: f32,
    /// The trust stream the record belongs to (`experiential` when unstamped).
    #[serde(default = "default_pillar")]
    pub pillar: String,
    /// The canonical category (`knowledge` when unstamped).
    #[serde(default = "default_category")]
    pub category: String,
    /// The record's calibration confidence.
    #[serde(default = "default_confidence")]
    pub confidence: f64,
    /// The record's stream trust weight.
    #[serde(default = "default_trust")]
    pub trust: f64,
    /// Where the record came from (its `source_kind`), `"unknown"` when
    /// unstamped.
    #[serde(default)]
    pub source: String,
    /// When the record was created, as the engine stored it.
    #[serde(default)]
    pub at: String,
    /// The `record_id`s of the records associated with this one through
    /// `linked_to` + `memory_rel` (both directions, `graph_depth` hops,
    /// deduplicated).
    #[serde(default)]
    pub associations: Vec<String>,
    /// How many recall traces reached the record inside the reinforcement
    /// window (the metamemory signal).
    #[serde(default)]
    pub reinforcement: i64,
    /// The record's salience in `[0, 1]`.
    #[serde(default = "default_salience")]
    pub salience: f64,
    /// How many procedural executions succeeded (`0` when non-procedural).
    #[serde(default)]
    pub success_count: i64,
    /// How many procedural executions failed (`0` when non-procedural).
    #[serde(default)]
    pub failure_count: i64,
    /// Summary coverage span (`covers`) when the record is a summary.
    #[serde(default)]
    pub covers: Option<String>,
    /// The subject key (`about`) when stamped on the record.
    #[serde(default)]
    pub about: Option<String>,
}

// ---------------------------------------------------------------------------
// Small helpers
// ---------------------------------------------------------------------------

/// Strip the `table:` prefix and the `<`>`/backtick escaping the engine adds
/// when a record id is stringified, leaving Phoenix's own key. Record link
/// fields and graph projections may arrive either as record ids or as their
/// stringified form depending on the projection shape; the same decoder the
/// hybrid recall uses for its graph context.
fn clean_record_key(raw: &str) -> String {
    let key = raw
        .split_once(':')
        .map(|(_, key)| key)
        .unwrap_or(raw)
        .trim_start_matches('\u{27e8}')
        .trim_end_matches('\u{27e9}')
        .trim_matches('`');
    key.to_string()
}

/// Pull Phoenix's own record key out of a projected `in`/`out` edge endpoint.
/// Depending on the projection the engine returns either a stringified record
/// id or a `{ tb, id }` object; both are normalised through
/// [`clean_record_key`].
fn record_key(raw: Option<&serde_json::Value>) -> String {
    let Some(raw) = raw else {
        return String::new();
    };
    match raw {
        serde_json::Value::String(text) => clean_record_key(text),
        serde_json::Value::Object(map) => {
            let id = map
                .get("id")
                .map(|value| match value {
                    serde_json::Value::String(text) => text.clone(),
                    other => other.to_string(),
                })
                .unwrap_or_default();
            clean_record_key(&id)
        }
        other => clean_record_key(&other.to_string()),
    }
}

/// The current time.
fn now() -> Datetime {
    Datetime::now()
}

/// Parse an RFC3339 timestamp at the API boundary.
fn parse_datetime(value: &str) -> SurrealResult<Datetime> {
    value.parse::<Datetime>().map_err(|error| {
        SurrealError::Record(format!("invalid RFC3339 datetime `{value}`: {error}"))
    })
}

/// Parse a SurrealQL duration string (`30d`, `12h`, ...) at the API boundary.
fn parse_duration(value: &str) -> SurrealResult<Duration> {
    value
        .parse::<Duration>()
        .map_err(|error| SurrealError::Record(format!("invalid duration `{value}`: {error}")))
}

/// The record id of a memory record.
fn memory_id(record_id: &str) -> RecordId {
    RecordId::new(MEMORY_TABLE, record_id)
}

/// The record id of a derived vector row.
fn vector_id(record_id: &str) -> RecordId {
    RecordId::new("memory_vector", record_id)
}

/// The record id of a trace-layer session node.
fn session_id(id: &str) -> RecordId {
    RecordId::new(SESSION_TABLE, id)
}

/// The `memory_item.memory_type` a category writes by default. The fine-grained
/// type enum predates the substrate; the mapping keeps substrate records inside
/// the existing enum so the tree view and the typed listings keep working.
fn default_memory_type(category: &str) -> &'static str {
    match category {
        "episodic" => "episodic",
        "context" => "working",
        "instructions" => "prospective",
        "procedural" => "procedural",
        "summary" => "summary",
        // identity | knowledge | case | uncertainty
        _ => "semantic",
    }
}

/// Validate the request's ranges and enum stamps before anything is written.
fn validate_request(req: &RememberRequest) -> SurrealResult<()> {
    if req.content.trim().is_empty() {
        return Err(SurrealError::Record(
            "memory content must not be empty".to_string(),
        ));
    }
    if req.owner.trim().is_empty() {
        return Err(SurrealError::Record(
            "the memory owner must be named".to_string(),
        ));
    }
    if !PILLARS.contains(&req.pillar.as_str()) {
        return Err(SurrealError::Record(format!(
            "unknown memory pillar `{}` (expected one of {})",
            req.pillar,
            PILLARS.join(", ")
        )));
    }
    if !CATEGORIES.contains(&req.category.as_str()) {
        return Err(SurrealError::Record(format!(
            "unknown memory category `{}` (expected one of {})",
            req.category,
            CATEGORIES.join(", ")
        )));
    }
    if let Some(memory_type) = req.memory_type.as_deref() {
        const MEMORY_TYPES: &[&str] = &[
            "working",
            "episodic",
            "semantic",
            "procedural",
            "prospective",
            "short_term",
            "long_term",
            "conversational",
            "summary",
            "goal",
            "task",
            "preference",
            "project",
            "workspace",
            "agent",
            "shared",
            "knowledge",
            "temporal",
            "event",
            "sensory",
            "parametric",
            "reflective",
            "note",
            "declarative",
        ];
        if !MEMORY_TYPES.contains(&memory_type) {
            return Err(SurrealError::Record(format!(
                "unknown memory type `{memory_type}`"
            )));
        }
    }
    for (name, weight) in [
        ("confidence", req.confidence),
        ("trust", req.trust),
        ("salience", req.salience),
    ] {
        if !weight.is_finite() || !(0.0..=1.0).contains(&weight) {
            return Err(SurrealError::Record(format!(
                "{name} must be a finite value in [0, 1], got {weight}"
            )));
        }
    }
    if let Some(embedding) = &req.embedding {
        if embedding.len() != EMBEDDING_DIMENSION || embedding.iter().any(|item| !item.is_finite())
        {
            return Err(SurrealError::Record(format!(
                "embedding must contain exactly {EMBEDDING_DIMENSION} finite values"
            )));
        }
    }
    if let Some(level) = req.level {
        if level < 0 {
            return Err(SurrealError::Record(format!(
                "summary level must be >= 0, got {level}"
            )));
        }
    }
    if let Some(spatial) = &req.spatial {
        validate_spatial(spatial)?;
    }
    Ok(())
}

/// Build the trigger object the FLEXIBLE `trigger_when` column stores.
///
/// An object field named `at` holding an RFC3339 string is stored as a native
/// datetime, so `trigger_when.at <= time::now()` compares datetimes inside the
/// database instead of comparing strings. Everything else passes through as the
/// bound JSON value.
fn trigger_when_value(json: Option<&serde_json::Value>) -> SurrealResult<Value> {
    let Some(json) = json else {
        return Ok(Value::None);
    };
    if let serde_json::Value::Object(map) = json {
        let mut object = Object::new();
        for (key, item) in map {
            if key == "at" {
                if let serde_json::Value::String(at) = item {
                    object.insert(key.as_str(), parse_datetime(at)?);
                    continue;
                }
            }
            object.insert(key.as_str(), value(item.clone()));
        }
        return Ok(Value::Object(object));
    }
    Ok(value(json.clone()))
}

/// The full `memory_item` body the substrate writer upserts: every pre-existing
/// field the house write path stamps, plus the substrate's pillar / category /
/// tri-temporal / prospective / procedural / summary fields and the record's own
/// embedding.
///
/// The body is built as a typed [`Object`] (the engine's own value shape) rather
/// than through a derived row struct, so the datetime and record-link fields
/// reach the engine as native values and the FLEXIBLE fields keep their
/// caller-provided shape.
#[allow(clippy::too_many_arguments)]
fn record_body(
    record_id: &str,
    req: &RememberRequest,
    category: &str,
    pillar: &str,
    state: &str,
    kind: &str,
    agent_id: Option<&str>,
    supersedes: Option<&str>,
    embedding: &[f32],
) -> SurrealResult<Object> {
    let timestamp = now();
    let memory_type = req
        .memory_type
        .as_deref()
        .unwrap_or_else(|| default_memory_type(category));
    let asserted_at = match &req.asserted_at {
        Some(asserted_at) => Some(parse_datetime(asserted_at)?),
        None => Some(timestamp),
    };
    let valid_from = match &req.valid_from {
        Some(valid_from) => Some(parse_datetime(valid_from)?),
        None => Some(timestamp),
    };
    let valid_until = match &req.valid_until {
        Some(valid_until) => Some(parse_datetime(valid_until)?),
        None => None,
    };
    let supersedes = match supersedes {
        Some(replaced) => Some(memory_id(replaced)),
        None => None,
    };
    let mut affect = Object::new();
    affect.insert("valence", 0.0f64);
    affect.insert("arousal", 0.0f64);
    affect.insert("label", "neutral");

    let mut body = Object::new();
    // --- the house record shape ------------------------------------------------
    body.insert("record_id", value(record_id));
    body.insert("memory_type", value(memory_type));
    body.insert("kind", value(kind));
    body.insert("scope", value(req.scope.as_deref().unwrap_or("global")));
    body.insert("owner_id", value(req.owner.as_str()));
    body.insert("workspace", req.workspace.clone());
    body.insert("project", req.project.clone());
    body.insert("agent_id", optional(agent_id));
    body.insert("key", req.about.clone());
    body.insert("content", value(req.content.as_str()));
    body.insert("summary", optional(req.summary.as_deref()));
    body.insert("tags", value(req.tags.clone()));
    body.insert("source_kind", optional(req.source_kind.as_deref()));
    body.insert("source_ref", optional(req.source_ref.as_deref()));
    body.insert("confidence", value(req.confidence));
    body.insert("salience", value(req.salience));
    body.insert("importance", value(req.salience));
    // Calibration honesty: the store's uncertainty is the complement of its
    // confidence.
    body.insert("uncertainty", value((1.0 - req.confidence).clamp(0.0, 1.0)));
    body.insert("affect", affect);
    body.insert("state", value(state));
    let provenance: Vec<serde_json::Value> = req
        .source_kind
        .as_ref()
        .map(|kind| {
            vec![serde_json::json!({
                "kind": kind,
                "reference": req.source_ref,
                "observed_at": req.asserted_at,
                "note": serde_json::Value::Null,
            })]
        })
        .unwrap_or_default();
    body.insert("provenance", value(provenance));
    body.insert("valid_from", valid_from);
    body.insert("valid_to", Option::<Datetime>::None);
    body.insert("observed_at", Some(timestamp));
    body.insert("accessed_at", Option::<Datetime>::None);
    body.insert("access_count", 0i64);
    body.insert("success_count", 0i64);
    body.insert("failure_count", 0i64);
    body.insert("last_reinforced_at", Option::<Datetime>::None);
    body.insert("created_at", timestamp);
    body.insert("updated_at", timestamp);
    body.insert("expires_at", Option::<Datetime>::None);
    body.insert("content_hash", Option::<String>::None);
    body.insert("superseded_by", Option::<String>::None);
    body.insert("metadata", Option::<Object>::None);
    // --- the substrate fields ---------------------------------------------------
    body.insert("pillar", value(pillar));
    body.insert("category", value(category));
    body.insert("trust", value(req.trust));
    body.insert("asserted_at", asserted_at);
    body.insert("valid_until", valid_until);
    body.insert("supersedes", supersedes);
    body.insert("source_span", optional(req.source_span.as_deref()));
    body.insert("predicate", optional(req.predicate.as_deref()));
    body.insert("object", optional(req.object.as_deref()));
    body.insert("about", optional(req.about.as_deref()));
    body.insert(
        "trigger_when",
        trigger_when_value(req.trigger_when.as_ref())?,
    );
    body.insert("steps", req.steps.clone());
    body.insert("level", req.level);
    body.insert("covers", optional(req.covers.as_deref()));
    // The typed spatial payload (roadmap §4.4), stored as a FLEXIBLE object.
    let spatial = match &req.spatial {
        Some(spatial) => value(serde_json::to_value(spatial).map_err(|error| {
            SurrealError::Record(format!("cannot serialize the spatial payload: {error}"))
        })?),
        None => Value::None,
    };
    body.insert("spatial", spatial);
    // The substrate's own HNSW column (the derived `memory_vector` row stays
    // written too, so the pre-substrate reads keep working — plan M1's exit
    // gate).
    let embedding: Vec<f64> = embedding.iter().map(|item| f64::from(*item)).collect();
    body.insert("embedding", embedding);
    Ok(body)
}

/// Write one substrate record — the record body, the record's own embedding
/// column, and the derived `memory_vector` row — in one transaction.
///
/// The record id is always freshly minted, so a substrate write never overwrites
/// an existing record (the calibration gate's "never overwrites" holds by
/// construction, not by checking).
async fn write_record(
    substrate: &MemorySubstrate,
    req: &RememberRequest,
    category: &str,
    pillar: &str,
    state: &str,
    kind: &str,
    agent_id: Option<&str>,
    supersedes: Option<&str>,
) -> SurrealResult<String> {
    let record_id = uuid::Uuid::new_v4().to_string();
    let embedding: Vec<f32> = match &req.embedding {
        Some(embedding) => embedding.clone(),
        None => crate::support::HashingEmbedding::default().embed_sync(&req.content),
    };
    if embedding.len() != EMBEDDING_DIMENSION {
        return Err(SurrealError::Record(
            "the local embedder dimension does not match the SurrealDB index".to_string(),
        ));
    }
    let embedding_f64: Vec<f64> = embedding.iter().map(|item| f64::from(*item)).collect();
    let body = record_body(
        &record_id, req, category, pillar, state, kind, agent_id, supersedes, &embedding,
    )?;
    let embedder = crate::support::HashingEmbedding::default();
    substrate
        .engine
        .execute_with(
            "BEGIN TRANSACTION; \
             UPSERT $item CONTENT $record; \
             UPSERT $vector SET record_id = $record_id, owner_id = $owner, scope = $scope, \
                 embedding = $embedding, embedding_dim = $dimension, \
                 embedding_model = $model, content_hash = NONE, updated_at = time::now(); \
             COMMIT TRANSACTION;",
            vec![
                ("item", value(memory_id(&record_id))),
                ("record", value(body)),
                ("vector", value(vector_id(&record_id))),
                ("record_id", value(record_id.clone())),
                ("owner", value(req.owner.as_str())),
                ("scope", value("global")),
                ("embedding", value(embedding_f64)),
                ("dimension", value(EMBEDDING_DIMENSION as i64)),
                ("model", value(embedder.model_name())),
            ],
        )
        .await?;
    Ok(record_id)
}

/// The projection the substrate read helpers decode: every [`MemoryRecord`]
/// field, aliased onto the struct's names, with the tri-temporal and substrate
/// columns included. Rows decode through `into_json_value` (the engine's value
/// becomes serde JSON) and then through `MemoryRecord`'s serde defaults, so
/// pre-substrate rows decode with their columns defaulted instead of failing.
const RECORD_PROJECTION: &str = "record_id AS id, owner_id AS owner, workspace, project, \
     memory_type, kind, scope, key, content, summary, pillar, category, about, confidence, trust, salience, source_kind, \
     source_ref, provenance, source_span, tags, predicate, object, spatial, asserted_at, valid_from, \
     valid_until, supersedes, state, trigger_when, steps, success_count, \
     failure_count AS fail_count, level, covers, embedding, created_at, updated_at, expires_at";

/// The projection the parametric registry read helpers decode onto
/// [`ParametricRegistryRow`].
const PARAMETRIC_PROJECTION: &str =
    "record_id, owner_id AS owner, workspace, project, model_id, model_name, provider, \
     version, base_model, training_method, dataset_ref, trained_at, repo_ref, notes, \
     created_at, updated_at";

/// Decode one probed row into a [`MemoryRecord`], cleaning the engine's
/// stringified record ids on the link fields.
fn decode_record(row: serde_json::Value) -> SurrealResult<MemoryRecord> {
    let mut record: MemoryRecord = serde_json::from_value(row)
        .map_err(|error| SurrealError::Query(format!("cannot decode a memory record: {error}")))?;
    record.supersedes = record.supersedes.take().map(|raw| clean_record_key(&raw));
    Ok(record)
}

fn decode_parametric(row: serde_json::Value) -> SurrealResult<ParametricRegistryRow> {
    serde_json::from_value(row).map_err(|error| {
        SurrealError::Query(format!("cannot decode a parametric registry row: {error}"))
    })
}

// ---------------------------------------------------------------------------
// The substrate
// ---------------------------------------------------------------------------

/// The canonical agent-memory substrate over one shared engine.
///
/// Construct it from an open engine ([`MemorySubstrate::new`]) or through the
/// memory repository's [`crate::repositories::memory::SurrealMemoryStore::
/// substrate`] accessor, so plugins share the connection the rest of storage
/// uses. Every method fences the owner partition explicitly (see the
/// [permissions note](self#a-note-on-permissions)).
#[derive(Clone)]
pub struct MemorySubstrate {
    engine: Arc<SurrealEngine>,
}

impl MemorySubstrate {
    /// Build the substrate over an already-open engine, taking a shared handle.
    pub fn new(engine: SurrealEngine) -> Self {
        Self {
            engine: Arc::new(engine),
        }
    }

    /// Build the substrate over a shared engine handle.
    pub fn from_arc(engine: Arc<SurrealEngine>) -> Self {
        Self { engine }
    }

    /// The engine underneath, for the code that needs the SDK directly.
    pub fn engine(&self) -> &SurrealEngine {
        &self.engine
    }

    /// The shared engine handle, for wiring the substrate into other owners.
    pub fn shared_engine(&self) -> Arc<SurrealEngine> {
        Arc::clone(&self.engine)
    }

    /// Apply the substrate DDL ([`crate::schema::SUBSTRATE_SCHEMA`]).
    ///
    /// The FULL schema (including this subset) is already applied on every
    /// engine open; this applies exactly the substrate statements for a caller
    /// holding only a substrate handle. Every statement is `IF NOT EXISTS`
    /// idempotent, so calling it again is a no-op.
    pub async fn apply_schema(&self) -> SurrealResult<()> {
        for statement in SUBSTRATE_SCHEMA {
            self.engine.execute(statement).await?;
        }
        Ok(())
    }

    /// Point-in-time belief inspection via SurrealKV's native `VERSION $at`
    /// clause, falling back to an `asserted_at <= $at` scan when the engine
    /// does not honor `VERSION` (e.g., `kv-mem`).
    pub async fn recall_at(
        &self,
        owner_id: &str,
        scope: &str,
        at_rfc3339: &str,
        limit: usize,
    ) -> SurrealResult<Vec<RecallHit>> {
        let at = chrono::DateTime::parse_from_rfc3339(at_rfc3339)
            .map_err(|e| SurrealError::Query(format!("invalid RFC3339 timestamp `{at_rfc3339}`: {e}")))?;
        let at_dt = surrealdb::types::Datetime::from(at.with_timezone(&chrono::Utc));
        let capped = limit.clamp(1, 100) as u32;

        #[derive(serde::Deserialize, surrealdb::types::SurrealValue)]
        struct AtRow {
            record_id: String,
            content: String,
            #[serde(default)]
            pillar: Option<String>,
            #[serde(default)]
            category: Option<String>,
            #[serde(default)]
            confidence: Option<f64>,
            #[serde(default)]
            trust: Option<f64>,
            #[serde(default)]
            salience: Option<f64>,
            #[serde(default)]
            source_kind: Option<String>,
            #[serde(default)]
            created_at: Option<String>,
            #[serde(default)]
            about: Option<String>,
            #[serde(default)]
            covers: Option<String>,
        }

        let versioned: SurrealResult<Vec<AtRow>> = self
            .engine
            .query_with(
                "SELECT record_id, content, pillar, category, confidence, trust, salience, \
                        source_kind, <string> created_at AS created_at, about, covers \
                 FROM memory_item \
                 WHERE owner_id = $owner AND scope = $scope AND state != 'forgotten' \
                 VERSION $at LIMIT $limit;",
                vec![
                    ("owner", value(owner_id.to_string())),
                    ("scope", value(scope.to_string())),
                    ("at", value(at_dt.clone())),
                    ("limit", value(capped)),
                ],
            )
            .await;

        let rows = match versioned {
            Ok(rows) => rows,
            Err(_) => {
                self.engine
                    .query_with(
                        "SELECT record_id, content, pillar, category, confidence, trust, salience, \
                                source_kind, <string> created_at AS created_at, about, covers \
                         FROM memory_item \
                         WHERE owner_id = $owner AND scope = $scope AND state != 'forgotten' \
                           AND (asserted_at = NONE OR asserted_at <= $at) \
                         ORDER BY created_at DESC LIMIT $limit;",
                        vec![
                            ("owner", value(owner_id.to_string())),
                            ("scope", value(scope.to_string())),
                            ("at", value(at_dt)),
                            ("limit", value(capped)),
                        ],
                    )
                    .await?
            }
        };

        Ok(rows
            .into_iter()
            .map(|r| RecallHit {
                record_id: r.record_id,
                text: r.content,
                score: r.confidence.unwrap_or(DEFAULT_CONFIDENCE) as f32,
                pillar: r.pillar.unwrap_or_else(default_pillar),
                category: r.category.unwrap_or_else(default_category),
                confidence: r.confidence.unwrap_or(DEFAULT_CONFIDENCE),
                trust: r.trust.unwrap_or(DEFAULT_TRUST),
                source: r.source_kind.unwrap_or_else(|| "unknown".into()),
                at: r.created_at.unwrap_or_default(),
                associations: Vec::new(),
                reinforcement: 0,
                salience: r.salience.unwrap_or(DEFAULT_SALIENCE),
                success_count: 0,
                failure_count: 0,
                covers: r.covers,
                about: r.about,
            })
            .collect())
    }

    /// Multi-hop recursive GraphRAG traversal (`{1..3}`) along `linked_to` edges
    /// starting from `record_id`, returning distinct connected memories in one query.
    pub async fn recall_deep_context(
        &self,
        owner_id: &str,
        record_id_str: &str,
        max_depth: u8,
    ) -> SurrealResult<Vec<String>> {
        let depth = max_depth.clamp(1, 5);
        let root = memory_id(record_id_str);
        let sql = format!(
            "SELECT VALUE ->linked_to{{1..{depth}}}->memory_item.content FROM $root WHERE owner_id = $owner;"
        );
        let rows: Vec<Vec<String>> = self
            .engine
            .query_with(
                &sql,
                vec![
                    ("root", value(root)),
                    ("owner", value(owner_id.to_string())),
                ],
            )
            .await?;
        Ok(rows.into_iter().flatten().collect())
    }

    /// Shortest causal/association path between two `memory_item` records via
    /// SurrealDB 4.0's native `{..+shortest=$target}` graph pathfinder.
    pub async fn shortest_memory_path(
        &self,
        owner_id: &str,
        from_record_id: &str,
        to_record_id: &str,
    ) -> SurrealResult<Vec<String>> {
        let start = memory_id(from_record_id);
        let target = memory_id(to_record_id);
        let rows: Vec<Vec<String>> = self
            .engine
            .query_with(
                "SELECT VALUE ->linked_to{..+shortest=$target}->memory_item.record_id \
                 FROM $start WHERE owner_id = $owner;",
                vec![
                    ("start", value(start)),
                    ("target", value(target)),
                    ("owner", value(owner_id.to_string())),
                ],
            )
            .await?;
        Ok(rows.into_iter().flatten().collect())
    }

    // -- the write paths ----------------------------------------------------

    /// Remember one assertion (plan §2.1's `remember` tool).
    ///
    /// The record lands with its pillar/category/calibration stamps, a derived
    /// (or caller-supplied) embedding on both the record and the derived vector
    /// row, and a FRESH record id — `remember` never overwrites.
    ///
    /// **The calibration gate**: when `req.confidence` is below
    /// [`CALIBRATION_FLOOR`], the record is written as `category = 'uncertainty'`,
    /// `state = 'uncertain'` instead — the assertion is stored (it still
    /// happened) but it is not a belief, it replaces nothing, and the hybrid
    /// recall excludes it unless the caller asks for uncertainty.
    ///
    /// Returns the Phoenix record id of the written record (the key of
    /// `memory_item:<id>`).
    ///
    /// # Errors
    ///
    /// Blank content or owner, out-of-range confidence/trust/salience, an
    /// unknown pillar/category, a wrong-dimension embedding, or an unparsable
    /// RFC3339 timestamp are rejected before anything is written.
    pub async fn remember(&self, req: &RememberRequest) -> SurrealResult<String> {
        validate_request(req)?;
        // The calibration gate: below the floor the assertion is uncertainty,
        // not a belief. The requested category is replaced; the pillar stays
        // (it records provenance, not belief status).
        let (category, state) = if req.confidence < CALIBRATION_FLOOR {
            ("uncertainty", "uncertain")
        } else {
            (req.category.as_str(), "active")
        };
        write_record(
            self,
            req,
            category,
            &req.pillar,
            state,
            req.memory_type
                .as_deref()
                .unwrap_or_else(|| default_memory_type(category)),
            None,
            None,
        )
        .await
    }

    /// Write a compatibility Phoenix row's canonical category and pillar while
    /// retaining its stable id, scope, key, provenance and confidence fields.
    pub async fn remember_compat_row(
        &self,
        owner: &str,
        row: &crate::MemoryRow,
    ) -> SurrealResult<()> {
        if owner.trim().is_empty() || row.id.trim().is_empty() || row.content.trim().is_empty() {
            return Err(SurrealError::Record(
                "compatibility memory write requires owner, id, and content".into(),
            ));
        }
        let memory_type = row.kind.as_str();
        let category = match memory_type {
            "working" | "short_term" | "sensory" => "context",
            "episodic" | "conversational" | "temporal" | "event" => "episodic",
            "procedural" => "procedural",
            "prospective" | "goal" | "task" => "instructions",
            "summary" => "summary",
            _ => "knowledge",
        };
        let pillar = if row
            .tags
            .split(',')
            .any(|tag| tag.trim() == "pillar:authoritative")
        {
            "authoritative"
        } else {
            "experiential"
        };
        let provenance: Vec<serde_json::Value> = match row.provenance.as_deref() {
            Some(raw) => serde_json::from_str::<serde_json::Value>(raw)
                .ok()
                .and_then(|value| value.get("sources").cloned().or(Some(value)))
                .and_then(|value| serde_json::from_value(value).ok())
                .unwrap_or_default(),
            None => row
                .source_kind
                .as_ref()
                .map(|kind| vec![serde_json::json!({"kind":kind})])
                .unwrap_or_default(),
        };
        let mut body = Object::new();
        body.insert("record_id", value(row.id.as_str()));
        body.insert("memory_type", value(memory_type));
        body.insert("kind", value(memory_type));
        body.insert("scope", value(row.scope.as_str()));
        body.insert("owner_id", value(owner));
        body.insert("workspace", row.workspace.clone());
        body.insert("project", Option::<String>::None);
        body.insert("agent_id", optional(row.agent_id.as_deref()));
        body.insert("key", row.memory_key.clone());
        body.insert("content", value(row.content.as_str()));
        body.insert("summary", row.summary.clone());
        body.insert(
            "tags",
            value(
                row.tags
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect::<Vec<_>>(),
            ),
        );
        body.insert("source_kind", row.source_kind.clone());
        body.insert("source_ref", row.source_ref.clone());
        body.insert("confidence", value(row.confidence));
        body.insert("salience", value(row.salience));
        body.insert("importance", value(row.importance));
        body.insert("uncertainty", value(row.uncertainty));
        let mut affect = Object::new();
        affect.insert("valence", row.affect_valence);
        affect.insert("arousal", row.affect_arousal);
        affect.insert("label", "neutral");
        body.insert("affect", affect);
        body.insert("state", value(row.state.as_deref().unwrap_or("active")));
        body.insert("provenance", value(provenance));
        body.insert(
            "valid_from",
            row.valid_from.as_deref().map(parse_datetime).transpose()?,
        );
        body.insert(
            "valid_to",
            row.valid_to.as_deref().map(parse_datetime).transpose()?,
        );
        body.insert(
            "observed_at",
            row.observed_at.as_deref().map(parse_datetime).transpose()?,
        );
        body.insert(
            "accessed_at",
            row.accessed_at.as_deref().map(parse_datetime).transpose()?,
        );
        body.insert("access_count", value(row.access_count));
        body.insert("success_count", value(row.success_count));
        body.insert("failure_count", value(row.failure_count));
        body.insert(
            "last_reinforced_at",
            row.last_reinforced_at
                .as_deref()
                .map(parse_datetime)
                .transpose()?,
        );
        body.insert("created_at", value(parse_datetime(&row.created_at)?));
        body.insert("updated_at", value(parse_datetime(&row.updated_at)?));
        body.insert(
            "expires_at",
            row.expires_at.as_deref().map(parse_datetime).transpose()?,
        );
        body.insert("content_hash", row.content_hash.clone());
        body.insert("superseded_by", row.superseded_by.clone());
        body.insert("metadata", Option::<Object>::None);
        body.insert("pillar", value(pillar));
        body.insert("category", value(category));
        body.insert("trust", value(row.confidence));
        body.insert(
            "asserted_at",
            row.observed_at.as_deref().map(parse_datetime).transpose()?,
        );
        body.insert(
            "valid_until",
            row.valid_to.as_deref().map(parse_datetime).transpose()?,
        );
        body.insert("supersedes", Option::<RecordId>::None);
        body.insert("source_span", value(row.content.as_str()));
        body.insert("predicate", Option::<String>::None);
        body.insert("object", Option::<String>::None);
        body.insert("spatial", Value::None);
        body.insert("trigger_when", Value::None);
        body.insert("steps", Value::None);
        body.insert("level", Option::<i64>::None);
        body.insert("covers", Option::<String>::None);
        body.insert("embedding", Value::None);
        self.engine
            .execute_with(
                "UPSERT $id CONTENT $record;",
                vec![("id", value(memory_id(&row.id))), ("record", value(body))],
            )
            .await
    }

    /// Replace the active working-context snapshot for one owner and thread.
    ///
    /// Selection of the prior snapshot, supersession of all active snapshots,
    /// record insertion and vector insertion run in one transaction. This
    /// prevents concurrent same-thread turns from committing two active heads.
    /// `thread_id` is the subject key (`about`); callers should set an expiry.
    /// The request owner must match `owner`; its category is set to `context`.
    pub async fn replace_working_context(
        &self,
        owner: &str,
        thread_id: &str,
        request: &RememberRequest,
    ) -> SurrealResult<String> {
        let owner = owner.trim();
        let thread_id = thread_id.trim();
        if owner.is_empty() || thread_id.is_empty() {
            return Err(SurrealError::Record(
                "working context requires a non-blank owner and thread id".to_string(),
            ));
        }
        if request.owner.trim() != owner {
            return Err(SurrealError::Record(
                "working context request owner does not match the owner scope".to_string(),
            ));
        }

        let mut next = request.clone();
        next.category = "context".to_string();
        next.about = Some(thread_id.to_string());
        next.source_kind.get_or_insert_with(|| "turn".to_string());
        validate_request(&next)?;
        if next.confidence < CALIBRATION_FLOOR {
            // A low-confidence snapshot is evidence of uncertainty; it must not
            // supersede the current working state.
            return self.remember(&next).await;
        }

        let owner = owner.to_string();
        let thread_id = thread_id.to_string();
        let record_id = uuid::Uuid::new_v4().to_string();
        let embedding = next.embedding.clone().unwrap_or_else(|| {
            crate::support::HashingEmbedding::default().embed_sync(&next.content)
        });
        if embedding.len() != EMBEDDING_DIMENSION {
            return Err(SurrealError::Record(
                "the local embedder dimension does not match the SurrealDB index".to_string(),
            ));
        }
        let embedding_f64: Vec<f64> = embedding.iter().map(|item| f64::from(*item)).collect();
        let model = crate::support::HashingEmbedding::default()
            .model_name()
            .to_string();
        self.engine
            .transaction(move |transaction| {
                Box::pin(async move {
                    #[derive(Debug, Deserialize, SurrealValue)]
                    struct ActiveContextId {
                        #[serde(default)]
                        record_id: String,
                    }

                    let mut response = transaction
                        .query(
                            "SELECT record_id FROM memory_item \
                             WHERE owner_id = $owner AND category = 'context' \
                               AND about = $thread AND state = 'active' \
                             ORDER BY created_at DESC LIMIT 256;",
                        )
                        .bind(("owner", value(owner.clone())))
                        .bind(("thread", value(thread_id.clone())))
                        .await
                        .map_err(|error| {
                            SurrealError::Query(format!(
                                "cannot read active working context: {error}"
                            ))
                        })?
                        .check()
                        .map_err(|error| {
                            SurrealError::Query(format!(
                                "cannot read active working context: {error}"
                            ))
                        })?;
                    let active: Vec<ActiveContextId> = response.take(0).map_err(|error| {
                        SurrealError::Query(format!(
                            "cannot decode active working context: {error}"
                        ))
                    })?;
                    let previous = active.first().map(|record| record.record_id.as_str());
                    let body = record_body(
                        &record_id,
                        &next,
                        "context",
                        &next.pillar,
                        "active",
                        default_memory_type("context"),
                        None,
                        previous,
                        &embedding,
                    )?;
                    transaction
                        .query(
                            "UPDATE memory_item \
                             SET state = 'superseded', valid_until = time::now(), \
                                 superseded_by = $new, updated_at = time::now() \
                             WHERE owner_id = $owner AND category = 'context' \
                               AND about = $thread AND state = 'active';",
                        )
                        .bind(("owner", value(owner.clone())))
                        .bind(("thread", value(thread_id.clone())))
                        .bind(("new", value(record_id.clone())))
                        .await
                        .map_err(|error| {
                            SurrealError::Query(format!(
                                "cannot supersede working context: {error}"
                            ))
                        })?
                        .check()
                        .map_err(|error| {
                            SurrealError::Query(format!(
                                "cannot supersede working context: {error}"
                            ))
                        })?;
                    transaction
                        .query(
                            "UPSERT $item CONTENT $record; \
                             UPSERT $vector SET record_id = $record_id, owner_id = $owner, \
                                 scope = 'global', embedding = $embedding, \
                                 embedding_dim = $dimension, embedding_model = $model, \
                                 content_hash = NONE, updated_at = time::now();",
                        )
                        .bind(("item", value(memory_id(&record_id))))
                        .bind(("record", value(body)))
                        .bind(("vector", value(vector_id(&record_id))))
                        .bind(("record_id", value(record_id.clone())))
                        .bind(("owner", value(owner)))
                        .bind(("embedding", value(embedding_f64)))
                        .bind(("dimension", value(EMBEDDING_DIMENSION as i64)))
                        .bind(("model", value(model)))
                        .await
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot write working context: {error}"))
                        })?
                        .check()
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot write working context: {error}"))
                        })?;
                    Ok(record_id)
                })
            })
            .await
    }

    /// Return the newest unexpired working-context snapshot for an owner and
    /// thread. Expired or superseded snapshots are never returned.
    pub async fn latest_working_context(
        &self,
        owner: &str,
        thread_id: &str,
    ) -> SurrealResult<Option<MemoryRecord>> {
        if owner.trim().is_empty() || thread_id.trim().is_empty() {
            return Err(SurrealError::Record(
                "working context lookup requires a non-blank owner and thread id".to_string(),
            ));
        }
        let statement = format!(
            "SELECT {RECORD_PROJECTION} FROM memory_item \\
             WHERE owner_id = $owner AND category = 'context' AND about = $thread \\
               AND state = 'active' AND (valid_until IS NONE OR valid_until > time::now()) \\
             ORDER BY created_at DESC LIMIT 1;"
        );
        let rows: Vec<serde_json::Value> = self
            .engine
            .query_with(
                &statement,
                vec![("owner", value(owner)), ("thread", value(thread_id))],
            )
            .await?;
        rows.into_iter().next().map(decode_record).transpose()
    }

    /// Reconcile a new assertion against an existing active record with the
    /// same subject (plan §2.3's reconciliation pillar).
    ///
    /// The caller detects the match — by the explicit subject key (`about`,
    /// through [`Self::find_active_about`]) or by embedding similarity through
    /// [`Self::recall_hybrid`] — and hands both sides here. Reconciliation
    /// **never overwrites silently**:
    ///
    /// * below the calibration floor: the new assertion is written as
    ///   uncertainty ([`ReconcileMode::Gated`]) and the existing record is not
    ///   touched — a low-confidence assertion never replaces anything;
    /// * the existing record is `authoritative` and the new one `experiential`:
    ///   both assertions stand ([`ReconcileMode::Uncertainty`]) and a separate
    ///   uncertainty record links BOTH through `uncertain_about` edges, with
    ///   `supersedes` explicitly unset — a conflict replaces nothing;
    /// * otherwise (the same trust stream): the new record supersedes the old
    ///   one ([`ReconcileMode::Superseded`]) — the chain is the tri-temporal
    ///   `supersedes` pointer on the new record, and the old record gets
    ///   `valid_until = now`, `state = 'superseded'` and the house
    ///   `superseded_by` back-pointer, so both generations of readers see the
    ///   chain.
    ///
    /// # Errors
    ///
    /// The existing record must exist under `new.owner` and be `active`. The
    /// new request must pass [`Self::remember`]'s validation.
    pub async fn reconcile(
        &self,
        new: &RememberRequest,
        existing_id: &str,
    ) -> SurrealResult<ReconcileOutcome> {
        validate_request(new)?;
        let existing = self
            .get_record(&new.owner, existing_id)
            .await?
            .ok_or_else(|| SurrealError::Record(format!("memory `{existing_id}` was not found")))?;
        if existing.state != "active" {
            return Err(SurrealError::Record(format!(
                "memory `{existing_id}` is `{}` and cannot be reconciled; only active records \
                 reconcile",
                existing.state
            )));
        }

        if new.confidence < CALIBRATION_FLOOR {
            // The calibration gate wins first: write the assertion as
            // uncertainty and leave the existing record exactly as it is.
            let record_id = self.remember(new).await?;
            return Ok(ReconcileOutcome {
                mode: ReconcileMode::Gated,
                new_record_id: record_id,
                uncertainty_record_id: None,
                superseded_record_id: None,
            });
        }

        let authoritative_vs_experiential =
            existing.pillar == "authoritative" && new.pillar == "experiential";
        if authoritative_vs_experiential {
            // The collective-trust path: the new assertion is recorded as its
            // own record, and a separate uncertainty record links both — never
            // a silent blend, never an overwrite.
            let new_record_id = self.remember(new).await?;
            let mut link_request = RememberRequest {
                owner: new.owner.clone(),
                content: format!(
                    "uncertainty: `{}` conflicts with the authoritative record `{}`",
                    new.content, existing.id
                ),
                pillar: "experiential".to_string(),
                category: "uncertainty".to_string(),
                about: new.about.clone().or_else(|| existing.about.clone()),
                source_kind: Some(RECONCILIATION_SOURCE.to_string()),
                source_ref: Some(existing.id.clone()),
                confidence: new.confidence,
                trust: new.trust,
                workspace: new.workspace.clone(),
                project: new.project.clone(),
                ..RememberRequest::default()
            };
            // `supersedes` stays unset on an uncertainty record: a conflict
            // replaces nothing.
            let uncertainty_id = write_record(
                self,
                &link_request,
                "uncertainty",
                "experiential",
                "uncertain",
                default_memory_type("uncertainty"),
                None,
                None,
            )
            .await?;
            for target in [&new_record_id, &existing.id] {
                self.engine
                    .execute_with(
                        "RELATE $from->uncertain_about->$to \
                         SET owner_id = $owner, scope = $scope, created_at = time::now();",
                        vec![
                            ("from", value(memory_id(&uncertainty_id))),
                            ("to", value(memory_id(target))),
                            ("owner", value(new.owner.as_str())),
                            ("scope", value("global")),
                        ],
                    )
                    .await?;
            }
            Ok(ReconcileOutcome {
                mode: ReconcileMode::Uncertainty,
                new_record_id,
                uncertainty_record_id: Some(uncertainty_id),
                superseded_record_id: None,
            })
        } else {
            // The same-stream path: supersede, with the forward chain written
            // onto the new record and the old record closed tri-temporally.
            let new_record_id = write_record(
                self,
                new,
                &new.category,
                &new.pillar,
                "active",
                default_memory_type(&new.category),
                None,
                Some(&existing.id),
            )
            .await?;
            self.close_superseded(&existing.id, &new.owner, &new_record_id)
                .await?;
            Ok(ReconcileOutcome {
                mode: ReconcileMode::Superseded,
                new_record_id,
                uncertainty_record_id: None,
                superseded_record_id: Some(existing.id),
            })
        }
    }

    /// Supersede one record explicitly (the tri-temporal chain writer, plan
    /// §2.3).
    ///
    /// Writes `new` with its `supersedes` pointer set to `old_id`, then closes
    /// the old record (`state = 'superseded'`, `valid_until = now`,
    /// `superseded_by` = the new record's id). The calibration gate still
    /// applies: a below-floor replacement is written as uncertainty and
    /// **nothing is chained** (`SupersedeOutcome::chained` is false), because
    /// nothing below the floor ever replaces anything.
    ///
    /// # Errors
    ///
    /// The old record must exist under `new.owner` and be `active`.
    pub async fn supersede(
        &self,
        old_id: &str,
        new: &RememberRequest,
    ) -> SurrealResult<SupersedeOutcome> {
        validate_request(new)?;
        let old = self
            .get_record(&new.owner, old_id)
            .await?
            .ok_or_else(|| SurrealError::Record(format!("memory `{old_id}` was not found")))?;
        if old.state != "active" {
            return Err(SurrealError::Record(format!(
                "memory `{old_id}` is `{}` and cannot be superseded; only active records \
                 supersede",
                old.state
            )));
        }
        let gated = new.confidence < CALIBRATION_FLOOR;
        let (category, state) = if gated {
            ("uncertainty", "uncertain")
        } else {
            (new.category.as_str(), "active")
        };
        let new_record_id = write_record(
            self,
            new,
            category,
            &new.pillar,
            state,
            default_memory_type(category),
            None,
            Some(&old.id),
        )
        .await?;
        if gated {
            return Ok(SupersedeOutcome {
                new_record_id,
                gated: true,
                chained: false,
            });
        }
        self.close_superseded(&old.id, &new.owner, &new_record_id)
            .await?;
        Ok(SupersedeOutcome {
            new_record_id,
            gated: false,
            chained: true,
        })
    }

    /// Close a superseded record: tri-temporal expiry plus the house
    /// back-pointer. The `state = 'active'` guard makes the close conditional,
    /// so a record that changed concurrently is reported instead of clobbered.
    async fn close_superseded(
        &self,
        old_id: &str,
        owner: &str,
        new_record_id: &str,
    ) -> SurrealResult<()> {
        let touched: Vec<serde_json::Value> = self
            .engine
            .query_with(
                "UPDATE memory_item \
                 SET state = 'superseded', valid_until = time::now(), superseded_by = $new, \
                     updated_at = time::now() \
                 WHERE record_id = $rid AND owner_id = $owner AND state = 'active' RETURN AFTER;",
                vec![
                    ("rid", value(old_id)),
                    ("owner", value(owner)),
                    ("new", value(new_record_id)),
                ],
            )
            .await?;
        if touched.is_empty() {
            return Err(SurrealError::Record(format!(
                "memory `{old_id}` changed state concurrently and was not superseded"
            )));
        }
        Ok(())
    }

    // -- the collective pillar ----------------------------------------------

    /// Corroborate a record (the collective pillar, plan §2.3).
    ///
    /// Writes a SEPARATE provenance record for `by_agent` — never a merge,
    /// never a confidence average — carrying the corroborated content verbatim,
    /// the corroborating agent, and the [`CORROBORATION_KIND`] stamp, and links
    /// it to the corroborated record through a `corroborated_by` edge that
    /// carries `by_agent`. The hybrid recall excludes provenance records by
    /// default: they are evidence, not assertions.
    ///
    /// Returns the Phoenix record id of the provenance record.
    ///
    /// # Errors
    ///
    /// The record must exist under `owner` and be `active`; `by_agent` must be
    /// named.
    pub async fn corroborate(
        &self,
        owner: &str,
        record_id: &str,
        by_agent: &str,
    ) -> SurrealResult<String> {
        if by_agent.trim().is_empty() {
            return Err(SurrealError::Record(
                "the corroborating agent must be named".to_string(),
            ));
        }
        let target = self
            .get_record(owner, record_id)
            .await?
            .ok_or_else(|| SurrealError::Record(format!("memory `{record_id}` was not found")))?;
        if target.state != "active" {
            return Err(SurrealError::Record(format!(
                "memory `{record_id}` is `{}` and cannot be corroborated; only active records \
                 corroborate",
                target.state
            )));
        }
        // The provenance record is written directly (not through `remember`)
        // because it carries the corroboration `kind` stamp and must never trip
        // the calibration gate: corroboration records what already happened.
        let req = RememberRequest {
            owner: owner.to_string(),
            content: target.content.clone(),
            pillar: "experiential".to_string(),
            category: target.category.clone(),
            about: target.about.clone(),
            source_kind: Some(CORROBORATION_SOURCE.to_string()),
            source_ref: Some(target.id.clone()),
            source_span: target.source_span.clone(),
            confidence: target.confidence.clamp(0.0, 1.0),
            trust: target.trust.clamp(0.0, 1.0),
            salience: target.salience.clamp(0.0, 1.0),
            ..RememberRequest::default()
        };
        let provenance_id = write_record(
            self,
            &req,
            &target.category,
            "experiential",
            "active",
            CORROBORATION_KIND,
            Some(by_agent),
            None,
        )
        .await?;
        self.engine
            .execute_with(
                "RELATE $from->corroborated_by->$to \
                 SET by_agent = $by, at = time::now(), owner_id = $owner, scope = $scope;",
                vec![
                    ("from", value(memory_id(&provenance_id))),
                    ("to", value(memory_id(&target.id))),
                    ("by", value(by_agent)),
                    ("owner", value(owner)),
                    ("scope", value("global")),
                ],
            )
            .await?;
        Ok(provenance_id)
    }

    /// How many DISTINCT agents corroborate a record.
    ///
    /// Every corroboration is its own provenance record linked by a
    /// `corroborated_by` edge carrying `by_agent`; the count is the number of
    /// distinct agents on the edges, so one agent corroborating twice still
    /// counts once.
    pub async fn corroboration_count(&self, owner: &str, record_id: &str) -> SurrealResult<i64> {
        let agents: Vec<String> = self
            .engine
            .query_with(
                "SELECT VALUE by_agent FROM corroborated_by \
                 WHERE out = $target AND owner_id = $owner;",
                vec![
                    ("target", value(memory_id(record_id))),
                    ("owner", value(owner)),
                ],
            )
            .await?;
        let distinct: std::collections::HashSet<String> = agents.into_iter().collect();
        Ok(distinct.len() as i64)
    }

    /// Promote a record to the `authoritative` pillar once distinct-agent
    /// corroboration crosses `threshold` (plan §2.3's collective promotion
    /// policy).
    ///
    /// Returns whether the record was promoted. A record that does not reach
    /// the threshold is left exactly as it is.
    pub async fn promote_if_corroborated(
        &self,
        owner: &str,
        record_id: &str,
        threshold: i64,
    ) -> SurrealResult<bool> {
        let count = self.corroboration_count(owner, record_id).await?;
        if count < threshold {
            return Ok(false);
        }
        let promoted: Vec<serde_json::Value> = self
            .engine
            .query_with(
                "UPDATE memory_item SET pillar = 'authoritative', updated_at = time::now() \
                 WHERE record_id = $rid AND owner_id = $owner AND state = 'active' RETURN AFTER;",
                vec![("rid", value(record_id)), ("owner", value(owner))],
            )
            .await?;
        Ok(!promoted.is_empty())
    }

    /// Associate two of the owner's records with a `linked_to` edge (plan
    /// §2.2): the elaborates/contradicts/supports/derives_from graph the
    /// substrate recall walks as its graph signal.
    ///
    /// # Errors
    ///
    /// `kind` must be one of [`ASSOCIATION_KINDS`]; both records must exist
    /// under `owner`.
    pub async fn associate(
        &self,
        owner: &str,
        from_id: &str,
        to_id: &str,
        kind: &str,
    ) -> SurrealResult<()> {
        if !ASSOCIATION_KINDS.contains(&kind) {
            return Err(SurrealError::Record(format!(
                "unknown association kind `{kind}` (expected one of {})",
                ASSOCIATION_KINDS.join(", ")
            )));
        }
        let from = self
            .get_record(owner, from_id)
            .await?
            .ok_or_else(|| SurrealError::Record(format!("memory `{from_id}` was not found")))?;
        let to = self
            .get_record(owner, to_id)
            .await?
            .ok_or_else(|| SurrealError::Record(format!("memory `{to_id}` was not found")))?;
        if from.owner != to.owner {
            return Err(SurrealError::Record(
                "association edges must stay within one owner".to_string(),
            ));
        }
        self.engine
            .execute_with(
                "RELATE $from->linked_to->$to \
                 SET kind = $kind, confidence = $confidence, at = time::now(), \
                     owner_id = $owner, scope = $scope;",
                vec![
                    ("from", value(memory_id(from_id))),
                    ("to", value(memory_id(to_id))),
                    ("kind", value(kind)),
                    ("confidence", value(0.7f64)),
                    ("owner", value(owner)),
                    ("scope", value("global")),
                ],
            )
            .await
    }

    // -- the trace layer -----------------------------------------------------

    /// Record one retrieval as a trace-layer edge:
    /// `session -> recalled -> memory_item` (plan §2.2 — retrievals are
    /// countable graph edges, not log lines).
    ///
    /// `session` groups the hits of one retrieval event; `None` mints one. The
    /// hybrid recall calls this for every hit it returns (rank = position), so
    /// a record's recent incoming edges are its reinforcement signal.
    ///
    /// Returns the session id the edge was recorded under.
    pub async fn trace_recall(
        &self,
        owner: &str,
        record_id: &str,
        session: Option<&str>,
        query: &str,
        rank: usize,
    ) -> SurrealResult<String> {
        let session = session
            .map(str::to_string)
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        self.engine
            .execute_with(
                "RELATE $session->recalled->$item \
                 SET at = time::now(), query = $query, rank = $rank, owner_id = $owner;",
                vec![
                    ("session", value(session_id(&session))),
                    ("item", value(memory_id(record_id))),
                    ("query", value(query)),
                    ("rank", value(rank as i64)),
                    ("owner", value(owner)),
                ],
            )
            .await?;
        Ok(session)
    }

    /// How many recall traces reached a record inside `window` (a SurrealQL
    /// duration string, `30d` by default).
    ///
    /// This is the metamemory signal: it feeds the ranker (plan §3's
    /// `reinforcement` term) and the decay job (an un-recalled record's
    /// half-life runs out; a recalled one resets).
    pub async fn reinforcement(
        &self,
        owner: &str,
        record_id: &str,
        window: &str,
    ) -> SurrealResult<i64> {
        let window = parse_duration(window)?;
        #[derive(Debug, Deserialize)]
        struct CountRow {
            #[serde(default)]
            total: Option<i64>,
        }
        let rows: Vec<serde_json::Value> = self
            .engine
            .query_with(
                "SELECT count() AS total FROM recalled \
                 WHERE out = $item AND owner_id = $owner AND at > time::now() - $window \
                 GROUP ALL;",
                vec![
                    ("item", value(memory_id(record_id))),
                    ("owner", value(owner)),
                    ("window", value(window)),
                ],
            )
            .await?;
        let total = rows
            .first()
            .and_then(|row| serde_json::from_value::<CountRow>(row.clone()).ok())
            .and_then(|row| row.total)
            .unwrap_or(0);
        Ok(total)
    }

    // -- forgetting ----------------------------------------------------------

    /// Forget a record softly: `state = 'forgotten'`, `valid_until = now` —
    /// the record is **never deleted**, so the audit trail survives (plan §2.4's
    /// Forgetter primitive).
    ///
    /// The hybrid recall excludes forgotten records through its `state` filter,
    /// and [`Self::stale`] is the listing the decay job drives with this
    /// writer.
    ///
    /// Returns whether the record was forgotten now (`false` when it was
    /// already forgotten or does not exist in this owner's partition).
    pub async fn forget(&self, owner: &str, record_id: &str) -> SurrealResult<bool> {
        let forgotten: Vec<serde_json::Value> = self
            .engine
            .query_with(
                "UPDATE memory_item \
                 SET state = 'forgotten', valid_until = time::now(), updated_at = time::now() \
                 WHERE record_id = $rid AND owner_id = $owner AND state != 'forgotten' \
                 RETURN AFTER;",
                vec![("rid", value(record_id)), ("owner", value(owner))],
            )
            .await?;
        Ok(!forgotten.is_empty())
    }

    /// List the decay job's candidates: active records created before
    /// `older_than` (RFC3339) whose reinforcement inside the default window is
    /// below `min_reinforcement`.
    ///
    /// This is a read-only listing — the forgetting itself is [`Self::forget`]'s
    /// call. The listing is capped at [`SCAN_LIMIT`] candidates.
    pub async fn stale(
        &self,
        owner: &str,
        older_than: &str,
        min_reinforcement: i64,
    ) -> SurrealResult<Vec<StaleRecord>> {
        let older_than = parse_datetime(older_than)?;
        let window = parse_duration(DEFAULT_REINFORCEMENT_WINDOW)?;

        #[derive(Debug, Deserialize)]
        struct StaleCandidate {
            #[serde(default)]
            id: Option<String>,
            #[serde(default)]
            pillar: Option<String>,
            #[serde(default)]
            category: Option<String>,
            #[serde(default)]
            confidence: Option<f64>,
            #[serde(default)]
            created_at: Option<String>,
        }
        #[derive(Debug, Deserialize)]
        struct StaleTrace {
            #[serde(default)]
            record_id: Option<String>,
        }
        #[derive(Debug, Deserialize)]
        struct StaleEnvelope {
            #[serde(default)]
            candidates: Vec<StaleCandidate>,
            #[serde(default)]
            recent: Vec<StaleTrace>,
        }

        // The LET-chain house shape: the candidates from the owner's active
        // set, the recent recall traces from the trace layer, fused in Rust —
        // one round-trip.
        let statement = format!(
            "LET $cands = (SELECT {RECORD_PROJECTION} FROM memory_item \
             WHERE owner_id = $owner AND state = 'active' AND created_at < $older_than \
             LIMIT {SCAN_LIMIT}); \
             LET $recent = (SELECT out.record_id AS record_id FROM {recalled} \
             WHERE owner_id = $owner AND at > time::now() - $window LIMIT {SCAN_LIMIT}); \
             RETURN {{ candidates: $cands, recent: $recent }};",
            recalled = MEMORY_RECALLED_EDGE_TABLE,
        );
        let probed: Vec<serde_json::Value> = self
            .engine
            .query_with_at(
                &statement,
                vec![
                    ("owner", value(owner)),
                    ("older_than", value(older_than)),
                    ("window", value(window)),
                ],
                2,
            )
            .await?;
        let envelope = probed
            .first()
            .cloned()
            .map(|value| {
                serde_json::from_value::<StaleEnvelope>(value).map_err(|error| {
                    SurrealError::Query(format!("cannot decode the stale listing: {error}"))
                })
            })
            .transpose()?
            .ok_or_else(|| {
                SurrealError::Query("the stale records statement returned no result".into())
            })?;

        let mut reinforcements: HashMap<String, i64> = HashMap::new();
        for trace in envelope.recent {
            if let Some(record_id) = trace.record_id {
                *reinforcements.entry(record_id).or_insert(0) += 1;
            }
        }
        Ok(envelope
            .candidates
            .into_iter()
            .filter_map(|candidate| {
                let record_id = candidate.id?;
                let count = reinforcements.get(&record_id).copied().unwrap_or(0);
                if count >= min_reinforcement {
                    return None;
                }
                Some(StaleRecord {
                    record_id: record_id.clone(),
                    pillar: candidate.pillar.unwrap_or_else(default_pillar),
                    category: candidate.category.unwrap_or_else(default_category),
                    confidence: candidate.confidence.unwrap_or_else(default_confidence),
                    created_at: candidate.created_at,
                    reinforcements: count,
                })
            })
            .collect())
    }

    // -- the owner-scoped parametric registry (roadmap §4.3) ------------------
    //
    // The parametric registry records *which* model/version/training produced a
    // given set of weights. It is an audit/registry table, not a retrievable
    // fact store: Phoenix never treats learned weights as ordinary records.

    /// Upsert one parametric registry row. A fresh `record_id` is minted when
    /// the caller leaves it blank; the row is written under `row.owner`.
    pub async fn upsert_parametric_registry(
        &self,
        row: &ParametricRegistryRow,
    ) -> SurrealResult<String> {
        if row.owner.trim().is_empty() {
            return Err(SurrealError::Record(
                "the parametric registry row must name an owner".to_string(),
            ));
        }
        if row.model_id.trim().is_empty() {
            return Err(SurrealError::Record(
                "the parametric registry row must name a model id".to_string(),
            ));
        }
        let record_id = if row.record_id.trim().is_empty() {
            uuid::Uuid::new_v4().to_string()
        } else {
            row.record_id.clone()
        };
        let timestamp = now();
        let created_at = match &row.created_at {
            Some(created_at) => Some(parse_datetime(created_at)?),
            None => Some(timestamp),
        };
        let trained_at = match &row.trained_at {
            Some(trained_at) => Some(parse_datetime(trained_at)?),
            None => None,
        };
        let mut body = Object::new();
        body.insert("record_id", value(record_id.as_str()));
        body.insert("owner_id", value(row.owner.as_str()));
        body.insert("scope", value("global"));
        body.insert("workspace", row.workspace.clone());
        body.insert("project", row.project.clone());
        body.insert("model_id", value(row.model_id.as_str()));
        body.insert("model_name", optional(row.model_name.as_deref()));
        body.insert("provider", optional(row.provider.as_deref()));
        body.insert("version", optional(row.version.as_deref()));
        body.insert("base_model", optional(row.base_model.as_deref()));
        body.insert("training_method", optional(row.training_method.as_deref()));
        body.insert("dataset_ref", optional(row.dataset_ref.as_deref()));
        body.insert("trained_at", trained_at);
        body.insert("repo_ref", optional(row.repo_ref.as_deref()));
        body.insert("notes", optional(row.notes.as_deref()));
        body.insert("created_at", created_at);
        body.insert("updated_at", timestamp);
        self.engine
            .execute_with(
                "UPSERT $item CONTENT $body;",
                vec![
                    (
                        "item",
                        value(RecordId::new(
                            MEMORY_PARAMETRIC_REGISTRY_TABLE,
                            record_id.as_str(),
                        )),
                    ),
                    ("body", value(body)),
                ],
            )
            .await?;
        Ok(record_id)
    }

    /// Read one parametric registry row under `owner`.
    pub async fn get_parametric_registry(
        &self,
        owner: &str,
        record_id: &str,
    ) -> SurrealResult<Option<ParametricRegistryRow>> {
        let statement = format!(
            "SELECT {PARAMETRIC_PROJECTION} FROM {table} \
             WHERE record_id = $rid AND owner_id = $owner LIMIT 1;",
            table = MEMORY_PARAMETRIC_REGISTRY_TABLE,
        );
        let rows: Vec<serde_json::Value> = self
            .engine
            .query_with(
                &statement,
                vec![("rid", value(record_id)), ("owner", value(owner))],
            )
            .await?;
        rows.into_iter().next().map(decode_parametric).transpose()
    }

    /// List the owner's parametric registry rows, newest first.
    pub async fn list_parametric_registry(
        &self,
        owner: &str,
        limit: usize,
    ) -> SurrealResult<Vec<ParametricRegistryRow>> {
        let statement = format!(
            "SELECT {PARAMETRIC_PROJECTION} FROM {table} \
             WHERE owner_id = $owner ORDER BY created_at DESC LIMIT {limit};",
            table = MEMORY_PARAMETRIC_REGISTRY_TABLE,
        );
        let rows: Vec<serde_json::Value> = self
            .engine
            .query_with(&statement, vec![("owner", value(owner))])
            .await?;
        rows.into_iter().map(decode_parametric).collect()
    }

    /// Delete one of the owner's parametric registry rows. Returns whether a row
    /// was actually removed.
    pub async fn delete_parametric_registry(
        &self,
        owner: &str,
        record_id: &str,
    ) -> SurrealResult<bool> {
        let statement = format!(
            "DELETE {table} WHERE record_id = $rid AND owner_id = $owner RETURN BEFORE;",
            table = MEMORY_PARAMETRIC_REGISTRY_TABLE,
        );
        let deleted: Vec<serde_json::Value> = self
            .engine
            .query_with(
                &statement,
                vec![("rid", value(record_id)), ("owner", value(owner))],
            )
            .await?;
        Ok(!deleted.is_empty())
    }

    // -- the one-query recall (plan §3) ---------------------------------------

    /// THE one-query hybrid recall (plan §3): semantic (HNSW KNN) + lexical
    /// (BM25) + graph (`linked_to` + `memory_rel` edges) + reinforcement (the
    /// trace layer) + trust/confidence, in one statement and one round-trip,
    /// scoped by owner (always) and workspace/project (when set), filtered to
    /// `state = 'active'` and unexpired (`valid_until IS NONE OR valid_until >
    /// time::now()`), with corroboration provenance rows always excluded and
    /// uncertainty records excluded unless `query.include_uncertain` is set.
    ///
    /// # The statement
    ///
    /// ```surql
    /// LET $lex = (SELECT record_id AS id, search::score(0) AS bm25
    ///             FROM memory_item WHERE ... AND content @0@ $q ...);
    /// LET $vec = (SELECT record_id AS id,
    ///                    vector::similarity::cosine(embedding, $qv) AS similarity,
    ///                    vector::distance::knn() AS distance
    ///             FROM memory_item WHERE ... AND embedding <|128,256|> $qv ...);
    /// LET $ids = array::distinct(array::concat($lex.*.id, $vec.*.id));
    /// LET $records = (SELECT ..., <->linked_to<->memory_item.record_id AS associations,
    ///                        <->memory_rel<->memory_item.record_id AS rel_links
    ///                 FROM memory_item WHERE record_id IN $ids ...);
    /// LET $traces = (SELECT out.record_id AS record_id FROM recalled WHERE ...);
    /// RETURN { lexical: $lex, vector: $vec, records: $records, traces: $traces };
    /// ```
    ///
    /// A half whose input is absent (blank text, empty vector) is skipped and
    /// its signal scores `0`; both absent is an error.
    ///
    /// # The blend
    ///
    /// As in [`crate::recall`], the weighted blend runs in Rust, not inside
    /// `ORDER BY`: the statement returns the two candidate arrays plus the
    /// hydrated, graph-annotated records, and this method applies a documented,
    /// deterministic blend. Per hit:
    ///
    /// * `semantic` — the v4 cosine **similarity**
    ///   (`vector::similarity::cosine`, `1` = identical) clamped into `[0, 1]`.
    ///   This is the re-signed half of plan §3's open item: the U2 recall
    ///   ([`crate::recall`]) consumes the cosine *distance* (`1 - similarity`)
    ///   and re-signs it; this recall consumes the similarity directly. The
    ///   `vector::distance::knn()` projection stays as an equivalent fallback.
    /// * `text` — the BM25 score divided by the best BM25 in this recall's
    ///   candidate set, so the best lexical hit scores `1.0` regardless of the
    ///   corpus.
    /// * `graph` — the record's distinct `linked_to` + `memory_rel` neighbours,
    ///   saturating at [`GRAPH_SCORE_SATURATION`].
    /// * `base` — the three signals combined with `query.weights`, normalized
    ///   to sum to one (an all-zero weight set falls back to equal thirds).
    /// * the **trust/confidence prior** — plan §3's additive
    ///   `confidence * $w_c` term, folded into a bounded multiplier
    ///   `0.5 + 0.25 * confidence + 0.25 * trust` in `[0.5, 1.0]`, so two
    ///   records with identical signals order by calibration while a
    ///   zero-signal record stays at zero (an additive term would let
    ///   trusted-but-irrelevant records outrank relevant ones).
    /// * the **reinforcement boost** — plan §3's metamemory term, folded into a
    ///   bounded multiplier `1 + 0.04 * min(recent traces, 5)`, at most `+20%`.
    ///
    /// The final score is `base * prior * boost`, clamped into `[0, 1]`. Ties
    /// break by record id, so the same recall is reproducible.
    ///
    /// # Errors
    ///
    /// Both signals absent, a wrong-dimension `query_vector`, or a query error.
    pub async fn recall_hybrid(&self, query: &RecallQuery) -> SurrealResult<Vec<RecallHit>> {
        if query.owner.trim().is_empty() {
            return Err(SurrealError::Record(
                "the recall owner must be named".to_string(),
            ));
        }
        let query_text = query.query_text.trim().to_string();
        let has_text = !query_text.is_empty();
        let has_vector = !query.query_vector.is_empty();
        if !has_text && !has_vector {
            return Err(SurrealError::Record(
                "the recall needs a query_text, a query_vector, or both".to_string(),
            ));
        }
        if has_vector
            && (query.query_vector.len() != EMBEDDING_DIMENSION
                || query.query_vector.iter().any(|item| !item.is_finite()))
        {
            return Err(SurrealError::Record(format!(
                "query embedding must contain exactly {EMBEDDING_DIMENSION} finite values"
            )));
        }
        let limit = query.limit.clamp(1, 256);
        // The candidate pool feeds both halves; four candidates per returned hit
        // is the same pool shape the crate's RRF and U2 recalls use.
        let pool = limit.saturating_mul(4).clamp(64, 512) as i64;
        let graph_depth = query.graph_depth.clamp(1, 3);
        let window = parse_duration(DEFAULT_REINFORCEMENT_WINDOW)?;
        let embedding: Vec<f64> = query
            .query_vector
            .iter()
            .map(|item| f64::from(*item))
            .collect();

        // The shared scope/lifecycle filters. `workspace`/`project` arrive as
        // NONE when the caller left that axis empty, which turns the predicate
        // into "no filter" — the soft-filter idiom the house listings use.
        // Uncertainty is excluded unless the caller asked for it (plan §2.3:
        // conflicts are stored, not surfaced as beliefs), and corroboration
        // provenance rows are always excluded: they are evidence, not
        // assertions.
        let state_filter = if query.include_uncertain {
            "state IN ['active', 'uncertain']"
        } else {
            "state = 'active' AND (category IS NONE OR category != 'uncertainty')"
        };
        let scope_filter = if query.scope.as_deref().is_some_and(|v| !v.trim().is_empty()) {
            "AND scope = $scope"
        } else {
            ""
        };
        let filters = format!(
            "owner_id = $owner AND {state_filter} {scope_filter} \
             AND ($workspace = NONE OR workspace = $workspace) \
             AND ($project = NONE OR project = $project) \
             AND ($category = NONE OR category = $category) \
             AND ($about = NONE OR about = $about) \
             AND ($valid_from = NONE OR valid_from <= $valid_from) \
             AND ($valid_until = NONE OR valid_from <= $valid_until) \
             AND (valid_until IS NONE OR valid_until > time::now()) \
             AND confidence >= $minimum_confidence \
             AND (kind IS NONE OR kind != $corroboration_kind)"
        );

        // The two candidate halves. `graph_depth` is clamped to 1..=3 and the
        // repeated arrow fragment is a fixed literal: no user data is ever
        // interpolated into a traversal.
        let assoc_hops = "<->linked_to<->memory_item".repeat(usize::from(graph_depth));
        let rel_hops = "<->memory_rel<->memory_item".repeat(usize::from(graph_depth));

        let mut statement = String::new();
        if has_text {
            statement.push_str(&format!(
                "LET $lex = ( \
                    SELECT record_id AS id, search::score(0) AS bm25 \
                    FROM memory_item \
                    WHERE {filters} AND content @0@ $q \
                    ORDER BY bm25 DESC LIMIT $pool \
                );\n"
            ));
        }
        if has_vector {
            statement.push_str(&format!(
                "LET $vec = ( \
                    SELECT record_id AS id, \
                           vector::similarity::cosine(embedding, $qv) AS similarity, \
                           vector::distance::knn() AS distance \
                    FROM memory_item \
                    WHERE {filters} AND embedding <|{KNN_CANDIDATES},{KNN_EF}|> $qv \
                    ORDER BY distance LIMIT $pool \
                );\n"
            ));
        }
        match (has_text, has_vector) {
            (true, true) => statement
                .push_str("LET $ids = array::distinct(array::concat($lex.*.id, $vec.*.id));\n"),
            (true, false) => statement.push_str("LET $ids = array::distinct($lex.*.id);\n"),
            (false, true) => statement.push_str("LET $ids = array::distinct($vec.*.id);\n"),
            (false, false) => unreachable!("validated above"),
        }
        statement.push_str(&format!(
            "LET $records = ( \
                SELECT record_id, content, summary, pillar, category, confidence, trust, \
                       salience, success_count, failure_count, covers, about, \
                       source_kind, created_at, \
                       {assoc_hops}.record_id AS associations, \
                       {rel_hops}.record_id AS rel_links \
                FROM memory_item \
                WHERE {filters} AND record_id IN $ids \
                LIMIT $pool \
            );\n"
        ));
        statement.push_str(&format!(
            "LET $traces = (SELECT out.record_id AS record_id FROM {recalled} \
             WHERE owner_id = $owner AND at > time::now() - $window LIMIT {SCAN_LIMIT});\n",
            recalled = MEMORY_RECALLED_EDGE_TABLE,
        ));
        match (has_text, has_vector) {
            (true, true) => {
                statement.push_str(
                    "RETURN { lexical: $lex, vector: $vec, records: $records, traces: $traces };\n",
                );
            }
            (true, false) => {
                statement.push_str(
                    "RETURN { lexical: $lex, vector: [], records: $records, traces: $traces };\n",
                );
            }
            (false, true) => {
                statement.push_str(
                    "RETURN { lexical: [], vector: $vec, records: $records, traces: $traces };\n",
                );
            }
            (false, false) => unreachable!("validated above"),
        }
        // The `RETURN { ... }` is the last statement of the assembled string.
        let envelope_index = statement.matches(';').count() - 1;

        let probed: Vec<serde_json::Value> = self
            .engine
            .query_with_at(
                &statement,
                vec![
                    ("owner", value(query.owner.as_str())),
                    (
                        "scope",
                        optional(query.scope.as_deref().filter(|v| !v.trim().is_empty())),
                    ),
                    ("workspace", optional(non_empty(&query.workspace))),
                    ("project", optional(non_empty(&query.project))),
                    (
                        "category",
                        optional(query.category.as_deref().filter(|v| !v.trim().is_empty())),
                    ),
                    (
                        "about",
                        optional(query.about.as_deref().filter(|v| !v.trim().is_empty())),
                    ),
                    (
                        "valid_from",
                        optional(
                            query
                                .valid_from
                                .as_deref()
                                .map(parse_datetime)
                                .transpose()?,
                        ),
                    ),
                    (
                        "valid_until",
                        optional(
                            query
                                .valid_until
                                .as_deref()
                                .map(parse_datetime)
                                .transpose()?,
                        ),
                    ),
                    ("minimum_confidence", value(CALIBRATION_FLOOR)),
                    ("q", value(query_text.as_str())),
                    ("qv", value(embedding)),
                    ("pool", value(pool)),
                    ("corroboration_kind", value(CORROBORATION_KIND)),
                    ("window", value(window)),
                ],
                envelope_index,
            )
            .await?;
        let envelope = probed
            .first()
            .cloned()
            .map(|value| {
                serde_json::from_value::<RecallEnvelope>(value).map_err(|error| {
                    SurrealError::Query(format!("cannot decode the recall envelope: {error}"))
                })
            })
            .transpose()?
            .ok_or_else(|| {
                SurrealError::Query("the substrate recall statement returned no result".into())
            })?;

        Ok(blend(query, envelope, limit))
    }

    // -- prospective memory ---------------------------------------------------

    /// The owner's due intentions (plan §2.1's prospective category): active
    /// `category = 'instructions'` records whose scheduled datetime has passed
    /// (`trigger_when.at <= $now` or `trigger_when.fire_at <= $now`) and whose
    /// validity window has not expired.
    ///
    /// Event-triggered intentions (no `at`/`fire_at`) surface through
    /// [`MemorySubstrate::matching_intentions`], not here — their "due" moment
    /// is event-driven, keeping clock ticks pure and deterministic.
    ///
    /// `now` is an RFC3339 timestamp; passing the caller's clock keeps the
    /// listing deterministic for tests and schedulers alike.
    pub async fn due_intentions(&self, owner: &str, now: &str) -> SurrealResult<Vec<MemoryRecord>> {
        let now = parse_datetime(now)?;
        let statement = format!(
            "SELECT {RECORD_PROJECTION} FROM memory_item \
             WHERE owner_id = $owner AND state = 'active' AND category = 'instructions' \
               AND (valid_until IS NONE OR valid_until > $now) \
               AND ( \
                 (trigger_when.at IS NOT NONE AND trigger_when.at <= $now) \
                 OR (trigger_when.fire_at IS NOT NONE AND trigger_when.fire_at <= $now) \
               ) \
             ORDER BY trigger_when.at ASC LIMIT {SCAN_LIMIT};"
        );
        let probed: Vec<serde_json::Value> = self
            .engine
            .query_with(
                &statement,
                vec![("owner", value(owner)), ("now", value(now))],
            )
            .await?;
        probed.into_iter().map(decode_record).collect()
    }

    /// Retrieve active prospective intentions matching an event cue, tag, or
    /// milestone condition.
    ///
    /// Matches records where `trigger_when.event = $event`,
    /// `trigger_when.event_match.kind = $event`, `trigger_when.after_milestone = $event`,
    /// or `tags CONTAINS $event`.
    pub async fn matching_intentions(
        &self,
        owner: &str,
        event: &str,
    ) -> SurrealResult<Vec<MemoryRecord>> {
        let statement = format!(
            "SELECT {RECORD_PROJECTION} FROM memory_item \
             WHERE owner_id = $owner AND state = 'active' AND category = 'instructions' \
               AND (valid_until IS NONE OR valid_until > time::now()) \
               AND ( \
                 trigger_when.event = $event \
                 OR trigger_when.event_match.kind = $event \
                 OR trigger_when.after_milestone = $event \
                 OR tags CONTAINS $event \
               ) \
             ORDER BY created_at ASC LIMIT {SCAN_LIMIT};"
        );
        let probed: Vec<serde_json::Value> = self
            .engine
            .query_with(
                &statement,
                vec![("owner", value(owner)), ("event", value(event))],
            )
            .await?;
        probed.into_iter().map(decode_record).collect()
    }

    /// Mark a due intention done: `state = 'archived'` — an intention that
    /// fired and completed leaves the active set; like every substrate state
    /// change it is a soft transition, never a delete.
    ///
    /// Delegates to [`MemorySubstrate::mark_intention_done_as`].
    pub async fn mark_intention_done(&self, owner: &str, record_id: &str) -> SurrealResult<bool> {
        self.mark_intention_done_as(owner, record_id, "archived")
            .await
    }

    /// Mark an intention done transitioning to a specific target state
    /// (`"derived"` or `"archived"`).
    ///
    /// Idempotent: repeated calls on an intention already in `target_state`
    /// (or archived) return `Ok(true)` without mutating or failing.
    pub async fn mark_intention_done_as(
        &self,
        owner: &str,
        record_id: &str,
        target_state: &str,
    ) -> SurrealResult<bool> {
        let target = match target_state {
            "derived" => "derived",
            _ => "archived",
        };

        let updated: Vec<serde_json::Value> = self
            .engine
            .query_with(
                "UPDATE memory_item \
                 SET state = $state, trigger_when.fired = true, updated_at = time::now() \
                 WHERE record_id = $rid AND owner_id = $owner \
                   AND (state = 'active' OR (state = 'derived' AND $state = 'archived')) \
                 RETURN AFTER;",
                vec![
                    ("rid", value(record_id)),
                    ("owner", value(owner)),
                    ("state", value(target)),
                ],
            )
            .await?;

        if !updated.is_empty() {
            return Ok(true);
        }

        let existing: Vec<serde_json::Value> = self
            .engine
            .query_with(
                "SELECT state FROM memory_item \
                 WHERE record_id = $rid AND owner_id = $owner \
                   AND (state = $state OR state = 'archived');",
                vec![
                    ("rid", value(record_id)),
                    ("owner", value(owner)),
                    ("state", value(target)),
                ],
            )
            .await?;

        Ok(!existing.is_empty())
    }

    /// Reschedule a recurring due intention so it stays `'active'` with its
    /// next scheduled fire timestamp (`next_at` RFC3339), instead of retiring it.
    pub async fn reschedule_intention(
        &self,
        owner: &str,
        record_id: &str,
        next_at: &str,
    ) -> SurrealResult<bool> {
        let next_dt = parse_datetime(next_at)?;
        let updated: Vec<serde_json::Value> = self
            .engine
            .query_with(
                "UPDATE memory_item \
                 SET state = 'active', \
                     trigger_when.at = $next_dt, \
                     trigger_when.fire_at = $next_dt, \
                     trigger_when.last_fired_at = time::now(), \
                     updated_at = time::now() \
                 WHERE record_id = $rid AND owner_id = $owner AND category = 'instructions' \
                 RETURN AFTER;",
                vec![
                    ("rid", value(record_id)),
                    ("owner", value(owner)),
                    ("next_dt", value(next_dt)),
                ],
            )
            .await?;
        Ok(!updated.is_empty())
    }

    // -- the blackboard --------------------------------------------------------

    /// Post one structured payload to the owner's blackboard (plan §2.2's
    /// shared-working-memory play).
    ///
    /// Posts land on the EXISTING `memory_blackboard` table — `section` maps to
    /// its `topic` column, `payload` to the substrate's FLEXIBLE `payload`
    /// column, `by` to `written_by` — inside the [`BLACKBOARD_PARTITION`]
    /// partition, so the swarm posts and the substrate's posts share one table
    /// and one changefeed. The realtime layer opens a `LIVE SELECT` on that
    /// table (see [`crate::schema::SUBSTRATE_SCHEMA`]'s note); this writer is
    /// deliberately plain so the same post feeds both.
    ///
    /// Returns the Phoenix record id of the post.
    ///
    /// # Errors
    ///
    /// `payload` must be a JSON object (the column is typed `object`);
    /// `section` and `by` must be non-blank.
    pub async fn blackboard_post(
        &self,
        owner: &str,
        section: &str,
        key: &str,
        payload: serde_json::Value,
        by: &str,
    ) -> SurrealResult<String> {
        if section.trim().is_empty() {
            return Err(SurrealError::Record(
                "the blackboard section must be named".to_string(),
            ));
        }
        if by.trim().is_empty() {
            return Err(SurrealError::Record(
                "the blackboard writer must be named".to_string(),
            ));
        }
        if !payload.is_object() {
            return Err(SurrealError::Record(
                "the blackboard payload must be a JSON object".to_string(),
            ));
        }
        let content = serde_json::to_string(&payload).map_err(|error| {
            SurrealError::Record(format!("cannot serialize the payload: {error}"))
        })?;
        let record_id = uuid::Uuid::new_v4().to_string();
        let timestamp = now();
        let mut body = Object::new();
        body.insert("record_id", value(record_id.as_str()));
        body.insert("owner_id", value(owner));
        body.insert("scope", value("global"));
        body.insert("swarm_id", value(BLACKBOARD_PARTITION));
        body.insert("topic", value(section));
        body.insert("key", value(key));
        body.insert("content", value(content.as_str()));
        body.insert("content_kind", value("note"));
        body.insert("written_by", value(by));
        body.insert("revision", 1i64);
        body.insert("state", value("active"));
        body.insert("visibility", value("swarm"));
        body.insert("created_at", timestamp);
        body.insert("updated_at", timestamp);
        body.insert("payload", value(payload));
        self.engine
            .execute_with(
                "UPSERT $post CONTENT $body;",
                vec![
                    (
                        "post",
                        value(RecordId::new(MEMORY_BLACKBOARD_TABLE, record_id.clone())),
                    ),
                    ("body", value(body)),
                ],
            )
            .await?;
        Ok(record_id)
    }

    /// Read one section of the owner's blackboard, newest change first.
    pub async fn blackboard_read(
        &self,
        owner: &str,
        section: &str,
    ) -> SurrealResult<Vec<BlackboardEntry>> {
        let probed: Vec<serde_json::Value> = self
            .engine
            .query_with(
                "SELECT record_id AS id, topic, key, payload, written_by, created_at, updated_at \
                 FROM memory_blackboard \
                 WHERE owner_id = $owner AND swarm_id = $partition AND topic = $section \
                   AND state = 'active' \
                 ORDER BY updated_at DESC LIMIT 256;",
                vec![
                    ("owner", value(owner)),
                    ("partition", value(BLACKBOARD_PARTITION)),
                    ("section", value(section)),
                ],
            )
            .await?;
        probed
            .into_iter()
            .map(|row| {
                serde_json::from_value::<BlackboardEntry>(row).map_err(|error| {
                    SurrealError::Query(format!("cannot decode a blackboard entry: {error}"))
                })
            })
            .collect()
    }

    /// Read one key from a section of the owner's blackboard, newest change first.
    pub async fn blackboard_read_key(
        &self,
        owner: &str,
        section: &str,
        key: &str,
    ) -> SurrealResult<Option<BlackboardEntry>> {
        let probed: Vec<serde_json::Value> = self
            .engine
            .query_with(
                "SELECT record_id AS id, topic, key, payload, written_by, created_at, updated_at \
                 FROM memory_blackboard \
                 WHERE owner_id = $owner AND swarm_id = $partition AND topic = $section \
                   AND key = $key AND state = 'active' \
                 ORDER BY updated_at DESC LIMIT 1;",
                vec![
                    ("owner", value(owner)),
                    ("partition", value(BLACKBOARD_PARTITION)),
                    ("section", value(section)),
                    ("key", value(key)),
                ],
            )
            .await?;
        probed
            .into_iter()
            .next()
            .map(|row| {
                serde_json::from_value::<BlackboardEntry>(row).map_err(|error| {
                    SurrealError::Query(format!("cannot decode a blackboard entry: {error}"))
                })
            })
            .transpose()
    }

    // -- procedural memory ------------------------------------------------------

    /// Record one procedural outcome (plan §1's procedural row: executable
    /// memory with success stats). `success` bumps `success_count`, otherwise
    /// `failure_count`; confidence is recalculated with a Beta(3, 2) prior
    /// centered on the substrate's default 0.6, so repeated failures lower
    /// retrieval eligibility without overreacting to one early outcome.
    ///
    /// Returns whether an active procedural record was found and updated.
    pub async fn record_procedure_outcome(
        &self,
        owner: &str,
        record_id: &str,
        success: bool,
    ) -> SurrealResult<bool> {
        let (success_increment, failure_increment) = if success { (1i64, 0i64) } else { (0, 1) };
        let statement =
            "UPDATE memory_item SET success_count = success_count + $success_increment, \
               failure_count = failure_count + $failure_increment, \
               confidence = (success_count + $success_increment + 3.0) / \
                 (success_count + failure_count + $success_increment + $failure_increment + 5.0), \
               updated_at = time::now() \
             WHERE record_id = $rid AND owner_id = $owner \
               AND category = 'procedural' AND state = 'active' RETURN AFTER;";
        let updated: Vec<serde_json::Value> = self
            .engine
            .query_with(
                statement,
                vec![
                    ("success_increment", value(success_increment)),
                    ("failure_increment", value(failure_increment)),
                    ("rid", value(record_id)),
                    ("owner", value(owner)),
                ],
            )
            .await?;
        Ok(!updated.is_empty())
    }

    // -- hierarchical summaries ---------------------------------------------------

    /// Write one hierarchical summary node (plan §1's hierarchical-summaries
    /// row): `pillar = 'consolidation'`, `category = 'summary'`, the `level`
    /// in the summary tree, and the `covers` time range it summarizes.
    ///
    /// When `embedding` is `None` the crate's deterministic local embedder
    /// derives one, so the node is immediately recallable.
    ///
    /// Returns the Phoenix record id of the summary node.
    pub async fn write_summary(
        &self,
        owner: &str,
        level: i64,
        covers: &str,
        content: &str,
        embedding: Option<Vec<f32>>,
    ) -> SurrealResult<String> {
        let req = RememberRequest {
            owner: owner.to_string(),
            content: content.to_string(),
            pillar: "consolidation".to_string(),
            category: "summary".to_string(),
            level: Some(level),
            covers: Some(covers.to_string()),
            source_kind: Some("consolidation".to_string()),
            embedding,
            ..RememberRequest::default()
        };
        validate_request(&req)?;
        write_record(
            self,
            &req,
            "summary",
            "consolidation",
            "active",
            default_memory_type("summary"),
            None,
            None,
        )
        .await
    }

    // -- reads -----------------------------------------------------------------

    /// Read one of the owner's records as a substrate record.
    pub async fn get_record(
        &self,
        owner: &str,
        record_id: &str,
    ) -> SurrealResult<Option<MemoryRecord>> {
        if owner.trim().is_empty() || record_id.trim().is_empty() {
            return Err(SurrealError::Record(
                "memory read requires a non-blank owner and record id".into(),
            ));
        }
        let statement = format!("SELECT {RECORD_PROJECTION} FROM $id WHERE owner_id = $owner;");
        let probed: Vec<serde_json::Value> = self
            .engine
            .query_with(
                &statement,
                vec![("id", value(memory_id(record_id))), ("owner", value(owner))],
            )
            .await?;
        probed.into_iter().next().map(decode_record).transpose()
    }

    /// The owner's active records carrying a subject key (`about`), newest
    /// first.
    ///
    /// This is the explicit half of the reconciliation match ("same subject");
    /// the similarity half is [`Self::recall_hybrid`]'s semantic score.
    /// Corroboration provenance rows are excluded: they copy their target's
    /// subject, but they are evidence about an assertion, not assertions about
    /// the subject.
    pub async fn find_active_about(
        &self,
        owner: &str,
        about: &str,
        limit: usize,
    ) -> SurrealResult<Vec<MemoryRecord>> {
        let statement = format!(
            "SELECT {RECORD_PROJECTION} FROM memory_item \
             WHERE owner_id = $owner AND state = 'active' AND about = $about \
               AND (kind IS NONE OR kind != $corroboration_kind) \
             ORDER BY created_at DESC LIMIT $limit;"
        );
        let probed: Vec<serde_json::Value> = self
            .engine
            .query_with(
                &statement,
                vec![
                    ("owner", value(owner)),
                    ("about", value(about)),
                    ("limit", value(limit.clamp(1, 256) as i64)),
                    ("corroboration_kind", value(CORROBORATION_KIND)),
                ],
            )
            .await?;
        probed.into_iter().map(decode_record).collect()
    }

    // -- the lifecycle-job surface -------------------------------------------
    //
    // The six Wave-4 jobs are pure decision functions over a small read/write
    // surface. These methods keep that surface in the storage crate, where the
    // canonical rows live; every statement is owner-scoped and bounded.

    /// List the owner's records under optional filters (one generic listing for
    /// the jobs). Empty/`None` axes are unfiltered; results are oldest first.
    pub async fn list_records(
        &self,
        owner: &str,
        workspace: &str,
        project: &str,
        pillar: Option<&str>,
        category: Option<&str>,
        state: Option<&str>,
        about: Option<&str>,
        limit: usize,
    ) -> SurrealResult<Vec<MemoryRecord>> {
        if owner.trim().is_empty() {
            return Err(SurrealError::Record(
                "memory read requires a non-blank owner".into(),
            ));
        }
        let mut filters = String::from("owner_id = $owner");
        if !workspace.trim().is_empty() {
            filters.push_str(" AND workspace = $workspace");
        }
        if !project.trim().is_empty() {
            filters.push_str(" AND project = $project");
        }
        if pillar.is_some() {
            filters.push_str(" AND pillar = $pillar");
        }
        if category.is_some() {
            filters.push_str(" AND category = $category");
        }
        if state.is_some() {
            filters.push_str(" AND state = $state");
        }
        if about.is_some() {
            filters.push_str(" AND about = $about");
        }
        // Only fixed SQL fragments are interpolated; every value rides a bind.
        let statement = format!(
            "SELECT {RECORD_PROJECTION} FROM memory_item WHERE {filters} \
             ORDER BY created_at ASC LIMIT $limit;"
        );
        let probed: Vec<serde_json::Value> = self
            .engine
            .query_with(
                &statement,
                vec![
                    ("owner", value(owner)),
                    ("workspace", value(workspace)),
                    ("project", value(project)),
                    ("pillar", value(pillar.unwrap_or(""))),
                    ("category", value(category.unwrap_or(""))),
                    ("state", value(state.unwrap_or(""))),
                    ("about", value(about.unwrap_or(""))),
                    ("limit", value(limit.clamp(1, SCAN_LIMIT as usize) as i64)),
                ],
            )
            .await?;
        probed.into_iter().map(decode_record).collect()
    }

    /// List canonical records for a service read using optional workspace and state filters.
    pub async fn list_records_for_service(
        &self,
        owner: &str,
        workspace: Option<&str>,
        state: Option<&str>,
        limit: usize,
    ) -> SurrealResult<Vec<MemoryRecord>> {
        if owner.trim().is_empty() {
            return Err(SurrealError::Record(
                "memory read requires a non-blank owner".into(),
            ));
        }
        if owner.trim().is_empty() {
            return Err(SurrealError::Record(
                "memory read requires a non-blank owner".into(),
            ));
        }
        let mut filters = String::from("owner_id = $owner");
        if workspace.is_some_and(|value| !value.trim().is_empty()) {
            filters.push_str(" AND workspace = $workspace");
        }
        if state.is_some_and(|value| !value.trim().is_empty()) {
            filters.push_str(" AND state = $state");
        }
        let statement = format!(
            "SELECT {RECORD_PROJECTION} FROM memory_item WHERE {filters} \
             ORDER BY updated_at DESC LIMIT $limit;"
        );
        let probed: Vec<serde_json::Value> = self
            .engine
            .query_with(
                &statement,
                vec![
                    ("owner", value(owner)),
                    (
                        "workspace",
                        optional(workspace.filter(|value| !value.trim().is_empty())),
                    ),
                    (
                        "state",
                        optional(state.filter(|value| !value.trim().is_empty())),
                    ),
                    ("limit", value(limit.clamp(1, 2_000) as i64)),
                ],
            )
            .await?;
        probed.into_iter().map(decode_record).collect()
    }

    /// Stamp a record's lifecycle state (the consolidator's `derived` mark).
    /// Returns whether a row was updated.
    pub async fn set_state(
        &self,
        owner: &str,
        record_id: &str,
        state: &str,
    ) -> SurrealResult<bool> {
        let rows: Vec<serde_json::Value> = self
            .engine
            .query_with(
                "UPDATE memory_item SET state = $state, updated_at = time::now() \
                 WHERE record_id = $rid AND owner_id = $owner RETURN AFTER;",
                vec![
                    ("state", value(state)),
                    ("rid", value(record_id)),
                    ("owner", value(owner)),
                ],
            )
            .await?;
        Ok(!rows.is_empty())
    }

    /// Close a record tri-temporally without writing a replacement:
    /// `state = 'superseded'`, `valid_until`/`valid_to = at`, and the house
    /// `superseded_by` back-pointer when a successor is named.
    pub async fn close_record(
        &self,
        owner: &str,
        record_id: &str,
        successor: Option<&str>,
        at: &str,
    ) -> SurrealResult<bool> {
        let at = parse_datetime(at)?;
        let rows: Vec<serde_json::Value> = self
            .engine
            .query_with(
                "UPDATE memory_item SET state = 'superseded', valid_until = $at, \
                 valid_to = $at, superseded_by = $successor, updated_at = time::now() \
                 WHERE record_id = $rid AND owner_id = $owner AND state != 'forgotten' \
                 RETURN AFTER;",
                vec![
                    ("at", value(at)),
                    ("successor", optional(successor)),
                    ("rid", value(record_id)),
                    ("owner", value(owner)),
                ],
            )
            .await?;
        Ok(!rows.is_empty())
    }

    /// Write one `linked_to` edge with an explicit confidence, returning a
    /// stable edge key. Both endpoints must belong to the owner.
    pub async fn link_records(
        &self,
        owner: &str,
        from_id: &str,
        to_id: &str,
        kind: &str,
        confidence: f64,
    ) -> SurrealResult<String> {
        if !ASSOCIATION_KINDS.contains(&kind) {
            return Err(SurrealError::Record(format!(
                "unknown association kind `{kind}` (expected one of {})",
                ASSOCIATION_KINDS.join(", ")
            )));
        }
        self.engine
            .execute_with(
                "RELATE $from->linked_to->$to \
                 SET kind = $kind, confidence = $confidence, at = time::now(), \
                     owner_id = $owner, scope = $scope;",
                vec![
                    ("from", value(memory_id(from_id))),
                    ("to", value(memory_id(to_id))),
                    ("kind", value(kind)),
                    ("confidence", value(confidence.clamp(0.0, 1.0))),
                    ("owner", value(owner)),
                    ("scope", value("global")),
                ],
            )
            .await?;
        Ok(format!("{from_id}->{kind}->{to_id}"))
    }

    /// The `linked_to` edges leaving one record, newest first.
    pub async fn links_from(
        &self,
        owner: &str,
        record_id: &str,
        kind: Option<&str>,
    ) -> SurrealResult<Vec<AssociationRow>> {
        let statement = if kind.is_some() {
            "SELECT in, out, kind, confidence, at FROM linked_to \
             WHERE in = $from AND owner_id = $owner AND kind = $kind \
             ORDER BY at DESC LIMIT 256;"
        } else {
            "SELECT in, out, kind, confidence, at FROM linked_to \
             WHERE in = $from AND owner_id = $owner ORDER BY at DESC LIMIT 256;"
        };
        let rows: Vec<serde_json::Value> = self
            .engine
            .query_with(
                statement,
                vec![
                    ("from", value(memory_id(record_id))),
                    ("owner", value(owner)),
                    ("kind", value(kind.unwrap_or(""))),
                ],
            )
            .await?;
        Ok(rows
            .into_iter()
            .map(|row| AssociationRow {
                from: record_key(row.get("in")),
                to: record_key(row.get("out")),
                kind: row
                    .get("kind")
                    .and_then(|value| value.as_str())
                    .unwrap_or("")
                    .to_string(),
                confidence: row
                    .get("confidence")
                    .and_then(|value| value.as_f64())
                    .unwrap_or(0.7),
                at: row
                    .get("at")
                    .and_then(|value| value.as_str())
                    .map(str::to_string),
            })
            .collect())
    }

    /// A record's recent recall traces, newest first (the reflector's inputs
    /// and the metamemory "what have I been thinking about" aggregation).
    pub async fn recent_traces(
        &self,
        owner: &str,
        record_id: &str,
        limit: usize,
    ) -> SurrealResult<Vec<RecallTraceRow>> {
        let rows: Vec<serde_json::Value> = self
            .engine
            .query_with(
                "SELECT query, rank, at, in AS session FROM recalled \
                 WHERE out = $item AND owner_id = $owner ORDER BY at DESC LIMIT $limit;",
                vec![
                    ("item", value(memory_id(record_id))),
                    ("owner", value(owner)),
                    ("limit", value(limit.clamp(1, SCAN_LIMIT as usize) as i64)),
                ],
            )
            .await?;
        Ok(rows
            .into_iter()
            .map(|row| RecallTraceRow {
                record_id: record_id.to_string(),
                query: row
                    .get("query")
                    .and_then(|value| value.as_str())
                    .unwrap_or("")
                    .to_string(),
                rank: row
                    .get("rank")
                    .and_then(|value| value.as_i64())
                    .unwrap_or(0),
                at: row
                    .get("at")
                    .and_then(|value| value.as_str())
                    .map(str::to_string),
                session: row.get("session").map(|value| record_key(Some(value))),
            })
            .collect())
    }

    /// Refresh a record's decay anchor (the forgetter's "keep + refresh").
    pub async fn touch(&self, owner: &str, record_id: &str) -> SurrealResult<bool> {
        let rows: Vec<serde_json::Value> = self
            .engine
            .query_with(
                "UPDATE memory_item SET last_reinforced_at = time::now(), \
                 accessed_at = time::now(), access_count += 1, updated_at = time::now() \
                 WHERE record_id = $rid AND owner_id = $owner RETURN AFTER;",
                vec![("rid", value(record_id)), ("owner", value(owner))],
            )
            .await?;
        Ok(!rows.is_empty())
    }

    /// Write one hierarchical summary by its *named* level
    /// (`turn-set` / `session` / `week` / `project`), keeping the numeric
    /// `level` column for ordered range queries and the name in `about`.
    pub async fn write_summary_named(
        &self,
        owner: &str,
        level_name: &str,
        covers: &str,
        content: &str,
        embedding: Option<Vec<f32>>,
    ) -> SurrealResult<String> {
        let level: i64 = match level_name {
            "turn-set" | "turn_set" => 0,
            "session" => 1,
            "week" => 2,
            "project" => 3,
            _ => 1,
        };
        let req = RememberRequest {
            owner: owner.to_string(),
            content: content.to_string(),
            category: "summary".to_string(),
            about: Some(level_name.to_string()),
            level: Some(level),
            covers: Some(covers.to_string()),
            embedding,
            ..RememberRequest::default()
        };
        self.remember(&req).await
    }

    /// The decay candidates as full canonical records (the Forgetter needs
    /// `salience` and `created_at`, which the compact [`Self::stale`] listing
    /// omits). Same one-round-trip LET-chain, filtered in Rust, owner-scoped.
    pub async fn stale_records(
        &self,
        owner: &str,
        older_than: &str,
        min_reinforcement: i64,
        limit: usize,
    ) -> SurrealResult<Vec<MemoryRecord>> {
        let older_than = parse_datetime(older_than)?;
        let window = parse_duration(DEFAULT_REINFORCEMENT_WINDOW)?;
        #[derive(Debug, Default, Deserialize)]
        struct Envelope {
            #[serde(default)]
            candidates: Vec<serde_json::Value>,
            #[serde(default)]
            recent: Vec<serde_json::Value>,
        }
        let statement = format!(
            "LET $cands = (SELECT {RECORD_PROJECTION} FROM memory_item \
             WHERE owner_id = $owner AND state = 'active' AND created_at < $older_than \
             LIMIT {SCAN_LIMIT}); \
             LET $recent = (SELECT out AS item FROM {recalled} \
             WHERE owner_id = $owner AND at > time::now() - $window LIMIT {SCAN_LIMIT}); \
             RETURN {{ candidates: $cands, recent: $recent }};",
            recalled = MEMORY_RECALLED_EDGE_TABLE,
        );
        let probed: Vec<serde_json::Value> = self
            .engine
            .query_with_at(
                &statement,
                vec![
                    ("owner", value(owner)),
                    ("older_than", value(older_than)),
                    ("window", value(window)),
                ],
                2,
            )
            .await?;
        let envelope: Envelope = probed
            .first()
            .cloned()
            .map(serde_json::from_value)
            .transpose()
            .map_err(|error| {
                SurrealError::Query(format!("cannot decode the stale listing: {error}"))
            })?
            .unwrap_or_default();
        let mut reinforcements: std::collections::HashMap<String, i64> =
            std::collections::HashMap::new();
        for row in &envelope.recent {
            let key = record_key(row.get("item"));
            if !key.is_empty() {
                *reinforcements.entry(key).or_insert(0) += 1;
            }
        }
        let mut records = Vec::new();
        for row in envelope.candidates {
            let record = decode_record(row)?;
            let hits = reinforcements.get(&record.id).copied().unwrap_or(0);
            if hits < min_reinforcement {
                records.push(record);
            }
            if records.len() >= limit {
                break;
            }
        }
        Ok(records)
    }
}

// ---------------------------------------------------------------------------
// The recall statement's output shapes and the blend
// ---------------------------------------------------------------------------

/// One BM25 candidate, as the lexical half returns it.
#[derive(Debug, Clone, Deserialize)]
struct LexicalCandidate {
    #[serde(default)]
    id: String,
    #[serde(default)]
    bm25: Option<f64>,
}

/// One KNN candidate, as the vector half returns it. `similarity` is the v4
/// cosine similarity (`1` = identical); `distance` is the KNN cosine distance
/// (`1 - similarity`) kept as the equivalent fallback.
#[derive(Debug, Clone, Deserialize)]
struct VectorCandidate {
    #[serde(default)]
    id: String,
    #[serde(default)]
    similarity: Option<f64>,
    #[serde(default)]
    distance: Option<f64>,
}

/// One hydrated record with its graph context, as the hydration half returns it.
#[derive(Debug, Clone, Deserialize)]
struct RecallRow {
    #[serde(default)]
    record_id: String,
    #[serde(default)]
    content: String,
    #[serde(default)]
    pillar: Option<String>,
    #[serde(default)]
    category: Option<String>,
    #[serde(default)]
    confidence: Option<f64>,
    #[serde(default)]
    trust: Option<f64>,
    #[serde(default)]
    salience: Option<f64>,
    #[serde(default)]
    success_count: Option<i64>,
    #[serde(default)]
    failure_count: Option<i64>,
    #[serde(default)]
    covers: Option<String>,
    #[serde(default)]
    about: Option<String>,
    #[serde(default)]
    source_kind: Option<String>,
    #[serde(default)]
    created_at: Option<String>,
    #[serde(default)]
    associations: Option<Vec<String>>,
    #[serde(default)]
    rel_links: Option<Vec<String>>,
}

/// One recent recall trace, as the trace scan returns it.
#[derive(Debug, Clone, Deserialize)]
struct TraceRow {
    #[serde(default)]
    record_id: Option<String>,
}

/// The statement's `RETURN { ... }` value.
#[derive(Debug, Clone, Deserialize)]
struct RecallEnvelope {
    #[serde(default)]
    lexical: Vec<LexicalCandidate>,
    #[serde(default)]
    vector: Vec<VectorCandidate>,
    #[serde(default)]
    records: Vec<RecallRow>,
    #[serde(default)]
    traces: Vec<TraceRow>,
}

/// `Some(text)` when the tenancy stamp is set, `None` when the axis is
/// unfiltered.
fn non_empty(text: &str) -> Option<&str> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

/// The record's deduplicated neighbour keys from BOTH association edges
/// (incoming and outgoing alike), excluding the record itself (a multi-hop walk
/// can return to its origin).
fn graph_context(row: &RecallRow) -> Vec<String> {
    let mut context: Vec<String> = Vec::new();
    for link in row
        .associations
        .iter()
        .flatten()
        .chain(row.rel_links.iter().flatten())
    {
        let key = clean_record_key(link);
        if key != row.record_id && !key.is_empty() && !context.contains(&key) {
            context.push(key);
        }
    }
    context
}

/// The deterministic weighted blend over the statement's candidate arrays. See
/// [`MemorySubstrate::recall_hybrid`] for the model and the v4 cosine
/// semantics.
fn blend(query: &RecallQuery, envelope: RecallEnvelope, limit: usize) -> Vec<RecallHit> {
    let lexical: HashMap<String, f64> = envelope
        .lexical
        .iter()
        .filter_map(|candidate| candidate.bm25.map(|bm25| (candidate.id.clone(), bm25)))
        .collect();
    let max_bm25 = lexical
        .values()
        .copied()
        .fold(0.0f64, |best, bm25| best.max(bm25));
    let vector: HashMap<String, &VectorCandidate> = envelope
        .vector
        .iter()
        .map(|candidate| (candidate.id.clone(), candidate))
        .collect();
    let records: HashMap<String, RecallRow> = envelope
        .records
        .into_iter()
        .map(|record| (record.record_id.clone(), record))
        .collect();
    let mut reinforcements: HashMap<String, i64> = HashMap::new();
    for trace in envelope.traces {
        if let Some(record_id) = trace.record_id {
            *reinforcements.entry(record_id).or_insert(0) += 1;
        }
    }

    let mut weights = [
        query.weights.vector.max(0.0),
        query.weights.text.max(0.0),
        query.weights.graph.max(0.0),
    ];
    let total = weights[0] + weights[1] + weights[2];
    weights = if total <= f32::EPSILON {
        [1.0f32 / 3.0; 3]
    } else {
        [weights[0] / total, weights[1] / total, weights[2] / total]
    };

    // The candidate union: lexical candidates first, then vector-only ones.
    // Duplicates are dropped in place. Candidates the hydration dropped
    // (out of scope, retired, missing) have no record and are excluded.
    let mut union: Vec<String> = Vec::with_capacity(lexical.len() + vector.len());
    for id in lexical.keys().chain(vector.keys()) {
        if !union.contains(id) {
            union.push(id.clone());
        }
    }

    let mut hits: Vec<RecallHit> = union
        .into_iter()
        .filter_map(|id| {
            let record = records.get(&id)?;
            // v4 cosine semantics: the engine's `vector::similarity::cosine`
            // IS the similarity (1 = identical, -1 = opposite). Clamp into
            // [0, 1]; the clamp floors the negative similarities two
            // anti-aligned embeddings can produce. The distance fallback is
            // the 3.x spelling: cosine distance = 1 - cosine similarity.
            let semantic = match vector.get(&id).copied() {
                Some(candidate) => match candidate.similarity {
                    Some(similarity) => similarity.clamp(0.0, 1.0) as f32,
                    None => match candidate.distance {
                        Some(distance) => (1.0 - distance).clamp(0.0, 1.0) as f32,
                        None => 0.0,
                    },
                },
                None => 0.0,
            };
            let text_score = match (lexical.get(&id).copied(), max_bm25 > 0.0) {
                (Some(bm25), true) => (bm25 / max_bm25).clamp(0.0, 1.0) as f32,
                _ => 0.0,
            };
            let associations = graph_context(record);
            let graph_score = (associations.len().min(GRAPH_SCORE_SATURATION) as f32)
                / GRAPH_SCORE_SATURATION as f32;
            let base = weights[0] * semantic + weights[1] * text_score + weights[2] * graph_score;
            // The trust/confidence prior (plan §3's confidence term, folded
            // into a bounded multiplier in [0.5, 1.0]) and the reinforcement
            // boost (plan §3's metamemory term, at most +20%).
            let confidence = record
                .confidence
                .unwrap_or(DEFAULT_CONFIDENCE)
                .clamp(0.0, 1.0);
            let trust = record.trust.unwrap_or(DEFAULT_TRUST).clamp(0.0, 1.0);
            let prior = 0.5 + 0.25 * confidence as f32 + 0.25 * trust as f32;
            let recent = reinforcements.get(&id).copied().unwrap_or(0).min(5);
            let boost = 1.0 + 0.04 * recent as f32;
            let score = (base * prior * boost).clamp(0.0, 1.0);
            Some(RecallHit {
                record_id: record.record_id.clone(),
                text: record.content.clone(),
                score,
                pillar: record.pillar.clone().unwrap_or_else(default_pillar),
                category: record.category.clone().unwrap_or_else(default_category),
                confidence,
                trust,
                source: record
                    .source_kind
                    .clone()
                    .unwrap_or_else(|| "unknown".into()),
                at: record.created_at.clone().unwrap_or_default(),
                associations,
                reinforcement: reinforcements.get(&id).copied().unwrap_or(0),
                salience: record.salience.unwrap_or(DEFAULT_SALIENCE).clamp(0.0, 1.0),
                success_count: record.success_count.unwrap_or(0).max(0),
                failure_count: record.failure_count.unwrap_or(0).max(0),
                covers: record.covers.clone(),
                about: record.about.clone(),
            })
        })
        .collect();

    hits.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.record_id.cmp(&b.record_id))
    });
    hits.truncate(limit);
    hits
}
