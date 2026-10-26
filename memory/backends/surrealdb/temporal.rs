use crate::core::{MemoryError, Timestamp};

/// Tri-temporal validity queries.
impl super::SurrealDbBackend {
    /// Return ids of records whose `valid_from <= t < valid_to` (or open-ended).
    pub async fn valid_at(
        &self,
        t: Timestamp,
        owner: &str,
        scope: &str,
    ) -> Result<Vec<String>, MemoryError> {
        let mut res = self
            .db()
            .query(
                "SELECT id FROM memory_item \
                 WHERE owner = $owner AND scope = $scope \
                 AND valid_from <= $t AND (valid_to IS NONE OR valid_to > $t) \
                 AND state = 'active'",
            )
            .bind(("owner", owner.to_string()))
            .bind(("scope", scope.to_string()))
            .bind(("t", t.as_millis()))
            .await
            .map_err(|e| MemoryError::Backend(e.to_string()))?;
        let ids: Vec<String> = res
            .take(0)
            .map_err(|e| MemoryError::Backend(e.to_string()))?;
        Ok(ids)
    }
}
