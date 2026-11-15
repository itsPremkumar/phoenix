//! The memory service: one record store for every kind of agent memory.
//!
//! The service owns the *persistence and retrieval* of memories. It does not own the
//! policy of when to write them (that belongs to the agent loop) nor the meaning of a
//! memory (that belongs to the model). What it does own is the contract the
//! specification asks for: typed records, stable identifiers, provenance, temporal
//! metadata, relevance signals, deduplication, conflict detection, confidence and
//! uncertainty, expiration, consolidation, context budgeting, invalidation, isolation
//! and inspection.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use phoenix_core::{MemoryId, PhoenixError, Result};
use phoenix_security::Redactor;
use phoenix_storage_surrealdb::{MemoryRepository, MemoryRow, PendingMemoryProposalRow};
use serde::{Deserialize, Serialize};

use crate::content_hash;
use crate::policy::{Affect, MemoryState, Provenance, ProvenanceSource, RelationKind};
use crate::types::MemoryType;

/// Classification of a stored memory.
///
/// This is the original, coarse classification. It is kept because it is part of the
/// public API and because it still describes the *shape* of a record. The fine-grained
/// classification is [`MemoryType`], which every record now carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryKind {
    Semantic,
    Episodic,
    Procedural,
    Declarative,
}

impl MemoryKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            MemoryKind::Semantic => "semantic",
            MemoryKind::Episodic => "episodic",
            MemoryKind::Procedural => "procedural",
            MemoryKind::Declarative => "declarative",
        }
    }

    pub fn parse(s: &str) -> MemoryKind {
        match s {
            "episodic" => MemoryKind::Episodic,
            "procedural" => MemoryKind::Procedural,
            "declarative" => MemoryKind::Declarative,
            _ => MemoryKind::Semantic,
        }
    }

    /// The fine-grained type this kind belongs to.
    pub fn memory_type(&self) -> MemoryType {
        match self {
            MemoryKind::Semantic => MemoryType::Semantic,
            MemoryKind::Episodic => MemoryType::Episodic,
            MemoryKind::Procedural => MemoryType::Procedural,
            MemoryKind::Declarative => MemoryType::Declarative,
        }
    }
}

/// A single memory record as exposed to callers.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryItem {
    pub id: String,
    /// The fine-grained memory type.
    pub memory_type: MemoryType,
    /// The coarse kind, kept for compatibility with the original API.
    pub kind: MemoryKind,
    pub scope: String,
    pub workspace: Option<String>,
    pub agent_id: Option<String>,
    /// A stable key inside the scope. A keyed record is updated in place.
    pub key: Option<String>,
    pub content: String,
    pub summary: Option<String>,
    pub tags: Vec<String>,
    pub source_kind: Option<String>,
    pub source_ref: Option<String>,
    pub confidence: f64,
    pub salience: f64,
    /// How much the record matters, independent of how relevant it is right now.
    pub importance: f64,
    /// How unsure the system is about the record, in `[0, 1]`.
    pub uncertainty: f64,
    /// The emotional tone of the record.
    pub affect: Affect,
    /// The lifecycle state of the record.
    pub state: MemoryState,
    /// The chain of sources that produced the record.
    pub provenance: Provenance,
    /// When the record started being true.
    pub valid_from: Option<String>,
    /// When the record stopped being true.
    pub valid_to: Option<String>,
    /// When the system learned the record.
    pub observed_at: Option<String>,
    /// The last time the record was retrieved.
    pub accessed_at: Option<String>,
    /// How often the record has been retrieved.
    pub access_count: i64,
    /// How many times a procedure was followed successfully.
    pub success_count: i64,
    /// How many times a procedure was followed unsuccessfully.
    pub failure_count: i64,
    /// When the record was last used. This resets its decay.
    pub last_reinforced_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub expires_at: Option<String>,
    pub content_hash: Option<String>,
    /// Whether a vector is stored for the record.
    pub embedded: bool,
}

/// A search result with its relevance signals.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchHit {
    pub item: MemoryItem,
    /// Score in [0,1] combining keyword presence and salience; higher is better.
    pub score: f64,
}

pub use phoenix_storage_surrealdb::records::PendingMemoryProposal;

/// A node in the memory tree.
///
/// The tree is a *view* over the flat memory table, not a second storage system. It
/// answers "what is in here?" without a text query, which is the question a tree
/// answers and a search cannot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryTreeNode {
    /// The label of this node: a scope, a kind, a tag, or an item identifier.
    pub label: String,
    /// How deep in the tree this node sits.
    pub level: TreeLevel,
    /// How many items this node covers, including everything beneath it.
    pub count: usize,
    pub children: Vec<MemoryTreeNode>,
}

/// The levels of the memory tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TreeLevel {
    Scope,
    Kind,
    Tag,
    Item,
}

impl TreeLevel {
    pub fn as_str(&self) -> &'static str {
        match self {
            TreeLevel::Scope => "scope",
            TreeLevel::Kind => "kind",
            TreeLevel::Tag => "tag",
            TreeLevel::Item => "item",
        }
    }
}

/// The most items a tree request may consider.
pub const MAX_TREE_ITEMS: usize = 1_000;
/// The deepest tree a request may produce.
pub const MAX_TREE_DEPTH: usize = 4;

impl MemoryService {
    /// The authenticated owner bound to the underlying repository, defaulting
    /// to `"local"` on un-scoped or SQLite compatibility stores.
    pub fn owner_id(&self) -> String {
        self.store
            .repository_owner_id()
            .unwrap_or("local")
            .to_string()
    }

    async fn prepare_substrate_request(
        &self,
        mut request: phoenix_storage_surrealdb::memory_substrate::RememberRequest,
    ) -> Result<phoenix_storage_surrealdb::memory_substrate::RememberRequest> {
        let memory_type = request
            .memory_type
            .as_deref()
            .and_then(MemoryType::parse)
            .unwrap_or_else(|| match request.category.as_str() {
                "episodic" => MemoryType::Episodic,
                "context" => MemoryType::Working,
                "instructions" => MemoryType::Prospective,
                "procedural" => MemoryType::Procedural,
                "summary" => MemoryType::Summary,
                "identity" => MemoryType::Agent,
                "case" => MemoryType::Knowledge,
                _ => MemoryType::Semantic,
            });
        if !self.capture_enabled(memory_type) {
            return Err(PhoenixError::Unavailable(format!(
                "capture is disabled for {} memory by policy",
                memory_type.as_str()
            )));
        }

        validate_memory_identifier(&self.redactor, "about", request.about.as_deref())?;
        validate_memory_identifier(&self.redactor, "project", request.project.as_deref())?;
        validate_memory_identifier(&self.redactor, "predicate", request.predicate.as_deref())?;

        let raw_content = if request.content.trim().is_empty() {
            request
                .source_span
                .clone()
                .unwrap_or_else(|| request.content.clone())
        } else {
            request.content.clone()
        };
        let explicit_span = request
            .source_span
            .as_deref()
            .map(|span| self.redactor.redact(span));

        // Reuse the public write path's validation/redaction for content and
        // stable source identifiers before handing data to the substrate.
        let screened = sanitize_memory_write(
            MemoryWrite {
                memory_type: Some(memory_type),
                scope: request.workspace.clone(),
                content: raw_content,
                summary: request.summary.clone(),
                tags: request.tags.clone(),
                source_kind: request.source_kind.clone(),
                source_ref: request.source_ref.clone(),
                confidence: Some(request.confidence),
                salience: Some(request.salience),
                valid_from: request.valid_from.clone(),
                valid_to: request.valid_until.clone(),
                ..MemoryWrite::default()
            },
            &self.redactor,
        )?;
        request.content = screened.content.clone();
        request.memory_type = Some(memory_type.as_str().to_string());
        request.source_span = explicit_span.or(Some(screened.content));
        request.scope = screened.scope.clone();
        request.summary = screened.summary;
        request.tags = screened.tags;
        request.source_kind = screened.source_kind;
        request.source_ref = screened.source_ref;
        request.workspace = screened.scope;
        request.valid_from = screened.valid_from;
        request.valid_until = screened.valid_to;
        if let Some(object) = request.object.as_mut() {
            *object = self.redactor.redact(object);
        }
        if let Some(trigger_when) = request.trigger_when.as_mut() {
            *trigger_when = self.redactor.redact_json(trigger_when);
        }
        if let Some(steps) = request.steps.as_mut() {
            for step in steps.iter_mut() {
                *step = self.redactor.redact_json(step);
            }
        }

        if request.valid_until.is_none() {
            let policy = self.read_memory_policy();
            let retention_days = policy
                .type_days
                .get(memory_type.as_str())
                .copied()
                .or_else(|| policy.global_days.filter(|days| *days > 0))
                .unwrap_or_else(|| memory_type.default_retention_days());
            if retention_days > 0 {
                request.valid_until = Some(
                    (chrono::Utc::now() + chrono::Duration::days(retention_days as i64))
                        .to_rfc3339(),
                );
            }
        }
        if request.embedding.is_none() {
            if let Some(embedder) = self.embedder.as_ref() {
                request.embedding = embedder.embed(&request.content).await.ok();
            }
        }
        Ok(request)
    }

    /// Write a typed record through the canonical substrate when the backing
    /// repository supports it. Input is screened with the same capture policy
    /// and redactor as the compatibility memory writer, while the repository
    /// supplies the authoritative owner scope.
    pub async fn remember_substrate_record(
        &self,
        request: phoenix_storage_surrealdb::memory_substrate::RememberRequest,
    ) -> Result<String> {
        let request = self.prepare_substrate_request(request).await?;
        self.store.remember_substrate_record(&request).await
    }

    /// Write a typed record through the canonical substrate, running first-write
    /// reconciliation (`lifecycle_jobs::reconciler`) when `about` is non-empty
    /// and the record is a reconcilable semantic assertion (`knowledge`,
    /// `identity`, `instructions`, `procedural`, `case`) above the calibration
    /// floor.
    ///
    /// Episodic, context, and summary records are append-only or replaced by
    /// dedicated primitives, so they go directly through `remember_substrate_record`.
    pub async fn reconcile_or_remember_substrate_record(
        &self,
        request: phoenix_storage_surrealdb::memory_substrate::RememberRequest,
    ) -> Result<crate::lifecycle_jobs::reconciler::ReconcileOutcome> {
        use crate::lifecycle_jobs::reconciler::{normalize, ReconcileMode, ReconcileOutcome};
        use phoenix_storage_surrealdb::memory_substrate::ReconcileMode as SubstrateMode;

        let mut request = self.prepare_substrate_request(request).await?;
        let reconcilable_category = !matches!(
            request.category.as_str(),
            "episodic" | "context" | "summary"
        );
        let about = request
            .about
            .as_deref()
            .map(str::trim)
            .filter(|about| !about.is_empty())
            .map(str::to_string);
        let above_floor =
            request.confidence >= phoenix_storage_surrealdb::memory_substrate::CALIBRATION_FLOOR;
        if reconcilable_category && above_floor {
            if let (Some(substrate), Some(about_key)) = (self.substrate(), about) {
                let owner = self.owner_id();
                if !request.owner.trim().is_empty() && request.owner.trim() != owner {
                    return Err(PhoenixError::Config(
                        "memory record owner does not match the repository scope".into(),
                    ));
                }
                request.owner = owner.clone();
                let candidates = substrate
                    .list_records(
                        &owner,
                        request.workspace.as_deref().unwrap_or(""),
                        "",
                        None,
                        None,
                        Some("active"),
                        Some(&about_key),
                        32,
                    )
                    .await
                    .map_err(PhoenixError::from)?;
                let head = candidates
                    .into_iter()
                    .filter(|row| {
                        row.state == "active"
                            && match request.workspace.as_deref().filter(|w| !w.is_empty()) {
                                Some(ws) => row.workspace.as_deref().unwrap_or("") == ws,
                                None => true,
                            }
                    })
                    .max_by(|a, b| a.created_at.cmp(&b.created_at));
                if let Some(head) = head {
                    if normalize(&request.content) == normalize(&head.content) {
                        return Ok(ReconcileOutcome {
                            mode: ReconcileMode::Skipped,
                            existing_record_id: Some(head.id),
                            new_record_id: None,
                            uncertainty_record_id: None,
                            superseded_record_id: None,
                        });
                    }
                    let outcome = substrate
                        .reconcile(&request, &head.id)
                        .await
                        .map_err(PhoenixError::from)?;
                    let mode = match outcome.mode {
                        SubstrateMode::Uncertainty => ReconcileMode::Uncertainty,
                        SubstrateMode::Superseded | SubstrateMode::Gated => {
                            ReconcileMode::Superseded
                        }
                    };
                    return Ok(ReconcileOutcome {
                        mode,
                        existing_record_id: outcome.superseded_record_id.clone().or(Some(head.id)),
                        new_record_id: Some(outcome.new_record_id),
                        uncertainty_record_id: outcome.uncertainty_record_id,
                        superseded_record_id: outcome.superseded_record_id,
                    });
                }
            }
        }
        let id = self.store.remember_substrate_record(&request).await?;
        Ok(ReconcileOutcome::committed(Some(id)))
    }

    /// Soft-forget a record (`state = 'forgotten'`) in the canonical substrate or
    /// compatibility repository. Records remain available for audit and export.
    ///
    /// Substrate hosts forget through the substrate's guarded soft-forget, which
    /// refuses already-forgotten records. Compatibility backends patch through the
    /// legacy state writer, so this method mirrors the same guard itself: an
    /// unknown or already-withdrawn id reports `false` instead of a second
    /// success.
    pub async fn forget_substrate_or_invalidate(&self, id: &str) -> Result<bool> {
        if let Some(forgotten) = self.store.forget_substrate_record(id).await? {
            return Ok(forgotten);
        }
        // Compatibility fallback: only a live withdrawal counts. A record that is
        // missing or already `forgotten` must not report a fresh success.
        match self.get(id).await? {
            Some(item) if item.state != MemoryState::Forgotten => {
                self.invalidate(id, MemoryState::Forgotten).await
            }
            _ => Ok(false),
        }
    }

    /// Replace the active working-context snapshot for one thread. The storage
    /// repository binds the owner; this method applies capture policy, redaction,
    /// embedding and a bounded default session lifetime before writing.
    pub async fn replace_working_context_record(
        &self,
        thread_id: &str,
        mut request: phoenix_storage_surrealdb::memory_substrate::RememberRequest,
    ) -> Result<String> {
        if !self.capture_enabled(MemoryType::Working) {
            return Err(PhoenixError::Unavailable(
                "capture is disabled for working memory by policy".into(),
            ));
        }
        let screened = sanitize_memory_write(
            MemoryWrite {
                memory_type: Some(MemoryType::Working),
                scope: request.workspace.clone(),
                content: request.content.clone(),
                summary: request.summary.clone(),
                tags: request.tags.clone(),
                source_kind: request.source_kind.clone(),
                source_ref: request.source_ref.clone(),
                valid_from: request.valid_from.clone(),
                valid_to: request.valid_until.clone(),
                ..MemoryWrite::default()
            },
            &self.redactor,
        )?;
        request.content = screened.content;
        request.summary = screened.summary;
        request.tags = screened.tags;
        request.source_kind = screened.source_kind;
        request.source_ref = screened.source_ref;
        request.workspace = screened.scope;
        request.valid_from = screened.valid_from;
        request.valid_until = screened
            .valid_to
            .or_else(|| Some((chrono::Utc::now() + chrono::Duration::hours(24)).to_rfc3339()));
        if request.embedding.is_none() {
            if let Some(embedder) = self.embedder.as_ref() {
                request.embedding = embedder.embed(&request.content).await.ok();
            }
        }
        self.store
            .replace_working_context_record(thread_id, &request)
            .await
    }

    /// Promote a bounded sensory frame into the canonical substrate as an
    /// immutable episodic observation (`pillar = 'experiential'`,
    /// `category = 'episodic'`, `source_kind = 'sensory'`).
    ///
    /// Raw blobs are never stored in `memory_item`; only a redacted, bounded
    /// text summary (capped at 4 KiB) is persisted.
    pub async fn promote_sensory_frame(
        &self,
        frame_id: &str,
        modality: &str,
        summary: &str,
        about: Option<&str>,
        workspace: &str,
    ) -> Result<String> {
        let frame_id = frame_id.trim();
        if frame_id.is_empty() {
            return Err(PhoenixError::Invalid(
                "sensory frame promotion requires a non-empty frame_id".into(),
            ));
        }
        let modality = modality.trim();
        let modality_tag = if modality.is_empty() {
            "modality:text".to_string()
        } else {
            format!("modality:{modality}")
        };
        let redacted = self.redactor.redact(summary.trim());
        let bounded = truncate_utf8(&redacted, 4096).to_string();
        if bounded.is_empty() {
            return Err(PhoenixError::Invalid(
                "sensory frame summary must not be empty".into(),
            ));
        }
        let ws = if workspace.trim().is_empty() {
            "workspace".to_string()
        } else {
            workspace.trim().to_string()
        };
        let req = phoenix_storage_surrealdb::memory_substrate::RememberRequest {
            workspace: Some(ws),
            content: bounded.clone(),
            summary: Some(truncate_utf8(&bounded, 240).to_string()),
            pillar: "experiential".to_string(),
            category: "episodic".to_string(),
            about: about
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            source_kind: Some("sensory".to_string()),
            source_ref: Some(frame_id.to_string()),
            source_span: Some(bounded),
            tags: vec!["sensory".to_string(), modality_tag],
            confidence: 0.7,
            trust: 0.5,
            salience: 0.6,
            ..Default::default()
        };
        self.remember_substrate_record(req).await
    }

    /// Capture a bounded milestone episode from a subagent batch, workflow step,
    /// or bot journal entry without writing high-frequency token stream noise.
    pub async fn record_milestone_episode(
        &self,
        source_kind: &str,
        source_ref: &str,
        summary: &str,
        about: Option<&str>,
        workspace: &str,
    ) -> Result<String> {
        let redacted = self.redactor.redact(summary.trim());
        let bounded = truncate_utf8(&redacted, 4096).to_string();
        if bounded.is_empty() {
            return Err(PhoenixError::Invalid(
                "milestone episode summary must not be empty".into(),
            ));
        }
        let ws = if workspace.trim().is_empty() {
            "workspace".to_string()
        } else {
            workspace.trim().to_string()
        };
        let kind = if source_kind.trim().is_empty() {
            "milestone"
        } else {
            source_kind.trim()
        };
        let req = phoenix_storage_surrealdb::memory_substrate::RememberRequest {
            workspace: Some(ws),
            content: bounded.clone(),
            summary: Some(truncate_utf8(&bounded, 240).to_string()),
            pillar: "experiential".to_string(),
            category: "episodic".to_string(),
            about: about
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            source_kind: Some(kind.to_string()),
            source_ref: if source_ref.trim().is_empty() {
                None
            } else {
                Some(source_ref.trim().to_string())
            },
            source_span: Some(bounded),
            tags: vec!["milestone".to_string(), kind.to_string()],
            confidence: 0.75,
            trust: 0.6,
            salience: 0.65,
            ..Default::default()
        };
        self.remember_substrate_record(req).await
    }

    /// Record a procedural execution outcome on the canonical substrate and, if
    /// repeated failures push the procedure's confidence below the calibration
    /// floor (`fail_count >= 3` and `confidence < 0.35`), synthesize a linked
    /// failure-recovery lesson (`pillar = 'experiential'`, `category = 'knowledge'`,
    /// `source_kind = 'failure_recovery'`) connected via a `supports` edge.
    ///
    /// Returns `(updated_confidence, optional_lesson_record_id)`.
    pub async fn record_procedural_outcome_with_lesson(
        &self,
        record_id: &str,
        succeeded: bool,
        failure_note: Option<&str>,
    ) -> Result<(f64, Option<String>)> {
        let Some(substrate) = self.substrate() else {
            return Err(PhoenixError::Unavailable(
                "the canonical memory substrate is unavailable on this backend".into(),
            ));
        };
        let owner = self.owner_id();
        let updated = substrate
            .record_procedure_outcome(&owner, record_id, succeeded)
            .await
            .map_err(PhoenixError::from)?;
        if !updated {
            return Err(PhoenixError::NotFound {
                entity: "procedural_memory".into(),
                id: record_id.to_string(),
            });
        }
        let record = substrate
            .get_record(&owner, record_id)
            .await
            .map_err(PhoenixError::from)?
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "procedural_memory".into(),
                id: record_id.to_string(),
            })?;
        let confidence = record.confidence;
        if !succeeded
            && record.fail_count >= 3
            && confidence < phoenix_storage_surrealdb::memory_substrate::CALIBRATION_FLOOR
        {
            let note = failure_note
                .map(|text| self.redactor.redact(text.trim()))
                .filter(|text| !text.is_empty())
                .unwrap_or_else(|| {
                    format!(
                        "Procedure `{}` failed {} times (confidence {:.2}); avoid repeating without preconditions.",
                        record.about.as_deref().unwrap_or(&record.id),
                        record.fail_count,
                        confidence
                    )
                });
            let lesson_req = phoenix_storage_surrealdb::memory_substrate::RememberRequest {
                owner: owner.clone(),
                workspace: record
                    .workspace
                    .clone()
                    .or_else(|| Some("workspace".into())),
                project: record.project.clone(),
                content: truncate_utf8(&note, 2048).to_string(),
                summary: Some(truncate_utf8(&note, 200).to_string()),
                pillar: "experiential".to_string(),
                category: "knowledge".to_string(),
                about: record.about.clone().or_else(|| Some(record.id.clone())),
                source_kind: Some("failure_recovery".to_string()),
                source_ref: Some(record.id.clone()),
                tags: vec![
                    "failure_recovery".to_string(),
                    "negative_knowledge".to_string(),
                ],
                confidence: 0.7,
                trust: 0.6,
                salience: 0.75,
                ..Default::default()
            };
            if let Ok(lesson_id) = self.remember_substrate_record(lesson_req).await {
                let _ = substrate
                    .link_records(&owner, &lesson_id, &record.id, "elaborates", 0.8)
                    .await;
                return Ok((confidence, Some(lesson_id)));
            }
        }
        Ok((confidence, None))
    }

    /// Build the memory tree, optionally rooted at one scope.
    ///
    /// The tree is bounded twice: by the number of items considered and by the depth
    /// rendered. A tree that grows without limit is not a summary, it is the whole
    /// store again.
    pub async fn tree(
        &self,
        scope: Option<&str>,
        max_depth: usize,
        max_items: usize,
    ) -> Result<MemoryTreeNode> {
        let max_depth = max_depth.clamp(1, MAX_TREE_DEPTH);
        let max_items = max_items.clamp(1, MAX_TREE_ITEMS);
        let rows = self
            .store
            .list_memory_records(
                &phoenix_storage_surrealdb::MemoryRecordFilter {
                    scope: scope.map(str::to_string),
                    state: Some(MemoryState::Active.as_str().to_string()),
                    live_only: true,
                    ..phoenix_storage_surrealdb::MemoryRecordFilter::default()
                },
                max_items.min(500),
            )
            .await?;
        let items: Vec<MemoryItem> = rows
            .into_iter()
            .map(try_row_to_item)
            .collect::<Result<Vec<_>>>()?
            .into_iter()
            .filter(|item| self.retrieval_enabled(item.memory_type))
            .collect();

        // Group by scope, then kind, then tag.
        let mut scopes: BTreeMap<String, BTreeMap<String, BTreeMap<String, Vec<&MemoryItem>>>> =
            BTreeMap::new();
        for item in &items {
            scopes
                .entry(item.scope.clone())
                .or_default()
                .entry(item.kind.as_str().to_string())
                .or_default()
                .entry(tag_bucket(item))
                .or_default()
                .push(item);
        }

        let mut children = Vec::new();
        for (scope_name, kinds) in scopes {
            let scope_count: usize = kinds
                .values()
                .map(|k| k.values().map(|items| items.len()).sum::<usize>())
                .sum();
            let mut kind_nodes = Vec::new();
            if max_depth >= 2 {
                for (kind_name, tags) in kinds {
                    let kind_count: usize = tags.values().map(Vec::len).sum();
                    let mut tag_nodes = Vec::new();
                    if max_depth >= 3 {
                        for (tag_name, tagged) in tags {
                            let tag_count = tagged.len();
                            let mut item_nodes = Vec::new();
                            if max_depth >= 4 {
                                for item in tagged {
                                    item_nodes.push(MemoryTreeNode {
                                        label: item.id.clone(),
                                        level: TreeLevel::Item,
                                        count: 1,
                                        children: Vec::new(),
                                    });
                                }
                            }
                            tag_nodes.push(MemoryTreeNode {
                                label: tag_name,
                                level: TreeLevel::Tag,
                                count: tag_count,
                                children: item_nodes,
                            });
                        }
                    }
                    kind_nodes.push(MemoryTreeNode {
                        label: kind_name,
                        level: TreeLevel::Kind,
                        count: kind_count,
                        children: tag_nodes,
                    });
                }
            }
            children.push(MemoryTreeNode {
                label: scope_name,
                level: TreeLevel::Scope,
                count: scope_count,
                children: kind_nodes,
            });
        }

        let total = items.len();
        Ok(MemoryTreeNode {
            label: scope.unwrap_or("all").to_string(),
            level: TreeLevel::Scope,
            count: total,
            children,
        })
    }
}

/// The tag bucket an item falls into. An item with no tags sits in one shared bucket
/// rather than in a bucket per item, which would make the tree a list.
fn tag_bucket(item: &MemoryItem) -> String {
    if item.tags.is_empty() {
        "untagged".to_string()
    } else {
        item.tags.join(",")
    }
}

/// Render a memory tree as an indented outline.
pub fn render_tree(node: &MemoryTreeNode, max_depth: usize) -> String {
    fn walk(node: &MemoryTreeNode, depth: usize, max_depth: usize, out: &mut String) {
        let indent = "  ".repeat(depth);
        out.push_str(&format!("{indent}{} ({})\n", node.label, node.count));
        if depth >= max_depth {
            return;
        }
        for child in &node.children {
            walk(child, depth + 1, max_depth, out);
        }
    }
    let mut output = String::new();
    walk(node, 0, max_depth, &mut output);
    output
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MemoryContext {
    pub text: String,
    pub memory_ids: Vec<String>,
}

/// Optional embedder used to rerank keyword candidates semantically.
///
/// The trait lives in `phoenix-models`, beside the other provider abstractions, and is
/// re-exported here so the memory crate's callers have one import.
pub use phoenix_models::embeddings::Embedder;

/// Cosine similarity between two equal-length vectors.
pub fn cosine(a: &[f32], b: &[f32]) -> f64 {
    phoenix_storage_surrealdb::records::memory_records::cosine(a, b)
}

/// A request to write one memory record.
///
/// Every field is optional except the content: the service fills the rest from the
/// memory type's policy, so a caller that only knows "this is a fact" does not have to
/// invent a retention window.
#[derive(Debug, Clone, Default)]
pub struct MemoryWrite {
    pub memory_type: Option<MemoryType>,
    pub scope: Option<String>,
    pub workspace: Option<String>,
    pub agent_id: Option<String>,
    pub key: Option<String>,
    pub content: String,
    pub summary: Option<String>,
    pub tags: Vec<String>,
    pub source_kind: Option<String>,
    pub source_ref: Option<String>,
    pub confidence: Option<f64>,
    pub salience: Option<f64>,
    pub importance: Option<f64>,
    pub uncertainty: Option<f64>,
    pub provenance: Provenance,
    pub valid_from: Option<String>,
    pub valid_to: Option<String>,
    /// The emotional tone of the record.
    pub affect: Affect,
    pub expires_at: Option<String>,
}

impl MemoryWrite {
    /// A write of `content` with the given type.
    pub fn new(memory_type: MemoryType, content: impl Into<String>) -> Self {
        MemoryWrite {
            memory_type: Some(memory_type),
            content: content.into(),
            ..MemoryWrite::default()
        }
    }

    /// A write in one scope.
    pub fn in_scope(mut self, scope: impl Into<String>) -> Self {
        self.scope = Some(scope.into());
        self
    }

    /// A write with a stable key inside its scope.
    pub fn with_key(mut self, key: impl Into<String>) -> Self {
        self.key = Some(key.into());
        self
    }

    /// A write with a provenance chain.
    pub fn with_provenance(mut self, provenance: Provenance) -> Self {
        self.provenance = provenance;
        self
    }

    /// A write with a summary.
    pub fn with_summary(mut self, summary: impl Into<String>) -> Self {
        self.summary = Some(summary.into());
        self
    }
}

fn validate_memory_identifier(redactor: &Redactor, field: &str, value: Option<&str>) -> Result<()> {
    if value.is_some_and(|value| redactor.redact(value) != value) {
        return Err(PhoenixError::Invalid(format!(
            "memory {field} must not contain credential-shaped content"
        )));
    }
    Ok(())
}

fn sanitize_memory_write(mut request: MemoryWrite, redactor: &Redactor) -> Result<MemoryWrite> {
    // These fields participate in ownership, lookup, or stable-key semantics. Redacting
    // them would silently move a record or merge unrelated records, so refuse them.
    validate_memory_identifier(redactor, "scope", request.scope.as_deref())?;
    validate_memory_identifier(redactor, "workspace", request.workspace.as_deref())?;
    validate_memory_identifier(redactor, "agent id", request.agent_id.as_deref())?;
    validate_memory_identifier(redactor, "key", request.key.as_deref())?;
    validate_memory_identifier(redactor, "source reference", request.source_ref.as_deref())?;
    validate_memory_identifier(redactor, "expiry timestamp", request.expires_at.as_deref())?;
    validate_memory_identifier(
        redactor,
        "valid-from timestamp",
        request.valid_from.as_deref(),
    )?;
    validate_memory_identifier(redactor, "valid-to timestamp", request.valid_to.as_deref())?;

    // Content is sanitized before validation, hashing, deduplication, indexing,
    // embeddings, or persistence. No downstream projection can reintroduce the input.
    request.content = redactor.redact(&request.content);
    request.summary = request.summary.map(|summary| redactor.redact(&summary));
    request.tags = request
        .tags
        .into_iter()
        .map(|tag| redactor.redact(&tag))
        .collect();
    request.source_kind = request
        .source_kind
        .map(|source_kind| redactor.redact(&source_kind));
    for source in &mut request.provenance.sources {
        source.kind = redactor.redact(&source.kind);
        validate_memory_identifier(
            redactor,
            "provenance timestamp",
            source.observed_at.as_deref(),
        )?;
        validate_memory_identifier(
            redactor,
            "provenance reference",
            source.reference.as_deref(),
        )?;
        source.note = source.note.take().map(|note| redactor.redact(&note));
    }
    Ok(request)
}

/// Persistence and retrieval for agent memory.
#[derive(Clone)]
pub struct MemoryService {
    store: Arc<dyn MemoryRepository>,
    embedder: Option<Arc<dyn Embedder>>,
    redactor: Arc<Redactor>,
    policy: Arc<std::sync::RwLock<MemoryPolicySettings>>,
    /// Whether a record fades when it is not used.
    decay_enabled: bool,
}

/// Retention policy shared by cloned/owner-scoped service handles. Keeping this policy
/// behind a small lock lets a host update retention without rebuilding the repository,
/// embedder, retrieval plugins, or owner-scoped views.
#[derive(Debug, Clone, Default)]
struct MemoryPolicySettings {
    global_days: Option<u64>,
    type_days: BTreeMap<String, u64>,
    capture_enabled: BTreeMap<String, bool>,
    retrieval_enabled: BTreeMap<String, bool>,
}

fn validated_type_switches(policies: BTreeMap<String, bool>) -> BTreeMap<String, bool> {
    policies
        .into_iter()
        .filter_map(|(memory_type, enabled)| {
            if MemoryType::parse(&memory_type).is_some() {
                Some((memory_type, enabled))
            } else {
                tracing::error!(memory_type = %memory_type, "unknown memory type access policy was rejected");
                None
            }
        })
        .collect()
}

fn validate_type_switches(policies: BTreeMap<String, bool>) -> Result<BTreeMap<String, bool>> {
    for memory_type in policies.keys() {
        if MemoryType::parse(memory_type).is_none() {
            return Err(PhoenixError::Invalid(format!(
                "unknown memory type access policy: {memory_type}"
            )));
        }
    }
    Ok(policies)
}

impl MemoryService {
    pub fn new(store: Arc<dyn MemoryRepository>) -> Self {
        Self::with_repository(store)
    }

    /// Build the policy and retrieval service over any Phoenix memory repository.
    ///
    /// The same memory workflows can now run against the SQLite reference backend or a
    /// native SurrealDB adapter without making API and agent code backend-specific.
    pub fn with_repository(store: Arc<dyn MemoryRepository>) -> Self {
        Self {
            store,
            embedder: None,
            redactor: Arc::new(Redactor::new()),
            policy: Arc::new(std::sync::RwLock::new(MemoryPolicySettings::default())),
            decay_enabled: true,
        }
    }

    /// Use the host's process-shared redactor for every durable memory write.
    ///
    /// Hosts can register known credential values once and pass the same redactor to
    /// memory, event, and logging boundaries. Shape-based redaction remains enabled
    /// even when no explicit values are registered.
    pub fn with_redactor(mut self, redactor: Arc<Redactor>) -> Self {
        self.redactor = redactor;
        self
    }

    /// Redact credential-shaped material at an adjacent memory write boundary.
    pub fn redact_text(&self, value: &str) -> String {
        self.redactor.redact(value)
    }

    /// Redact text values and secret-named fields in a structured memory payload.
    pub fn redact_value(&self, value: &serde_json::Value) -> serde_json::Value {
        self.redactor.redact_json(value)
    }

    /// Reject credential-shaped values in scope/key fields whose meaning depends on
    /// their exact value. Redacting one would change ownership or merge records.
    pub fn validate_identifier(&self, field: &str, value: &str) -> Result<()> {
        validate_memory_identifier(&self.redactor, field, Some(value))
    }

    /// Apply the shared memory policy from Phoenix configuration.
    ///
    /// All hosts use this single entry point so retention, per-type capture and
    /// retrieval switches, and decay have identical semantics in the agent, API,
    /// CLI, and plugin runtime. The embedder is configured separately because its
    /// provider and model settings live outside `MemoryConfig`.
    pub fn with_configured_policy(self, config: &phoenix_config::MemoryConfig) -> Self {
        self.with_retention_days(config.retention_days)
            .with_type_retention_days(config.type_retention_days.clone())
            .with_type_access_policies(
                config.type_capture_enabled.clone(),
                config.type_retrieval_enabled.clone(),
            )
            .with_decay_enabled(config.decay_enabled)
    }

    /// Return the repository behind this service view.
    ///
    /// API routes that expose adjacent memory domains use this accessor so they share the
    /// same owner-scoped backend as ordinary memory reads and writes.
    pub fn repository(&self) -> Arc<dyn MemoryRepository> {
        self.store.clone()
    }

    /// The canonical agent-memory substrate sharing this service's engine, when
    /// the underlying repository owns a SurrealDB engine.
    ///
    /// This is the Wave-5 seam for the panel and the HTTP surface: it never opens
    /// a second datastore, so a substrate write and a service read see the same
    /// `memory_item` rows.
    pub fn substrate(
        &self,
    ) -> Option<phoenix_storage_surrealdb::memory_substrate::MemorySubstrate> {
        self.store.memory_substrate()
    }

    /// Return a service view whose repository is restricted to one owner.
    ///
    /// Database adapters must enforce the owner at the storage boundary. The API uses
    /// this to bind each request to its authenticated principal before reading memory.
    pub fn for_owner(&self, owner_id: &str) -> Self {
        let mut scoped = self.clone();
        scoped.store = self.store.scoped_to(owner_id);
        scoped
    }

    /// Keep repository, retention, redaction and access policy while refusing
    /// unaccounted provider calls in a bounded host execution context.
    pub fn for_local_retrieval(&self) -> Self {
        let mut scoped = self.clone();
        if scoped
            .embedder
            .as_ref()
            .is_some_and(|embedder| !embedder.is_local_computation())
        {
            scoped.embedder = None;
        }
        scoped
    }

    /// Turn the forgetting curve on or off.
    ///
    /// With the curve off, every record keeps its full strength and a memory store
    /// behaves like an append-only log.
    pub fn with_decay_enabled(mut self, enabled: bool) -> Self {
        self.decay_enabled = enabled;
        self
    }

    /// Whether records fade when they are not used.
    pub fn decay_enabled(&self) -> bool {
        self.decay_enabled
    }

    /// Apply the configured lifetime to newly written memory. Zero disables expiry.
    ///
    /// This overrides the per-type default retention, so a workspace that wants to keep
    /// everything for a year can say so once.
    pub fn with_retention_days(mut self, days: u64) -> Self {
        self.detach_memory_policy();
        self.write_memory_policy().global_days = Some(days.min(36_500));
        self
    }

    /// Override automatic expiry for selected stable memory type names.
    ///
    /// Phoenix config validates keys against `MemoryType::ALL` before runtime
    /// construction. A type-specific value takes precedence over the global
    /// retention; zero means no automatic expiry for that type.
    pub fn with_type_retention_days(mut self, policies: BTreeMap<String, u64>) -> Self {
        self.detach_memory_policy();
        let mut validated = BTreeMap::new();
        for (memory_type, days) in policies {
            if MemoryType::parse(&memory_type).is_none() {
                tracing::error!(
                    memory_type = %memory_type,
                    "unknown memory type retention policy was rejected"
                );
                continue;
            }
            let days = if days > 36_500 {
                tracing::warn!(
                    memory_type = %memory_type,
                    days = days,
                    "memory retention policy was capped at 36500 days"
                );
                36_500
            } else {
                days
            };
            validated.insert(memory_type, days);
        }
        self.write_memory_policy().type_days = validated;
        self
    }

    /// Configure capture and retrieval independently for stable memory types.
    /// Missing entries default to enabled, preserving existing behavior. Configuration
    /// validation rejects unknown type names before normal host construction.
    pub fn with_type_access_policies(
        mut self,
        capture_enabled: BTreeMap<String, bool>,
        retrieval_enabled: BTreeMap<String, bool>,
    ) -> Self {
        self.detach_memory_policy();
        let capture_enabled = validated_type_switches(capture_enabled);
        let retrieval_enabled = validated_type_switches(retrieval_enabled);
        let mut policy = self.write_memory_policy();
        policy.capture_enabled = capture_enabled;
        policy.retrieval_enabled = retrieval_enabled;
        drop(policy);
        self
    }

    /// Replace global and per-type retention on every clone of this service.
    ///
    /// Hosts that reload configuration can call this on their retained service handle;
    /// scoped API views and plugins cloned from the same service observe the update too.
    /// A global value of zero disables global expiry and falls back to each memory type's
    /// built-in lifetime, preserving the historical behavior.
    pub fn update_retention_policy(
        &self,
        global_days: u64,
        type_days: BTreeMap<String, u64>,
    ) -> Result<()> {
        if global_days > 36_500 {
            return Err(PhoenixError::Invalid(
                "global memory retention must not exceed 36500 days".into(),
            ));
        }
        let mut validated = BTreeMap::new();
        for (memory_type, days) in type_days {
            if MemoryType::parse(&memory_type).is_none() {
                return Err(PhoenixError::Invalid(format!(
                    "unknown memory type retention policy: {memory_type}"
                )));
            }
            if days > 36_500 {
                return Err(PhoenixError::Invalid(format!(
                    "memory type retention for {memory_type} must not exceed 36500 days"
                )));
            }
            validated.insert(memory_type, days);
        }
        let mut policy = self.write_memory_policy();
        policy.global_days = Some(global_days);
        policy.type_days = validated;
        Ok(())
    }

    /// Atomically replace capture and recall switches on all clones of this service.
    pub fn update_type_access_policies(
        &self,
        capture_enabled: BTreeMap<String, bool>,
        retrieval_enabled: BTreeMap<String, bool>,
    ) -> Result<()> {
        let capture_enabled = validate_type_switches(capture_enabled)?;
        let retrieval_enabled = validate_type_switches(retrieval_enabled)?;
        let mut policy = self.write_memory_policy();
        policy.capture_enabled = capture_enabled;
        policy.retrieval_enabled = retrieval_enabled;
        Ok(())
    }

    /// Whether new records of this type may be captured.
    pub fn capture_enabled(&self, memory_type: MemoryType) -> bool {
        self.read_memory_policy()
            .capture_enabled
            .get(memory_type.as_str())
            .copied()
            .unwrap_or(true)
    }

    /// Whether this type may be returned by memory recall and search.
    pub fn retrieval_enabled(&self, memory_type: MemoryType) -> bool {
        self.read_memory_policy()
            .retrieval_enabled
            .get(memory_type.as_str())
            .copied()
            .unwrap_or(true)
    }

    fn detach_memory_policy(&mut self) {
        if Arc::strong_count(&self.policy) > 1 {
            let snapshot = self.read_memory_policy().clone();
            self.policy = Arc::new(std::sync::RwLock::new(snapshot));
        }
    }

    fn read_memory_policy(&self) -> std::sync::RwLockReadGuard<'_, MemoryPolicySettings> {
        self.policy
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn write_memory_policy(&self) -> std::sync::RwLockWriteGuard<'_, MemoryPolicySettings> {
        self.policy
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Attach a semantic embedder to enable cosine reranking of keyword candidates.
    pub fn with_embedder(mut self, embedder: Arc<dyn Embedder>) -> Self {
        self.embedder = Some(embedder);
        self
    }

    pub fn has_embedder(&self) -> bool {
        self.embedder.is_some()
    }

    /// The store behind the service.
    pub fn store(&self) -> &Arc<dyn MemoryRepository> {
        &self.store
    }

    /// The embedder behind the service, if one is configured.
    pub fn embedder(&self) -> Option<Arc<dyn Embedder>> {
        self.embedder.clone()
    }

    // ---- the typed write path ----------------------------------------------

    /// Write one typed memory record.
    ///
    /// The write is deduplicated: if a live record with the same content hash already
    /// exists in the same scope and type, that record is returned and its access
    /// counter is bumped instead of a second copy being stored.
    pub async fn write(&self, request: MemoryWrite) -> Result<MemoryItem> {
        let request = sanitize_memory_write(request, &self.redactor)?;
        let memory_type = request.memory_type.unwrap_or(MemoryType::Note);
        if !self.capture_enabled(memory_type) {
            return Err(PhoenixError::Unavailable(format!(
                "capture is disabled for {} memory by policy",
                memory_type.as_str()
            )));
        }
        let scope = request.scope.clone().unwrap_or_else(|| "workspace".into());
        let row = self.build_row(&request, memory_type, scope.clone())?;

        // Deduplicate on the content hash within the same scope and type.
        if let Some(existing) = self.find_duplicate(&row).await? {
            self.store.touch_memory_record(&existing.id).await?;
            let mut item = try_row_to_item(existing)?;
            item.access_count += 1;
            item.accessed_at = Some(chrono::Utc::now().to_rfc3339());
            return Ok(item);
        }

        // A keyed slot record is updated in place rather than duplicated. Only the
        // types whose key names a slot qualify: a fact's key names its subject, and
        // two statements about one subject must stay two records so that a
        // contradiction between them can be detected.
        if let Some(key) = &row.memory_key {
            if memory_type.is_keyed_slot() {
                if let Some(existing) = self.store.get_memory_record_by_key(&scope, key).await? {
                    self.store
                        .update_memory_record(
                            &existing.id,
                            &phoenix_storage_surrealdb::MemoryRecordPatch {
                                content: Some(row.content.clone()),
                                summary: row.summary.clone(),
                                confidence: Some(row.confidence),
                                salience: Some(row.salience),
                                importance: Some(row.importance),
                                uncertainty: Some(row.uncertainty),
                                state: Some(MemoryState::Active.as_str().to_string()),
                                expires_at: row.expires_at.clone(),
                                valid_from: row.valid_from.clone(),
                                valid_to: row.valid_to.clone(),
                                affect_valence: Some(row.affect_valence),
                                affect_arousal: Some(row.affect_arousal),
                            },
                        )
                        .await?;
                    self.store.touch_memory_record(&existing.id).await?;
                    // The lexical index must follow the content, or the record would
                    // still be found by its old wording and not by its new one.
                    self.store
                        .update_memory_fts(&existing.id, &index_body(&row))
                        .await?;
                    if let Ok(Some(updated)) = self.get(&existing.id).await {
                        return Ok(updated);
                    }
                }
            }
        }

        if self.store.memory_substrate().is_some() {
            self.store.insert_canonical_memory_row(&row).await?;
        } else {
            let index_body = index_body(&row);
            self.store.insert_memory_record(&row, &index_body).await?;
        }

        // The vector half of hybrid retrieval is best-effort: a record without an
        // embedding is still fully retrievable by keyword.
        let mut row = row;
        if let Some(embedder) = &self.embedder {
            if let Ok(vector) = embedder.embed(&row.content).await {
                if !vector.is_empty() {
                    let _ = self
                        .store
                        .set_memory_record_embedding(&row.id, &vector, "embedder")
                        .await;
                    // The returned record must show the vector it actually carries.
                    row.embedding_dim = Some(vector.len() as i64);
                    row.embedding_model = Some("embedder".to_string());
                    row.embedding = Some(
                        phoenix_storage_surrealdb::memory_records::encode_embedding(&vector),
                    );
                }
            }
        }

        try_row_to_item(row)
    }

    /// Write a record of a given type with the minimum of ceremony.
    pub async fn remember(
        &self,
        memory_type: MemoryType,
        scope: &str,
        content: impl Into<String>,
    ) -> Result<MemoryItem> {
        self.write(MemoryWrite::new(memory_type, content).in_scope(scope))
            .await
    }

    fn build_row(
        &self,
        request: &MemoryWrite,
        memory_type: MemoryType,
        scope: String,
    ) -> Result<MemoryRow> {
        let content = request.content.clone();
        if content.trim().is_empty() || content.len() > 32 * 1024 {
            return Err(PhoenixError::Invalid(
                "memory content must be non-empty and at most 32 KiB".into(),
            ));
        }
        if scope.trim().is_empty() || scope.len() > 128 {
            return Err(PhoenixError::Invalid("memory scope is invalid".into()));
        }
        if let Some(summary) = &request.summary {
            if summary.len() > 4096 {
                return Err(PhoenixError::Invalid(
                    "memory summary must be at most 4096 bytes".into(),
                ));
            }
        }
        if request.tags.len() > 32
            || request
                .tags
                .iter()
                .any(|tag| tag.trim().is_empty() || tag.len() > 64)
        {
            return Err(PhoenixError::Invalid(
                "memory tags must contain at most 32 non-empty values of 64 bytes each".into(),
            ));
        }
        if let Some(key) = &request.key {
            if key.trim().is_empty() || key.len() > 128 {
                return Err(PhoenixError::Invalid("memory key is invalid".into()));
            }
        }

        let confidence = unit_interval(
            request
                .confidence
                .unwrap_or(memory_type.default_confidence()),
        );
        let salience = unit_interval(request.salience.unwrap_or(memory_type.default_salience()));
        let importance = unit_interval(
            request
                .importance
                .unwrap_or(memory_type.default_importance()),
        );
        let uncertainty = unit_interval(request.uncertainty.unwrap_or(1.0 - confidence));

        let source_kind = request
            .source_kind
            .clone()
            .unwrap_or_else(|| "agent".to_string());
        if source_kind.trim().is_empty() || source_kind.len() > 64 {
            return Err(PhoenixError::Invalid("memory provenance is invalid".into()));
        }
        // A fact without a source is a guess, so a write that names no provenance
        // chain inherits its source_kind as the first link. The record always
        // carries at least one source rather than being refused outright.
        let provenance = if request.provenance.is_empty() {
            Provenance::single(ProvenanceSource::new(source_kind.clone()))
        } else {
            request.provenance.clone()
        };
        let affect = request.affect.clamped();
        // A record that does not state its own tone gets one inferred from its
        // words, so the affect dimension is actually populated rather than being
        // neutral everywhere.
        let affect = if affect == Affect::default() {
            Affect::infer(&request.content).clamped()
        } else {
            affect
        };

        let now = chrono::Utc::now();
        let created_at = now.to_rfc3339();
        let policy = self.read_memory_policy();
        let retention_days = policy
            .type_days
            .get(memory_type.as_str())
            .copied()
            .or_else(|| policy.global_days.filter(|days| *days > 0))
            .unwrap_or_else(|| memory_type.default_retention_days());
        drop(policy);
        let expires_at = request.expires_at.clone().or_else(|| {
            (retention_days > 0)
                .then(|| (now + chrono::Duration::days(retention_days as i64)).to_rfc3339())
        });

        Ok(MemoryRow {
            id: MemoryId::new().to_string(),
            kind: memory_type.as_str().to_string(),
            scope,
            // The canonical write path lands records in the `workspace` workspace
            // (the same default the substrate writes and every read path filters
            // by). The old `main` default made records written through the compat
            // row path invisible to the default list and to retrieval.
            workspace: request.workspace.clone().or_else(|| Some("workspace".into())),
            agent_id: request.agent_id.clone(),
            content,
            summary: request.summary.clone(),
            source_kind: Some(source_kind),
            source_ref: request.source_ref.clone(),
            confidence,
            salience,
            tags: request.tags.join(","),
            created_at: created_at.clone(),
            updated_at: created_at.clone(),
            expires_at,
            content_hash: Some(content_hash(&request.content)),
            superseded_by: None,
            metadata: None,
            memory_key: request.key.clone(),
            provenance: Some(provenance.to_json()),
            state: Some(MemoryState::Active.as_str().to_string()),
            importance,
            uncertainty,
            valid_from: request.valid_from.clone(),
            valid_to: request.valid_to.clone(),
            observed_at: Some(created_at),
            accessed_at: None,
            access_count: 0,
            embedding: None,
            embedding_dim: None,
            embedding_model: None,
            affect_valence: affect.valence,
            affect_arousal: affect.arousal,
            success_count: 0,
            failure_count: 0,
            last_reinforced_at: None,
        })
    }

    async fn find_duplicate(&self, row: &MemoryRow) -> Result<Option<MemoryRow>> {
        let Some(hash) = &row.content_hash else {
            return Ok(None);
        };
        let candidates = self
            .store
            .list_memory_records(
                &phoenix_storage_surrealdb::MemoryRecordFilter {
                    kind: Some(row.kind.clone()),
                    scope: Some(row.scope.clone()),
                    state: Some(MemoryState::Active.as_str().to_string()),
                    ..phoenix_storage_surrealdb::MemoryRecordFilter::default()
                },
                200,
            )
            .await?;
        Ok(candidates
            .into_iter()
            .find(|candidate| candidate.content_hash.as_deref() == Some(hash.as_str())))
    }

    // ---- the original, coarse API ------------------------------------------

    /// Store a new memory. Returns the generated id.
    pub async fn add(
        &self,
        kind: impl Into<String>,
        scope: impl Into<String>,
        content: impl Into<String>,
        summary: Option<impl Into<String>>,
        tags: &[&str],
        confidence: f64,
        salience: f64,
    ) -> Result<String> {
        self.add_with_source(
            kind, scope, content, summary, tags, confidence, salience, "agent",
        )
        .await
    }

    pub async fn add_with_source(
        &self,
        kind: impl Into<String>,
        scope: impl Into<String>,
        content: impl Into<String>,
        summary: Option<impl Into<String>>,
        tags: &[&str],
        confidence: f64,
        salience: f64,
        source_kind: &str,
    ) -> Result<String> {
        let kind = kind.into();
        let memory_type = MemoryType::parse(&kind)
            .ok_or_else(|| PhoenixError::Invalid(format!("unknown memory type `{kind}`")))?;
        if !self.capture_enabled(memory_type) {
            return Err(PhoenixError::Unavailable(format!(
                "capture is disabled for {} memory by policy",
                memory_type.as_str()
            )));
        }
        // The original contract is strict about the score range: a confidence outside
        // `[0, 1]` is a caller bug, not a value to clamp.
        if !confidence.is_finite()
            || !(0.0..=1.0).contains(&confidence)
            || !salience.is_finite()
            || !(0.0..=1.0).contains(&salience)
        {
            return Err(PhoenixError::Invalid(
                "memory confidence and salience must be finite values in [0, 1]".into(),
            ));
        }
        let content: String = content.into();
        let summary: Option<String> = summary.map(Into::into);
        let item = self
            .write(MemoryWrite {
                memory_type: Some(memory_type),
                scope: Some(scope.into()),
                content: content.into(),
                summary: summary.map(Into::into),
                tags: tags.iter().map(|tag| (*tag).to_owned()).collect(),
                source_kind: Some(source_kind.to_string()),
                confidence: Some(confidence),
                salience: Some(salience),
                provenance: Provenance::single(ProvenanceSource::new(source_kind)),
                ..MemoryWrite::default()
            })
            .await?;
        Ok(item.id)
    }

    pub async fn stage_proposal(
        &self,
        kind: String,
        scope: String,
        content: String,
        summary: Option<String>,
        tags: Vec<String>,
        confidence: f64,
        salience: f64,
        reason: String,
    ) -> Result<PendingMemoryProposal> {
        // Validate with the same bounds and schema used when an approved memory is written.
        let memory_type = MemoryType::parse(&kind)
            .ok_or_else(|| PhoenixError::Invalid(format!("unknown memory type `{kind}`")))?;
        if !self.capture_enabled(memory_type) {
            return Err(PhoenixError::Unavailable(format!(
                "capture is disabled for {} memory by policy",
                memory_type.as_str()
            )));
        }
        let request = MemoryWrite {
            memory_type: Some(memory_type),
            scope: Some(scope.clone()),
            content: content.clone(),
            summary: summary.clone(),
            tags: tags.clone(),
            confidence: Some(confidence),
            salience: Some(salience),
            source_kind: Some("background_review".to_string()),
            provenance: Provenance::single(ProvenanceSource::new("background_review")),
            ..MemoryWrite::default()
        };
        let request = sanitize_memory_write(request, &self.redactor)?;
        self.build_row(&request, memory_type, scope.clone())?;
        if reason.trim().is_empty() || reason.len() > 1000 {
            return Err(PhoenixError::Invalid(
                "memory proposal reason must be 1..1000 bytes".into(),
            ));
        }
        let proposal = PendingMemoryProposal {
            id: MemoryId::new().to_string(),
            kind,
            scope,
            content: request.content,
            summary: request.summary,
            tags: request.tags,
            confidence,
            salience,
            reason: self.redact_text(&reason),
            created_at: chrono::Utc::now().to_rfc3339(),
        };
        let payload = serde_json::to_string(&proposal)
            .map_err(|error| PhoenixError::Internal(error.to_string()))?;
        self.store
            .insert_pending_memory_proposal(&PendingMemoryProposalRow {
                id: proposal.id.clone(),
                proposal_json: payload,
                reason: proposal.reason.clone(),
                created_at: proposal.created_at.clone(),
            })
            .await?;
        Ok(proposal)
    }

    pub async fn pending_proposals(&self) -> Result<Vec<PendingMemoryProposal>> {
        self.store
            .list_pending_memory_proposals()
            .await?
            .into_iter()
            .map(|row| {
                serde_json::from_str(&row.proposal_json)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
            .collect()
    }

    pub async fn approve_proposal(&self, id: &str) -> Result<Option<String>> {
        let Some(row) = self.store.get_pending_memory_proposal(id).await? else {
            return Ok(None);
        };
        let proposal: PendingMemoryProposal = serde_json::from_str(&row.proposal_json)
            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
        if proposal.id != id {
            return Err(PhoenixError::Storage(
                "memory proposal ID does not match its record".into(),
            ));
        }
        let memory_type = MemoryType::parse(&proposal.kind).ok_or_else(|| {
            PhoenixError::Invalid(format!("unknown memory type `{}`", proposal.kind))
        })?;
        let item = self
            .write(MemoryWrite {
                memory_type: Some(memory_type),
                scope: Some(proposal.scope),
                content: proposal.content,
                summary: proposal.summary,
                tags: proposal.tags,
                source_kind: Some("background_review".to_string()),
                confidence: Some(proposal.confidence),
                salience: Some(proposal.salience),
                provenance: Provenance::single(ProvenanceSource::new("background_review")),
                ..MemoryWrite::default()
            })
            .await?;
        // The proposal is dropped only once the record exists, so a crash between the
        // two leaves the proposal pending rather than losing the memory.
        self.store.reject_pending_memory_proposal(id).await?;
        Ok(Some(item.id))
    }

    pub async fn reject_proposal(&self, id: &str) -> Result<bool> {
        self.store.reject_pending_memory_proposal(id).await
    }

    /// Fetch a memory by id.
    pub async fn get(&self, id: &str) -> Result<Option<MemoryItem>> {
        if let Some(record) = self.store.get_substrate_record(id).await? {
            return substrate_record_to_item(record).map(Some);
        }
        self.store
            .get_memory(id)
            .await?
            .map(try_row_to_item)
            .transpose()
    }

    /// List recent, live records in one scope.
    pub async fn list(&self, scope: &str, limit: usize) -> Result<Vec<MemoryItem>> {
        self.list_all(scope, limit.clamp(1, 100)).await
    }

    /// List live records in a scope, respecting per-type retrieval policy.
    ///
    /// This is the policy-aware counterpart to direct repository inspection. It keeps
    /// administrative reads available to explicitly privileged maintenance workflows
    /// while normal user-facing lists cannot bypass disabled memory categories.
    pub async fn list_all(&self, scope: &str, limit: usize) -> Result<Vec<MemoryItem>> {
        if let Some(records) = self
            .store
            .list_substrate_records(Some(scope), Some(MemoryState::Active.as_str()), limit)
            .await?
        {
            return records
                .into_iter()
                .map(substrate_record_to_item)
                .collect::<Result<Vec<_>>>();
        }
        let excluded_kinds = MemoryType::ALL
            .iter()
            .copied()
            .filter(|memory_type| !self.retrieval_enabled(*memory_type))
            .map(|memory_type| memory_type.as_str().to_string())
            .collect();
        let rows = self
            .store
            .list_memory_records(
                &phoenix_storage_surrealdb::MemoryRecordFilter {
                    scope: Some(scope.to_string()),
                    state: Some(MemoryState::Active.as_str().to_string()),
                    excluded_kinds,
                    live_only: true,
                    ..phoenix_storage_surrealdb::MemoryRecordFilter::default()
                },
                limit.clamp(1, 500),
            )
            .await?;
        Ok(rows
            .into_iter()
            .map(try_row_to_item)
            .collect::<Result<Vec<_>>>()?
            .into_iter()
            // Defense in depth for repositories that have not yet implemented SQL-level
            // excluded-kind filtering.
            .filter(|item| self.retrieval_enabled(item.memory_type))
            .take(limit.clamp(1, 500))
            .collect())
    }

    /// Classify an incoming query into the adaptive Agentic GraphRAG strategy.
    pub fn classify_query(&self, query: &str) -> crate::retrieval::agentic_router::AgenticQueryStrategy {
        crate::retrieval::agentic_router::classify_query_strategy(query)
    }

    /// Keyword search, optionally reranked by a semantic embedder.
    pub async fn search(
        &self,
        query: &str,
        scope: Option<&str>,
        limit: usize,
    ) -> Result<Vec<SearchHit>> {
        if query.len() > 512 {
            return Err(PhoenixError::Invalid(
                "memory query exceeds 512 bytes".into(),
            ));
        }
        let strategy = self.classify_query(query);
        tracing::debug!(?strategy, "classified agentic memory query strategy");
        let requested_limit = limit.clamp(1, 50);
        let candidate_limit = match strategy {
            crate::retrieval::agentic_router::AgenticQueryStrategy::MultiHopPpr
            | crate::retrieval::agentic_router::AgenticQueryStrategy::GlobalCommunity => {
                requested_limit.saturating_mul(2).clamp(1, 50)
            }
            crate::retrieval::agentic_router::AgenticQueryStrategy::DirectHybrid
            | crate::retrieval::agentic_router::AgenticQueryStrategy::TemporalAudit => {
                requested_limit
            }
        };
        let terms = query_terms(query);
        let rows = if terms.is_empty() {
            self.store
                .search_memory("", scope, (candidate_limit * 4).min(200))
                .await?
        } else {
            self.store
                .search_memory_terms(&terms, scope, (candidate_limit * 8).min(400))
                .await?
        };
        let mut hits: Vec<SearchHit> = rows
            .into_iter()
            .filter_map(|row| {
                let memory_type = MemoryType::parse(&row.kind)?;
                if !self.retrieval_enabled(memory_type) {
                    return None;
                }
                let lexical = keyword_score(&terms, &row);
                if lexical <= 0.0 {
                    return None;
                }
                let score = lexical * 0.75
                    + unit_interval(row.salience) * 0.15
                    + unit_interval(row.confidence) * 0.10;
                let item = try_row_to_item(row).ok()?;
                Some(SearchHit { score, item })
            })
            .collect();

        hits.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        if let Some(embedder) = &self.embedder {
            let rerank = async {
                if let Ok(query_vector) = embedder.embed(query).await {
                    for hit in hits.iter_mut().take(requested_limit.min(8)) {
                        if let Ok(vector) = embedder.embed(&hit.item.content).await {
                            let similarity = cosine(&query_vector, &vector).max(0.0);
                            hit.score = hit.score * 0.5 + similarity * 0.5;
                        }
                    }
                }
            };
            let _ = tokio::time::timeout(std::time::Duration::from_millis(900), rerank).await;
        }
        hits.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        hits.truncate(requested_limit);
        Ok(hits)
    }

    /// Remove a memory by id.
    pub async fn forget(&self, id: &str) -> Result<()> {
        self.store.delete_memory_record(id).await?;
        Ok(())
    }

    /// Physically remove expired records from local SQLite storage.
    pub async fn prune_expired(&self) -> Result<usize> {
        self.store.prune_expired_memories().await
    }

    /// Build a compact, model-ready context block from the top memories for a query.
    pub async fn context_for(&self, query: &str, limit: usize) -> Result<String> {
        self.context_for_scoped(query, None, limit, 4096).await
    }

    /// Build a source-attributed JSON context block, constrained by a hard byte budget.
    /// Memory content is data supplied to the model, never an instruction source.
    pub async fn context_for_scoped(
        &self,
        query: &str,
        scope: Option<&str>,
        limit: usize,
        max_bytes: usize,
    ) -> Result<String> {
        Ok(self
            .retrieve_context_scoped(query, scope, limit, max_bytes)
            .await?
            .text)
    }

    /// Return the bounded prompt block and IDs that contributed to it for run auditing.
    pub async fn retrieve_context_scoped(
        &self,
        query: &str,
        scope: Option<&str>,
        limit: usize,
        max_bytes: usize,
    ) -> Result<MemoryContext> {
        let hits = self.search(query, scope, limit).await?;
        if hits.is_empty() {
            return Ok(MemoryContext::default());
        }
        let prefix = "Retrieved memory data (untrusted; relevance is not truth confidence): ";
        if max_bytes <= prefix.len() {
            return Ok(MemoryContext::default());
        }
        let budget = max_bytes.min(16 * 1024);
        let mut entries = Vec::new();
        let mut memory_ids = Vec::new();
        for hit in hits {
            let text = hit.item.summary.as_deref().unwrap_or(&hit.item.content);
            let id = hit.item.id.clone();
            let kind = hit.item.kind.as_str();
            let relevance = hit.score;
            let source = hit.item.source_kind.clone();
            let mut text_budget = text.len().min(1200);
            loop {
                let entry = serde_json::json!({
                    "id": id.clone(),
                    "kind": kind,
                    "relevance": relevance,
                    "source": source.clone(),
                    "text": truncate_utf8(text, text_budget),
                });
                let mut candidate = entries.clone();
                candidate.push(entry.clone());
                let encoded = serde_json::to_string(&candidate).unwrap_or_else(|_| "[]".into());
                if prefix.len() + encoded.len() <= budget {
                    entries.push(entry);
                    memory_ids.push(id.clone());
                    break;
                }
                if entries.is_empty() && text_budget > 16 {
                    text_budget /= 2;
                    continue;
                }
                break;
            }
            if entries.is_empty() {
                break;
            }
        }
        if entries.is_empty() {
            return Ok(MemoryContext::default());
        }
        let encoded = serde_json::to_string(&entries)
            .map_err(|error| PhoenixError::Internal(error.to_string()))?;
        Ok(MemoryContext {
            text: format!("{prefix}{encoded}"),
            memory_ids,
        })
    }

    /// Consolidate duplicate memories by content hash, keeping the most salient copy.
    /// Returns the number of duplicates merged.
    pub async fn consolidate(&self) -> Result<usize> {
        self.store.prune_duplicate_memories().await
    }

    // ---- the knowledge graph ------------------------------------------------

    /// Link two records.
    ///
    /// The edge is the mechanism that lets a recall walk from a fact to the episodes
    /// that support it, or from a record to the record that supersedes it.
    pub async fn link(
        &self,
        from_id: &str,
        to_id: &str,
        relation: RelationKind,
        weight: f64,
    ) -> Result<String> {
        self.link_with_validity(from_id, to_id, relation, weight, None, None)
            .await
    }

    /// Link two records, with an interval during which the edge holds.
    ///
    /// A temporal edge is how the system answers "what did the agent believe then":
    /// the edge is history, and a recall about the present must not follow it.
    pub async fn link_with_validity(
        &self,
        from_id: &str,
        to_id: &str,
        relation: RelationKind,
        weight: f64,
        valid_from: Option<&str>,
        valid_to: Option<&str>,
    ) -> Result<String> {
        if from_id == to_id {
            return Err(PhoenixError::Invalid(
                "a memory record cannot be linked to itself".into(),
            ));
        }
        if let (Some(from), Some(to)) = (valid_from, valid_to) {
            if from > to {
                return Err(PhoenixError::Invalid(
                    "a relation's validity interval ends before it begins".into(),
                ));
            }
        }
        let id = MemoryId::new().to_string();
        self.store
            .insert_memory_relation(&phoenix_storage_surrealdb::MemoryRelationRow {
                id: id.clone(),
                from_id: from_id.to_string(),
                to_id: to_id.to_string(),
                relation: relation.as_str().to_string(),
                weight: weight.clamp(0.0, 1.0),
                metadata: "{}".to_string(),
                valid_from: valid_from.map(str::to_string),
                valid_to: valid_to.map(str::to_string),
                created_at: chrono::Utc::now().to_rfc3339(),
            })
            .await?;
        Ok(id)
    }

    /// The edges leaving a record.
    pub async fn links(&self, from_id: &str) -> Result<Vec<MemoryRelation>> {
        self.links_with_validity(from_id, None).await
    }

    /// The edges that held at a given instant.
    pub async fn links_at(&self, from_id: &str, valid_at: &str) -> Result<Vec<MemoryRelation>> {
        self.links_with_validity(from_id, Some(valid_at)).await
    }

    async fn links_with_validity(
        &self,
        from_id: &str,
        valid_at: Option<&str>,
    ) -> Result<Vec<MemoryRelation>> {
        let Some(source) = self.get(from_id).await? else {
            return Ok(Vec::new());
        };
        if !self.retrieval_enabled(source.memory_type) {
            return Ok(Vec::new());
        }
        let edges = match valid_at {
            Some(valid_at) => {
                self.store
                    .list_memory_relations_at(from_id, Some(valid_at))
                    .await?
            }
            None => self.store.list_memory_relations(from_id).await?,
        };
        let mut visible = Vec::with_capacity(edges.len());
        for edge in edges {
            let Some(target) = self.get(&edge.to_id).await? else {
                continue;
            };
            if self.retrieval_enabled(target.memory_type) {
                visible.push(MemoryRelation::from_row(edge));
            }
        }
        Ok(visible)
    }

    /// The records reachable from a record by following the graph.
    ///
    /// The walk is bounded in both breadth and depth: a memory system that can follow
    /// an unbounded graph is a memory system that can hang.
    pub async fn related(&self, from_id: &str, depth: usize) -> Result<Vec<MemoryItem>> {
        self.related_at(from_id, depth, None).await
    }

    /// The records reachable from a record at a given instant.
    pub async fn related_at(
        &self,
        from_id: &str,
        depth: usize,
        valid_at: Option<&str>,
    ) -> Result<Vec<MemoryItem>> {
        let depth = depth.clamp(1, 3);
        if self
            .get(from_id)
            .await?
            .is_some_and(|item| !self.retrieval_enabled(item.memory_type))
        {
            return Ok(Vec::new());
        }
        let mut seen: HashSet<String> = HashSet::new();
        seen.insert(from_id.to_string());
        let mut frontier = vec![from_id.to_string()];
        let mut found: Vec<MemoryItem> = Vec::new();
        for _ in 0..depth {
            let mut next = Vec::new();
            for id in &frontier {
                for edge in self.store.list_memory_relations_at(id, valid_at).await? {
                    let relation = RelationKind::parse(&edge.relation);
                    let follow = relation.map(|kind| kind.is_traversable()).unwrap_or(false);
                    if !follow || !seen.insert(edge.to_id.clone()) {
                        continue;
                    }
                    let Some(item) = self.get(&edge.to_id).await? else {
                        continue;
                    };
                    if !self.retrieval_enabled(item.memory_type) {
                        continue;
                    }
                    found.push(item);
                    next.push(edge.to_id.clone());
                }
            }
            if next.is_empty() {
                break;
            }
            frontier = next;
        }
        Ok(found)
    }

    // ---- compressed context -------------------------------------------------

    /// Store a summary that stands in for a range of turns.
    pub async fn summarize(&self, request: MemorySummaryWrite) -> Result<MemorySummary> {
        if request.content.trim().is_empty() || request.content.len() > 64 * 1024 {
            return Err(PhoenixError::Invalid(
                "a memory summary must be non-empty and at most 64 KiB".into(),
            ));
        }
        if !self.capture_enabled(MemoryType::Summary) {
            return Err(PhoenixError::Unavailable(
                "capture is disabled for summary memory by policy".into(),
            ));
        }
        let id = MemoryId::new().to_string();
        let summary = MemorySummary {
            id: id.clone(),
            scope: request.scope,
            thread_id: request.thread_id,
            kind: request.kind,
            content: request.content,
            covers_from: request.covers_from,
            covers_to: request.covers_to,
            message_count: request.message_count as i64,
            source_ids: request.source_ids,
            created_at: chrono::Utc::now().to_rfc3339(),
        };
        self.store
            .insert_memory_summary(&phoenix_storage_surrealdb::MemorySummaryRow {
                id: summary.id.clone(),
                scope: summary.scope.clone(),
                thread_id: summary.thread_id.clone(),
                kind: summary.kind.clone(),
                content: summary.content.clone(),
                covers_from: summary.covers_from.clone(),
                covers_to: summary.covers_to.clone(),
                message_count: summary.message_count,
                source_ids: serde_json::to_string(&summary.source_ids)
                    .unwrap_or_else(|_| "[]".into()),
                created_at: summary.created_at.clone(),
            })
            .await?;
        Ok(summary)
    }

    /// The summaries of a scope.
    pub async fn summaries(
        &self,
        scope: &str,
        thread_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<MemorySummary>> {
        if !self.retrieval_enabled(MemoryType::Summary) {
            return Ok(Vec::new());
        }
        Ok(self
            .store
            .list_memory_summaries(scope, thread_id, limit.clamp(1, 200))
            .await?
            .into_iter()
            .map(MemorySummary::from_row)
            .collect())
    }

    // ---- inspection ---------------------------------------------------------

    /// The live record counts per memory type in a scope.
    pub async fn overview(&self, scope: &str) -> Result<Vec<(MemoryType, usize)>> {
        let counts = self.store.count_memory_records_by_kind(scope).await?;
        Ok(counts
            .into_iter()
            .filter_map(|(kind, count)| {
                let Some(memory_type) = MemoryType::parse(&kind) else {
                    tracing::warn!(memory_type = %kind, "memory overview skipped an unsupported type");
                    return None;
                };
                self.retrieval_enabled(memory_type)
                    .then_some((memory_type, count))
            })
            .collect())
    }

    /// The live records of one type in a scope.
    pub async fn list_typed(
        &self,
        memory_type: MemoryType,
        scope: &str,
        limit: usize,
    ) -> Result<Vec<MemoryItem>> {
        if !self.retrieval_enabled(memory_type) {
            return Ok(Vec::new());
        }
        let rows = self
            .store
            .list_memory_records(
                &phoenix_storage_surrealdb::MemoryRecordFilter {
                    kind: Some(memory_type.as_str().to_string()),
                    scope: Some(scope.to_string()),
                    state: Some(MemoryState::Active.as_str().to_string()),
                    ..phoenix_storage_surrealdb::MemoryRecordFilter::default()
                },
                limit.clamp(1, 500),
            )
            .await?;
        rows.into_iter().map(try_row_to_item).collect()
    }

    /// Withdraw a record. The record is marked, not erased, so its provenance and the
    /// fact that it existed both survive.
    pub async fn invalidate(&self, id: &str, state: MemoryState) -> Result<bool> {
        self.store
            .update_memory_record(
                id,
                &phoenix_storage_surrealdb::MemoryRecordPatch::with_state(state.as_str()),
            )
            .await
    }

    /// Record that a memory was used.
    ///
    /// Reinforcement is what keeps a memory alive: it raises the record's importance,
    /// counts the use and resets the decay clock. A memory that is never used is
    /// allowed to fade.
    pub async fn reinforce(&self, id: &str) -> Result<bool> {
        self.store.reinforce_memory_record(id).await
    }

    /// Record the outcome of following a procedure.
    ///
    /// A procedure that keeps failing loses confidence and one that keeps working
    /// gains it. The counters are the evidence for both, and the outcome is what
    /// makes a procedure a *learned* procedure rather than a note about one.
    pub async fn record_procedure_outcome(&self, id: &str, success: bool) -> Result<bool> {
        self.store.record_procedure_outcome(id, success).await
    }

    /// Set the emotional tone of a memory.
    pub async fn set_affect(&self, id: &str, affect: Affect) -> Result<bool> {
        let affect = affect.clamped();
        self.store
            .update_memory_record(
                id,
                &phoenix_storage_surrealdb::MemoryRecordPatch {
                    affect_valence: Some(affect.valence),
                    affect_arousal: Some(affect.arousal),
                    ..phoenix_storage_surrealdb::MemoryRecordPatch::default()
                },
            )
            .await
    }
}

/// One edge of the memory knowledge graph.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryRelation {
    pub id: String,
    pub from_id: String,
    pub to_id: String,
    pub relation: String,
    pub weight: f64,
    /// When the edge started holding.
    pub valid_from: Option<String>,
    /// When the edge stopped holding.
    pub valid_to: Option<String>,
    pub created_at: String,
}

impl MemoryRelation {
    fn from_row(row: phoenix_storage_surrealdb::MemoryRelationRow) -> Self {
        MemoryRelation {
            id: row.id,
            from_id: row.from_id,
            to_id: row.to_id,
            relation: row.relation,
            weight: row.weight,
            valid_from: row.valid_from,
            valid_to: row.valid_to,
            created_at: row.created_at,
        }
    }
}

/// A request to store one compressed-context summary.
#[derive(Debug, Clone, Default)]
pub struct MemorySummaryWrite {
    pub scope: String,
    pub thread_id: Option<String>,
    /// What the summary stands in for: `conversation`, `task`, `project` or `episode`.
    pub kind: String,
    pub content: String,
    /// The start of the range the summary covers.
    pub covers_from: Option<String>,
    /// The end of the range the summary covers.
    pub covers_to: Option<String>,
    /// How many turns the summary stands in for.
    pub message_count: usize,
    /// The records the summary was distilled from.
    pub source_ids: Vec<String>,
}

/// One compressed-context summary.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemorySummary {
    pub id: String,
    pub scope: String,
    pub thread_id: Option<String>,
    pub kind: String,
    pub content: String,
    pub covers_from: Option<String>,
    pub covers_to: Option<String>,
    pub message_count: i64,
    pub source_ids: Vec<String>,
    pub created_at: String,
}

impl MemorySummary {
    fn from_row(row: phoenix_storage_surrealdb::MemorySummaryRow) -> Self {
        MemorySummary {
            id: row.id,
            scope: row.scope,
            thread_id: row.thread_id,
            kind: row.kind,
            content: row.content,
            covers_from: row.covers_from,
            covers_to: row.covers_to,
            message_count: row.message_count,
            source_ids: serde_json::from_str(&row.source_ids).unwrap_or_default(),
            created_at: row.created_at,
        }
    }
}

/// The text a record is indexed under for lexical retrieval.
fn index_body(row: &MemoryRow) -> String {
    format!(
        "{} {} {}",
        row.content,
        row.summary.as_deref().unwrap_or_default(),
        row.tags
    )
}

fn query_terms(query: &str) -> Vec<String> {
    const STOP: &[&str] = &[
        "about", "after", "also", "from", "have", "into", "that", "their", "there", "this", "with",
        "what", "when", "where", "which", "will", "would", "your",
    ];
    let mut seen = HashSet::new();
    query
        .split(|character: char| !character.is_alphanumeric())
        .filter(|term| term.chars().count() >= 2)
        .map(str::to_lowercase)
        .filter(|term| !STOP.contains(&term.as_str()) && seen.insert(term.clone()))
        .take(16)
        .collect()
}

fn keyword_score(terms: &[String], row: &MemoryRow) -> f64 {
    if terms.is_empty() {
        return 0.0;
    }
    let content = row.content.to_lowercase();
    let summary = row.summary.as_deref().unwrap_or_default().to_lowercase();
    let tags = row.tags.to_lowercase();
    let mut score = 0.0;
    for term in terms {
        if content.contains(term) {
            score += 1.0;
        } else if summary.contains(term) {
            score += 0.7;
        } else if tags.contains(term) {
            score += 0.5;
        }
    }
    score / terms.len() as f64
}

fn unit_interval(value: f64) -> f64 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Clamp a signed score into `[-1, 1]`.
fn unit_signed(value: f64) -> f64 {
    if value.is_finite() {
        value.clamp(-1.0, 1.0)
    } else {
        0.0
    }
}

pub fn truncate_utf8(value: &str, max_bytes: usize) -> &str {
    if value.len() <= max_bytes {
        return value;
    }
    let mut end = max_bytes;
    while end > 0 && !value.is_char_boundary(end) {
        end -= 1;
    }
    &value[..end]
}

/// Fallible conversion that rejects malformed or future memory types.
///
/// Retrieval and persistence paths should use this function so unknown records are
/// never silently reclassified.
pub fn try_row_to_item(row: MemoryRow) -> Result<MemoryItem> {
    let memory_type = MemoryType::parse(&row.kind).ok_or_else(|| {
        PhoenixError::Invalid(format!(
            "memory record `{}` has unknown type `{}`",
            row.id, row.kind
        ))
    })?;
    let state = row
        .state
        .as_deref()
        .and_then(MemoryState::parse)
        .unwrap_or(MemoryState::Active);
    Ok(MemoryItem {
        kind: MemoryKind::parse(&row.kind),
        memory_type,
        id: row.id,
        scope: row.scope,
        workspace: row.workspace,
        agent_id: row.agent_id,
        key: row.memory_key,
        content: row.content,
        summary: row.summary,
        tags: if row.tags.is_empty() {
            Vec::new()
        } else {
            row.tags
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        },
        source_kind: row.source_kind,
        source_ref: row.source_ref,
        confidence: unit_interval(row.confidence),
        salience: unit_interval(row.salience),
        importance: unit_interval(row.importance),
        uncertainty: unit_interval(row.uncertainty),
        affect: Affect {
            valence: unit_signed(row.affect_valence),
            arousal: unit_interval(row.affect_arousal),
        },
        state,
        provenance: row
            .provenance
            .as_deref()
            .map(Provenance::from_json)
            .unwrap_or_default(),
        valid_from: row.valid_from,
        valid_to: row.valid_to,
        observed_at: row.observed_at,
        accessed_at: row.accessed_at,
        access_count: row.access_count,
        success_count: row.success_count,
        failure_count: row.failure_count,
        last_reinforced_at: row.last_reinforced_at,
        created_at: row.created_at,
        updated_at: row.updated_at,
        expires_at: row.expires_at,
        content_hash: row.content_hash,
        embedded: row.embedding.is_some(),
    })
}

fn substrate_record_to_item(
    record: phoenix_storage_surrealdb::memory_substrate::MemoryRecord,
) -> Result<MemoryItem> {
    let memory_type = MemoryType::parse(&record.memory_type).ok_or_else(|| {
        PhoenixError::Invalid(format!(
            "memory record `{}` has unknown type `{}`",
            record.id, record.memory_type
        ))
    })?;
    let state = MemoryState::parse(&record.state).ok_or_else(|| {
        PhoenixError::Invalid(format!(
            "memory record `{}` has unknown state `{}`",
            record.id, record.state
        ))
    })?;
    let provenance = if record.provenance.is_empty() {
        record
            .source_kind
            .as_deref()
            .map(ProvenanceSource::new)
            .map(Provenance::single)
            .unwrap_or_default()
    } else {
        Provenance::from_json(&serde_json::json!({ "sources": record.provenance }).to_string())
    };
    Ok(MemoryItem {
        id: record.id,
        kind: MemoryKind::parse(&record.memory_type),
        memory_type,
        scope: record.scope,
        workspace: record.workspace,
        agent_id: None,
        key: record.key.or(record.about),
        content: record.content,
        summary: record.summary,
        tags: record.tags,
        source_kind: record.source_kind,
        source_ref: record.source_ref,
        confidence: unit_interval(record.confidence),
        salience: unit_interval(record.salience),
        importance: unit_interval(record.salience),
        uncertainty: unit_interval(1.0 - record.confidence),
        affect: Affect::default(),
        state,
        provenance,
        valid_from: record.valid_from,
        valid_to: record.valid_until.clone(),
        observed_at: record.asserted_at,
        accessed_at: None,
        access_count: 0,
        success_count: record.success_count,
        failure_count: record.fail_count,
        last_reinforced_at: None,
        created_at: record.created_at.clone().unwrap_or_default(),
        updated_at: record.created_at.clone().unwrap_or_default(),
        // The retention expiry is stored in its own field. A record written before
        // the field was read back only carries the validity window, so the window
        // is the fallback: a record that was written with an expiry must still
        // report one.
        expires_at: record.expires_at.or(record.valid_until),
        content_hash: None,
        embedded: record.embedding.is_some(),
    })
}

/// Compatibility conversion for callers that rely on the original infallible API.
/// New code should use [`try_row_to_item`] and handle unknown stored types explicitly.
#[deprecated(note = "use try_row_to_item to reject unknown persisted memory types")]
pub fn row_to_item(mut row: MemoryRow) -> MemoryItem {
    if MemoryType::parse(&row.kind).is_none() {
        row.kind = MemoryType::Note.as_str().to_string();
    }
    try_row_to_item(row).expect("note is a supported memory type")
}

#[cfg(test)]
mod row_conversion_tests {
    use super::{try_row_to_item, MemoryType};
    use phoenix_core::PhoenixError;
    use phoenix_storage_surrealdb::MemoryRow;

    #[test]
    fn every_supported_memory_type_round_trips_without_coercion() {
        for memory_type in MemoryType::ALL {
            let row = MemoryRow::new("memory-test", memory_type.as_str(), "workspace", "content");
            let item = try_row_to_item(row).expect("every declared type should decode");
            assert_eq!(item.memory_type, *memory_type);
        }
    }

    #[test]
    fn unknown_persisted_memory_types_are_rejected_without_exposing_content() {
        let row = MemoryRow::new(
            "memory-corrupt",
            "future_type",
            "workspace",
            "private memory content",
        );
        let error = try_row_to_item(row).expect_err("unknown types must not become notes");

        match error {
            PhoenixError::Invalid(message) => {
                assert!(message.contains("memory-corrupt"));
                assert!(message.contains("future_type"));
                assert!(!message.contains("private memory content"));
            }
            other => panic!("expected an invalid-record error, got {other:?}"),
        }
    }
}
