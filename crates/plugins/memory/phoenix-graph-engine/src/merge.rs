//! Merge-upsert semantics, after LightRAG.
//!
//! Re-extracting a document or ingesting an overlapping one must never rebuild
//! the graph: entities are keyed by their normalized name and *merged* —
//! descriptions are deduplicated and appended, source-chunk lists accumulate,
//! counters bump. Relations are keyed by `(subject, predicate, object)` and
//! accumulate the same way.

use phoenix_storage_surrealdb::{GraphEntityRow, GraphRelationRow};

use crate::types::ExtractedRelation;

/// The maximum description lines kept on one entity.
const MAX_DESCRIPTION_LINES: usize = 8;
/// The maximum source chunks tracked by one entity.
const MAX_SOURCE_CHUNKS: usize = 64;
/// The maximum fact sentences kept on one relation.
const MAX_FACTS: usize = 8;

/// Lowercase, strip punctuation, collapse whitespace: the entity key.
pub fn normalize_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut last_space = true;
    for character in name.chars() {
        if character.is_alphanumeric() {
            out.extend(character.to_lowercase());
            last_space = false;
        } else if !last_space {
            out.push(' ');
            last_space = true;
        }
    }
    out.trim().to_string()
}

/// The merged entity values, ready to persist.
pub struct MergedEntity {
    pub name: String,
    pub entity_type: String,
    pub description: String,
    pub source_chunk_ids: Vec<String>,
    pub source_count: i64,
}

/// Merge one extraction into an entity's stored state.
pub fn merge_entity(
    existing: Option<&GraphEntityRow>,
    name: &str,
    entity_type: &str,
    description: &str,
    chunk_id: &str,
) -> MergedEntity {
    match existing {
        None => MergedEntity {
            name: name.to_string(),
            entity_type: entity_type.to_string(),
            description: description
                .lines()
                .take(MAX_DESCRIPTION_LINES)
                .collect::<Vec<_>>()
                .join("\n"),
            source_chunk_ids: vec![chunk_id.to_string()],
            source_count: 1,
        },
        Some(row) => {
            let mut lines: Vec<String> = row
                .description
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .map(str::to_string)
                .collect();
            let candidate = description.trim();
            if !candidate.is_empty() && !lines.iter().any(|line| line == candidate) {
                lines.push(candidate.to_string());
            }
            lines.truncate(MAX_DESCRIPTION_LINES);
            let mut chunks = row.source_chunk_ids.clone();
            if !chunks.iter().any(|existing| existing == chunk_id)
                && chunks.len() < MAX_SOURCE_CHUNKS
            {
                chunks.push(chunk_id.to_string());
            }
            MergedEntity {
                name: row.name.clone(),
                entity_type: if row.entity_type == "unknown" || row.entity_type.is_empty() {
                    entity_type.to_string()
                } else {
                    row.entity_type.clone()
                },
                description: lines.join("\n"),
                source_chunk_ids: chunks,
                source_count: row.source_count + 1,
            }
        }
    }
}

/// The merged relation values, ready to persist.
pub struct MergedRelation {
    pub predicate: String,
    pub fact: String,
    pub weight: f64,
    pub confidence: f64,
    pub polarity: String,
    pub source_chunk_ids: Vec<String>,
    pub source_count: i64,
}

/// Merge one extraction into a relation's stored state.
pub fn merge_relation(
    existing: Option<&GraphRelationRow>,
    incoming: &ExtractedRelation,
    chunk_id: &str,
) -> MergedRelation {
    match existing {
        None => MergedRelation {
            predicate: incoming.predicate.clone(),
            fact: incoming
                .fact
                .lines()
                .take(MAX_FACTS)
                .collect::<Vec<_>>()
                .join("\n"),
            weight: 1.0,
            confidence: incoming.confidence,
            polarity: incoming.polarity.clone(),
            source_chunk_ids: vec![chunk_id.to_string()],
            source_count: 1,
        },
        Some(row) => {
            let mut facts: Vec<String> = row
                .fact
                .split('\n')
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .map(str::to_string)
                .collect();
            let candidate = incoming.fact.trim();
            if !candidate.is_empty() && !facts.iter().any(|existing| existing == candidate) {
                facts.push(candidate.to_string());
            }
            facts.truncate(MAX_FACTS);
            let mut chunks = row.source_chunk_ids.clone();
            if !chunks.iter().any(|existing| existing == chunk_id)
                && chunks.len() < MAX_SOURCE_CHUNKS
            {
                chunks.push(chunk_id.to_string());
            }
            MergedRelation {
                predicate: row.predicate.clone(),
                fact: facts.join("\n"),
                weight: row.weight + 1.0,
                confidence: row.confidence.max(incoming.confidence),
                polarity: incoming.polarity.clone(),
                source_chunk_ids: chunks,
                source_count: row.source_count + 1,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_normalize_stably() {
        assert_eq!(normalize_name("  Phoenix  Rebuild "), "phoenix rebuild");
        assert_eq!(normalize_name("SurrealDB-3.x!"), "surrealdb 3 x");
        assert_eq!(normalize_name("Alpha"), normalize_name("ALPHA"));
    }

    #[test]
    fn entity_merge_accumulates_descriptions_and_chunks() {
        let merged = merge_entity(None, "Phoenix", "project", "first fact", "c1");
        assert_eq!(merged.source_count, 1);
        // Build a stored row from the first merge.
        let row = GraphEntityRow {
            id: surrealdb::types::RecordId::new("graph_entity", "x"),
            entity_id: "x".into(),
            owner_id: "o".into(),
            workspace: "w".into(),
            name: merged.name.clone(),
            normalized_name: "phoenix".into(),
            entity_type: merged.entity_type.clone(),
            description: merged.description.clone(),
            source_chunk_ids: merged.source_chunk_ids.clone(),
            source_count: merged.source_count,
            degree: 0,
            pagerank: 0.0,
            community_id: None,
            valid_from: None,
            valid_to: None,
            created_at: surrealdb::types::Datetime::now(),
            updated_at: surrealdb::types::Datetime::now(),
        };
        let second = merge_entity(Some(&row), "Phoenix", "project", "second fact", "c1");
        assert_eq!(second.source_count, 2, "same chunk still bumps the counter");
        assert_eq!(
            second.source_chunk_ids.len(),
            1,
            "chunk list stays deduplicated"
        );
        let third = merge_entity(Some(&row), "Phoenix", "project", "second fact", "c2");
        assert!(third.description.contains("second fact"));
        assert_eq!(third.source_chunk_ids.len(), 2);
    }
}
