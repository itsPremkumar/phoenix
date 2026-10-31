//! Recovered backend-neutral contracts; no database implementation.

pub const DEFAULT_CANDIDATES: usize = 40;

pub const DEFAULT_RRF_K: f64 = 60.0;

pub fn rrf_score(rank: usize, k: f64) -> f64 {
    1.0 / (k + rank as f64)
}

pub fn fuse(lanes: &[Vec<String>], k: f64) -> Vec<(String, f64)> {
    let mut scores: std::collections::HashMap<String, f64> = std::collections::HashMap::new();
    for lane in lanes {
        for (index, id) in lane.iter().enumerate() {
            *scores.entry(id.clone()).or_insert(0.0) += rrf_score(index + 1, k);
        }
    }
    let mut fused: Vec<(String, f64)> = scores.into_iter().collect();
    fused.sort_by(|left, right| {
        right
            .1
            .partial_cmp(&left.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(left.0.cmp(&right.0))
    });
    fused
}
