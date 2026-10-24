//! The predictive RSI service's record.
//!
//! Every forecast is written down, and the outcome that followed it is written down when
//! it is known. The record is what makes the calibration measurable: a forecaster that is
//! never checked is a guess with a decimal point.

use phoenix_core::{PhoenixError, Result, RunId};
use rusqlite::params;

/// One recorded forecast.
#[derive(Debug, Clone, PartialEq)]
pub struct RecordedPrediction {
    /// The prediction's identifier.
    pub id: String,
    /// The probability that was stated.
    pub predicted: f64,
    /// Whether the run succeeded, once it was known.
    pub outcome: Option<bool>,
    /// The run the forecast was about.
    pub run_id: Option<String>,
    /// When the forecast was made.
    pub created_at: String,
    /// When the outcome was recorded.
    pub resolved_at: Option<String>,
}

impl crate::Store {
    /// Record a forecast.
    pub async fn record_rsi_prediction(
        &self,
        predicted: f64,
        run_id: Option<RunId>,
    ) -> Result<RecordedPrediction> {
        if !(0.0..=1.0).contains(&predicted) {
            return Err(PhoenixError::Invalid(
                "a predicted probability must be between zero and one".into(),
            ));
        }
        let id = phoenix_core::EventId::new().to_string();
        let created_at = chrono::Utc::now().to_rfc3339();
        let run = run_id.map(|id| id.to_string());
        let pool = self.pool.clone();
        let stored_id = id.clone();
        let stored_created_at = created_at.clone();
        let stored_run = run.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "INSERT INTO rsi_predictions (id, predicted, outcome, run_id, created_at) VALUES (?1, ?2, NULL, ?3, ?4)",
                        params![stored_id, predicted, stored_run, stored_created_at],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))??;
        Ok(RecordedPrediction {
            id,
            predicted,
            outcome: None,
            run_id: run,
            created_at,
            resolved_at: None,
        })
    }

    /// Record the outcome of a forecast.
    pub async fn resolve_rsi_prediction(&self, id: &str, outcome: bool) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let changed = connection
                    .execute(
                        "UPDATE rsi_predictions SET outcome = ?2, resolved_at = datetime('now') WHERE id = ?1 AND outcome IS NULL",
                        params![id, i64::from(outcome)],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The recorded forecasts, oldest first.
    pub async fn list_rsi_predictions(&self, limit: usize) -> Result<Vec<RecordedPrediction>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare("SELECT id, predicted, outcome, run_id, created_at, resolved_at FROM rsi_predictions ORDER BY created_at ASC, rowid ASC LIMIT ?1")
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![limit.clamp(1, 1_000) as i64], |row| {
                        Ok(RecordedPrediction {
                            id: row.get(0)?,
                            predicted: row.get(1)?,
                            outcome: row
                                .get::<_, Option<i64>>(2)?
                                .map(|value| value != 0),
                            run_id: row.get(3)?,
                            created_at: row.get(4)?,
                            resolved_at: row.get(5)?,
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

    /// The number of runs that finished well and the number that did not.
    ///
    /// The counts are the basis of the forecast: a service that has seen nothing says so
    /// rather than guessing.
    pub async fn count_run_outcomes(&self) -> Result<(i64, i64)> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let wins: i64 = connection
                    .query_row(
                        "SELECT COUNT(*) FROM runs WHERE state = 'completed'",
                        [],
                        |row| row.get(0),
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let losses: i64 = connection
                    .query_row(
                        "SELECT COUNT(*) FROM runs WHERE state IN ('failed','cancelled')",
                        [],
                        |row| row.get(0),
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok((wins, losses))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Count run outcomes visible to an owner, including unclaimed legacy runs.
    pub async fn count_run_outcomes_for_owner(&self, owner_id: &str) -> Result<(i64, i64)> {
        let pool = self.pool.clone();
        let owner_id = owner_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let wins: i64 = connection
                    .query_row(
                        "SELECT COUNT(*) FROM runs WHERE state = 'completed' AND (owner_id = ?1 OR owner_id IS NULL OR owner_id = ?2)",
                        params![owner_id, crate::LEGACY_OWNER],
                        |row| row.get(0),
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let losses: i64 = connection
                    .query_row(
                        "SELECT COUNT(*) FROM runs WHERE state IN ('failed','cancelled') AND (owner_id = ?1 OR owner_id IS NULL OR owner_id = ?2)",
                        params![owner_id, crate::LEGACY_OWNER],
                        |row| row.get(0),
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok((wins, losses))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }
}

#[cfg(test)]
mod tests {
    use super::RecordedPrediction;
    use tempfile::tempdir;

    #[tokio::test]
    async fn a_forecast_is_recorded_and_resolved() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("rsi.db")).unwrap();
        let prediction = store.record_rsi_prediction(0.75, None).await.unwrap();
        assert_eq!(prediction.outcome, None);
        assert!(
            store
                .resolve_rsi_prediction(&prediction.id, true)
                .await
                .unwrap()
        );
        let recorded = store.list_rsi_predictions(10).await.unwrap();
        assert_eq!(recorded.len(), 1);
        assert_eq!(recorded[0].outcome, Some(true));
    }

    #[tokio::test]
    async fn an_impossible_probability_is_refused() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("rsi.db")).unwrap();
        assert!(store.record_rsi_prediction(1.5, None).await.is_err());
    }

    #[tokio::test]
    async fn the_outcome_counts_come_from_the_runs() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("rsi.db")).unwrap();
        let thread = phoenix_core::ThreadId::new();
        store.create_thread(thread, None, None).await.unwrap();
        let run = phoenix_core::RunId::new();
        store.create_run(run, thread, "the work").await.unwrap();
        store
            .transition_run_state(run, phoenix_core::RunState::Ready)
            .await
            .unwrap();
        store
            .transition_run_state(run, phoenix_core::RunState::Running)
            .await
            .unwrap();
        store
            .transition_run_state(run, phoenix_core::RunState::Completed)
            .await
            .unwrap();
        let (wins, losses) = store.count_run_outcomes().await.unwrap();
        assert_eq!(wins, 1);
        assert_eq!(losses, 0);
    }
}
