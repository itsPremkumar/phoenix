//! Decision stats over `brain_decision_stats` — per-tier hit/miss/skip
//! counters for the cached-decision gate.

use surrealdb::types::SurrealValue;
use uuid::Uuid;
use crate::shim::db::store::{value, BrainStore};
/// One tier's counter snapshot, as the reports read it.
#[derive(Debug, Clone, surrealdb::types::SurrealValue)]
pub struct DecisionStats {
    pub tier: String,
    pub hits: i64,
    pub misses: i64,
    pub skips: i64,
}
/// Per-tier counters over `brain_decision_stats`.
pub struct DecisionStatsRepository {
    pool: BrainStore,
}
impl DecisionStatsRepository {
    pub fn new(pool: BrainStore) -> Self {
        Self { pool }
    }
    /// Bump a tier's counters: `hit` for a cache hit, `would_hit` for a
    /// miss the cache WOULD have caught, `skip` for a bypass.
    pub async fn bump(&self, tier: &str, hit: bool, would_hit: bool) -> Result<(), String> {
        let (hits, misses, skips) = match (hit, would_hit) {
            (true, _) => (1, 0, 0),
            (false, true) => (0, 1, 0),
            (false, false) => (0, 0, 1),
        };
        self.pool
            .db()
            .query(
                "UPSERT type::record('brain_decision_stats', $record_id) SET \
                 tier: $tier, hits += $hits, misses += $misses, skips += $skips;",
            )
            .bind(("record_id", value(Uuid::new_v5(&Uuid::NAMESPACE_DNS, tier.as_bytes()).to_string())))
            .bind(("tier", value(tier.to_string())))
            .bind(("hits", value(hits)))
            .bind(("misses", value(misses)))
            .bind(("skips", value(skips)))
            .await
            .map_err(|e| format!("decision stats bump failed: {e}"))?
            .check()
            .map_err(|e| format!("decision stats bump failed: {e}"))?;
        Ok(())
    }
    /// Every tier's counters.
    pub async fn all(&self) -> Result<Vec<DecisionStats>, String> {
        let mut response = self
            .pool
            .db()
            .query("SELECT tier, hits, misses, skips FROM brain_decision_stats;")
            .await
            .map_err(|e| format!("decision stats query failed: {e}"))?
            .check()
            .map_err(|e| format!("decision stats query failed: {e}"))?;
        let rows: Vec<DecisionStats> = response
            .take(0)
            .map_err(|e| format!("decision stats decode failed: {e}"))?;
        Ok(rows)
    }
}
