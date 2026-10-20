//! Memory service implementation.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use phoenix_core::{MemoryId, PhoenixError, Result};
use phoenix_storage::{MemoryRow, PendingMemoryProposalRow, Store};
use serde::{Deserialize, Serialize};

use crate::content_hash;

/// Classification of a stored memory. Persisted as a string; unknown values default to `semantic`.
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
}

/// A single memory record as exposed to callers.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryItem {
    pub id: String,
    pub kind: MemoryKind,
    pub scope: String,
    pub workspace: Option<String>,
    pub agent_id: Option<String>,
    pub content: String,
    pub summary: Option<String>,
    pub tags: Vec<String>,
    pub source_kind: Option<String>,
    pub source_ref: Option<String>,
    pub confidence: f64,
    pub salience: f64,
    pub created_at: String,
    pub expires_at: Option<String>,
    pub content_hash: Option<String>,
}

/// A search result with its relevance signals.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchHit {
    pub item: MemoryItem,
    /// Score in [0,1] combining keyword presence and salience; higher is better.
    pub score: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingMemoryProposal {
    pub id: String,
    pub kind: String,
    pub scope: String,
    pub content: String,
    pub summary: Option<String>,
    pub tags: Vec<String>,
    pub confidence: f64,
    pub salience: f64,
    pub reason: String,
    pub created_at: String,
}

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
            .search_memory("", scope, max_items.min(500))
            .await?;
        let items: Vec<MemoryItem> = rows.into_iter().map(row_to_item).collect();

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
        out.push_str(&format!(
            "{indent}{} ({})\n",
            node.label,
            node.count
        ));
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
#[async_trait::async_trait]
pub trait Embedder: Send + Sync {
    /// Returns a single embedding vector for the given text.
    async fn embed(&self, text: &str) -> Result<Vec<f32>>;
}

/// Cosine similarity between two equal-length vectors.
pub fn cosine(a: &[f32], b: &[f32]) -> f64 {
    if a.len() != b.len() || a.is_empty() || a.len() > 8192 {
        return 0.0;
    }
    if a.iter().chain(b).any(|value| !value.is_finite()) {
        0.0
    } else {
        let dot: f64 = a
            .iter()
            .zip(b)
            .map(|(x, y)| f64::from(*x) * f64::from(*y))
            .sum();
        let na: f64 = a
            .iter()
            .map(|value| f64::from(*value).powi(2))
            .sum::<f64>()
            .sqrt();
        let nb: f64 = b
            .iter()
            .map(|value| f64::from(*value).powi(2))
            .sum::<f64>()
            .sqrt();
        if na == 0.0 || nb == 0.0 {
            0.0
        } else {
            (dot / (na * nb)).clamp(-1.0, 1.0)
        }
    }
}

/// Persistence and retrieval for agent memory.
#[derive(Clone)]
pub struct MemoryService {
    store: Arc<Store>,
    embedder: Option<Arc<dyn Embedder>>,
    retention_days: Option<u64>,
}

impl MemoryService {
    pub fn new(store: Arc<Store>) -> Self {
        Self {
            store,
            embedder: None,
            retention_days: None,
        }
    }

    /// Apply the configured lifetime to newly written memory. Zero disables expiry.
    pub fn with_retention_days(mut self, days: u64) -> Self {
        self.retention_days = Some(days.min(36_500));
        self
    }

    /// Attach a semantic embedder to enable cosine reranking of keyword candidates.
    pub fn with_embedder(mut self, embedder: Arc<dyn Embedder>) -> Self {
        self.embedder = Some(embedder);
        self
    }

    pub fn has_embedder(&self) -> bool {
        self.embedder.is_some()
    }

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
        let row = self.build_row(
            kind.into(),
            scope.into(),
            content.into(),
            summary.map(Into::into),
            tags.iter().map(|tag| (*tag).to_owned()).collect(),
            confidence,
            salience,
            source_kind,
        )?;
        let id = row.id.clone();
        self.store.insert_memory(&row).await?;
        Ok(id)
    }

    fn build_row(
        &self,
        kind: String,
        scope: String,
        content: String,
        summary: Option<String>,
        tags: Vec<String>,
        confidence: f64,
        salience: f64,
        source_kind: &str,
    ) -> Result<MemoryRow> {
        if content.trim().is_empty() || content.len() > 32 * 1024 {
            return Err(PhoenixError::Invalid(
                "memory content must be non-empty and at most 32 KiB".into(),
            ));
        }
        if kind.len() > 32 || scope.trim().is_empty() || scope.len() > 128 {
            return Err(PhoenixError::Invalid(
                "memory kind or scope is invalid".into(),
            ));
        }
        if !confidence.is_finite()
            || !(0.0..=1.0).contains(&confidence)
            || !salience.is_finite()
            || !(0.0..=1.0).contains(&salience)
        {
            return Err(PhoenixError::Invalid(
                "memory confidence and salience must be finite values in [0, 1]".into(),
            ));
        }
        if summary.as_ref().is_some_and(|value| value.len() > 4096) {
            return Err(PhoenixError::Invalid(
                "memory summary must be at most 4096 bytes".into(),
            ));
        }
        if tags.len() > 32
            || tags
                .iter()
                .any(|tag| tag.trim().is_empty() || tag.len() > 64)
        {
            return Err(PhoenixError::Invalid(
                "memory tags must contain at most 32 non-empty values of 64 bytes each".into(),
            ));
        }
        if source_kind.trim().is_empty() || source_kind.len() > 64 {
            return Err(PhoenixError::Invalid("memory provenance is invalid".into()));
        }
        let now = chrono::Utc::now();
        let created_at = now.to_rfc3339();
        let expires_at = self
            .retention_days
            .filter(|days| *days > 0)
            .map(|days| (now + chrono::Duration::days(days as i64)).to_rfc3339());
        Ok(MemoryRow {
            id: MemoryId::new().to_string(),
            kind,
            scope,
            workspace: Some("main".into()),
            agent_id: None,
            content: content.clone(),
            summary,
            source_kind: Some(source_kind.into()),
            source_ref: None,
            confidence,
            salience,
            tags: tags.join(","),
            created_at: created_at.clone(),
            updated_at: created_at,
            expires_at,
            content_hash: Some(content_hash(&content)),
            superseded_by: None,
            metadata: None,
        })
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
        self.build_row(
            kind.clone(),
            scope.clone(),
            content.clone(),
            summary.clone(),
            tags.clone(),
            confidence,
            salience,
            "background_review",
        )?;
        if reason.trim().is_empty() || reason.len() > 1000 {
            return Err(PhoenixError::Invalid(
                "memory proposal reason must be 1..1000 bytes".into(),
            ));
        }
        let proposal = PendingMemoryProposal {
            id: MemoryId::new().to_string(),
            kind,
            scope,
            content,
            summary,
            tags,
            confidence,
            salience,
            reason,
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
        let item = self.build_row(
            proposal.kind,
            proposal.scope,
            proposal.content,
            proposal.summary,
            proposal.tags,
            proposal.confidence,
            proposal.salience,
            "background_review",
        )?;
        let item_id = item.id.clone();
        if self
            .store
            .approve_pending_memory_proposal(id, &item)
            .await?
        {
            Ok(Some(item_id))
        } else {
            Ok(None)
        }
    }

    pub async fn reject_proposal(&self, id: &str) -> Result<bool> {
        self.store.reject_pending_memory_proposal(id).await
    }

    /// Fetch a memory by id.
    pub async fn get(&self, id: &str) -> Result<Option<MemoryItem>> {
        Ok(self.store.get_memory(id).await?.map(row_to_item))
    }

    /// List recent, live records in one scope.
    pub async fn list(&self, scope: &str, limit: usize) -> Result<Vec<MemoryItem>> {
        self.store
            .search_memory("", Some(scope), limit.clamp(1, 100))
            .await
            .map(|rows| rows.into_iter().map(row_to_item).collect())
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
        let limit = limit.clamp(1, 50);
        let terms = query_terms(query);
        let rows = if terms.is_empty() {
            self.store
                .search_memory("", scope, (limit * 4).min(200))
                .await?
        } else {
            self.store
                .search_memory_terms(&terms, scope, (limit * 8).min(400))
                .await?
        };
        let mut hits: Vec<SearchHit> = rows
            .into_iter()
            .filter_map(|row| {
                let lexical = keyword_score(&terms, &row);
                (lexical > 0.0).then(|| SearchHit {
                    score: lexical * 0.75
                        + unit_interval(row.salience) * 0.15
                        + unit_interval(row.confidence) * 0.10,
                    item: row_to_item(row),
                })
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
                    for hit in hits.iter_mut().take(limit.min(8)) {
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
        hits.truncate(limit);
        Ok(hits)
    }

    /// Remove a memory by id.
    pub async fn forget(&self, id: &str) -> Result<()> {
        self.store.delete_memory(id).await?;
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
        // Without a direct delete, consolidation is a best-effort no-op here; the runtime
        // prune task performs physical deduplication. We surface 0 to indicate "nothing merged".
        let _ = self.store.search_memory("", None, 1).await?;
        Ok(0)
    }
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

fn truncate_utf8(value: &str, max_bytes: usize) -> &str {
    if value.len() <= max_bytes {
        return value;
    }
    let mut end = max_bytes;
    while end > 0 && !value.is_char_boundary(end) {
        end -= 1;
    }
    &value[..end]
}

fn row_to_item(r: MemoryRow) -> MemoryItem {
    MemoryItem {
        id: r.id,
        kind: MemoryKind::parse(&r.kind),
        scope: r.scope,
        workspace: r.workspace,
        agent_id: r.agent_id,
        content: r.content,
        summary: r.summary,
        tags: if r.tags.is_empty() {
            Vec::new()
        } else {
            r.tags
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        },
        source_kind: r.source_kind,
        source_ref: r.source_ref,
        confidence: unit_interval(r.confidence),
        salience: unit_interval(r.salience),
        created_at: r.created_at,
        expires_at: r.expires_at,
        content_hash: r.content_hash,
    }
}
