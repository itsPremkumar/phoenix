//! The usage dashboard's data.
//!
//! The runtime already records one usage row per provider request. The dashboard needs
//! those rows *grouped*: by model, by day, and by the kind of work the session did.
//!
//! The first two are SQL. The third is a heuristic over the session's text, and it lives
//! in `phoenix-observability`; this module supplies the text.

use chrono::{DateTime, Utc};
use phoenix_core::{PhoenixError, Result};

/// One grouped row: the usage of one model over a period.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelUsageRow {
    pub provider: String,
    pub model: String,
    pub requests: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cached_input_tokens: i64,
    pub cost_micros: i64,
    pub total_latency_ms: i64,
}

/// One grouped row: the usage of one day.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DailyUsageRow {
    pub day: String,
    pub requests: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cost_micros: i64,
}

/// The usage of one session, with the text that classifies it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionUsageRow {
    pub thread_id: String,
    pub title: Option<String>,
    /// The concatenated text of the session's user turns.
    pub text: String,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cost_micros: i64,
}

impl crate::Store {
    /// The usage grouped by model, over a period.
    pub async fn usage_by_model(&self, since: Option<DateTime<Utc>>) -> Result<Vec<ModelUsageRow>> {
        let pool = self.pool.clone();
        let since = since.map(|value| value.to_rfc3339());
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(
                        "SELECT provider, model, COUNT(*), \
                                COALESCE(SUM(input_tokens), 0), \
                                COALESCE(SUM(output_tokens), 0), \
                                COALESCE(SUM(COALESCE(cached, 0)), 0), \
                                COALESCE(SUM(cost_micros), 0), \
                                COALESCE(SUM(latency_ms), 0) \
                         FROM usage_records \
                         WHERE (?1 IS NULL OR ts >= ?1) \
                         GROUP BY provider, model ORDER BY SUM(cost_micros) DESC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(rusqlite::params![since], |row| {
                        Ok(ModelUsageRow {
                            provider: row.get(0)?,
                            model: row.get(1)?,
                            requests: row.get(2)?,
                            input_tokens: row.get(3)?,
                            output_tokens: row.get(4)?,
                            cached_input_tokens: row.get(5)?,
                            cost_micros: row.get(6)?,
                            total_latency_ms: row.get(7)?,
                        })
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The usage grouped by day, over a period.
    pub async fn usage_by_day(&self, since: Option<DateTime<Utc>>) -> Result<Vec<DailyUsageRow>> {
        let pool = self.pool.clone();
        let since = since.map(|value| value.to_rfc3339());
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(
                        "SELECT substr(ts, 1, 10), COUNT(*), \
                                COALESCE(SUM(input_tokens), 0), \
                                COALESCE(SUM(output_tokens), 0), \
                                COALESCE(SUM(cost_micros), 0) \
                         FROM usage_records WHERE (?1 IS NULL OR ts >= ?1) \
                         GROUP BY substr(ts, 1, 10) ORDER BY substr(ts, 1, 10) ASC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(rusqlite::params![since], |row| {
                        Ok(DailyUsageRow {
                            day: row.get(0)?,
                            requests: row.get(1)?,
                            input_tokens: row.get(2)?,
                            output_tokens: row.get(3)?,
                            cost_micros: row.get(4)?,
                        })
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The sessions of a period, with the text that classifies them.
    ///
    /// Only the **user** turns are read. The assistant's own words describe the work, but
    /// the user's words are what the session was *about*, and reading them keeps the
    /// classification from echoing the model's own vocabulary back at itself.
    pub async fn session_usage(
        &self,
        since: Option<DateTime<Utc>>,
        limit: usize,
    ) -> Result<Vec<SessionUsageRow>> {
        let pool = self.pool.clone();
        let since = since.map(|value| value.to_rfc3339());
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(
                        "SELECT t.id, t.title, \
                                COALESCE(SUM(COALESCE(u.input_tokens, 0)), 0), \
                                COALESCE(SUM(COALESCE(u.output_tokens, 0)), 0), \
                                COALESCE(SUM(COALESCE(u.cost_micros, 0)), 0), \
                                COALESCE((SELECT GROUP_CONCAT(m.parts, ' ') FROM messages m \
                                          WHERE m.thread_id = t.id AND m.role = 'user'), '') \
                         FROM threads t LEFT JOIN usage_records u ON u.run_id IN \
                                (SELECT r.id FROM runs r WHERE r.thread_id = t.id) \
                         WHERE (?1 IS NULL OR t.updated_at >= ?1) \
                         GROUP BY t.id, t.title \
                         ORDER BY t.updated_at DESC LIMIT ?2",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(
                        rusqlite::params![since, limit.clamp(1, 2000) as i64],
                        |row| {
                            Ok(SessionUsageRow {
                                thread_id: row.get(0)?,
                                title: row.get(1)?,
                                input_tokens: row.get(2)?,
                                output_tokens: row.get(3)?,
                                cost_micros: row.get(4)?,
                                text: row.get(5)?,
                            })
                        },
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[tokio::test]
    async fn the_usage_is_grouped_by_model_and_by_day() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("usage.db")).unwrap();
        for index in 0..3 {
            store
                .insert_usage(&crate::UsageRecord {
                    id: format!("u{index}"),
                    ts: chrono::Utc::now().to_rfc3339(),
                    provider: "openai".into(),
                    model: "gpt-4o".into(),
                    run_id: None,
                    input_tokens: 100,
                    output_tokens: 20,
                    cached: Some(50),
                    reasoning: None,
                    cost_micros: 7,
                    latency_ms: 100,
                    ok: true,
                    error_kind: None,
                })
                .await
                .unwrap();
        }
        let by_model = store.usage_by_model(None).await.unwrap();
        assert_eq!(by_model.len(), 1);
        assert_eq!(by_model[0].requests, 3);
        assert_eq!(by_model[0].input_tokens, 300);
        assert_eq!(by_model[0].cached_input_tokens, 150);

        let by_day = store.usage_by_day(None).await.unwrap();
        assert_eq!(by_day.len(), 1);
        assert_eq!(by_day[0].requests, 3);
    }
}
