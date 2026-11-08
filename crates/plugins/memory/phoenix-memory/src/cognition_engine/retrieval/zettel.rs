//! A-MEM style agentic memory: Zettelkasten linking on ingress and neighbor
//! evolution.
//!
//! A Zettelkasten stays useful because each new note is *linked* into the notes it
//! relates to at the moment it is written, and because writing a note strengthens
//! the neighbors it touched — retrieval then follows the web of associations
//! instead of a flat keyword index. A-MEM mechanizes both habits for agent memory:
//! keywords drive automatic linking of a new note to its closest existing notes,
//! and the act of writing lifts those neighbors' salience so they surface sooner.
//! The links are `memory_rel` edges, so the Zettelkasten and the relation graph
//! are one structure.

use std::collections::HashMap;

use surrealdb::types::{RecordId, SurrealValue};

use phoenix_storage_surrealdb::engine::value;
use phoenix_storage_surrealdb::schema::{MEMORY_RELATION_TABLE, MEMORY_TABLE};

use crate::cognition_engine::repo::{now_datetime, CognitionRepo};
use crate::cognition_engine::types::{CognitionError, CognitionResult, OwnerScope};

/// Words too common to discriminate between notes. Tokens shorter than four
/// characters are dropped outright, so only the longer stopwords appear here.
const KEYWORD_STOPWORDS: &[&str] = &[
    "about", "after", "again", "also", "always", "been", "before", "being", "both", "could",
    "does", "done", "each", "every", "from", "have", "here", "into", "just", "like", "made",
    "make", "more", "most", "much", "must", "only", "other", "over", "same", "shall", "should",
    "some", "such", "than", "that", "their", "them", "then", "there", "these", "they", "this",
    "those", "through", "under", "until", "very", "were", "what", "when", "where", "which",
    "while", "will", "with", "would", "your",
];

/// The discriminative keywords of a text, for linking and cueing.
///
/// Lowercase alphanumeric tokens only, stopwords and tokens shorter than four
/// characters dropped — short tokens and function words match too broadly to link
/// notes meaningfully. Order is frequency first, then first appearance, which makes
/// the top keywords both the most distinctive and the earliest-introduced.
pub fn keywords(text: &str, max: usize) -> Vec<String> {
    let lower = text.to_lowercase();
    let mut counts: HashMap<&str, (usize, usize)> = HashMap::new();
    let mut position = 0usize;
    for token in lower.split(|c: char| !c.is_alphanumeric()) {
        if token.is_empty() {
            continue;
        }
        let first_position = position;
        position += 1;
        if token.chars().count() < 4 || KEYWORD_STOPWORDS.contains(&token) {
            continue;
        }
        let entry = counts.entry(token).or_insert((0, first_position));
        entry.0 += 1;
    }
    let mut tokens: Vec<(&str, usize, usize)> = counts
        .into_iter()
        .map(|(token, (count, first))| (token, count, first))
        .collect();
    tokens.sort_by(|left, right| {
        right
            .1
            .cmp(&left.1)
            .then_with(|| left.2.cmp(&right.2))
            .then_with(|| left.0.cmp(right.0))
    });
    tokens
        .into_iter()
        .take(max)
        .map(|(token, _, _)| token.to_string())
        .collect()
}

/// One candidate neighbor from the full-text lookup.
#[derive(Debug, Clone, SurrealValue, serde::Serialize, serde::Deserialize)]
struct ItemRow {
    pub record_id: String,
    /// Kept so the row mirrors the query's projection; linking needs only the id.
    #[allow(dead_code)]
    pub content: String,
}

/// One linked neighbor projected out of `memory_rel`.
#[derive(Debug, Clone, SurrealValue, serde::Serialize, serde::Deserialize)]
struct NeighborRow {
    pub neighbor: String,
}

/// One neighbor's current salience, read before the evolution bump is computed.
#[derive(Debug, Clone, SurrealValue, serde::Serialize, serde::Deserialize)]
struct SalienceRow {
    pub record_id: String,
    pub salience: f64,
}

fn storage(error: phoenix_storage_surrealdb::error::SurrealError) -> CognitionError {
    CognitionError::Storage(error.to_string())
}

/// Link a freshly written note to its closest existing notes (A-MEM ingress).
///
/// The note's top two keywords run against the active memory items; notes that
/// share keywords are the ones a human Zettelkasten keeper would have filed
/// together. Up to `max_links` distinct neighbors are picked by keyword coverage,
/// and each link is a `memory_rel` edge with `kind = 'linked'` whose weight grows
/// with the number of shared keywords — two shared keywords mean more than one.
///
/// The full-text match runs against `search_text` (the field the schema's FULLTEXT
/// index covers, whose value embeds `content`): the pure-text path, no embeddings.
/// Returns the linked neighbor record ids.
pub async fn link_new_note(
    repo: &CognitionRepo,
    owner: &OwnerScope,
    note_record_id: &str,
    text: &str,
    max_links: usize,
) -> CognitionResult<Vec<String>> {
    if max_links == 0 {
        return Ok(Vec::new());
    }
    let top = keywords(text, 2);
    if top.is_empty() {
        return Ok(Vec::new());
    }
    // record id -> (keyword coverage, first matching keyword's index)
    let mut candidates: HashMap<String, (usize, usize)> = HashMap::new();
    for (keyword_index, keyword) in top.iter().enumerate() {
        let rows: Vec<ItemRow> = repo
            .engine()
            .query_with(
                "SELECT record_id, content FROM memory_item \
                 WHERE owner_id = $owner AND scope = $scope AND state = 'active' \
                 AND record_id != $note AND search_text @0@ $kw LIMIT 6;",
                vec![
                    ("owner", value(owner.owner_id.clone())),
                    ("scope", value(owner.scope.clone())),
                    ("note", value(note_record_id.to_string())),
                    ("kw", value(keyword.clone())),
                ],
            )
            .await
            .map_err(storage)?;
        for row in rows {
            if row.record_id == note_record_id {
                continue;
            }
            let entry = candidates
                .entry(row.record_id)
                .or_insert((0, keyword_index));
            entry.0 += 1;
        }
    }
    let mut picked: Vec<(String, usize, usize)> = candidates
        .into_iter()
        .map(|(record_id, (coverage, first))| (record_id, coverage, first))
        .collect();
    // Best coverage first, then earlier keywords, then ids: a total order keeps
    // the pick deterministic when coverage ties.
    picked.sort_by(|left, right| {
        right
            .1
            .cmp(&left.1)
            .then_with(|| left.2.cmp(&right.2))
            .then_with(|| left.0.cmp(&right.0))
    });
    picked.truncate(max_links);
    let mut linked = Vec::with_capacity(picked.len());
    for (neighbor, coverage, _) in picked {
        let weight = (0.3 + 0.1 * coverage as f64).min(0.9);
        repo.engine()
            .execute_with(
                "RELATE $from->$edge->$to SET kind = 'linked', owner_id = $owner, \
                 scope = $scope, weight = $weight, metadata = $metadata, created_at = $now;",
                vec![
                    (
                        "from",
                        value(RecordId::new(MEMORY_TABLE, note_record_id.to_string())),
                    ),
                    (
                        "edge",
                        value(RecordId::new(
                            MEMORY_RELATION_TABLE,
                            uuid::Uuid::new_v4().to_string(),
                        )),
                    ),
                    ("to", value(RecordId::new(MEMORY_TABLE, neighbor.clone()))),
                    ("owner", value(owner.owner_id.clone())),
                    ("scope", value(owner.scope.clone())),
                    ("weight", value(weight)),
                    ("metadata", value("{}".to_string())),
                    ("now", value(now_datetime())),
                ],
            )
            .await
            .map_err(storage)?;
        linked.push(neighbor);
    }
    Ok(linked)
}

/// Evolve the note's neighbors after a write (A-MEM evolution).
///
/// Writing about a topic is evidence it matters: every neighbor already linked to
/// this note has its salience lifted by a fixed increment (capped at 1.0) and its
/// `updated_at` refreshed, so the associations this note participates in surface
/// earlier in salience-ranked recall. The new salience is computed in Rust from a
/// read of the current value — the arithmetic stays in one place and honors the
/// `[0, 1]` ASSERT bound by construction. Returns how many neighbors evolved.
pub async fn evolve_neighbors(
    repo: &CognitionRepo,
    owner: &OwnerScope,
    note_record_id: &str,
) -> CognitionResult<usize> {
    let rows: Vec<NeighborRow> = repo
        .engine()
        .query_with(
            "SELECT out.record_id AS neighbor FROM memory_rel \
             WHERE in = $note AND kind = 'linked' AND owner_id = $owner AND scope = $scope;",
            vec![
                (
                    "note",
                    value(RecordId::new(MEMORY_TABLE, note_record_id.to_string())),
                ),
                ("owner", value(owner.owner_id.clone())),
                ("scope", value(owner.scope.clone())),
            ],
        )
        .await
        .map_err(storage)?;
    let mut evolved = 0usize;
    for row in rows {
        let current: Vec<SalienceRow> = repo
            .engine()
            .query_with(
                "SELECT record_id, salience FROM memory_item \
                 WHERE owner_id = $owner AND scope = $scope AND record_id = $record LIMIT 1;",
                vec![
                    ("owner", value(owner.owner_id.clone())),
                    ("scope", value(owner.scope.clone())),
                    ("record", value(row.neighbor.clone())),
                ],
            )
            .await
            .map_err(storage)?;
        let Some(current) = current.into_iter().next() else {
            continue;
        };
        let salience = (current.salience + 0.05).min(1.0);
        repo.engine()
            .execute_with(
                "UPDATE $id SET salience = $salience, updated_at = $now \
                 WHERE owner_id = $owner;",
                vec![
                    (
                        "id",
                        value(RecordId::new(MEMORY_TABLE, current.record_id.clone())),
                    ),
                    ("salience", value(salience)),
                    ("now", value(now_datetime())),
                    ("owner", value(owner.owner_id.clone())),
                ],
            )
            .await
            .map_err(storage)?;
        evolved += 1;
    }
    Ok(evolved)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keywords_rank_by_frequency_then_appearance() {
        let words = keywords(
            "Memory consolidation strengthens memory; memory decays overnight.",
            3,
        );
        assert_eq!(words, vec!["memory", "consolidation", "strengthens"]);
    }

    #[test]
    fn keywords_drop_short_and_stopword_tokens() {
        let words = keywords("This is a test of the zen garden", 10);
        // "this" and "the" are stopwords; "is", "a", "of" and "zen" are shorter
        // than four characters.
        assert_eq!(words, vec!["test", "garden"]);
    }

    #[test]
    fn keywords_cap_at_max() {
        let words = keywords("alpha beta gamma delta epsilon", 2);
        assert_eq!(words, vec!["alpha", "beta"]);
    }

    #[test]
    fn keywords_of_empty_text_are_empty() {
        assert!(keywords("", 5).is_empty());
        assert!(keywords("the and but for", 5).is_empty());
    }
}
