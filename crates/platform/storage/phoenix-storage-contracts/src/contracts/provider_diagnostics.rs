use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum FailureClass {
    Transient,
    RateLimited,
    Auth,
    Invalid,
    Unavailable,
    Unknown,
}

impl FailureClass {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Transient => "transient",
            Self::RateLimited => "rate_limited",
            Self::Auth => "auth",
            Self::Invalid => "invalid",
            Self::Unavailable => "unavailable",
            Self::Unknown => "unknown",
        }
    }
    pub fn parse(value: &str) -> Self {
        match value {
            "transient" => Self::Transient,
            "rate_limited" => Self::RateLimited,
            "auth" => Self::Auth,
            "invalid" => Self::Invalid,
            "unavailable" => Self::Unavailable,
            _ => Self::Unknown,
        }
    }
    pub fn retryable(&self) -> bool {
        matches!(
            self,
            Self::Transient | Self::RateLimited | Self::Unavailable | Self::Unknown
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderDiagnostic {
    pub record_id: String,
    pub provider: String,
    pub model: String,
    pub failure_class: Option<String>,
    pub status: Option<i64>,
    pub latency_ms: i64,
    pub attempt: i64,
    pub recovered: bool,
    pub detail: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderRoute {
    pub record_id: String,
    pub capability: String,
    pub providers: Vec<String>,
    pub max_attempts: i64,
    pub updated_at: String,
}

/// A provider call outcome to record.
#[derive(Debug, Clone)]
pub struct ProviderDiagnosticEntry<'a> {
    pub provider: &'a str,
    pub model: &'a str,
    pub failure_class: Option<FailureClass>,
    pub status: Option<i64>,
    pub latency_ms: i64,
    pub attempt: i64,
    pub recovered: bool,
    pub detail: Option<&'a str>,
}

#[async_trait]
pub trait ProviderDiagnosticsRepository: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn ProviderDiagnosticsRepository>;
    async fn record(&self, entry: ProviderDiagnosticEntry<'_>) -> Result<ProviderDiagnostic>;
    async fn set_route(
        &self,
        capability: &str,
        providers: &[String],
        max_attempts: i64,
    ) -> Result<ProviderRoute>;
    async fn get_route(&self, capability: &str) -> Result<Option<ProviderRoute>>;
    async fn next_provider(
        &self,
        capability: &str,
        failed_provider: &str,
        failure_class: FailureClass,
    ) -> Result<Option<String>>;
    async fn recent(&self, provider: &str, limit: usize) -> Result<Vec<ProviderDiagnostic>>;
}

pub const DEFAULT_MAX_ATTEMPTS: i64 = 3;

pub fn is_valid_capability(capability: &str) -> bool {
    !capability.trim().is_empty() && capability.len() <= 64
}

pub fn validate_diagnostic(provider: &str, model: &str) -> Result<()> {
    if provider.trim().is_empty() || model.trim().is_empty() {
        return Err(PhoenixError::Invalid(
            "provider diagnostics require provider and model".into(),
        ));
    }
    Ok(())
}
