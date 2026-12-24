use crate::{BenchmarkResultRow, CredentialRequestRow, OperationsRepository, RecordedPrediction};
use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result, RunId};
use surrealdb::types::{RecordId, SurrealValue};

use super::common::storage_error;
use crate::{engine::value, SurrealEngine};

/// Rows per keyset page when a list method drains a full result.
const CREDENTIAL_REQUEST_PAGE_SIZE: usize = 500;

#[derive(Debug, Clone, SurrealValue)]
struct BenchmarkRecord {
    record_id: String,
    suite: String,
    score: f64,
    cases: String,
    passed: i64,
    failed: i64,
    created_at: String,
}

#[derive(Debug, Clone, SurrealValue)]
struct CredentialRequestRecord {
    record_id: String,
    provider: String,
    name: String,
    reason: Option<String>,
    state: String,
    created_at: String,
    resolved_at: Option<String>,
}

#[derive(Debug, Clone, SurrealValue)]
struct PredictionRecord {
    record_id: String,
    predicted: f64,
    outcome: Option<bool>,
    run_id: Option<String>,
    created_at: String,
    resolved_at: Option<String>,
}

#[derive(Clone)]
pub struct SurrealOperationsRepository {
    engine: SurrealEngine,
}

impl SurrealOperationsRepository {
    pub fn new(engine: SurrealEngine) -> Self {
        Self { engine }
    }

    fn benchmark_row(row: BenchmarkRecord) -> BenchmarkResultRow {
        BenchmarkResultRow {
            id: row.record_id,
            suite: row.suite,
            score: row.score,
            cases: row.cases,
            passed: row.passed,
            failed: row.failed,
            created_at: row.created_at,
        }
    }

    fn credential_row(row: CredentialRequestRecord) -> CredentialRequestRow {
        CredentialRequestRow {
            id: row.record_id,
            provider: row.provider,
            name: row.name,
            reason: row.reason,
            state: row.state,
            created_at: row.created_at,
            resolved_at: row.resolved_at,
        }
    }

    /// One bounded keyset page of credential requests ordered by `record_id`.
    ///
    /// `list_credential_requests` drains it and restores the caller-facing
    /// `created_at, record_id` order, so the public response shape is unchanged
    /// while every datastore read is bounded.
    async fn credential_requests_page(
        &self,
        cursor: Option<&str>,
        limit: usize,
    ) -> Result<(Vec<CredentialRequestRecord>, Option<String>)> {
        let limit = limit.clamp(1, 500);
        // One row past the page tells us whether a next page exists.
        let fetch = limit.saturating_add(1);
        let mut statement = String::from("SELECT * FROM credential_request");
        let mut bindings = vec![("limit", value(fetch as i64))];
        if let Some(cursor) = cursor {
            statement.push_str(" WHERE record_id > $cursor");
            bindings.push(("cursor", value(cursor.to_owned())));
        }
        statement.push_str(" ORDER BY record_id ASC LIMIT $limit;");
        let mut rows: Vec<CredentialRequestRecord> = self
            .engine
            .query_with(&statement, bindings)
            .await
            .map_err(storage_error)?;
        let next = if rows.len() > limit {
            rows.truncate(limit);
            rows.last().map(|row| row.record_id.clone())
        } else {
            None
        };
        Ok((rows, next))
    }

    fn prediction_row(row: PredictionRecord) -> RecordedPrediction {
        RecordedPrediction {
            id: row.record_id,
            predicted: row.predicted,
            outcome: row.outcome,
            run_id: row.run_id,
            created_at: row.created_at,
            resolved_at: row.resolved_at,
        }
    }
}

#[async_trait]
impl OperationsRepository for SurrealOperationsRepository {
    async fn list_benchmark_results(
        &self,
        suite: Option<&str>,
        limit: usize,
    ) -> Result<Vec<BenchmarkResultRow>> {
        let rows: Vec<BenchmarkRecord> = self
            .engine
            .query_with(
                "SELECT * FROM benchmark_result WHERE $suite = NONE OR suite = $suite ORDER BY created_at DESC, record_id DESC LIMIT $limit;",
                vec![
                    ("suite", crate::engine::optional(suite.map(str::to_owned))),
                    ("limit", value(limit.clamp(1, 5000) as i64)),
                ],
            )
            .await
            .map_err(storage_error)?;
        Ok(rows.into_iter().map(Self::benchmark_row).collect())
    }

    async fn insert_benchmark_result(&self, row: &BenchmarkResultRow) -> Result<()> {
        let id = RecordId::new("benchmark_result", row.id.clone());
        let record = BenchmarkRecord {
            record_id: row.id.clone(),
            suite: row.suite.clone(),
            score: row.score,
            cases: row.cases.clone(),
            passed: row.passed,
            failed: row.failed,
            created_at: row.created_at.clone(),
        };
        let _: Option<BenchmarkRecord> = self
            .engine
            .db()
            .create(id)
            .content(record)
            .await
            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
        Ok(())
    }

    async fn list_credential_requests(&self) -> Result<Vec<CredentialRequestRow>> {
        let mut rows = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let (mut page, next) = self
                .credential_requests_page(cursor.as_deref(), CREDENTIAL_REQUEST_PAGE_SIZE)
                .await?;
            rows.append(&mut page);
            match next {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        // The page read is ordered by record_id; restore the historical order.
        rows.sort_by(|a, b| {
            a.created_at
                .cmp(&b.created_at)
                .then_with(|| a.record_id.cmp(&b.record_id))
        });
        Ok(rows.into_iter().map(Self::credential_row).collect())
    }

    async fn insert_credential_request(&self, row: &CredentialRequestRow) -> Result<()> {
        let id = RecordId::new("credential_request", row.id.clone());
        let record = CredentialRequestRecord {
            record_id: row.id.clone(),
            provider: row.provider.clone(),
            name: row.name.clone(),
            reason: row.reason.clone(),
            state: row.state.clone(),
            created_at: row.created_at.clone(),
            resolved_at: row.resolved_at.clone(),
        };
        let _: Option<CredentialRequestRecord> = self
            .engine
            .db()
            .create(id)
            .content(record)
            .await
            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
        Ok(())
    }

    async fn resolve_credential_request(&self, id: &str, state: &str) -> Result<bool> {
        let resolved_at = chrono::Utc::now().to_rfc3339();
        let changed: Vec<CredentialRequestRecord> = self
            .engine
            .query_with(
                "UPDATE credential_request SET state = $state, resolved_at = $resolved_at WHERE record_id = $id AND state = 'pending' RETURN AFTER;",
                vec![
                    ("state", value(state.to_owned())),
                    ("resolved_at", value(resolved_at)),
                    ("id", value(id.to_owned())),
                ],
            )
            .await
            .map_err(storage_error)?;
        Ok(!changed.is_empty())
    }

    async fn list_rsi_predictions(&self, limit: usize) -> Result<Vec<RecordedPrediction>> {
        let rows: Vec<PredictionRecord> = self
            .engine
            .query_with(
                "SELECT * FROM rsi_prediction ORDER BY created_at ASC, record_id ASC LIMIT $limit;",
                vec![("limit", value(limit.clamp(1, 1000) as i64))],
            )
            .await
            .map_err(storage_error)?;
        Ok(rows.into_iter().map(Self::prediction_row).collect())
    }

    async fn record_rsi_prediction(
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
        let record = PredictionRecord {
            record_id: id.clone(),
            predicted,
            outcome: None,
            run_id: run_id.map(|run_id| run_id.to_string()),
            created_at: created_at.clone(),
            resolved_at: None,
        };
        let record_id = RecordId::new("rsi_prediction", id);
        let _: Option<PredictionRecord> = self
            .engine
            .db()
            .create(record_id)
            .content(record.clone())
            .await
            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
        Ok(Self::prediction_row(record))
    }

    async fn resolve_rsi_prediction(&self, id: &str, outcome: bool) -> Result<bool> {
        let resolved_at = chrono::Utc::now().to_rfc3339();
        let changed: Vec<PredictionRecord> = self
            .engine
            .query_with(
                "UPDATE rsi_prediction SET outcome = $outcome, resolved_at = $resolved_at WHERE record_id = $id AND outcome = NONE RETURN AFTER;",
                vec![
                    ("outcome", value(outcome)),
                    ("resolved_at", value(resolved_at)),
                    ("id", value(id.to_owned())),
                ],
            )
            .await
            .map_err(storage_error)?;
        Ok(!changed.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn credential(id: &str, second: usize) -> CredentialRequestRow {
        CredentialRequestRow {
            id: id.to_owned(),
            provider: "github".into(),
            name: "token".into(),
            reason: None,
            state: "pending".into(),
            created_at: format!("2026-01-01T00:00:{second:02}Z"),
            resolved_at: None,
        }
    }

    /// Task 10: `list_credential_requests` used to be one unbounded SELECT. 120
    /// rows at page size 50 must take exactly three bounded pages, every row
    /// once, and the public list keeps its created_at ordering and length.
    #[tokio::test]
    async fn credential_requests_are_paged_and_walk_every_row_once() {
        let engine = SurrealEngine::open_isolated().await.expect("engine opens");
        let repository = SurrealOperationsRepository::new(engine);
        for n in 0..120 {
            repository
                .insert_credential_request(&credential(&format!("cred-{n:03}"), n % 60))
                .await
                .expect("credential request persists");
        }

        let mut seen = Vec::new();
        let mut cursor: Option<String> = None;
        let mut pages = 0;
        loop {
            let (page, next) = repository
                .credential_requests_page(cursor.as_deref(), 50)
                .await
                .expect("page loads");
            assert!(page.len() <= 50, "page {pages} exceeded the 50-row limit");
            pages += 1;
            seen.extend(page.into_iter().map(|row| row.record_id));
            match next {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        assert_eq!(pages, 3, "120 rows at 50 per page is exactly three pages");
        assert_eq!(seen.len(), 120);
        let unique: std::collections::HashSet<&String> = seen.iter().collect();
        assert_eq!(unique.len(), 120, "no row is returned by two pages");

        let all = repository
            .list_credential_requests()
            .await
            .expect("list drains every page");
        assert_eq!(all.len(), 120, "the draining list still returns every row");
        let stamps: Vec<&str> = all.iter().map(|row| row.created_at.as_str()).collect();
        let mut sorted = stamps.clone();
        sorted.sort();
        assert_eq!(stamps, sorted, "the public created_at order is preserved");
    }
}
