//! Operator benchmark, credential-request, and forecast calibration storage.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result, RunId};
use phoenix_storage::{
    BenchmarkResultRow, CredentialRequestRow, OperationsRepository, RecordedPrediction,
};
use surrealdb::types::{RecordId, SurrealValue};

use crate::{SurrealEngine, engine::value};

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

    fn storage(error: impl std::fmt::Display) -> PhoenixError {
        PhoenixError::Storage(error.to_string())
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
            .map_err(Self::storage)?;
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
            .map_err(Self::storage)?;
        Ok(())
    }

    async fn list_credential_requests(&self) -> Result<Vec<CredentialRequestRow>> {
        let rows: Vec<CredentialRequestRecord> = self
            .engine
            .query_with(
                "SELECT * FROM credential_request ORDER BY created_at ASC, record_id ASC;",
                vec![],
            )
            .await
            .map_err(Self::storage)?;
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
            .map_err(Self::storage)?;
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
            .map_err(Self::storage)?;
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
            .map_err(Self::storage)?;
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
            .map_err(Self::storage)?;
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
            .map_err(Self::storage)?;
        Ok(!changed.is_empty())
    }
}
