use crate::usage::{DailyUsageRow, ModelUsageRow, SessionUsageRow};
use crate::{UsageDashboardData, UsageRecord, UsageRepository, UsageTotals};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use phoenix_core::{PhoenixError, Result};
use std::sync::Arc;
use surrealdb::types::Datetime;

use crate::engine::value;
use crate::{MessageRecord, SurrealCoreStore, UsageRecordRow};

const DASHBOARD_PREVIEW_MESSAGES: usize = 200;

#[derive(Clone)]
pub struct SurrealUsageRepository {
    core: SurrealCoreStore,
    owner_id: String,
}

impl SurrealUsageRepository {
    phoenix_storage_contracts::storage_repo_new!(core, SurrealCoreStore);

    fn storage_error(error: impl std::fmt::Display) -> PhoenixError {
        PhoenixError::Storage(error.to_string())
    }

    fn usage_row(row: UsageRecordRow) -> UsageRecord {
        UsageRecord {
            id: row.record_id,
            ts: row.created_at.to_string(),
            provider: row.provider,
            model: row.model,
            run_id: row.run_id,
            input_tokens: row.tokens_in,
            output_tokens: row.tokens_out,
            cached: row.cached,
            reasoning: row.reasoning,
            // AL-06: `None` is persisted for unpriced observations; the
            // marker makes the distinction explicit to every consumer.
            cost_micros: row.cost_micros,
            cost_unknown: row.cost_micros.is_none(),
            latency_ms: row.latency_ms,
            ok: row.ok,
            error_kind: row.error_kind,
        }
    }

    async fn dashboard_sessions(
        &self,
        since: Option<DateTime<Utc>>,
        limit: usize,
    ) -> Result<Vec<SessionDashboardRecord>> {
        let (thread_period, since_binding) = if let Some(since) = since {
            (
                " AND updated_at >= $since",
                Some(value(Datetime::from(since))),
            )
        } else {
            ("", None)
        };
        let sql = format!(
            "SELECT record_id, title, \
                 (SELECT * FROM message WHERE owner_id = $owner \
                  AND thread_id = $parent.id \
                  ORDER BY created_at ASC LIMIT $preview_limit) AS messages, \
                 (SELECT count() AS requests, math::sum(tokens_in) AS input_tokens, \
                  math::sum(tokens_out) AS output_tokens, math::sum(cost_micros) AS cost_micros, \
                  count(cost_micros IS NOT NONE AND cost_micros IS NOT NULL) AS cost_known_count \
                  FROM usage_record WHERE owner_id = $owner AND run_id IN $parent.run_ids GROUP ALL) AS totals \
             FROM (SELECT *, (SELECT VALUE record_id FROM run WHERE owner_id = $owner \
                              AND thread_id = $parent.id) AS run_ids \
                   FROM (SELECT * FROM thread WHERE owner_id = $owner{thread_period} \
                         ORDER BY updated_at DESC LIMIT $limit)) \
             ORDER BY updated_at DESC;"
        );
        let mut bindings = vec![
            ("owner", value(self.owner_id.clone())),
            ("limit", value(limit.clamp(1, 2000) as i64)),
            ("preview_limit", value(DASHBOARD_PREVIEW_MESSAGES as i64)),
        ];
        if let Some(since) = since_binding {
            bindings.push(("since", since));
        }
        self.core
            .engine()
            .query_with::<SessionDashboardRecord>(&sql, bindings)
            .await
            .map_err(Self::storage_error)
    }
}

#[async_trait]
impl UsageRepository for SurrealUsageRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn UsageRepository> {
        Arc::new(Self::new(self.core.clone(), owner_id))
    }

    async fn apply_provider_usage(&self, record: &UsageRecord, steps: u64) -> Result<()> {
        self.core
            .apply_provider_usage_for_owner(&self.owner_id, record, steps)
            .await
            .map_err(Self::storage_error)
    }

    async fn list_usage_records(
        &self,
        run_id: Option<String>,
        limit: usize,
    ) -> Result<Vec<UsageRecord>> {
        self.core
            .list_usage_records_for_owner(&self.owner_id, run_id.as_deref(), limit)
            .await
            .map(|rows| rows.into_iter().map(Self::usage_row).collect())
            .map_err(Self::storage_error)
    }

    async fn usage_totals(&self, run_id: Option<String>) -> Result<UsageTotals> {
        let totals = self
            .core
            .usage_totals_for_owner(&self.owner_id, run_id.as_deref())
            .await
            .map_err(Self::storage_error)?;
        // AL-06: `math::sum` skips unpriced rows and returns 0 for a group with
        // no priced values, so the sum alone cannot tell "free" from
        // "unpriced". Count the rows with no persisted cost explicitly.
        let (sql, bindings): (&str, Vec<crate::engine::Param>) = if run_id.is_some() {
            (
                    "SELECT count(cost_micros IS NONE OR cost_micros IS NULL) AS unknown_count FROM usage_record \
                     WHERE owner_id = $owner AND run_id = $run GROUP ALL;",
                    vec![
                        ("owner", value(self.owner_id.clone())),
                        ("run", value(run_id.clone())),
                    ],
                )
        } else {
            (
                    "SELECT count(cost_micros IS NONE OR cost_micros IS NULL) AS unknown_count FROM usage_record \
                     WHERE owner_id = $owner GROUP ALL;",
                    vec![("owner", value(self.owner_id.clone()))],
                )
        };
        let unknown = self
            .core
            .engine()
            .query_with::<CostUnknownCount>(sql, bindings)
            .await
            .map_err(Self::storage_error)?
            .into_iter()
            .next()
            .unwrap_or_default();
        Ok(UsageTotals {
            requests: totals.requests.unwrap_or(0),
            failures: totals.failures.unwrap_or(0),
            input_tokens: totals.input_tokens.unwrap_or(0),
            output_tokens: totals.output_tokens.unwrap_or(0),
            cached_input_tokens: totals.cached_input_tokens.unwrap_or(0),
            reasoning_output_tokens: totals.reasoning_output_tokens.unwrap_or(0),
            cost_micros: totals.cost_micros.unwrap_or(0),
            cost_unknown: unknown.unknown_count.unwrap_or(0) > 0 || totals.cost_micros.is_none(),
        })
    }

    async fn dashboard(
        &self,
        since: Option<DateTime<Utc>>,
        session_limit: usize,
    ) -> Result<UsageDashboardData> {
        let mut model_bindings = vec![("owner", value(self.owner_id.clone()))];
        let mut day_bindings = vec![("owner", value(self.owner_id.clone()))];
        let (model_period, day_period) = if let Some(since) = since {
            let since = value(Datetime::from(since));
            model_bindings.push(("since", since.clone()));
            day_bindings.push(("since", since));
            (" AND created_at >= $since", " AND created_at >= $since")
        } else {
            ("", "")
        };
        let model_sql = format!(
            "SELECT provider, model, count() AS requests, \
             math::sum(tokens_in) AS input_tokens, math::sum(tokens_out) AS output_tokens, \
             math::sum(cached ?? 0) AS cached_input_tokens, \
             math::sum(cost_micros) AS cost_micros, count(cost_micros IS NOT NONE AND cost_micros IS NOT NULL) AS cost_known_count, \
             math::sum(latency_ms) AS total_latency_ms \
             FROM usage_record WHERE owner_id = $owner{model_period} \
             GROUP BY provider, model ORDER BY cost_micros DESC;"
        );
        let model_rows = self
            .core
            .engine()
            .query_with::<ModelDashboardRecord>(&model_sql, model_bindings)
            .await
            .map_err(Self::storage_error)?;
        let by_model = model_rows.into_iter().map(ModelUsageRow::from).collect();

        let day_sql = format!(
            "SELECT time::format(created_at, '%Y-%m-%d') AS day, count() AS requests, \
             math::sum(tokens_in) AS input_tokens, math::sum(tokens_out) AS output_tokens, \
             math::sum(cost_micros) AS cost_micros, count(cost_micros IS NOT NONE AND cost_micros IS NOT NULL) AS cost_known_count \
             FROM usage_record WHERE owner_id = $owner{day_period} \
             GROUP BY day ORDER BY day ASC;"
        );
        let by_day = self
            .core
            .engine()
            .query_with::<DailyDashboardRecord>(&day_sql, day_bindings)
            .await
            .map_err(Self::storage_error)?
            .into_iter()
            .map(DailyUsageRow::from)
            .collect();

        let sessions = self.dashboard_sessions(since, session_limit).await?;
        let sessions = sessions
            .into_iter()
            .map(|session| {
                let totals = match session.totals.and_then(|rows| rows.into_iter().next()) {
                    Some(totals) => totals,
                    None => SessionUsageTotals::default(),
                };
                let text = session
                    .messages
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|message| message.role == "user")
                    .map(|message| message.parts)
                    .collect::<Vec<_>>()
                    .join(" ");
                SessionUsageRow {
                    thread_id: session.record_id,
                    title: session.title,
                    text,
                    input_tokens: totals.input_tokens.unwrap_or(0),
                    output_tokens: totals.output_tokens.unwrap_or(0),
                    cost_micros: totals.cost_micros.unwrap_or(0),
                    cost_unknown: totals.cost_known_count.unwrap_or(0)
                        < totals.requests.unwrap_or(0),
                }
            })
            .collect();

        Ok(UsageDashboardData {
            by_model,
            by_day,
            sessions,
        })
    }
}

#[derive(Debug, Clone, Default, serde::Deserialize, surrealdb::types::SurrealValue)]
struct ModelDashboardRecord {
    provider: String,
    model: String,
    requests: i64,
    input_tokens: Option<i64>,
    output_tokens: Option<i64>,
    cached_input_tokens: Option<i64>,
    cost_micros: Option<i64>,
    cost_known_count: Option<i64>,
    total_latency_ms: Option<i64>,
}

impl From<ModelDashboardRecord> for ModelUsageRow {
    fn from(row: ModelDashboardRecord) -> Self {
        Self {
            provider: row.provider,
            model: row.model,
            requests: row.requests,
            input_tokens: row.input_tokens.unwrap_or(0),
            output_tokens: row.output_tokens.unwrap_or(0),
            cached_input_tokens: row.cached_input_tokens.unwrap_or(0),
            cost_micros: row.cost_micros.unwrap_or(0),
            cost_unknown: row.cost_known_count.unwrap_or(0) < row.requests,
            total_latency_ms: row.total_latency_ms.unwrap_or(0),
        }
    }
}

#[derive(Debug, Clone, Default, serde::Deserialize, surrealdb::types::SurrealValue)]
struct DailyDashboardRecord {
    day: String,
    requests: i64,
    input_tokens: Option<i64>,
    output_tokens: Option<i64>,
    cost_micros: Option<i64>,
    cost_known_count: Option<i64>,
}

impl From<DailyDashboardRecord> for DailyUsageRow {
    fn from(row: DailyDashboardRecord) -> Self {
        Self {
            day: row.day,
            requests: row.requests,
            input_tokens: row.input_tokens.unwrap_or(0),
            output_tokens: row.output_tokens.unwrap_or(0),
            cost_micros: row.cost_micros.unwrap_or(0),
            cost_unknown: row.cost_known_count.unwrap_or(0) < row.requests,
        }
    }
}

#[derive(Debug, Clone, Default, serde::Deserialize, surrealdb::types::SurrealValue)]
struct CostUnknownCount {
    unknown_count: Option<i64>,
}

#[derive(Debug, Clone, Default, serde::Deserialize, surrealdb::types::SurrealValue)]
struct SessionUsageTotals {
    requests: Option<i64>,
    input_tokens: Option<i64>,
    output_tokens: Option<i64>,
    cost_micros: Option<i64>,
    cost_known_count: Option<i64>,
}

#[derive(Debug, Clone, Default, serde::Deserialize, surrealdb::types::SurrealValue)]
struct SessionDashboardRecord {
    record_id: String,
    title: Option<String>,
    #[serde(default)]
    messages: Option<Vec<MessageRecord>>,
    #[serde(default)]
    totals: Option<Vec<SessionUsageTotals>>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// AL-06 regression: no pricing yields an explicitly unknown cost and a
    /// marker, never a measured zero.
    #[test]
    fn an_unpriced_observation_is_cost_unknown_not_zero() {
        let unpriced = ModelDashboardRecord {
            provider: "p".into(),
            model: "unpriced-model".into(),
            requests: 1,
            input_tokens: Some(10),
            output_tokens: Some(5),
            cached_input_tokens: None,
            cost_micros: None,
            cost_known_count: Some(0),
            total_latency_ms: Some(1),
        };
        let row = ModelUsageRow::from(unpriced);
        assert_eq!(row.cost_micros, 0);
        assert!(row.cost_unknown, "an unpriced model must be disclosed");

        let priced = ModelDashboardRecord {
            provider: "p".into(),
            model: "priced-model".into(),
            requests: 1,
            input_tokens: Some(10),
            output_tokens: Some(5),
            cached_input_tokens: None,
            cost_micros: Some(12_500),
            cost_known_count: Some(1),
            total_latency_ms: Some(1),
        };
        let row = ModelUsageRow::from(priced);
        assert_eq!(row.cost_micros, 12_500);
        assert!(!row.cost_unknown, "exact known cost is preserved");
    }

    #[test]
    fn a_mixed_price_group_is_disclosed_as_partly_unknown() {
        let row = DailyUsageRow::from(DailyDashboardRecord {
            day: "2026-11-27".into(),
            requests: 2,
            input_tokens: Some(20),
            output_tokens: Some(10),
            cost_micros: Some(500),
            cost_known_count: Some(1),
        });
        assert_eq!(row.cost_micros, 500);
        assert!(row.cost_unknown);
    }
}
