use crate::core::MemoryError;

/// Vector recall helpers over `memory_vector` joined to scoped `memory_item`.
impl super::SurrealDbBackend {
    /// KNN over the embedded vectors, scoped by owner/scope, returning ranked ids.
    pub async fn vector_search(
        &self,
        query_vec: &[f32],
        owner: &str,
        scope: &str,
        limit: usize,
    ) -> Result<Vec<(String, f32)>, MemoryError> {
        // Vector math fusion is performed in-DB where the engine supports it;
        // here we fetch candidate vectors and score with cosine similarity.
        let mut res = self
            .db()
            .query(
                "SELECT record_id, vector FROM memory_vector WHERE record_id IN \
                 (SELECT id FROM memory_item WHERE owner = $owner AND scope = $scope)",
            )
            .bind(("owner", owner.to_string()))
            .bind(("scope", scope.to_string()))
            .await
            .map_err(|e| MemoryError::Backend(e.to_string()))?;
        let rows: Vec<(String, Vec<f32>)> = res
            .take(0)
            .map_err(|e| MemoryError::Backend(e.to_string()))?;
        let mut scored: Vec<(String, f32)> = rows
            .into_iter()
            .map(|(id, v)| (id, cosine(&query_vec.to_vec(), &v)))
            .collect();
        scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        scored.truncate(limit);
        Ok(scored)
    }
}

/// Cosine similarity in `[0,1]` for two equal-length vectors.
pub fn cosine(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let dot: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    let na: f32 = a.iter().map(|x| x * x).sum::<f32>().sqrt();
    let nb: f32 = b.iter().map(|x| x * x).sum::<f32>().sqrt();
    if na == 0.0 || nb == 0.0 {
        0.0
    } else {
        (dot / (na * nb)).clamp(0.0, 1.0)
    }
}
