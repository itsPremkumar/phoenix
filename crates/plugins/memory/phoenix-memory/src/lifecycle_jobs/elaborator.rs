use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use super::link_kinds::{CONTRADICTS, ELABORATES, SUPPORTS};
use super::{
    clamp01, cosine_similarity, storage_error, JobResult, LinkEdge, MemoryRecord, RecallSpec,
    Substrate, MAX_EDGES_PER_RECORD,
};

pub const RECALL_CANDIDATE_LIMIT: usize = 24;

pub const ELABORATE_OVERLAP_FLOOR: f64 = 0.30;

pub const SUPPORT_OVERLAP_FLOOR: f64 = 0.60;

pub const NEGATION_CUES: &[&str] = &[
    "not", "no", "never", "none", "nothing", "cannot", "without", "nor", "neither",
];

pub const STOPWORDS: &[&str] = &[
    "the", "a", "an", "and", "or", "but", "if", "then", "of", "to", "in", "on", "at", "for",
    "with", "is", "are", "was", "were", "be", "been", "it", "its", "this", "that", "as", "by",
    "from", "we", "our", "you", "your",
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlannedEdge {
    #[serde(default)]
    pub to: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub confidence: f64,
}

pub fn tokens(text: &str) -> HashSet<String> {
    let mut set = HashSet::new();
    let mut current = String::new();
    for character in text.chars() {
        if character.is_alphanumeric() {
            current.extend(character.to_lowercase());
        } else if !current.is_empty() {
            if !STOPWORDS.contains(&current.as_str()) {
                set.insert(current.clone());
            }
            current.clear();
        }
    }
    if !current.is_empty() && !STOPWORDS.contains(&current.as_str()) {
        set.insert(current);
    }
    set
}

pub fn token_overlap(a: &str, b: &str) -> f64 {
    let (set_a, set_b) = (tokens(a), tokens(b));
    if set_a.is_empty() || set_b.is_empty() {
        return 0.0;
    }
    let intersection = set_a.intersection(&set_b).count();
    let union = set_a.len() + set_b.len() - intersection;
    if union == 0 {
        return 0.0;
    }
    intersection as f64 / union as f64
}

pub fn has_negation(text: &str) -> bool {
    tokens(text)
        .iter()
        .any(|token| NEGATION_CUES.contains(&token.as_str()))
}

pub fn classify_link(
    same_about: bool,
    overlap: f64,
    polarity_differs: bool,
) -> Option<&'static str> {
    if polarity_differs && overlap >= ELABORATE_OVERLAP_FLOOR {
        return Some(CONTRADICTS);
    }
    if overlap >= SUPPORT_OVERLAP_FLOOR {
        return Some(SUPPORTS);
    }
    if same_about && overlap >= ELABORATE_OVERLAP_FLOOR {
        return Some(ELABORATES);
    }
    None
}

pub fn plan_edges(
    record: &MemoryRecord,
    candidates: &[MemoryRecord],
    already_linked: &HashSet<String>,
    max_edges: usize,
) -> Vec<PlannedEdge> {
    let record_negative = has_negation(&record.content);
    let mut planned: Vec<PlannedEdge> = Vec::new();
    for candidate in candidates {
        if candidate.id == record.id || already_linked.contains(&candidate.id) {
            continue;
        }
        let mut overlap = token_overlap(&record.content, &candidate.content);
        if let (Some(mine), Some(theirs)) =
            (record.embedding.as_deref(), candidate.embedding.as_deref())
        {
            let similarity = f64::from(cosine_similarity(mine, theirs));
            if similarity >= 0.8 {
                overlap = (overlap + (similarity - 0.8)).min(1.0);
            }
        }
        let same_about =
            record.about.is_some() && candidate.about.is_some() && record.about == candidate.about;
        let polarity_differs = has_negation(&candidate.content) != record_negative;
        let Some(kind) = classify_link(same_about, overlap, polarity_differs) else {
            continue;
        };
        let confidence = clamp01(0.4 + 0.5 * overlap);
        planned.push(PlannedEdge {
            to: candidate.id.clone(),
            kind: kind.to_string(),
            confidence,
        });
    }
    planned.sort_by(|a, b| {
        b.confidence
            .partial_cmp(&a.confidence)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    planned.truncate(max_edges.max(1));
    planned
}

pub async fn run_elaboration(
    substrate: &Substrate,
    record: &MemoryRecord,
) -> JobResult<Vec<LinkEdge>> {
    let spec = RecallSpec {
        owner: String::new(),
        workspace: record.workspace.clone(),
        project: Some(record.project.clone()),
        query_text: record.content.clone(),
        query_vector: record.embedding.clone(),
        limit: RECALL_CANDIDATE_LIMIT,
        weights: None,
    };
    let hits = substrate
        .recall(&spec)
        .await
        .map_err(|error| storage_error(format!("elaborator: recall: {error}")))?;

    let mut candidates: Vec<MemoryRecord> = Vec::new();
    for hit in hits.iter().take(RECALL_CANDIDATE_LIMIT) {
        if hit.record_id == record.id {
            continue;
        }
        if let Some(candidate) = substrate
            .record(&hit.record_id)
            .await
            .map_err(|error| storage_error(format!("elaborator: hydrating candidate: {error}")))?
        {
            candidates.push(candidate);
        }
    }

    let already: HashSet<String> = substrate
        .links_from(&record.id, None)
        .await
        .map_err(|error| storage_error(format!("elaborator: existing links: {error}")))?
        .into_iter()
        .map(|edge| edge.to)
        .collect();

    let mut written = Vec::new();
    for edge in plan_edges(record, &candidates, &already, MAX_EDGES_PER_RECORD) {
        substrate
            .link(&record.id, &edge.to, &edge.kind, edge.confidence)
            .await
            .map_err(|error| storage_error(format!("elaborator: writing edge: {error}")))?;
        written.push(LinkEdge {
            from: record.id.clone(),
            to: edge.to,
            kind: edge.kind,
            confidence: edge.confidence,
            at: Some(super::now_rfc3339()),
        });
    }
    Ok(written)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::lifecycle_jobs::link_kinds;
    use crate::lifecycle_jobs::mock::MockSubstrate;

    fn hit(record_id: &str, text: &str) -> crate::storage_backend::recall::RecallHit {
        crate::storage_backend::recall::RecallHit {
            record_id: record_id.to_string(),
            text: text.to_string(),
            score: 0.9,
            source: "test".to_string(),
            at: String::new(),
            graph_context: Vec::new(),
        }
    }

    fn seeded_mock() -> Arc<MockSubstrate> {
        let mock = Arc::new(MockSubstrate::new());
        let mut state = mock.lock();
        state.insert(
            "rec_self",
            "atlas deploy pipeline failed at the integration stage",
            Some("atlas"),
            "experiential",
            "episodic",
            "2026-01-01T09:00:00+00:00",
        );
        state.insert(
            "cand_1",
            "atlas deploy pipeline stages were retried manually",
            Some("atlas"),
            "experiential",
            "episodic",
            "2026-01-02T09:00:00+00:00",
        );
        state.insert(
            "cand_2",
            "atlas deploy pipeline did not fail at the integration stage",
            Some("atlas"),
            "experiential",
            "episodic",
            "2026-01-03T09:00:00+00:00",
        );
        state.insert(
            "cand_3",
            "quarterly budget review moved to thursday",
            Some("finance"),
            "experiential",
            "knowledge",
            "2026-01-03T10:00:00+00:00",
        );
        drop(state);
        mock
    }

    fn record_of(mock: &MockSubstrate, id: &str) -> MemoryRecord {
        mock.lock().find(id).cloned().expect("record exists")
    }

    #[tokio::test]
    async fn shared_about_candidates_get_elaborates_edges() {
        let mock = seeded_mock();
        let substrate: Substrate = mock.clone();
        let record = record_of(&mock, "rec_self");

        {
            let mut state = mock.lock();
            state.recall_hits = vec![
                hit(
                    "cand_1",
                    "atlas deploy pipeline stages were retried manually",
                ),
                hit("cand_3", "quarterly budget review moved to thursday"),
            ];
        }

        let edges = run_elaboration(&substrate, &record).await.unwrap();
        assert_eq!(edges.len(), 1);
        assert_eq!(edges[0].to, "cand_1");
        assert_eq!(edges[0].kind, link_kinds::ELABORATES);
        let state = mock.lock();
        assert!(state.links.iter().all(|edge| edge.to != "cand_3"));
    }

    #[tokio::test]
    async fn opposing_polarity_becomes_a_contradicts_edge() {
        let mock = seeded_mock();
        let substrate: Substrate = mock.clone();
        let record = record_of(&mock, "rec_self");

        {
            let mut state = mock.lock();
            state.recall_hits = vec![hit(
                "cand_2",
                "atlas deploy pipeline did not fail at the integration stage",
            )];
        }

        let edges = run_elaboration(&substrate, &record).await.unwrap();
        assert_eq!(edges.len(), 1);
        assert_eq!(edges[0].kind, link_kinds::CONTRADICTS);
    }

    #[tokio::test]
    async fn edges_are_bounded_and_self_and_duplicates_are_skipped() {
        let mock = seeded_mock();
        let substrate: Substrate = mock.clone();
        let record = record_of(&mock, "rec_self");

        {
            let mut state = mock.lock();
            state.recall_hits.push(hit(
                "rec_self",
                "atlas deploy pipeline failed at the integration stage",
            ));
            for index in 0..12 {
                let id = format!("dup_{index}");
                state.insert(
                    &id,
                    "atlas deploy pipeline failed at the integration stage again",
                    Some("atlas"),
                    "experiential",
                    "episodic",
                    "2026-01-04T09:00:00+00:00",
                );
                state.recall_hits.push(hit(&id, "atlas deploy pipeline"));
            }
            state.links.push(LinkEdge {
                from: "rec_self".to_string(),
                to: "cand_1".to_string(),
                kind: "elaborates".to_string(),
                confidence: 0.9,
                at: None,
            });
            state.recall_hits.push(hit(
                "cand_1",
                "atlas deploy pipeline stages were retried manually",
            ));
        }

        let edges = run_elaboration(&substrate, &record).await.unwrap();
        assert_eq!(edges.len(), MAX_EDGES_PER_RECORD, "bounded at the cap");
        assert!(edges.iter().all(|edge| edge.from == "rec_self"));
        assert!(
            edges.iter().all(|edge| edge.to != "rec_self"),
            "no self edge"
        );
        assert!(edges.iter().all(|edge| edge.to != "cand_1"), "no re-link");

        let state = mock.lock();
        let total = state
            .links
            .iter()
            .filter(|edge| edge.from == "rec_self")
            .count();
        assert_eq!(total, MAX_EDGES_PER_RECORD + 1, "pre-existing edge intact");
    }

    #[test]
    fn classification_prefers_contradiction_then_support_then_elaboration() {
        assert_eq!(
            classify_link(true, 0.9, true),
            Some(link_kinds::CONTRADICTS)
        );
        assert_eq!(classify_link(true, 0.9, false), Some(link_kinds::SUPPORTS));
        assert_eq!(
            classify_link(true, 0.4, false),
            Some(link_kinds::ELABORATES)
        );
        assert_eq!(classify_link(false, 0.2, false), None);
        assert_eq!(classify_link(false, 0.1, true), None);
    }

    #[test]
    fn overlap_and_negation_heuristics_behave() {
        assert!(
            (token_overlap(
                "atlas deploy pipeline failed",
                "atlas deploy pipeline failed again"
            ) - 4.0 / 5.0)
                .abs()
                < 1e-9
        );
        assert_eq!(token_overlap("", "something"), 0.0);
        assert_eq!(token_overlap("the of to", "the of to"), 0.0);
        assert!(has_negation("the pipeline did not fail"));
        assert!(!has_negation("the pipeline failed loudly"));
        assert!(!has_negation("the pipeline failed"));
        assert!(has_negation("the pipeline has never been green"));
    }
}
