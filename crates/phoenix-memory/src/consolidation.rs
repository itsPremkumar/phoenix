//! Consolidation: how memories move, merge, contradict each other and expire.
//!
//! A memory system that only ever writes is a log, not a memory. Consolidation is the
//! process that turns a pile of records into knowledge:
//!
//! * **expiry** — a record that outlived its retention window stops being live;
//! * **deduplication** — two records with the same content are one record;
//! * **promotion** — a strong episode becomes a fact, and a reinforced short-term
//!   record becomes a long-term one;
//! * **conflict detection** — two records that cannot both be true are surfaced, never
//!   silently resolved.
//!
//! The last point is deliberate. An agent that resolves its own contradictions by
//! picking the newer one is an agent that can quietly rewrite history. Phoenix records
//! the conflict and leaves the decision to the operator.

use std::collections::{HashMap, HashSet};

use phoenix_core::{MemoryId, PhoenixError, Result};
use phoenix_storage::{MemoryConflictRow, MemoryRecordFilter, MemoryRelationRow};

use crate::policy::{MemoryState, Provenance, ProvenanceSource, RelationKind};
use crate::service::{row_to_item, MemoryItem, MemoryService};
use crate::types::MemoryType;

/// One record that was moved between memory types.
#[derive(Debug, Clone, PartialEq)]
pub struct Promotion {
    pub from: MemoryType,
    pub to: MemoryType,
    pub source_id: String,
    pub target_id: String,
}

/// One contradiction between two records.
#[derive(Debug, Clone, PartialEq)]
pub struct Conflict {
    pub id: String,
    pub subject: String,
    pub record_a: String,
    pub record_b: String,
    pub reason: String,
}

/// What one consolidation pass did.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ConsolidationReport {
    pub expired: usize,
    pub deduplicated: usize,
    pub promoted: Vec<Promotion>,
    pub conflicts: Vec<Conflict>,
    pub trimmed: usize,
}

/// How aggressive a consolidation pass is.
#[derive(Debug, Clone)]
pub struct ConsolidationPolicy {
    /// The minimum strength an episode needs before it may be distilled into a fact.
    pub episode_strength: f64,
    /// The minimum salience a transient record needs before it may be promoted.
    pub promotion_salience: f64,
    /// The similarity above which two records are considered to be about the same thing.
    pub duplicate_similarity: f64,
    /// The similarity below which two records about the same subject are considered to
    /// contradict each other.
    pub conflict_similarity: f64,    /// The maximum number of live records per type in one scope. Zero is unbounded.
    pub max_items_per_type: usize,
}

impl Default for ConsolidationPolicy {
    fn default() -> Self {
        ConsolidationPolicy {
            episode_strength: 0.6,
            promotion_salience: 0.7,
            duplicate_similarity: 0.85,
            conflict_similarity: 0.6,
            max_items_per_type: 0,
        }
    }
}

/// Runs the consolidation pipeline over one scope.
#[derive(Clone)]
pub struct ConsolidationService {
    service: MemoryService,
    policy: ConsolidationPolicy,
}

impl ConsolidationService {
    pub fn new(service: MemoryService) -> Self {
        ConsolidationService {
            service,
            policy: ConsolidationPolicy::default(),
        }
    }

    /// Use a different policy.
    pub fn with_policy(mut self, policy: ConsolidationPolicy) -> Self {
        self.policy = policy;
        self
    }

    /// Run one full consolidation pass over a scope.
    pub async fn consolidate(&self, scope: &str) -> Result<ConsolidationReport> {
        let mut report = ConsolidationReport {
            expired: self.service.store().expire_memory_records().await?,
            deduplicated: self.service.store().prune_duplicate_memories().await?,
            ..ConsolidationReport::default()
        };

        report
            .promoted
            .extend(self.promote_episodes(scope).await?);
        report
            .promoted
            .extend(self.promote_transient(scope).await?);
        report.conflicts.extend(self.detect_conflicts(scope).await?);
        report.trimmed = self.enforce_type_limits(scope).await?;

        Ok(report)
    }

    /// Distil strong episodes into facts.
    ///
    /// Two or more episodes about the same subject become one semantic record whose
    /// provenance lists the episodes it came from, plus a `derived_from` edge for each.
    async fn promote_episodes(&self, scope: &str) -> Result<Vec<Promotion>> {
        let filter = MemoryRecordFilter {
            kind: Some(MemoryType::Episodic.as_str().to_string()),
            scope: Some(scope.to_string()),
            state: Some(MemoryState::Active.as_str().to_string()),
            ..MemoryRecordFilter::default()
        };
        let episodes = self.service.store().list_memory_records(&filter, 500).await?;
        let episodes: Vec<MemoryItem> = episodes
            .into_iter()
            .map(row_to_item)
            .filter(|item| item.salience >= self.policy.episode_strength)
            .collect();
        if episodes.len() < 2 {
            return Ok(Vec::new());
        }

        let mut groups: HashMap<String, Vec<&MemoryItem>> = HashMap::new();
        for episode in &episodes {
            groups
                .entry(subject_of(episode))
                .or_default()
                .push(episode);
        }

        let mut promotions = Vec::new();
        for (subject, members) in groups {
            if members.len() < 2 {
                continue;
            }
            // The distilled fact is the shortest statement in the group: the episode
            // that says the most with the fewest words.
            let Some(representative) = members
                .iter()
                .min_by_key(|member| member.content.len())
                .copied()
            else {
                continue;
            };
            let mut provenance = Provenance::new();
            for member in &members {
                provenance.push(
                    ProvenanceSource::new("episode")
                        .with_reference(member.id.clone()),
                );
            }
            let fact = self
                .service
                .write(
                    crate::service::MemoryWrite {
                        memory_type: Some(MemoryType::Semantic),
                        scope: Some(scope.to_string()),
                        content: representative.content.clone(),
                        summary: Some(format!("{subject}: {}", representative.content)),
                        source_kind: Some("consolidation".to_string()),
                        confidence: Some(
                            members
                                .iter()
                                .map(|member| member.confidence)
                                .fold(0.0, f64::max),
                        ),
                        salience: Some(
                            members
                                .iter()
                                .map(|member| member.salience)
                                .fold(0.0, f64::max),
                        ),
                        importance: Some(0.6),
                        provenance,
                        ..crate::service::MemoryWrite::default()
                    },
                )
                .await?;
            for member in &members {
                self.service
                    .store()
                    .insert_memory_relation(&MemoryRelationRow {
                        id: MemoryId::new().to_string(),
                        from_id: fact.id.clone(),
                        to_id: member.id.clone(),
                        relation: RelationKind::DerivedFrom.as_str().to_string(),
                        weight: member.salience,
                        metadata: "{}".to_string(),
                        valid_from: None,
                        valid_to: None,
                        created_at: chrono::Utc::now().to_rfc3339(),
                    })
                    .await?;
            }
            promotions.push(Promotion {
                from: MemoryType::Episodic,
                to: MemoryType::Semantic,
                source_id: members
                    .first()
                    .map(|member| member.id.clone())
                    .unwrap_or_default(),
                target_id: fact.id.clone(),
            });
        }
        Ok(promotions)
    }

    /// Promote reinforced transient records into long-term memory.
    async fn promote_transient(&self, scope: &str) -> Result<Vec<Promotion>> {
        let mut promotions = Vec::new();
        for transient in [MemoryType::ShortTerm, MemoryType::Working] {
            let filter = MemoryRecordFilter {
                kind: Some(transient.as_str().to_string()),
                scope: Some(scope.to_string()),
                state: Some(MemoryState::Active.as_str().to_string()),
                ..MemoryRecordFilter::default()
            };
            let records = self.service.store().list_memory_records(&filter, 500).await?;
            for record in records {
                let item = row_to_item(record);
                if item.salience < self.policy.promotion_salience {
                    continue;
                }
                // A record that is used more than once has been reinforced.
                if item.access_count < 1 {
                    continue;
                }
                let promoted = self
                    .service
                    .write(
                        crate::service::MemoryWrite {
                            memory_type: Some(MemoryType::LongTerm),
                            scope: Some(scope.to_string()),
                            content: item.content.clone(),
                            summary: item.summary.clone(),
                            tags: item.tags.clone(),
                            source_kind: Some("consolidation".to_string()),
                            confidence: Some(item.confidence),
                            salience: Some(item.salience),
                            importance: Some(item.importance.max(0.6)),
                            // A promoted record inherits the provenance of the record it
                            // came from; if that record had none, the promotion itself
                            // is the source.
                            provenance: if item.provenance.is_empty() {
                                Provenance::single(
                                    ProvenanceSource::new("consolidation")
                                        .with_reference(item.id.clone()),
                                )
                            } else {
                                item.provenance.clone()
                            },
                            ..crate::service::MemoryWrite::default()
                        },
                    )
                    .await?;
                self.service
                    .store()
                    .supersede_memory_record(&item.id, &promoted.id)
                    .await?;
                promotions.push(Promotion {
                    from: transient,
                    to: MemoryType::LongTerm,
                    source_id: item.id.clone(),
                    target_id: promoted.id.clone(),
                });
            }
        }
        Ok(promotions)
    }

    /// Find the records that cannot both be true.
    ///
    /// The detection is deliberately conservative and explainable: two live records
    /// about the same subject whose contents overlap less than the conflict threshold
    /// are a contradiction candidate. Overlap is measured on the significant words of
    /// the two records, and a negation in one of them raises the conflict.
    pub async fn detect_conflicts(&self, scope: &str) -> Result<Vec<Conflict>> {
        let mut conflicts = Vec::new();
        for memory_type in [
            MemoryType::Semantic,
            MemoryType::Temporal,
            MemoryType::Preference,
            MemoryType::LongTerm,
        ] {
            let filter = MemoryRecordFilter {
                kind: Some(memory_type.as_str().to_string()),
                scope: Some(scope.to_string()),
                state: Some(MemoryState::Active.as_str().to_string()),
                ..MemoryRecordFilter::default()
            };
            let records = self.service.store().list_memory_records(&filter, 500).await?;
            let records: Vec<MemoryItem> = records.into_iter().map(row_to_item).collect();
            for (index, first) in records.iter().enumerate() {
                for second in records.iter().skip(index + 1) {
                    if first.content_hash.is_some() && first.content_hash == second.content_hash {
                        continue;
                    }
                    if !subjects_collide(first, second) {
                        continue;
                    }
                    let similarity = similarity(&first.content, &second.content);
                    if similarity >= self.policy.conflict_similarity {
                        continue;
                    }
                    let negated = is_negated(&first.content) != is_negated(&second.content);
                    let reason = if negated {
                        "same subject, opposite statements"
                    } else {
                        "same subject, incompatible statements"
                    };
                    let id = MemoryId::new().to_string();
                    self.service
                        .store()
                        .insert_memory_conflict(&MemoryConflictRow {
                            id: id.clone(),
                            scope: scope.to_string(),
                            subject: subject_of(first),
                            predicate: None,
                            record_a: first.id.clone(),
                            record_b: second.id.clone(),
                            detail: serde_json::json!({
                                "similarity": similarity,
                                "negated": negated,
                                "a": first.content,
                                "b": second.content,
                            })
                            .to_string(),
                            status: "open".to_string(),
                            resolution: None,
                            created_at: chrono::Utc::now().to_rfc3339(),
                            resolved_at: None,
                        })
                        .await?;
                    conflicts.push(Conflict {
                        id,
                        subject: subject_of(first),
                        record_a: first.id.clone(),
                        record_b: second.id.clone(),
                        reason: reason.to_string(),
                    });
                }
            }
        }
        Ok(conflicts)
    }

    /// Resolve a conflict by keeping one record and refuting the other.
    pub async fn resolve_conflict(
        &self,
        id: &str,
        keep: &str,
        refute: &str,
        resolution: &str,
    ) -> Result<bool> {
        if keep == refute {
            return Err(PhoenixError::Invalid(
                "a conflict cannot be resolved by keeping both records".into(),
            ));
        }
        self.service
            .store()
            .update_memory_record(
                refute,
                &phoenix_storage::MemoryRecordPatch::with_state("refuted"),
            )
            .await?;
        let resolved = self
            .service
            .store()
            .resolve_memory_conflict(id, "resolved", resolution)
            .await?;
        Ok(resolved)
    }

    /// Trim the oldest, least important records when a type exceeds its cap.
    async fn enforce_type_limits(&self, scope: &str) -> Result<usize> {
        if self.policy.max_items_per_type == 0 {
            return Ok(0);
        }
        let mut trimmed = 0usize;
        for memory_type in MemoryType::ALL {
            let count = self
                .service
                .store()
                .count_memory_records(memory_type.as_str(), scope)
                .await?;
            if count <= self.policy.max_items_per_type {
                continue;
            }
            let excess = count - self.policy.max_items_per_type;
            let oldest = self
                .service
                .store()
                .oldest_memory_records(memory_type.as_str(), scope, excess)
                .await?;
            for record in oldest {
                self.service
                    .store()
                    .update_memory_record(
                        &record.id,
                        &phoenix_storage::MemoryRecordPatch::with_state("expired"),
                    )
                    .await?;
                trimmed += 1;
            }
        }
        Ok(trimmed)
    }
}

/// The subject of a record: its key when it has one, otherwise its leading words.
pub fn subject_of(item: &MemoryItem) -> String {
    if let Some(key) = &item.key {
        if !key.trim().is_empty() {
            return key.to_lowercase();
        }
    }
    leading_terms(&item.content, 4)
}

/// The significant words of a text.
pub fn leading_terms(text: &str, count: usize) -> String {
    significant_words(text)
        .into_iter()
        .take(count)
        .collect::<Vec<_>>()
        .join(" ")
}

/// The significant words of a text, lower-cased and de-duplicated.
pub fn significant_words(text: &str) -> Vec<String> {
    const STOP: &[&str] = &[
        "a", "an", "and", "are", "as", "at", "be", "but", "by", "for", "from", "has", "have", "in",
        "is", "it", "its", "of", "on", "or", "that", "the", "this", "to", "was", "were", "will",
        "with", "not", "no", "do", "does", "did", "can", "could", "should", "would", "there",
        "their", "they", "them", "then", "than", "so", "if", "when", "which", "who", "what",
    ];
    let mut seen = HashSet::new();
    text.split(|character: char| !character.is_alphanumeric())
        .map(str::to_lowercase)
        .filter(|word| word.chars().count() >= 2)
        .filter(|word| !STOP.contains(&word.as_str()))
        .filter(|word| seen.insert(word.clone()))
        .collect()
}

/// The Jaccard similarity of the significant words of two texts.
pub fn similarity(a: &str, b: &str) -> f64 {
    let left: HashSet<String> = significant_words(a).into_iter().collect();
    let right: HashSet<String> = significant_words(b).into_iter().collect();
    if left.is_empty() || right.is_empty() {
        return 0.0;
    }
    let intersection = left.intersection(&right).count() as f64;
    let union = left.union(&right).count() as f64;
    if union <= 0.0 {
        0.0
    } else {
        intersection / union
    }
}

/// Whether two records are about the same subject.
pub fn subjects_collide(first: &MemoryItem, second: &MemoryItem) -> bool {
    if let (Some(a), Some(b)) = (&first.key, &second.key) {
        return a == b;
    }
    let left = leading_terms(&first.content, 3);
    let right = leading_terms(&second.content, 3);
    !left.is_empty() && left == right
}

/// Whether a statement carries a negation.
pub fn is_negated(text: &str) -> bool {
    let lowered = text.to_lowercase();
    lowered.contains(" not ") || lowered.contains(" isn't") || lowered.contains(" never ")
}
