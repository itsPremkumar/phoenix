use crate::cognition_engine::types::{CognitionError, CognitionResult, ScoredMemory};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StreamWeights {
    pub recency: f64,
    pub importance: f64,
    pub relevance: f64,
}

impl StreamWeights {
    pub fn from_config(config: &phoenix_config::CognitionConfig) -> Self {
        Self {
            recency: config.stream_w_recency,
            importance: config.stream_w_importance,
            relevance: config.stream_w_relevance,
        }
    }
}

#[derive(Debug, Clone)]
pub struct StreamCandidate {
    pub record_id: String,
    pub content: String,
    pub summary: Option<String>,
    pub memory_type: String,
    pub importance: f64,
    pub salience: f64,
    pub last_touched_at: String,
    pub affect_valence: Option<f64>,
    pub embedding: Option<Vec<f32>>,
}

fn age_days(last: chrono::DateTime<chrono::Utc>, now: chrono::DateTime<chrono::Utc>) -> f64 {
    (now - last).num_milliseconds() as f64 / 86_400_000.0
}

pub fn recency_factor(last_touched_at: &str, half_life_days: f64) -> CognitionResult<f64> {
    if half_life_days <= 0.0 {
        return Err(CognitionError::Record(
            "recency half-life must be positive".into(),
        ));
    }
    if last_touched_at.trim().is_empty() {
        return Err(CognitionError::Record("recency timestamp is empty".into()));
    }
    let last = chrono::DateTime::parse_from_rfc3339(last_touched_at.trim())
        .map_err(|error| CognitionError::Record(format!("invalid RFC3339 timestamp: {error}")))?
        .with_timezone(&chrono::Utc);
    let factor = 0.5f64.powf(age_days(last, chrono::Utc::now()) / half_life_days);
    Ok(factor.clamp(0.0, 1.0))
}

fn raw_cosine(a: &[f32], b: &[f32]) -> Option<f64> {
    if a.len() != b.len() || a.is_empty() {
        return None;
    }
    let (mut dot, mut norm_a, mut norm_b) = (0.0f64, 0.0f64, 0.0f64);
    for (x, y) in a.iter().zip(b.iter()) {
        let (x, y) = (*x as f64, *y as f64);
        dot += x * y;
        norm_a += x * x;
        norm_b += y * y;
    }
    if norm_a == 0.0 || norm_b == 0.0 {
        return None;
    }
    Some(dot / (norm_a * norm_b).sqrt())
}

pub fn cosine(a: &[f32], b: &[f32]) -> f64 {
    raw_cosine(a, b).unwrap_or(0.0)
}

pub fn relevance_factor(candidate: &StreamCandidate, query_embedding: Option<&[f32]>) -> f64 {
    let (Some(query), Some(item)) = (query_embedding, candidate.embedding.as_deref()) else {
        return 0.0;
    };
    match raw_cosine(item, query) {
        Some(similarity) => ((similarity + 1.0) / 2.0).clamp(0.0, 1.0),
        None => 0.0,
    }
}

pub fn score(
    candidate: &StreamCandidate,
    query_embedding: Option<&[f32]>,
    weights: &StreamWeights,
    half_life_days: f64,
) -> CognitionResult<ScoredMemory> {
    let recency = recency_factor(&candidate.last_touched_at, half_life_days)?;
    let relevance = relevance_factor(candidate, query_embedding);
    let importance = candidate.importance.clamp(0.0, 1.0);
    let composite =
        weights.recency * recency + weights.importance * importance + weights.relevance * relevance;
    Ok(ScoredMemory {
        record_id: candidate.record_id.clone(),
        content: candidate.content.clone(),
        summary: candidate.summary.clone(),
        memory_type: candidate.memory_type.clone(),
        importance,
        salience: candidate.salience.clamp(0.0, 1.0),
        relevance,
        recency,
        score: composite,
    })
}

pub fn rank(
    candidates: Vec<StreamCandidate>,
    query_embedding: Option<&[f32]>,
    weights: &StreamWeights,
    half_life_days: f64,
    limit: usize,
) -> Vec<ScoredMemory> {
    let mut scored: Vec<ScoredMemory> = candidates
        .into_iter()
        .filter_map(
            |candidate| match score(&candidate, query_embedding, weights, half_life_days) {
                Ok(scored) => Some(scored),
                Err(error) => {
                    tracing::debug!(
                        record_id = %candidate.record_id,
                        %error,
                        "dropping stream candidate with an unparseable timestamp"
                    );
                    None
                }
            },
        )
        .collect();
    scored.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    scored.truncate(limit);
    scored
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stamp_days_ago(days: i64) -> String {
        (chrono::Utc::now() - chrono::Duration::days(days)).to_rfc3339()
    }

    fn candidate(
        id: &str,
        importance: f64,
        age_days: i64,
        embedding: Option<Vec<f32>>,
    ) -> StreamCandidate {
        StreamCandidate {
            record_id: id.into(),
            content: format!("content of {id}"),
            summary: None,
            memory_type: "semantic".into(),
            importance,
            salience: 0.5,
            last_touched_at: stamp_days_ago(age_days),
            affect_valence: None,
            embedding,
        }
    }

    #[test]
    fn recency_factor_halves_per_half_life() {
        assert!((recency_factor(&stamp_days_ago(0), 7.0).unwrap() - 1.0).abs() < 1e-9);
        assert!((recency_factor(&stamp_days_ago(7), 7.0).unwrap() - 0.5).abs() < 1e-6);
        assert!((recency_factor(&stamp_days_ago(14), 7.0).unwrap() - 0.25).abs() < 1e-6);
        assert!((recency_factor(&stamp_days_ago(15), 30.0).unwrap() - 0.5f64.sqrt()).abs() < 1e-6);
    }

    #[test]
    fn recency_factor_rejects_bad_input_and_clamps_the_future() {
        assert!(recency_factor("not-a-timestamp", 7.0).is_err());
        assert!(recency_factor("", 7.0).is_err());
        assert!(recency_factor(&stamp_days_ago(1), 0.0).is_err());
        let future = (chrono::Utc::now() + chrono::Duration::days(3)).to_rfc3339();
        assert!((recency_factor(&future, 7.0).unwrap() - 1.0).abs() < 1e-12);
    }

    #[test]
    fn cosine_handles_alignment_opposition_and_degenerate_cases() {
        assert!((cosine(&[1.0, 0.0], &[1.0, 0.0]) - 1.0).abs() < 1e-9);
        assert!((cosine(&[1.0, 0.0], &[0.0, 1.0]) - 0.0).abs() < 1e-9);
        assert!((cosine(&[1.0, 0.0], &[-1.0, 0.0]) + 1.0).abs() < 1e-9);
        assert_eq!(cosine(&[1.0, 0.0], &[1.0]), 0.0);
        assert_eq!(cosine(&[0.0, 0.0], &[1.0, 0.0]), 0.0);
        assert_eq!(cosine(&[], &[]), 0.0);
    }

    #[test]
    fn relevance_factor_maps_cosine_range_and_missing_evidence() {
        let query: Vec<f32> = vec![1.0, 0.0];
        let aligned = candidate("a", 0.5, 0, Some(vec![1.0, 0.0]));
        let orthogonal = candidate("b", 0.5, 0, Some(vec![0.0, 1.0]));
        let opposite = candidate("c", 0.5, 0, Some(vec![-1.0, 0.0]));
        let unembedded = candidate("d", 0.5, 0, None);
        let zeroed = candidate("e", 0.5, 0, Some(vec![0.0, 0.0]));
        assert!((relevance_factor(&aligned, Some(&query)) - 1.0).abs() < 1e-9);
        assert!((relevance_factor(&orthogonal, Some(&query)) - 0.5).abs() < 1e-9);
        assert!((relevance_factor(&opposite, Some(&query)) - 0.0).abs() < 1e-9);
        assert_eq!(relevance_factor(&unembedded, Some(&query)), 0.0);
        assert_eq!(relevance_factor(&aligned, None), 0.0);
        assert_eq!(relevance_factor(&zeroed, Some(&query)), 0.0);
    }

    #[test]
    fn score_composes_the_three_signals() {
        let weights = StreamWeights {
            recency: 0.2,
            importance: 0.3,
            relevance: 0.5,
        };
        let query: Vec<f32> = vec![1.0, 0.0];
        let fresh_relevant = candidate("a", 1.0, 0, Some(vec![1.0, 0.0]));
        let scored = score(&fresh_relevant, Some(&query), &weights, 7.0).unwrap();
        assert!((scored.score - 1.0).abs() < 1e-9);
        assert!((scored.recency - 1.0).abs() < 1e-9);
        assert!((scored.relevance - 1.0).abs() < 1e-9);
        assert_eq!(scored.record_id, "a");
        let stale = candidate("b", 0.0, 100, None);
        let scored = score(&stale, Some(&query), &weights, 7.0).unwrap();
        assert!(scored.score < 0.2 * 0.5 + 1e-9);
        assert!(scored.score > 0.0);
    }

    #[test]
    fn rank_orders_desc_and_truncates() {
        let weights = StreamWeights {
            recency: 0.2,
            importance: 0.3,
            relevance: 0.5,
        };
        let query: Vec<f32> = vec![1.0, 0.0];
        let candidates = vec![
            candidate("old-relevant", 0.2, 60, Some(vec![1.0, 0.0])),
            candidate("fresh-relevant", 0.9, 0, Some(vec![1.0, 0.0])),
            candidate("fresh-orthogonal", 0.9, 0, Some(vec![0.0, 1.0])),
        ];
        let ranked = rank(candidates, Some(&query), &weights, 7.0, 2);
        assert_eq!(ranked.len(), 2);
        assert_eq!(ranked[0].record_id, "fresh-relevant");
        assert!(ranked[0].score > ranked[1].score);
        assert_eq!(ranked[1].record_id, "fresh-orthogonal");
        let candidates = vec![candidate("a", 0.1, 90, None), candidate("b", 0.9, 0, None)];
        let ranked = rank(candidates, None, &weights, 7.0, 10);
        assert_eq!(ranked.len(), 2);
        assert_eq!(ranked[0].record_id, "b");
        assert_eq!(ranked[1].record_id, "a");
    }

    #[test]
    fn rank_drops_unparseable_candidates_instead_of_failing() {
        let weights = StreamWeights {
            recency: 0.2,
            importance: 0.3,
            relevance: 0.5,
        };
        let mut broken = candidate("broken", 0.9, 0, None);
        broken.last_touched_at = "yesterday-ish".into();
        let healthy = candidate("healthy", 0.5, 0, None);
        let ranked = rank(vec![broken, healthy], None, &weights, 7.0, 10);
        assert_eq!(ranked.len(), 1);
        assert_eq!(ranked[0].record_id, "healthy");
    }
}
