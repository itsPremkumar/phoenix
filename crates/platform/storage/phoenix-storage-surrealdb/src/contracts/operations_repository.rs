//! Installation operational records and calibration repository contract.

use crate::{BenchmarkResultRow, CredentialRequestRow, RecordedPrediction};
use async_trait::async_trait;
use phoenix_core::{Result, RunId};

#[async_trait]
pub trait OperationsRepository: Send + Sync {
    async fn list_benchmark_results(
        &self,
        suite: Option<&str>,
        limit: usize,
    ) -> Result<Vec<BenchmarkResultRow>>;
    async fn insert_benchmark_result(&self, row: &BenchmarkResultRow) -> Result<()>;
    async fn list_credential_requests(&self) -> Result<Vec<CredentialRequestRow>>;
    async fn insert_credential_request(&self, row: &CredentialRequestRow) -> Result<()>;
    async fn resolve_credential_request(&self, id: &str, state: &str) -> Result<bool>;
    async fn list_rsi_predictions(&self, limit: usize) -> Result<Vec<RecordedPrediction>>;
    async fn record_rsi_prediction(
        &self,
        predicted: f64,
        run_id: Option<RunId>,
    ) -> Result<RecordedPrediction>;
    async fn resolve_rsi_prediction(&self, id: &str, outcome: bool) -> Result<bool>;
}
