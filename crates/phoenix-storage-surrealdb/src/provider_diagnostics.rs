//! SurrealDB adapter for provider diagnostics and routing.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use phoenix_storage::provider_diagnostics::{
    validate_diagnostic, FailureClass, ProviderDiagnostic, ProviderDiagnosticsRepository,
    ProviderRoute,
};
use std::sync::Arc;
use surrealdb::types::{Datetime, RecordId, SurrealValue};

use crate::engine::{optional, value, SurrealEngine};

#[derive(Debug, Clone, SurrealValue)]
struct ProviderDiagnosticRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    provider: String,
    model: String,
    failure_class: Option<String>,
    status: Option<i64>,
    latency_ms: i64,
    attempt: i64,
    recovered: bool,
    detail: Option<String>,
    created_at: Datetime,
}

#[derive(Debug, Clone, SurrealValue)]
struct ProviderRouteRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    capability: String,
    providers: Vec<String>,
    max_attempts: i64,
    updated_at: Datetime,
}

#[derive(Clone)]
pub struct SurrealProviderDiagnosticsRepository {
    engine: SurrealEngine,
    owner_id: String,
}

impl SurrealProviderDiagnosticsRepository {
    pub fn new(engine: SurrealEngine, owner_id: impl Into<String>) -> Self {
        Self {
            engine,
            owner_id: owner_id.into(),
        }
    }

    fn storage(error: impl std::fmt::Display) -> PhoenixError {
        PhoenixError::Storage(error.to_string())
    }

    fn row(record: ProviderDiagnosticRecord) -> ProviderDiagnostic {
        ProviderDiagnostic {
            record_id: record.record_id,
            provider: record.provider,
            model: record.model,
            failure_class: record.failure_class,
            status: record.status,
            latency_ms: record.latency_ms,
            attempt: record.attempt,
            recovered: record.recovered,
            detail: record.detail,
            created_at: record.created_at.to_string(),
        }
    }

    fn route_row(record: ProviderRouteRecord) -> ProviderRoute {
        ProviderRoute {
            record_id: record.record_id,
            capability: record.capability,
            providers: record.providers,
            max_attempts: record.max_attempts,
            updated_at: record.updated_at.to_string(),
        }
    }
}

#[async_trait]
impl ProviderDiagnosticsRepository for SurrealProviderDiagnosticsRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn ProviderDiagnosticsRepository> {
        Arc::new(Self::new(self.engine.clone(), owner_id.to_owned()))
    }

    async fn record(
        &self,
        provider: &str,
        model: &str,
        failure_class: Option<FailureClass>,
        status: Option<i64>,
        latency_ms: i64,
        attempt: i64,
        recovered: bool,
        detail: Option<&str>,
    ) -> Result<ProviderDiagnostic> {
        validate_diagnostic(provider, model)?;
        let id = phoenix_core::EventId::new().to_string();
        let records: Vec<ProviderDiagnosticRecord> = self
            .engine
            .query_with(
                r#"
                CREATE type::record('provider_diagnostic', $id) CONTENT {
                    record_id: $id,
                    owner_id: $owner,
                    provider: $provider,
                    model: $model,
                    failure_class: $failure,
                    status: $status,
                    latency_ms: $latency,
                    attempt: $attempt,
                    recovered: $recovered,
                    detail: $detail,
                    created_at: time::now()
                } RETURN AFTER;
                "#,
                vec![
                    ("id", value(id)),
                    ("owner", value(self.owner_id.clone())),
                    ("provider", value(provider.to_owned())),
                    ("model", value(model.to_owned())),
                    (
                        "failure",
                        optional(failure_class.map(|c| c.as_str().to_string())),
                    ),
                    ("status", optional(status)),
                    ("latency", value(latency_ms)),
                    ("attempt", value(attempt)),
                    ("recovered", value(recovered)),
                    ("detail", optional(detail.map(str::to_owned))),
                ],
            )
            .await
            .map_err(Self::storage)?;
        records
            .into_iter()
            .next()
            .map(Self::row)
            .ok_or_else(|| PhoenixError::Storage("diagnostic record returned no record".into()))
    }

    async fn set_route(
        &self,
        capability: &str,
        providers: &[String],
        max_attempts: i64,
    ) -> Result<ProviderRoute> {
        if providers.is_empty() {
            return Err(PhoenixError::Invalid(
                "a provider route needs at least one provider".into(),
            ));
        }
        let records: Vec<ProviderRouteRecord> = self
            .engine
            .query_with(
                r#"
                UPSERT type::record('provider_route', $cap) CONTENT {
                    record_id: $cap,
                    owner_id: $owner,
                    capability: $cap,
                    providers: $providers,
                    max_attempts: $max,
                    updated_at: time::now()
                } RETURN AFTER;
                "#,
                vec![
                    ("cap", value(capability.to_owned())),
                    ("owner", value(self.owner_id.clone())),
                    ("providers", value(providers.to_vec())),
                    ("max", value(max_attempts.max(1))),
                ],
            )
            .await
            .map_err(Self::storage)?;
        records
            .into_iter()
            .next()
            .map(Self::route_row)
            .ok_or_else(|| PhoenixError::Storage("set_route returned no record".into()))
    }

    async fn get_route(&self, capability: &str) -> Result<Option<ProviderRoute>> {
        let rows: Vec<ProviderRouteRecord> = self
            .engine
            .query_with(
                "SELECT * FROM provider_route WHERE owner_id = $owner AND record_id = $cap LIMIT 1;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("cap", value(capability.to_owned())),
                ],
            )
            .await
            .map_err(Self::storage)?;
        Ok(rows.into_iter().next().map(Self::route_row))
    }

    async fn next_provider(
        &self,
        capability: &str,
        failed_provider: &str,
        failure_class: FailureClass,
    ) -> Result<Option<String>> {
        let route = match self.get_route(capability).await? {
            Some(route) => route,
            None => return Ok(None),
        };
        if !failure_class.retryable() {
            return Ok(None);
        }
        if route.max_attempts <= 1 {
            return Ok(None);
        }
        let idx = route.providers.iter().position(|p| p == failed_provider);
        let next = match idx {
            Some(i) => route
                .providers
                .get(i + 1)
                .cloned()
                .or_else(|| route.providers.first().cloned()),
            None => route.providers.first().cloned(),
        };
        Ok(next)
    }

    async fn recent(&self, provider: &str, limit: usize) -> Result<Vec<ProviderDiagnostic>> {
        let limit = limit.clamp(1, 500) as i64;
        let rows: Vec<ProviderDiagnosticRecord> = self
            .engine
            .query_with(
                "SELECT * FROM provider_diagnostic WHERE owner_id = $owner AND provider = $provider ORDER BY created_at DESC LIMIT $limit;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("provider", value(provider.to_owned())),
                    ("limit", value(limit)),
                ],
            )
            .await
            .map_err(Self::storage)?;
        Ok(rows.into_iter().map(Self::row).collect())
    }
}
