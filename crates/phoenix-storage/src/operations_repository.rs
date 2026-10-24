//! Backend-neutral persistence for operator benchmark and credential records and
//! RSI calibration observations.

use async_trait::async_trait;
use phoenix_core::{Result, RunId};

use crate::{BenchmarkResultRow, CredentialRequestRow, RecordedPrediction, Store};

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

#[async_trait]
impl OperationsRepository for Store {
    async fn list_benchmark_results(
        &self,
        suite: Option<&str>,
        limit: usize,
    ) -> Result<Vec<BenchmarkResultRow>> {
        Store::list_benchmark_results(self, suite, limit).await
    }

    async fn insert_benchmark_result(&self, row: &BenchmarkResultRow) -> Result<()> {
        Store::insert_benchmark_result(self, row).await
    }

    async fn list_credential_requests(&self) -> Result<Vec<CredentialRequestRow>> {
        Store::list_credential_requests(self).await
    }

    async fn insert_credential_request(&self, row: &CredentialRequestRow) -> Result<()> {
        Store::insert_credential_request(self, row).await
    }

    async fn resolve_credential_request(&self, id: &str, state: &str) -> Result<bool> {
        Store::resolve_credential_request(self, id, state).await
    }

    async fn list_rsi_predictions(&self, limit: usize) -> Result<Vec<RecordedPrediction>> {
        Store::list_rsi_predictions(self, limit).await
    }

    async fn record_rsi_prediction(
        &self,
        predicted: f64,
        run_id: Option<RunId>,
    ) -> Result<RecordedPrediction> {
        Store::record_rsi_prediction(self, predicted, run_id).await
    }

    async fn resolve_rsi_prediction(&self, id: &str, outcome: bool) -> Result<bool> {
        Store::resolve_rsi_prediction(self, id, outcome).await
    }
}
