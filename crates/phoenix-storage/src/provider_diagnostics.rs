//! Provider diagnostics and routing.
//!
//! When a model/provider call fails, Phoenix classifies the failure, records
//! health detail, tracks retry behaviour, and consults the configured routing
//! table to pick the next provider. All of it is persisted so the operator can
//! see why a run degraded and which providers are healthy.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// High-level failure class for a provider call.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum FailureClass {
    /// Transient; safe to retry.
    Transient,
    /// Rate limited; back off.
    RateLimited,
    /// Authentication/credential problem; do not retry blindly.
    Auth,
    /// The request was malformed; do not retry.
    Invalid,
    /// Provider is down or unreachable.
    Unavailable,
    /// Unknown; treat as transient but flag.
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
    pub fn from_str(value: &str) -> Self {
        match value {
            "transient" => Self::Transient,
            "rate_limited" => Self::RateLimited,
            "auth" => Self::Auth,
            "invalid" => Self::Invalid,
            "unavailable" => Self::Unavailable,
            _ => Self::Unknown,
        }
    }
    /// Whether this class should be retried by the routing layer.
    pub fn retryable(&self) -> bool {
        matches!(
            self,
            Self::Transient | Self::RateLimited | Self::Unavailable | Self::Unknown
        )
    }
}

/// A persisted provider health/diagnostic record.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderDiagnostic {
    /// Phoenix record id (`provider_diagnostic:<uuid>`).
    pub record_id: String,
    /// Provider name, e.g. `openai`, `anthropic`, `local`.
    pub provider: String,
    /// Model id.
    pub model: String,
    /// Failure class if the call failed.
    pub failure_class: Option<String>,
    /// HTTP/gRPC status, if any.
    pub status: Option<i64>,
    /// Latency in milliseconds.
    pub latency_ms: i64,
    /// Retry attempt index (0 for first try).
    pub attempt: i64,
    /// Whether the call eventually succeeded.
    pub recovered: bool,
    /// Free-form detail.
    pub detail: Option<String>,
    /// ISO timestamp.
    pub created_at: String,
}

/// A configured routing rule: which provider to use for a capability, and the
/// ordered fallback list.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderRoute {
    /// Phoenix record id (`provider_route:<uuid>`).
    pub record_id: String,
    /// Capability key, e.g. `chat`, `embed`, `reason`.
    pub capability: String,
    /// Ordered provider names; index 0 is primary.
    pub providers: Vec<String>,
    /// Optional maximum retry attempts.
    pub max_attempts: i64,
    /// ISO timestamp.
    pub updated_at: String,
}

/// Owner-bound provider diagnostics and routing.
#[async_trait]
pub trait ProviderDiagnosticsRepository: Send + Sync {
    /// Return an owner-scoped view of this repository.
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn ProviderDiagnosticsRepository>;

    /// Record a diagnostic observation for a provider/model call.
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
    ) -> Result<ProviderDiagnostic>;

    /// Upsert a routing rule for a capability.
    async fn set_route(
        &self,
        capability: &str,
        providers: &[String],
        max_attempts: i64,
    ) -> Result<ProviderRoute>;

    /// Get the configured route for a capability.
    async fn get_route(&self, capability: &str) -> Result<Option<ProviderRoute>>;

    /// Choose the next provider after a failure, honouring the route order and
    /// the failure class. Returns `None` when no further attempt is warranted.
    async fn next_provider(
        &self,
        capability: &str,
        failed_provider: &str,
        failure_class: FailureClass,
    ) -> Result<Option<String>>;

    /// Recent diagnostics for a provider, newest first.
    async fn recent(&self, provider: &str, limit: usize) -> Result<Vec<ProviderDiagnostic>>;
}

/// Default retry ceiling when a route does not specify one.
pub const DEFAULT_MAX_ATTEMPTS: i64 = 3;

/// Validate a capability key.
pub fn is_valid_capability(capability: &str) -> bool {
    !capability.trim().is_empty() && capability.len() <= 64
}

/// Guard used before recording a diagnostic.
pub fn validate_diagnostic(provider: &str, model: &str) -> Result<()> {
    if provider.trim().is_empty() || model.trim().is_empty() {
        return Err(PhoenixError::Invalid(
            "provider diagnostics require provider and model".into(),
        ));
    }
    Ok(())
}
