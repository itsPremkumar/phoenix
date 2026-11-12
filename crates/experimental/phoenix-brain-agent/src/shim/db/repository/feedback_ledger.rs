//! Feedback ledger repository over `brain_feedback_ledger`.
//!
//! Append-only quality signal: tool-health events, discovery misses, user
//! corrections, applied improvements — every row carries its dimension so
//! the health card can score a tool prefix (`tool_…`) against its own
//! history.

use surrealdb::types::SurrealValue;

use uuid::Uuid;

use crate::shim::db::store::{optional, value, BrainStore};

/// One dimension's aggregated ledger health.
#[derive(Debug, Clone, surrealdb::types::SurrealValue)]
pub struct DimensionStats {
    pub dimension: String,
    pub total_events: i64,
    pub successes: i64,
    pub failures: i64,
    pub success_rate: f64,
}

/// One ledger row, as `by_event_type` returns it.
#[derive(Debug, Clone, surrealdb::types::SurrealValue)]
pub struct LedgerRow {
    pub session_id: String,
    pub event: String,
    pub dimension: String,
    pub value: f64,
    pub meta: Option<String>,
    pub recorded_at: String,
}

/// Append-only quality signal over `brain_feedback_ledger`.
pub struct FeedbackLedgerRepository {
    pool: BrainStore,
}

impl FeedbackLedgerRepository {
    pub fn new(pool: BrainStore) -> Self {
        Self { pool }
    }

    /// Append one feedback event.
    pub async fn record(
        &self,
        session_id: &Uuid,
        event: &str,
        dimension: &str,
        value: f64,
        meta: Option<&str>,
    ) -> Result<(), String> {
        self.pool
            .db()
            .query(
                "CREATE brain_feedback_ledger CONTENT \
                 { session_id: $session_id, event: $event, dimension: $dimension, \
                 value: $value, meta: $meta, recorded_at: $now };",
            )
            .bind(("session_id", value(session_id.to_string())))
            .bind(("event", value(event.to_string())))
            .bind(("dimension", value(dimension.to_string())))
            .bind(("value", value(value)))
            .bind(("meta", optional(meta.map(str::to_string))))
            .bind(("now", value(now())))
            .await
            .map_err(|e| format!("feedback record failed: {e}"))?
            .check()
            .map_err(|e| format!("feedback record failed: {e}"))?;
        Ok(())
    }

    /// Total rows in the ledger.
    pub async fn total_count(&self) -> Result<i64, String> {
        #[derive(surrealdb::types::SurrealValue)]
        struct Count {
            total: i64,
        }
        let mut response = self
            .pool
            .db()
            .query("SELECT count() AS total FROM brain_feedback_ledger GROUP ALL;")
            .await
            .map_err(|e| format!("feedback count failed: {e}"))?
            .check()
            .map_err(|e| format!("feedback count failed: {e}"))?;
        let rows: Vec<Count> = response
            .take(0)
            .map_err(|e| format!("feedback decode failed: {e}"))?;
        Ok(rows.first().map(|c| c.total).unwrap_or(0))
    }

    /// A coarse ledger summary: total rows and distinct event kinds.
    pub async fn summary(&self) -> Result<(i64, usize), String> {
        #[derive(surrealdb::types::SurrealValue)]
        struct Count {
            total: i64,
        }
        let total = self.total_count().await?;
        let mut response = self
            .pool
            .db()
            .query("SELECT count() AS total FROM brain_feedback_ledger GROUP BY event;")
            .await
            .map_err(|e| format!("feedback summary failed: {e}"))?
            .check()
            .map_err(|e| format!("feedback summary failed: {e}"))?;
        let rows: Vec<Count> = response
            .take(0)
            .map_err(|e| format!("feedback decode failed: {e}"))?;
        Ok((total, rows.len()))
    }

    /// Per-dimension aggregates whose dimension carries `prefix`.
    pub async fn stats_by_dimension(
        &self,
        prefix: &str,
    ) -> Result<Vec<DimensionStats>, String> {
        self.stats_by_dimension_since(prefix, None).await
    }

    /// Per-dimension aggregates for rows recorded after `since`.
    pub async fn stats_by_dimension_since(
        &self,
        prefix: &str,
        since: Option<&String>,
    ) -> Result<Vec<DimensionStats>, String> {
        let sql = match since {
            Some(_) => {
                "SELECT dimension, count() AS total_events, \
                 count((WHERE value >= 1.0)) AS successes, \
                 count((WHERE value < 1.0)) AS failures, \
                 math::mean((WHERE value >= 1.0)) AS mean_success \
                 FROM brain_feedback_ledger \
                 WHERE string::starts_with(dimension, $prefix) AND recorded_at > $since \
                 GROUP BY dimension;"
            }
            None => {
                "SELECT dimension, count() AS total_events, \
                 count((WHERE value >= 1.0)) AS successes, \
                 count((WHERE value < 1.0)) AS failures, \
                 math::mean((WHERE value >= 1.0)) AS mean_success \
                 FROM brain_feedback_ledger \
                 WHERE string::starts_with(dimension, $prefix) \
                 GROUP BY dimension;"
            }
        };
        #[derive(surrealdb::types::SurrealValue)]
        struct RawRow {
            dimension: String,
            total_events: i64,
            successes: i64,
            failures: i64,
            mean_success: Option<f64>,
        }
        let mut builder = self.pool.db().query(sql).bind(("prefix", value(prefix.to_string())));
        if let Some(since) = since {
            builder = builder.bind(("since", value(since.clone())));
        }
        let mut response = builder
            .await
            .map_err(|e| format!("feedback stats failed: {e}"))?
            .check()
            .map_err(|e| format!("feedback stats failed: {e}"))?;
        let rows: Vec<RawRow> = response
            .take(0)
            .map_err(|e| format!("feedback decode failed: {e}"))?;
        Ok(rows
            .into_iter()
            .map(|r| {
                let success_rate = r.mean_success.unwrap_or(0.0);
                DimensionStats {
                    dimension: r.dimension,
                    total_events: r.total_events,
                    successes: r.successes,
                    failures: r.failures,
                    success_rate,
                }
            })
            .collect())
    }

    /// The most recent rows of one event kind, newest first.
    pub async fn by_event_type(
        &self,
        event: &str,
        limit: usize,
    ) -> Result<Vec<LedgerRow>, String> {
        let mut response = self
            .pool
            .db()
            .query(
                "SELECT session_id, event, dimension, value, meta, recorded_at \
                 FROM brain_feedback_ledger WHERE event = $event \
                 ORDER BY recorded_at DESC LIMIT $limit;",
            )
            .bind(("event", value(event.to_string())))
            .bind(("limit", value(limit as u32)))
            .await
            .map_err(|e| format!("feedback query failed: {e}"))?
            .check()
            .map_err(|e| format!("feedback query failed: {e}"))?;
        let rows: Vec<LedgerRow> = response
            .take(0)
            .map_err(|e| format!("feedback decode failed: {e}"))?;
        Ok(rows)
    }
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}
