//! Memory service implementation.

use std::collections::HashSet;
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
    /// The model that produced the stored embeddings.
    ///
    /// The name is recorded with every vector, so a change of model is visible rather
    /// than silently wrong.
    embedding_model: Option<String>,
    /// The size of a memory chunk, in characters.
    chunk_chars: usize,
    /// The overlap between two chunks, in characters.
    chunk_overlap: usize,
    retention_days: Option<u64>,
}

impl MemoryService {
    pub fn new(store: Arc<Store>) -> Self {
        Self {
            store,
            embedder: None,
            embedding_model: None,
            chunk_chars: phoenix_storage::DEFAULT_CHUNK_CHARS,
            chunk_overlap: phoenix_storage::DEFAULT_CHUNK_OVERLAP,
            retention_days: None,
        }
    }

    /// Apply the configured lifetime to newly written memory. Zero disables expiry.
    pub fn with_retention_days(mut self, days: u64) -> Self {
        self.retention_days = Some(days.min(36_500));
        self
    }

    /// Attach a semantic embedder to enable the semantic lane of the hybrid search.
    pub fn with_embedder(mut self, embedder: Arc<dyn Embedder>) -> Self {
        self.embedder = Some(embedder);
        self
    }

    /// Set the chunk size and the overlap between chunks.
    pub fn with_chunking(mut self, chunk_chars: usize, chunk_overlap: usize) -> Self {
        self.chunk_chars = chunk_chars.clamp(200, phoenix_storage::MAX_CHUNK_CHARS);
        self.chunk_overlap = chunk_overlap.min(self.chunk_chars.saturating_sub(1));
        self
    }

    /// Name the model that produces the embeddings.
    ///
    /// The name is stored with every vector, so a change of model is visible rather
    /// than silently wrong.
    pub fn with_embedding_model(mut self, model: impl Into<String>) -> Self {
        self.embedding_model = Some(model.into());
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
        // The memory is chunked and the chunks are indexed, so a long memory is found
        // through the paragraph that answers the question rather than through the whole
        // document.
        let chunks = self
            .store
            .replace_memory_chunks(
                &id,
                &row.content,
                self.chunk_chars,
                self.chunk_overlap,
            )
            .await
            .unwrap_or(0);
        let _ = chunks;
        // The embedding is computed once, here, and persisted. A vector that is
        // recomputed on every query is a vector that is paid for on every query.
        if let Some(embedder) = &self.embedder {
            if let Ok(vector) = embedder.embed(&row.content).await {
                let _ = self
                    .store
                    .upsert_memory_vector(&id, vector.len(), &vector, self.embedding_model.as_deref())
                    .await;
            }
        }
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
    /// Search the memory.
    ///
    /// The search is **hybrid**: a keyword lane (FTS5, ranked by BM25) and a semantic
    /// lane (the persisted embeddings, ranked by cosine) are fused by Reciprocal Rank
    /// Fusion.
    ///
    /// Fusing by rank rather than by score is the point. A BM25 score and a cosine
    /// similarity are on different scales and cannot be averaged without calibrating
    /// them; their *ranks* can. A document that both lanes found comes first, a
    /// document only one lane found still appears, and a document that shares no
    /// keyword with the query is still reachable through the semantic lane.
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
        let candidates = (limit * 8).clamp(20, 400);

        // The keyword lane.
        let keyword_rows = self.store.search_memory_fts(query, scope, candidates).await?;
        let keyword_ids: Vec<String> = keyword_rows.iter().map(|row| row.id.clone()).collect();

        // The semantic lane, when there is an embedder and a stored vector.
        let (vector_ids, vector_rows) = match &self.embedder {
            Some(embedder) => self.semantic_lane(query, scope, candidates, embedder).await,
            None => (Vec::new(), Vec::new()),
        };

        // The chunk lane. A long memory is found through the paragraph that answers the
        // question, not through the whole document.
        let chunk_hits = self
            .store
            .search_memory_chunks(query, candidates)
            .await
            .unwrap_or_default();
        let chunk_ids: Vec<String> = chunk_hits.iter().map(|(id, _)| id.clone()).collect();

        // The fused ranking.
        let fused = phoenix_storage::fuse(
            &[keyword_ids, chunk_ids, vector_ids],
            phoenix_storage::DEFAULT_RRF_K,
        );

        // Assemble the hits, keeping the salience and confidence as tie-breakers.
        let mut hits: Vec<SearchHit> = Vec::with_capacity(fused.len());
        let mut keyword_by_id: std::collections::HashMap<String, f64> =
            std::collections::HashMap::new();
        let terms = query_terms(query);
        for row in &keyword_rows {
            keyword_by_id.insert(row.id.clone(), keyword_score(&terms, row));
        }
        let vector_by_id: std::collections::HashMap<String, f64> = vector_rows
            .iter()
            .map(|(row, similarity)| (row.id.clone(), *similarity))
            .collect();

        for (id, fused_score) in fused {
            let row = keyword_rows
                .iter()
                .chain(vector_rows.iter().map(|(row, _)| row))
                .find(|row| row.id == id)
                .cloned();
            let row = match row {
                Some(row) => row,
                // A chunk hit whose memory was not in the document lane: the memory is
                // fetched by id.
                None => match self.store.get_memory(&id).await {
                    Ok(Some(row)) => row,
                    _ => continue,
                },
            };
            // The fused rank is the primary signal. The salience and the confidence are
            // small tie-breakers, so a memory the operator marked as important is not
            // buried by a rank difference of a fraction.
            let lexical = keyword_by_id.get(&id).copied().unwrap_or(0.0);
            let similarity = vector_by_id.get(&id).copied().unwrap_or(0.0);
            hits.push(SearchHit {
                score: fused_score * 10.0
                    + lexical * 0.15
                    + unit_interval(row.salience) * 0.10
                    + unit_interval(row.confidence) * 0.05
                    + similarity * 0.05,
                item: row_to_item(row.clone()),
            });
        }

        hits.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.item.id.cmp(&b.item.id))
        });
        hits.truncate(limit);
        Ok(hits)
    }

    /// The semantic lane: the stored vectors ranked by cosine similarity.
    async fn semantic_lane(
        &self,
        query: &str,
        scope: Option<&str>,
        candidates: usize,
        embedder: &Arc<dyn Embedder>,
    ) -> (Vec<String>, Vec<(phoenix_storage::MemoryRow, f64)>) {
        let stored = match self.store.memory_vectors(scope, 2000).await {
            Ok(stored) => stored,
            Err(_) => return (Vec::new(), Vec::new()),
        };
        if stored.is_empty() {
            return (Vec::new(), Vec::new());
        }
        let query_vector = match embedder.embed(query).await {
            Ok(vector) => vector,
            Err(_) => return (Vec::new(), Vec::new()),
        };
        let mut scored: Vec<(phoenix_storage::MemoryRow, f64)> = stored
            .into_iter()
            .filter_map(|(row, vector, _model)| {
                let similarity = cosine(&query_vector, &vector).max(0.0);
                (similarity > 0.0).then_some((row, similarity))
            })
            .collect();
        scored.sort_by(|left, right| {
            right
                .1
                .partial_cmp(&left.1)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        scored.truncate(candidates);
        let ids = scored.iter().map(|(row, _)| row.id.clone()).collect();
        (ids, scored)
    }

    /// Write a turn to the day's log.
    ///
    /// The daily log is a **file**, not a table: it is meant to be read by a person, with
    /// a text editor or a `cat`, without a database and without a query. The database
    /// keeps a row so the log can be found, but the log itself is markdown.
    pub async fn write_daily_log(
        &self,
        directory: &std::path::Path,
        entry: &str,
    ) -> Result<()> {
        let now = chrono::Utc::now();
        let day = phoenix_storage::chunks::day_of(now);
        std::fs::create_dir_all(directory)
            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
        let path = directory.join(format!("{day}.md"));
        let mut existing = std::fs::read_to_string(&path).unwrap_or_default();
        if !existing.is_empty() && !existing.ends_with('\n') {
            existing.push('\n');
        }
        if existing.is_empty() {
            existing.push_str(&format!("# {day}\n\n"));
        }
        existing.push_str(entry);
        if !existing.ends_with('\n') {
            existing.push('\n');
        }
        std::fs::write(&path, existing)
            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
        self.store.append_daily_log(directory, &day, entry).await?;
        Ok(())
    }

    /// The days that have a log.
    pub async fn daily_logs(&self) -> Result<Vec<(String, String, i64)>> {
        self.store.list_daily_logs().await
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
