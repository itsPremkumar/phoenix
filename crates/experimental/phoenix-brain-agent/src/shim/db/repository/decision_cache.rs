//! Decision cache over `brain_decision_cache` — the cached verdicts the
//! cached-decision tool reads before spending a model call.

use surrealdb::types::SurrealValue;
use chrono::Utc;
use crate::shim::db::store::{value, BrainStore};
/// One cached decision row.
#[derive(Debug, Clone, surrealdb::types::SurrealValue)]
pub struct DecisionCacheRow {
    pub filter: String,
    pub tier: String,
    pub result_json: String,
    pub created_at: String,
}
/// What a caller deposits into the cache.
#[derive(Debug, Clone)]
pub struct DecisionPut {
    pub filter: String,
    pub tier: String,
    pub result_json: String,
}
/// Cache reads and writes over `brain_decision_cache`.
pub struct DecisionCacheRepository {
    pool: BrainStore,
}
impl DecisionCacheRepository {
    pub fn new(pool: BrainStore) -> Self {
        Self { pool }
    }
    /// Deposit a fresh verdict, replacing any prior row for the filter.
    pub async fn put(&self, put: &DecisionPut) -> Result<(), String> {
        self.pool
            .db()
            .query(
                "DELETE FROM brain_decision_cache WHERE filter = $filter; \
                 CREATE brain_decision_cache CONTENT \
                 { filter: $filter, tier: $tier, result_json: $result_json, \
                 created_at: $now };",
            )
            .bind(("filter", value(put.filter.clone())))
            .bind(("tier", value(put.tier.clone())))
            .bind(("result_json", value(put.result_json.clone())))
            .bind(("now", value(Utc::now().to_rfc3339())))
            .await
            .map_err(|e| format!("decision cache put failed: {e}"))?
            .check()
            .map_err(|e| format!("decision cache put failed: {e}"))?;
        Ok(())
    }
    /// The newest cached verdict for a filter, if any.
    pub async fn latest(&self, filter: &str) -> Result<Option<DecisionCacheRow>, String> {
        let mut response = self
            .pool
            .db()
            .query(
                "SELECT filter, tier, result_json, created_at FROM brain_decision_cache \
                 WHERE filter = $filter ORDER BY created_at DESC LIMIT 1;",
            )
            .bind(("filter", value(filter.to_string())))
            .await
            .map_err(|e| format!("decision cache query failed: {e}"))?
            .check()
            .map_err(|e| format!("decision cache query failed: {e}"))?;
        let rows: Vec<DecisionCacheRow> = response
            .take(0)
            .map_err(|e| format!("decision cache decode failed: {e}"))?;
        Ok(rows.into_iter().next())
    }
}
