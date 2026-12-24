use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use async_stream::stream;
use async_trait::async_trait;
use futures_util::StreamExt;
use phoenix_core::{ErrorClass, PhoenixError, ProviderKind, Result as PResult, Usage};
use phoenix_observability::Metrics;
use serde::Serialize;

use crate::adapters::{AdapterConfig, ProviderAdapter};
use crate::auxiliary::{AuxiliaryConfig, AuxiliaryRoute, AuxiliaryRouter};
use crate::capabilities;
use crate::circuit::CircuitBreaker;
use crate::provider::{ChatProvider, UsageRecord, UsageSink};
use crate::registry::{CapabilityMismatch, ModelRegistry};
use crate::retry::RetryPolicy;
use crate::types::{ChatRequest, ChatResponse, ChatStream, UpstreamModel};

#[path = "scoped_budget.rs"]
mod scoped_budget;

struct ProviderEntry {
    adapter: Arc<dyn ChatProvider>,
    retry: RetryPolicy,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct RouterAttempt {
    pub model_id: String,
    pub provider: String,
    pub attempt: u32,
    pub ok: bool,
    pub error: Option<String>,
    pub retry_after_ms: Option<u64>,
    pub fallback: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct RouterTrace {
    pub requested_model: String,
    pub served_model: Option<String>,
    pub fallback_used: bool,
    pub attempts: Vec<RouterAttempt>,
}

impl RouterTrace {
    pub fn attempts_for(&self, model_id: &str) -> usize {
        self.attempts
            .iter()
            .filter(|attempt| attempt.model_id == model_id)
            .count()
    }
}

/// Turns a registration mismatch into the typed error a failed boot or
/// activation reports, naming the model, the capability and both sides.
fn capability_registration_error(mismatch: CapabilityMismatch) -> PhoenixError {
    PhoenixError::UnsupportedCapability {
        model: mismatch.model_id,
        capability: mismatch.capability.to_owned(),
        detail: format!(
            "provider `{}` adapter declares {} but the registry advertises {}",
            mismatch.provider_id,
            mismatch.adapter.as_str(),
            mismatch.registry.as_str()
        ),
    }
}

#[derive(Clone)]
pub struct ModelRouter {
    providers: Arc<HashMap<String, ProviderEntry>>,
    registry: Arc<ModelRegistry>,
    breakers: Arc<HashMap<String, CircuitBreaker>>,
    usage_sink: Option<Arc<dyn UsageSink>>,
    metrics: Option<Arc<Metrics>>,
    /// Resolved default model id (aliases already collapsed by
    /// `Config::default_model_id()`). An adapter, not a config source.
    default_model: Option<String>,
    tier_selection: Option<crate::smart_routing::TierSelection>,
    strict_capabilities: bool,
    scoped_budget: Option<scoped_budget::ScopedModelBudget>,
    auxiliary: AuxiliaryRouter,
    capture: Option<(
        Arc<dyn crate::capture::CaptureSink>,
        phoenix_security::redact::Redactor,
    )>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ProviderModelDiscovery {
    pub provider: String,
    pub ok: bool,
    pub models: Vec<UpstreamModel>,
    pub error: Option<String>,
}

impl ModelRouter {
    pub fn auxiliary(&self) -> &AuxiliaryRouter {
        &self.auxiliary
    }

    pub async fn complete_auxiliary(
        &self,
        request: &crate::types::ChatRequest,
        primary_model: Option<&str>,
    ) -> PResult<crate::types::ChatResponse> {
        if let Some(scope) = &self.scoped_budget {
            let mut request = request.clone();
            if let Some(primary) = primary_model {
                request.model = primary.into();
            }
            return self
                .complete_with(&request, Some(scope.run_id.clone()))
                .await;
        }
        let mut failed: Vec<String> = Vec::new();
        for route in self.auxiliary.chain_without(primary_model, &failed) {
            let asked_model = if route.model.is_empty() {
                request.model.clone()
            } else {
                route.model.clone()
            };
            let adapter = match self.providers.get(&route.provider) {
                Some(entry) => entry.adapter.clone(),
                None if route.provider == "main" || route.provider == "fallback" => {
                    match self.provider_for(&asked_model) {
                        Some(adapter) => adapter,
                        None => {
                            failed.push(route.provider.clone());
                            continue;
                        }
                    }
                }
                None => {
                    failed.push(route.provider.clone());
                    continue;
                }
            };
            let mut attempt = request.clone();
            // `asked_model` may be a configured model id (e.g. `nemotron`)
            // rather than the provider's model string. The primary path does
            // this through `desc.upstream_model` in `try_model`; do the same
            // here or the provider receives the bare alias and rejects it.
            attempt.model = self
                .registry
                .get(&asked_model)
                .map(|desc| desc.upstream_model.clone())
                .unwrap_or_else(|| asked_model.clone());
            match adapter.complete(&attempt).await {
                Ok(response) => return Ok(response),
                Err(error) => {
                    tracing::warn!(%error, provider = %route.provider, "an auxiliary route failed");
                    failed.push(route.provider.clone());
                }
            }
        }
        Err(PhoenixError::provider(
            "auxiliary",
            "no auxiliary route answered".to_string(),
        ))
    }

    fn provider_for(&self, model: &str) -> Option<Arc<dyn ChatProvider>> {
        if model.is_empty() {
            return None;
        }
        let provider_id = self.registry.providers_for(model)?;
        self.providers
            .get(&provider_id)
            .map(|entry| entry.adapter.clone())
    }
}

impl ModelRouter {
    pub fn build(
        config: &phoenix_config::Config,
        usage_sink: Option<Arc<dyn UsageSink>>,
        metrics: Option<Arc<Metrics>>,
    ) -> PResult<Self> {
        Self::build_with_capture(config, usage_sink, metrics, None)
    }

    pub fn build_with_capture(
        config: &phoenix_config::Config,
        usage_sink: Option<Arc<dyn UsageSink>>,
        metrics: Option<Arc<Metrics>>,
        capture: Option<(
            Arc<dyn crate::capture::CaptureSink>,
            phoenix_security::redact::Redactor,
        )>,
    ) -> PResult<Self> {
        let retained_capture = capture.clone();
        let resolved = config
            .resolve_providers()
            .map_err(|error| PhoenixError::Config(error))?;
        let mut providers = HashMap::new();
        let mut breakers = HashMap::new();
        for provider in resolved.iter().filter(|provider| provider.enabled) {
            let adapter_config = AdapterConfig::from_parts(
                provider.id.clone(),
                provider.kind,
                provider.wire_api,
                provider.base_url.clone(),
                provider.api_key.clone(),
                provider.timeout_ms,
                provider.max_retries,
                provider.headers.clone(),
            );
            let mut adapter = ProviderAdapter::new(adapter_config)?;
            if let Some((sink, redactor)) = capture.as_ref() {
                adapter = adapter.with_capture(sink.clone(), redactor.clone());
            }
            let id = provider.id.clone();
            providers.insert(
                id.clone(),
                ProviderEntry {
                    adapter: Arc::new(adapter),
                    retry: RetryPolicy::from_provider(provider),
                },
            );
            breakers.insert(id, CircuitBreaker::new(3, Duration::from_secs(30)));
        }
        let registry = Arc::new(ModelRegistry::build(&config.models, &resolved));
        let router = Self {
            providers: Arc::new(providers),
            registry,
            breakers: Arc::new(breakers),
            usage_sink,
            metrics,
            // Adapter: hold the single resolved id, never a second source.
            default_model: config.default_model_id().map(str::to_string),
            tier_selection: None,
            strict_capabilities: config.agent.strict_capabilities,
            scoped_budget: None,
            auxiliary: AuxiliaryRouter::new(AuxiliaryConfig {
                routes: config
                    .auxiliary
                    .routes
                    .iter()
                    .map(|route| AuxiliaryRoute {
                        provider: route.provider.clone(),
                        model: route.model.clone(),
                        base_url: route.base_url.clone(),
                    })
                    .collect(),
                free_only: config.auxiliary.free_only,
                fallback_model: config.auxiliary.fallback_model.clone(),
            }),
            capture: retained_capture,
        };
        router
            .verify_capabilities()
            .map_err(capability_registration_error)?;
        Ok(router)
    }

    pub fn with_runtime_config(&self, config: &phoenix_config::Config) -> PResult<Self> {
        self.with_runtime_config_and_pin(config, None)
    }

    pub fn with_runtime_config_pinned(
        &self,
        config: &phoenix_config::Config,
        provider_id: &str,
        hostname: &str,
        addresses: &[std::net::SocketAddr],
    ) -> PResult<Self> {
        self.with_runtime_config_and_pin(config, Some((provider_id, hostname, addresses)))
    }

    fn with_runtime_config_and_pin(
        &self,
        config: &phoenix_config::Config,
        pinned: Option<(&str, &str, &[std::net::SocketAddr])>,
    ) -> PResult<Self> {
        let resolved = config.resolve_providers().map_err(PhoenixError::Config)?;
        let mut providers = HashMap::new();
        let mut breakers = HashMap::new();
        for provider in resolved.iter().filter(|provider| provider.enabled) {
            let adapter_config = AdapterConfig::from_parts(
                provider.id.clone(),
                provider.kind,
                provider.wire_api,
                provider.base_url.clone(),
                provider.api_key.clone(),
                provider.timeout_ms,
                provider.max_retries,
                provider.headers.clone(),
            );
            let mut adapter = match pinned {
                Some((pinned_provider, hostname, addresses))
                    if pinned_provider == provider.id.as_str() =>
                {
                    ProviderAdapter::new_with_pinned_addresses(adapter_config, hostname, addresses)?
                }
                _ => ProviderAdapter::new(adapter_config)?,
            };
            if let Some((sink, base_redactor)) = self.capture.as_ref() {
                let mut redactor = base_redactor.clone();
                redactor.register_secret(provider.api_key.expose());
                for value in provider.headers.values() {
                    redactor.register_secret(value);
                }
                adapter = adapter.with_capture(sink.clone(), redactor);
            }
            let id = provider.id.clone();
            providers.insert(
                id.clone(),
                ProviderEntry {
                    adapter: Arc::new(adapter),
                    retry: RetryPolicy::from_provider(provider),
                },
            );
            breakers.insert(
                id.clone(),
                self.breakers
                    .get(&id)
                    .cloned()
                    .unwrap_or_else(|| CircuitBreaker::new(3, Duration::from_secs(30))),
            );
        }
        let router = Self {
            providers: Arc::new(providers),
            registry: Arc::new(ModelRegistry::build(&config.models, &resolved)),
            breakers: Arc::new(breakers),
            usage_sink: self.usage_sink.clone(),
            metrics: self.metrics.clone(),
            // Adapter: re-resolve from the incoming config, not from the raw field.
            default_model: config.default_model_id().map(str::to_string),
            tier_selection: self.tier_selection.clone(),
            strict_capabilities: config.agent.strict_capabilities,
            scoped_budget: self.scoped_budget.clone(),
            auxiliary: self.auxiliary.clone(),
            capture: self.capture.clone(),
        };
        router
            .verify_capabilities()
            .map_err(capability_registration_error)?;
        Ok(router)
    }

    /// Builds a router from adapters and a registry supplied by the caller.
    ///
    /// This constructor does not cross-check the two: an adapter paired with a
    /// registry that advertises something it refuses is caught only when the
    /// caller invokes [`ModelRouter::verify_capabilities`]. [`ModelRouter::build`]
    /// and [`ModelRouter::with_runtime_config`] derive both sides from one
    /// configuration and verify before returning.
    pub fn new(
        providers: Vec<Arc<dyn ChatProvider>>,
        registry: ModelRegistry,
        usage_sink: Option<Arc<dyn UsageSink>>,
        metrics: Option<Arc<Metrics>>,
    ) -> Self {
        let mut pmap = HashMap::new();
        let mut bmap = HashMap::new();
        for provider in providers {
            let id = provider.id().to_string();
            let retry = RetryPolicy {
                max_attempts: match provider.kind() {
                    ProviderKind::Ollama => 1,
                    _ => 3,
                },
                ..RetryPolicy::default()
            };
            bmap.insert(id.clone(), CircuitBreaker::new(3, Duration::from_secs(30)));
            pmap.insert(
                id,
                ProviderEntry {
                    adapter: provider,
                    retry,
                },
            );
        }
        Self {
            providers: Arc::new(pmap),
            registry: Arc::new(registry),
            breakers: Arc::new(bmap),
            usage_sink,
            metrics,
            default_model: None,
            tier_selection: None,
            strict_capabilities: false,
            scoped_budget: None,
            auxiliary: AuxiliaryRouter::new(AuxiliaryConfig::default()),
            capture: None,
        }
    }

    pub fn with_strict_capabilities(mut self, strict: bool) -> Self {
        self.strict_capabilities = strict;
        self
    }

    pub fn registry(&self) -> &ModelRegistry {
        &self.registry
    }

    /// Cross-checks every registered adapter against the capability claims of
    /// the registry it serves.
    ///
    /// [`ModelRouter::build`] and [`ModelRouter::with_runtime_config`] call this
    /// before returning, and model catalog activation calls it before publishing
    /// the registry. [`ModelRouter::new`] does not: it takes adapters and a
    /// registry from its caller, so a caller that pairs them out of band must
    /// call this itself.
    ///
    /// Only registered adapters are checked. A provider that is absent or
    /// disabled has no adapter and stays a request-time
    /// [`PhoenixError::Unavailable`], never a boot failure.
    pub fn verify_capabilities(&self) -> Result<(), CapabilityMismatch> {
        let mut provider_ids: Vec<&String> = self.providers.keys().collect();
        // Deterministic diagnostics: the first mismatch must not depend on
        // hash-map iteration order.
        provider_ids.sort();
        for provider_id in provider_ids {
            if let Some(entry) = self.providers.get(provider_id) {
                self.registry.verify_adapter(entry.adapter.as_ref())?;
            }
        }
        Ok(())
    }

    pub fn with_tier_selection(mut self, selection: crate::smart_routing::TierSelection) -> Self {
        self.tier_selection = Some(selection);
        self
    }

    pub fn resolve_model(
        &self,
        req: &ChatRequest,
    ) -> (String, Option<crate::smart_routing::ComplexityTier>) {
        if !req.model.is_empty() {
            return (req.model.clone(), None);
        }
        if let Some(selection) = &self.tier_selection {
            let shape = crate::smart_routing::shape_of(req);
            let score = crate::smart_routing::score(&shape);
            let tier = score.tier();
            if let Some(model) = selection.model_for_score(&score) {
                return (model.to_string(), Some(tier));
            }
        }
        (self.default_model.clone().unwrap_or_default(), None)
    }

    pub fn default_model(&self) -> Option<&str> {
        self.default_model.as_deref()
    }

    pub fn provider_count(&self) -> usize {
        self.providers.len()
    }

    pub fn strict_capabilities(&self) -> bool {
        self.strict_capabilities
    }

    pub async fn generate_images(
        &self,
        model_id: &str,
        request: &crate::images::ImageRequest,
    ) -> PResult<crate::images::ImageResponse> {
        let desc = self
            .registry
            .get(model_id)
            .ok_or_else(|| PhoenixError::Invalid(format!("unknown model id `{model_id}`")))?
            .clone();
        if desc.capabilities.image_output == phoenix_core::CapabilityState::Unsupported {
            return Err(PhoenixError::UnsupportedCapability {
                model: model_id.to_string(),
                capability: "image output".into(),
                detail: "the model declares image generation as unsupported".into(),
            });
        }
        let entry = self.providers.get(&desc.provider).ok_or_else(|| {
            PhoenixError::Unavailable(format!("provider `{}` is not configured", desc.provider))
        })?;
        let breaker = self.breakers.get(&desc.provider);
        if let Some(b) = breaker {
            if !b.allow() {
                return Err(PhoenixError::Unavailable(format!(
                    "provider `{}` circuit breaker is open",
                    desc.provider
                )));
            }
        }
        let mut upstream = request.clone();
        upstream.model = desc.upstream_model.clone();
        match entry.adapter.generate_images(&upstream).await {
            Ok(response) => {
                if let Some(b) = breaker {
                    b.record_success();
                }
                Ok(response)
            }
            Err(error) => {
                if let Some(b) = breaker {
                    b.record_failure();
                }
                Err(error)
            }
        }
    }

    pub async fn complete(&self, req: &ChatRequest) -> PResult<ChatResponse> {
        self.complete_with(req, None).await
    }

    pub async fn complete_traced(
        &self,
        req: &ChatRequest,
        run_id: Option<String>,
    ) -> PResult<(ChatResponse, RouterTrace)> {
        let model_id = self.resolve_requested_model(req)?;
        let mut trace = RouterTrace {
            requested_model: model_id.clone(),
            ..RouterTrace::default()
        };
        let primary = self
            .try_model(&model_id, req, run_id.clone(), true, false, &mut trace)
            .await;
        match primary {
            Ok(response) => {
                trace.served_model = Some(model_id.clone());
                Ok((response, trace))
            }
            Err(first_error) => {
                if self.scoped_budget.is_some()
                    && matches!(
                        first_error,
                        PhoenixError::BudgetExhausted(_) | PhoenixError::PermissionDenied(_)
                    )
                {
                    return Err(first_error);
                }
                let Some(desc) = self.registry.get(&model_id) else {
                    return Err(first_error);
                };
                if desc.fallback_mode != phoenix_core::FallbackMode::Configured {
                    return Err(first_error);
                }
                tracing::warn!(
                    requested = %model_id,
                    error = %first_error,
                    "primary model failed; trying only the configured fallbacks"
                );
                for fallback in &desc.fallbacks {
                    if fallback == &model_id {
                        continue;
                    }
                    match self
                        .try_model(fallback, req, run_id.clone(), true, true, &mut trace)
                        .await
                    {
                        Ok(response) => {
                            trace.fallback_used = true;
                            trace.served_model = Some(fallback.clone());
                            tracing::warn!(
                                requested = %model_id,
                                served = %fallback,
                                "a configured fallback model served the request"
                            );
                            return Ok((response, trace));
                        }
                        Err(error) => {
                            tracing::warn!(
                                requested = %model_id,
                                fallback = %fallback,
                                error = %error,
                                "configured fallback failed"
                            );
                        }
                    }
                }
                Err(first_error)
            }
        }
    }

    pub async fn complete_with(
        &self,
        req: &ChatRequest,
        run_id: Option<String>,
    ) -> PResult<ChatResponse> {
        self.complete_traced(req, run_id)
            .await
            .map(|(response, _)| response)
    }

    fn resolve_requested_model(&self, req: &ChatRequest) -> PResult<String> {
        let (model_id, _tier) = self.resolve_model(req);
        if model_id.is_empty() {
            return Err(PhoenixError::Invalid(
                "no model specified and no default configured".into(),
            ));
        }
        Ok(model_id)
    }

    async fn try_model(
        &self,
        model_id: &str,
        req: &ChatRequest,
        run_id: Option<String>,
        allow_retry: bool,
        fallback: bool,
        trace: &mut RouterTrace,
    ) -> PResult<ChatResponse> {
        let desc = self
            .registry
            .get(model_id)
            .ok_or_else(|| PhoenixError::Invalid(format!("unknown model id `{model_id}`")))?
            .clone();
        let entry = self.providers.get(&desc.provider).ok_or_else(|| {
            PhoenixError::Unavailable(format!("provider `{}` is not configured", desc.provider))
        })?;
        let report = capabilities::enforce(&desc, req, self.strict_capabilities)?;
        if report.estimated_input_tokens > 0 {
            tracing::debug!(
                model = %desc.id,
                estimated_input_tokens = report.estimated_input_tokens,
                "capability check passed"
            );
        }
        let breaker = self.breakers.get(&desc.provider);
        if let Some(b) = breaker {
            if !b.allow() {
                return Err(PhoenixError::Unavailable(format!(
                    "provider `{}` circuit breaker is open",
                    desc.provider
                )));
            }
        }
        let mut attempts_made = 0u32;
        loop {
            let (mut upstream, reservations) = self.reserve_scoped_request(&desc, req)?;
            upstream.model = desc.upstream_model.clone();
            attempts_made = attempts_made.saturating_add(1);
            match entry.adapter.complete(&upstream).await {
                Ok(mut response) => {
                    response.model = desc.display_name.clone();
                    // AL-05: a provider that omits usage stays unknown. Do not
                    // fabricate a measured `Usage::default()` for estimates,
                    // sink accounting or budget settlement.
                    if let Some(usage) = response.usage.as_mut() {
                        if let Some(est) = self.registry.estimate_cost(model_id, usage) {
                            usage.estimated_cost_usd = Some(est);
                        } else if scoped_budget::cost_is_free(&desc) {
                            usage.estimated_cost_usd = Some(0.0);
                        }
                    }
                    let usage_for_accounting = response.usage.unwrap_or_default();
                    self.record_usage(
                        &desc.provider,
                        &desc.upstream_model,
                        run_id.clone(),
                        response.usage.as_ref(),
                        true,
                        None,
                    )
                    .await?;
                    if self.scoped_budget.is_some()
                        && !scoped_budget::cost_is_free(&desc)
                        && response
                            .usage
                            .map_or(true, |u| u.input_tokens == 0 && u.output_tokens == 0)
                    {
                        return Err(PhoenixError::BudgetExhausted("priced provider omitted measured token usage; further capped execution is refused".into()));
                    }
                    for reservation in reservations {
                        reservation.settle(&usage_for_accounting)?;
                    }
                    if let Some(b) = breaker {
                        b.record_success();
                    }
                    if let Some(m) = &self.metrics {
                        m.incr(phoenix_observability::names::MODEL_REQUESTS, 1);
                    }
                    trace.attempts.push(RouterAttempt {
                        model_id: model_id.to_string(),
                        provider: desc.provider.clone(),
                        attempt: attempts_made,
                        ok: true,
                        error: None,
                        retry_after_ms: None,
                        fallback,
                    });
                    return Ok(response);
                }
                Err(error) => {
                    scoped_budget::release_failed_attempt(reservations, &error);
                    let retryable = error.is_retryable();
                    let can_retry =
                        allow_retry && retryable && entry.retry.allows_attempt(attempts_made);
                    let delay = can_retry
                        .then(|| entry.retry.delay_for(attempts_made, error.retry_after()));
                    trace.attempts.push(RouterAttempt {
                        model_id: model_id.to_string(),
                        provider: desc.provider.clone(),
                        attempt: attempts_made,
                        ok: false,
                        error: Some(error.public_message()),
                        retry_after_ms: delay.map(|delay| delay.as_millis() as u64),
                        fallback,
                    });
                    if let Some(b) = breaker {
                        if error.is_client_error() {
                            b.record_success();
                        } else if !retryable {
                            b.trip();
                        } else {
                            b.record_failure();
                        }
                    }
                    if let Some(m) = &self.metrics {
                        m.incr(phoenix_observability::names::MODEL_FAILURES, 1);
                    }
                    match delay {
                        Some(delay) => {
                            tracing::warn!(
                                provider = %desc.provider,
                                model = %model_id,
                                attempt = attempts_made,
                                delay_ms = delay.as_millis() as u64,
                                %error,
                                "retryable provider failure; retrying"
                            );
                            tokio::time::sleep(delay).await;
                        }
                        None => {
                            let kind = error.class().as_str().to_string();
                            if let Err(accounting) = self
                                .record_usage(
                                    &desc.provider,
                                    &desc.upstream_model,
                                    run_id,
                                    Some(&Usage::default()),
                                    false,
                                    Some(kind),
                                )
                                .await
                            {
                                // Preserve the original provider error; never
                                // mask it with the accounting failure.
                                tracing::error!(%accounting, "usage accounting failed on a failed provider call");
                            }
                            return Err(error);
                        }
                    }
                }
            }
        }
    }

    pub async fn stream(&self, req: ChatRequest) -> PResult<ChatStream> {
        self.stream_with(req, None).await
    }

    pub async fn stream_with(
        &self,
        req: ChatRequest,
        run_id: Option<String>,
    ) -> PResult<ChatStream> {
        let (model_id, _tier) = self.resolve_model(&req);
        if model_id.is_empty() {
            return Err(PhoenixError::Invalid(
                "no model specified and no default configured".into(),
            ));
        }
        self.stream_traced(req, run_id)
            .await
            .map(|(stream, _)| stream)
    }

    pub async fn stream_traced(
        &self,
        req: ChatRequest,
        run_id: Option<String>,
    ) -> PResult<(ChatStream, RouterTrace)> {
        let model_id = self.resolve_requested_model(&req)?;
        let mut trace = RouterTrace {
            requested_model: model_id.clone(),
            ..RouterTrace::default()
        };
        match self
            .open_stream(&model_id, req.clone(), run_id.clone(), false, &mut trace)
            .await
        {
            Ok(stream) => {
                trace.served_model = Some(model_id);
                Ok((stream, trace))
            }
            Err(first_error) => {
                if self.scoped_budget.is_some()
                    && matches!(
                        first_error,
                        PhoenixError::BudgetExhausted(_) | PhoenixError::PermissionDenied(_)
                    )
                {
                    return Err(first_error);
                }
                let Some(desc) = self.registry.get(&model_id) else {
                    return Err(first_error);
                };
                if desc.fallback_mode != phoenix_core::FallbackMode::Configured {
                    return Err(first_error);
                }
                for fallback in &desc.fallbacks {
                    if fallback == &model_id {
                        continue;
                    }
                    match self
                        .open_stream(fallback, req.clone(), run_id.clone(), true, &mut trace)
                        .await
                    {
                        Ok(stream) => {
                            trace.fallback_used = true;
                            trace.served_model = Some(fallback.clone());
                            tracing::warn!(
                                requested = %model_id,
                                served = %fallback,
                                "a configured fallback model opened the stream"
                            );
                            return Ok((stream, trace));
                        }
                        Err(error) => {
                            tracing::warn!(
                                requested = %model_id,
                                fallback = %fallback,
                                error = %error,
                                "configured fallback stream failed to open"
                            );
                        }
                    }
                }
                Err(first_error)
            }
        }
    }

    async fn open_stream(
        &self,
        model_id: &str,
        request: ChatRequest,
        run_id: Option<String>,
        fallback: bool,
        trace: &mut RouterTrace,
    ) -> PResult<ChatStream> {
        let desc = self
            .registry
            .get(model_id)
            .ok_or_else(|| PhoenixError::Invalid(format!("unknown model id `{model_id}`")))?
            .clone();
        let entry = self.providers.get(&desc.provider).ok_or_else(|| {
            PhoenixError::Unavailable(format!("provider `{}` is not configured", desc.provider))
        })?;
        capabilities::enforce(&desc, &request, self.strict_capabilities)?;
        if let Some(b) = self.breakers.get(&desc.provider) {
            if !b.allow() {
                return Err(PhoenixError::Unavailable(format!(
                    "provider `{}` circuit breaker is open",
                    desc.provider
                )));
            }
        }
        let mut attempts_made = 0u32;
        let (base, reservations) = loop {
            let (mut upstream, reservations) = self.reserve_scoped_request(&desc, &request)?;
            upstream.model = desc.upstream_model.clone();
            attempts_made = attempts_made.saturating_add(1);
            match entry.adapter.stream(upstream.clone()).await {
                Ok(stream) => {
                    if let Some(b) = self.breakers.get(&desc.provider) {
                        b.record_success();
                    }
                    trace.attempts.push(RouterAttempt {
                        model_id: model_id.to_string(),
                        provider: desc.provider.clone(),
                        attempt: attempts_made,
                        ok: true,
                        error: None,
                        retry_after_ms: None,
                        fallback,
                    });
                    break (stream, reservations);
                }
                Err(error) => {
                    scoped_budget::release_failed_attempt(reservations, &error);
                    let retryable = error.is_retryable();
                    let can_retry = retryable && entry.retry.allows_attempt(attempts_made);
                    let delay = can_retry
                        .then(|| entry.retry.delay_for(attempts_made, error.retry_after()));
                    trace.attempts.push(RouterAttempt {
                        model_id: model_id.to_string(),
                        provider: desc.provider.clone(),
                        attempt: attempts_made,
                        ok: false,
                        error: Some(error.public_message()),
                        retry_after_ms: delay.map(|delay| delay.as_millis() as u64),
                        fallback,
                    });
                    if let Some(b) = self.breakers.get(&desc.provider) {
                        if error.is_client_error() {
                            b.record_success();
                        } else if !retryable {
                            b.trip();
                        } else {
                            b.record_failure();
                        }
                    }
                    match delay {
                        Some(delay) => {
                            tracing::warn!(
                                provider = %desc.provider,
                                model = %model_id,
                                attempt = attempts_made,
                                %error,
                                "retryable stream-open failure; retrying"
                            );
                            tokio::time::sleep(delay).await;
                        }
                        None => return Err(error),
                    }
                }
            }
        };

        let sink = self.usage_sink.clone();
        let provider = desc.provider.clone();
        let upstream_model = desc.upstream_model.clone();
        let self_metrics = self.metrics.clone();
        let rid = run_id;
        let registry = self.registry.clone();
        let requested_model = model_id.to_string();
        let free = scoped_budget::cost_is_free(&desc);
        let s = stream! {
            let mut b = base;
            let mut accounting = StreamAccounting::new(
                reservations,
                sink,
                provider,
                upstream_model,
                rid,
                self_metrics,
            );
            while let Some(mut item) = b.next().await {
                if let Ok(ref mut c) = item {
                    if let Some(mut usage) = c.usage {
                        if usage.estimated_cost_usd.is_none() {
                            usage.estimated_cost_usd = registry.estimate_cost(&requested_model, &usage).or(free.then_some(0.0));
                        }
                        c.usage = Some(usage);
                        accounting.observe(usage);
                    }
                }
                if let Err(error) = &item {
                    accounting.fail(error.class().as_str().to_string()).await;
                    yield item;
                    return;
                }
                yield item;
            }
            if let Some(error) = accounting.finish().await {
                yield Err(error);
            }
        };
        Ok(Box::pin(s))
    }

    async fn record_usage(
        &self,
        provider: &str,
        model: &str,
        run_id: Option<String>,
        usage: Option<&Usage>,
        ok: bool,
        error_kind: Option<String>,
    ) -> phoenix_core::Result<()> {
        // AL-05: no reported usage means there is no measured observation to
        // persist. Emitting `Usage::default()` would claim zero tokens/cost.
        let Some(usage) = usage else {
            return Ok(());
        };
        if let Some(sink) = self.usage_sink.as_ref() {
            let rec = UsageRecord {
                provider: provider.to_string(),
                model: model.to_string(),
                run_id,
                latency_ms: 0,
                ok,
                error_kind,
                usage: *usage,
            };
            sink.record(rec).await?;
        }
        Ok(())
    }

    pub async fn list_models(&self) -> Vec<UpstreamModel> {
        let mut out = Vec::new();
        for entry in self.providers.values() {
            if let Ok(mut models) = entry.adapter.list_models().await {
                out.append(&mut models);
            }
        }
        out
    }

    pub async fn discover_provider_models(&self) -> Vec<ProviderModelDiscovery> {
        let results =
            futures_util::future::join_all(self.providers.iter().map(|(provider, entry)| {
                discover_provider_catalog(provider.clone(), Arc::clone(&entry.adapter))
            }))
            .await;
        let mut results = results;
        results.sort_by(|left, right| left.provider.cmp(&right.provider));
        results
    }

    pub async fn discover_provider_models_for(
        &self,
        provider: &str,
    ) -> Option<ProviderModelDiscovery> {
        let entry = self.providers.get(provider)?;
        Some(discover_provider_catalog(provider.to_owned(), Arc::clone(&entry.adapter)).await)
    }

    pub async fn embeddings(&self, model_id: &str, texts: &[String]) -> PResult<Vec<Vec<f32>>> {
        if self.scoped_budget.is_some() {
            return Err(PhoenixError::PermissionDenied(
                "embeddings require their own accounted host capability, not a scoped chat budget"
                    .into(),
            ));
        }
        let desc = self
            .registry
            .get(model_id)
            .ok_or_else(|| PhoenixError::Invalid(format!("unknown model id `{model_id}`")))?;
        if desc.capabilities.embeddings == phoenix_core::CapabilityState::Unsupported {
            return Err(PhoenixError::UnsupportedCapability {
                model: model_id.to_string(),
                capability: "embeddings".into(),
                detail: "the model declares embeddings as unsupported".into(),
            });
        }
        let entry = self.providers.get(&desc.provider).ok_or_else(|| {
            PhoenixError::Unavailable(format!("provider `{}` is not configured", desc.provider))
        })?;
        entry.adapter.embeddings(&desc.upstream_model, texts).await
    }

    pub fn supports_tools(&self, model_id: &str) -> bool {
        self.registry.supports_tools(model_id)
    }

    pub fn classify(error: &PhoenixError) -> ErrorClass {
        error.class()
    }
}

/// Budget and usage accounting for one streamed model response.
///
/// Reservations settle when the stream ends normally or fails mid-stream. A
/// consumer can also drop the stream (cancel or disconnect); the guard then
/// settles from the last observed usage instead of leaving every reservation
/// to book its whole upper bound as indeterminate, and records the dropped
/// observation on a best-effort basis.
struct StreamAccounting {
    reservations: Vec<phoenix_core::CostReservation>,
    last_usage: Option<Usage>,
    sink: Option<Arc<dyn UsageSink>>,
    provider: String,
    upstream_model: String,
    run_id: Option<String>,
    metrics: Option<Arc<Metrics>>,
    finished: bool,
}

impl StreamAccounting {
    fn new(
        reservations: Vec<phoenix_core::CostReservation>,
        sink: Option<Arc<dyn UsageSink>>,
        provider: String,
        upstream_model: String,
        run_id: Option<String>,
        metrics: Option<Arc<Metrics>>,
    ) -> Self {
        Self {
            reservations,
            last_usage: None,
            sink,
            provider,
            upstream_model,
            run_id,
            metrics,
            finished: false,
        }
    }

    fn observe(&mut self, usage: Usage) {
        self.last_usage = Some(usage);
    }

    fn usage_record(&self, usage: Usage, ok: bool, error_kind: Option<String>) -> UsageRecord {
        UsageRecord {
            provider: self.provider.clone(),
            model: self.upstream_model.clone(),
            run_id: self.run_id.clone(),
            latency_ms: 0,
            ok,
            error_kind,
            usage,
        }
    }

    /// Settle after the provider stream ended normally. Returns an accounting
    /// failure for the caller to yield after the content.
    async fn finish(&mut self) -> Option<PhoenixError> {
        self.finished = true;
        let usage = self.last_usage.take()?;
        let mut failure = None;
        for reservation in self.reservations.drain(..) {
            if let Err(error) = reservation.settle(&usage) {
                failure = failure.or(Some(error));
            }
        }
        if let Some(sink) = self.sink.take() {
            if let Err(error) = sink.record(self.usage_record(usage, true, None)).await {
                failure = failure.or(Some(error));
            }
        }
        if let Some(metrics) = self.metrics.take() {
            metrics.incr(phoenix_observability::names::MODEL_REQUESTS, 1);
        }
        failure
    }

    /// Settle after the provider stream yielded an error item.
    async fn fail(&mut self, error_kind: String) {
        self.finished = true;
        if let Some(metrics) = self.metrics.take() {
            metrics.incr(phoenix_observability::names::MODEL_FAILURES, 1);
        }
        let Some(usage) = self.last_usage.take() else {
            return;
        };
        for reservation in self.reservations.drain(..) {
            if let Err(error) = reservation.settle(&usage) {
                tracing::warn!(%error, "a failed stream's reservation could not be settled");
            }
        }
        if let Some(sink) = self.sink.take() {
            if let Err(error) = sink
                .record(self.usage_record(usage, false, Some(error_kind)))
                .await
            {
                tracing::error!(%error, "a failed stream's usage could not be recorded");
            }
        }
    }
}

impl Drop for StreamAccounting {
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        self.finished = true;
        if let Some(metrics) = self.metrics.take() {
            metrics.incr(phoenix_observability::names::MODEL_FAILURES, 1);
        }
        let Some(usage) = self.last_usage.take() else {
            return;
        };
        for reservation in self.reservations.drain(..) {
            if let Err(error) = reservation.settle(&usage) {
                tracing::warn!(%error, "a dropped stream's reservation could not be settled");
            }
        }
        let Some(sink) = self.sink.take() else {
            return;
        };
        let record = self.usage_record(usage, false, Some("stream_dropped".to_string()));
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            tracing::warn!(
                "a dropped stream's usage could not be recorded: no async runtime is active"
            );
            return;
        };
        drop(handle.spawn(async move {
            if let Err(error) = sink.record(record).await {
                tracing::warn!(%error, "a dropped stream's usage could not be recorded");
            }
        }));
    }
}

async fn discover_provider_catalog(
    provider: String,
    adapter: Arc<dyn ChatProvider>,
) -> ProviderModelDiscovery {
    match adapter.list_models().await {
        Ok(models) => ProviderModelDiscovery {
            provider,
            ok: true,
            models,
            error: None,
        },
        Err(error) => {
            let (message, _) = phoenix_core::redact(&error.to_string());
            ProviderModelDiscovery {
                provider,
                ok: false,
                models: Vec::new(),
                error: Some(message),
            }
        }
    }
}

#[async_trait]
pub trait RouterProvider: ChatProvider + 'static {}
#[async_trait]
impl<T: ChatProvider + 'static> RouterProvider for T {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::ModelRegistry;
    use async_trait::async_trait;
    use phoenix_config::{ModelConfig, ProviderConfig};
    use phoenix_core::{Capabilities, CapabilityState, FinishReason, Message, ProviderKind};
    use std::sync::atomic::{AtomicU32, Ordering};

    use crate::types::ChatChunk;

    struct EchoProvider {
        id: String,
        should_fail: std::sync::atomic::AtomicBool,
        failures_left: AtomicU32,
        complete_calls: AtomicU32,
    }

    impl EchoProvider {
        fn new(id: &str) -> Self {
            Self {
                id: id.into(),
                should_fail: std::sync::atomic::AtomicBool::new(false),
                failures_left: AtomicU32::new(0),
                complete_calls: AtomicU32::new(0),
            }
        }

        fn failing_until(&self, failures: u32) {
            self.failures_left.store(failures, Ordering::SeqCst);
        }
    }

    #[async_trait]
    impl ChatProvider for EchoProvider {
        fn id(&self) -> &str {
            &self.id
        }
        fn kind(&self) -> ProviderKind {
            ProviderKind::OpenAiCompatible
        }
        async fn complete(&self, req: &ChatRequest) -> PResult<ChatResponse> {
            self.complete_calls.fetch_add(1, Ordering::SeqCst);
            if self.should_fail.load(std::sync::atomic::Ordering::SeqCst) {
                return Err(PhoenixError::provider("echo", "forced failure"));
            }
            let remaining = self.failures_left.load(Ordering::SeqCst);
            if remaining > 0 {
                self.failures_left.store(remaining - 1, Ordering::SeqCst);
                return Err(PhoenixError::Provider {
                    provider: "echo".into(),
                    message: "temporary".into(),
                    status: Some(503),
                    retryable: true,
                });
            }
            Ok(ChatResponse {
                content: format!("echo:{}", req.model),
                tool_calls: Vec::new(),
                reasoning_content: None,
                finish_reason: FinishReason::Stop,
                usage: Some(Usage::default()),
                model: req.model.clone(),
                latency_ms: 0,
                raw_finish: None,
            })
        }
        async fn stream(&self, _req: ChatRequest) -> PResult<ChatStream> {
            Err(PhoenixError::provider(self.id(), "no streaming in test"))
        }
        async fn list_models(&self) -> PResult<Vec<UpstreamModel>> {
            Ok(vec![])
        }
        async fn embeddings(&self, _model: &str, _texts: &[String]) -> PResult<Vec<Vec<f32>>> {
            Ok(vec![])
        }
    }

    fn test_config() -> phoenix_config::Config {
        let mut cfg = phoenix_config::Config::default();
        cfg.providers.push(ProviderConfig {
            id: "echo".into(),
            kind: ProviderKind::OpenAiCompatible,
            ..Default::default()
        });
        cfg.models.push(ModelConfig {
            id: "m1".into(),
            provider: "echo".into(),
            model: "upstream-m1".into(),
            capabilities: Some(Capabilities {
                tool_calling: CapabilityState::Supported,
                structured_output: CapabilityState::Supported,
                ..Default::default()
            }),
            ..Default::default()
        });
        cfg.default_model = Some("m1".into());
        cfg
    }

    #[tokio::test]
    async fn router_resolves_and_calls_provider() {
        let cfg = test_config();
        let reg = ModelRegistry::build(&cfg.models, &cfg.providers);
        let provider = Arc::new(EchoProvider::new("echo"));
        let router = ModelRouter::new(vec![provider], reg, None, None);
        let req = ChatRequest::new("m1", vec![]);
        let resp = router.complete(&req).await.unwrap();
        assert_eq!(resp.content, "echo:upstream-m1");
    }

    #[tokio::test]
    async fn router_records_failure_on_error() {
        let cfg = test_config();
        let reg = ModelRegistry::build(&cfg.models, &cfg.providers);
        let provider = Arc::new(EchoProvider::new("echo"));
        provider
            .should_fail
            .store(true, std::sync::atomic::Ordering::SeqCst);
        let router = ModelRouter::new(vec![provider], reg, None, None);
        let req = ChatRequest::new("m1", vec![]);
        assert!(router.complete(&req).await.is_err());
    }

    #[tokio::test]
    async fn retries_transient_failures_and_reports_the_trace() {
        let cfg = test_config();
        let reg = ModelRegistry::build(&cfg.models, &cfg.providers);
        let provider = Arc::new(EchoProvider::new("echo"));
        provider.failing_until(2);
        let router = ModelRouter::new(vec![provider.clone()], reg, None, None);
        let req = ChatRequest::new("m1", vec![]);
        let (response, trace) = router.complete_traced(&req, None).await.unwrap();
        assert_eq!(response.content, "echo:upstream-m1");
        assert_eq!(provider.complete_calls.load(Ordering::SeqCst), 3);
        assert_eq!(trace.attempts_for("m1"), 3);
        assert_eq!(
            trace.attempts.iter().filter(|attempt| !attempt.ok).count(),
            2
        );
        assert!(trace
            .attempts
            .iter()
            .any(|attempt| attempt.retry_after_ms.is_some()));
    }

    #[tokio::test]
    async fn fallback_runs_only_when_explicitly_configured() {
        let mut cfg = test_config();
        cfg.providers.push(ProviderConfig {
            id: "backup".into(),
            kind: ProviderKind::OpenAiCompatible,
            ..Default::default()
        });
        cfg.models.push(ModelConfig {
            id: "m2".into(),
            provider: "backup".into(),
            model: "upstream-m2".into(),
            capabilities: Some(Capabilities::default()),
            ..Default::default()
        });
        cfg.models[0].fallbacks = vec!["m2".into()];
        let reg = ModelRegistry::build(&cfg.models, &cfg.providers);
        let primary = Arc::new(EchoProvider::new("echo"));
        primary.should_fail.store(true, Ordering::SeqCst);
        let backup = Arc::new(EchoProvider::new("backup"));
        let router = ModelRouter::new(vec![primary, backup], reg, None, None);
        let req = ChatRequest::new("m1", vec![]);
        let (response, trace) = router.complete_traced(&req, None).await.unwrap();
        assert_eq!(response.content, "echo:upstream-m2");
        assert!(trace.fallback_used);
        assert_eq!(trace.served_model.as_deref(), Some("m2"));
    }

    #[tokio::test]
    async fn fallback_is_refused_when_explicitly_disabled() {
        let mut cfg = test_config();
        cfg.providers.push(ProviderConfig {
            id: "backup".into(),
            kind: ProviderKind::OpenAiCompatible,
            ..Default::default()
        });
        cfg.models.push(ModelConfig {
            id: "m2".into(),
            provider: "backup".into(),
            model: "upstream-m2".into(),
            ..Default::default()
        });
        cfg.models[0].fallbacks = vec!["m2".into()];
        cfg.models[0].fallback_mode = Some(phoenix_core::FallbackMode::Disabled);
        let reg = ModelRegistry::build(&cfg.models, &cfg.providers);
        let primary = Arc::new(EchoProvider::new("echo"));
        primary.should_fail.store(true, Ordering::SeqCst);
        let backup = Arc::new(EchoProvider::new("backup"));
        let router = ModelRouter::new(vec![primary, backup.clone()], reg, None, None);
        let req = ChatRequest::new("m1", vec![]);
        assert!(router.complete(&req).await.is_err());
        assert_eq!(backup.complete_calls.load(Ordering::SeqCst), 0);
    }

    struct StreamProvider {
        id: String,
        stream_calls: AtomicU32,
        fail_stream: std::sync::atomic::AtomicBool,
    }

    impl StreamProvider {
        fn new(id: &str) -> Self {
            Self {
                id: id.into(),
                stream_calls: AtomicU32::new(0),
                fail_stream: std::sync::atomic::AtomicBool::new(false),
            }
        }
    }

    #[async_trait]
    impl ChatProvider for StreamProvider {
        fn id(&self) -> &str {
            &self.id
        }
        fn kind(&self) -> ProviderKind {
            ProviderKind::OpenAiCompatible
        }
        async fn complete(&self, _req: &ChatRequest) -> PResult<ChatResponse> {
            Err(PhoenixError::Internal(
                "the stream path must not be used".into(),
            ))
        }
        async fn stream(&self, _req: ChatRequest) -> PResult<ChatStream> {
            self.stream_calls.fetch_add(1, Ordering::SeqCst);
            if self.fail_stream.load(Ordering::SeqCst) {
                return Err(PhoenixError::provider(
                    &self.id,
                    "the stream could not be opened",
                ));
            }
            Ok(Box::pin(futures_util::stream::iter(vec![Ok(ChatChunk {
                delta_text: format!("streamed by {}", self.id),
                ..Default::default()
            })])))
        }
        async fn list_models(&self) -> PResult<Vec<UpstreamModel>> {
            Ok(vec![])
        }
        async fn embeddings(&self, _model: &str, _texts: &[String]) -> PResult<Vec<Vec<f32>>> {
            Ok(vec![])
        }
    }

    #[tokio::test]
    async fn a_configured_fallback_serves_a_stream_when_the_primary_cannot_open_it() {
        let mut cfg = test_config();
        cfg.providers.push(ProviderConfig {
            id: "backup".into(),
            kind: ProviderKind::OpenAiCompatible,
            ..Default::default()
        });
        cfg.models.push(ModelConfig {
            id: "m2".into(),
            provider: "backup".into(),
            model: "upstream-m2".into(),
            ..Default::default()
        });
        cfg.models[0].fallbacks = vec!["m2".into()];
        let reg = ModelRegistry::build(&cfg.models, &cfg.providers);
        let primary = Arc::new(StreamProvider::new("echo"));
        primary.fail_stream.store(true, Ordering::SeqCst);
        let backup = Arc::new(StreamProvider::new("backup"));
        let router = ModelRouter::new(vec![primary.clone(), backup.clone()], reg, None, None);

        let (mut stream, trace) = router
            .stream_traced(ChatRequest::new("m1", vec![]), None)
            .await
            .expect("the configured fallback opens the stream");
        assert!(trace.fallback_used);
        assert_eq!(trace.served_model.as_deref(), Some("m2"));
        assert_eq!(primary.stream_calls.load(Ordering::SeqCst), 1);
        assert_eq!(backup.stream_calls.load(Ordering::SeqCst), 1);
        let mut text = String::new();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.expect("the fallback stream must not fail");
            text.push_str(&chunk.delta_text);
        }
        assert_eq!(text, "streamed by backup");
    }

    #[tokio::test]
    async fn strict_mode_refuses_an_unverified_capability_before_dispatch() {
        let mut cfg = test_config();
        cfg.models[0].capabilities = Some(Capabilities::default());
        let reg = ModelRegistry::build(&cfg.models, &cfg.providers);
        let provider = Arc::new(EchoProvider::new("echo"));
        let router = ModelRouter::new(vec![provider.clone()], reg, None, None)
            .with_strict_capabilities(true);
        let request = ChatRequest::new("m1", vec![Message::user("hello")]).with_tools(vec![
            phoenix_core::ToolSpec::new(
                "read",
                "read",
                serde_json::json!({"type": "object"}),
                phoenix_core::RiskLevel::ReadOnly,
            ),
        ]);
        let error = router.complete(&request).await.unwrap_err();
        assert!(matches!(error, PhoenixError::UnsupportedCapability { .. }));
        assert_eq!(provider.complete_calls.load(Ordering::SeqCst), 0);

        let reg = ModelRegistry::build(&cfg.models, &cfg.providers);
        let provider = Arc::new(EchoProvider::new("echo"));
        let permissive = ModelRouter::new(vec![provider.clone()], reg, None, None);
        assert!(permissive.complete(&request).await.is_ok());
        assert_eq!(provider.complete_calls.load(Ordering::SeqCst), 1);
    }

    struct RecordingSink(std::sync::Mutex<Vec<UsageRecord>>);

    #[async_trait]
    impl UsageSink for RecordingSink {
        async fn record(&self, rec: UsageRecord) -> phoenix_core::Result<()> {
            self.0.lock().unwrap().push(rec);
            Ok(())
        }
    }

    #[tokio::test]
    async fn a_successful_request_is_recorded_by_the_usage_sink_before_it_returns() {
        let cfg = test_config();
        let reg = ModelRegistry::build(&cfg.models, &cfg.providers);
        let provider = Arc::new(EchoProvider::new("echo"));
        let sink = Arc::new(RecordingSink(std::sync::Mutex::new(Vec::new())));
        let router = ModelRouter::new(vec![provider], reg, Some(sink.clone()), None);
        let request = ChatRequest::new("m1", vec![Message::user("hello")]);
        router.complete(&request).await.unwrap();
        let records = sink.0.lock().unwrap();
        assert_eq!(records.len(), 1);
        assert!(records[0].ok);
        assert_eq!(records[0].provider, "echo");
        assert_eq!(records[0].model, "upstream-m1");
    }

    #[tokio::test]
    async fn an_explicitly_unsupported_capability_is_refused_before_dispatch() {
        let mut cfg = test_config();
        cfg.models[0].capabilities = Some(Capabilities {
            tool_calling: CapabilityState::Unsupported,
            ..Default::default()
        });
        let reg = ModelRegistry::build(&cfg.models, &cfg.providers);
        let provider = Arc::new(EchoProvider::new("echo"));
        let router = ModelRouter::new(vec![provider.clone()], reg, None, None);
        let request = ChatRequest::new("m1", vec![Message::user("hello")]).with_tools(vec![
            phoenix_core::ToolSpec::new(
                "read",
                "read",
                serde_json::json!({"type": "object"}),
                phoenix_core::RiskLevel::ReadOnly,
            ),
        ]);
        let error = router.complete(&request).await.unwrap_err();
        assert!(matches!(error, PhoenixError::UnsupportedCapability { .. }));
        assert_eq!(provider.complete_calls.load(Ordering::SeqCst), 0);
        assert_eq!(ModelRouter::classify(&error), ErrorClass::Validation);
    }

    #[tokio::test]
    async fn a_streaming_request_is_refused_before_dispatch_when_streaming_is_unsupported() {
        let mut cfg = test_config();
        cfg.models[0].capabilities = Some(Capabilities {
            streaming: CapabilityState::Unsupported,
            ..Capabilities::default()
        });
        let reg = ModelRegistry::build(&cfg.models, &cfg.providers);
        let provider = Arc::new(EchoProvider::new("echo"));
        let router = ModelRouter::new(vec![provider], reg, None, None);
        let request = ChatRequest::new("m1", vec![Message::user("hello")]).streaming();
        let result = router.stream(request).await;
        assert!(
            matches!(&result, Err(PhoenixError::UnsupportedCapability { .. })),
            "the capability gate must refuse before the adapter is called: {:?}",
            result.as_ref().err()
        );
    }

    #[test]
    fn runtime_configuration_is_request_scoped_and_keeps_the_original_registry_unchanged() {
        let base = test_config();
        let router = ModelRouter::build(&base, None, None).unwrap();
        let mut request_config = base;
        request_config.models.push(ModelConfig {
            id: "echo:owner-model".into(),
            provider: "echo".into(),
            model: "owner-upstream-model".into(),
            ..Default::default()
        });

        let request_router = router.with_runtime_config(&request_config).unwrap();

        assert!(router.registry().get("echo:owner-model").is_none());
        assert!(request_router.registry().get("echo:owner-model").is_some());
        assert!(request_router.registry().get("m1").is_some());
    }

    fn native_adapter(id: &str, kind: ProviderKind) -> ProviderAdapter {
        ProviderAdapter::new(AdapterConfig::from_parts(
            id,
            kind,
            phoenix_config::WireApi::ChatCompletions,
            "http://127.0.0.1:9",
            phoenix_security::Secret::new(""),
            1_000,
            0,
            HashMap::new(),
        ))
        .expect("the native adapter builds without a network")
    }

    #[test]
    fn a_registration_that_contradicts_the_registry_is_refused() {
        let mut cfg = test_config();
        // The registry advertises streaming from the OpenAI-compatible
        // transport configured above, but the adapter paired below is native
        // Gemini, which has no streaming path.
        cfg.models[0].capabilities = Some(Capabilities {
            streaming: CapabilityState::Supported,
            tool_calling: CapabilityState::Supported,
            structured_output: CapabilityState::Supported,
            ..Capabilities::default()
        });
        let registry = ModelRegistry::build(&cfg.models, &cfg.providers);
        let adapter = native_adapter("echo", ProviderKind::Gemini);
        let router = ModelRouter::new(vec![Arc::new(adapter)], registry, None, None);

        let mismatch = router
            .verify_capabilities()
            .expect_err("a contradictory registration is refused");
        assert_eq!(mismatch.model_id, "m1");
        assert_eq!(mismatch.provider_id, "echo");
        assert_eq!(mismatch.capability, "streaming");

        let error = capability_registration_error(mismatch);
        assert!(matches!(error, PhoenixError::UnsupportedCapability { .. }));
        assert!(error.to_string().contains("streaming"), "{error}");
        assert!(error.to_string().contains("echo"), "{error}");
    }

    #[test]
    fn a_registration_that_matches_the_registry_verifies() {
        let cfg = test_config();
        let registry = ModelRegistry::build(&cfg.models, &cfg.providers);
        let router = ModelRouter::new(
            vec![Arc::new(EchoProvider::new("echo"))],
            registry,
            None,
            None,
        );
        router
            .verify_capabilities()
            .expect("the registry only advertises what the adapter backs");
    }

    #[tokio::test]
    async fn a_model_without_a_registered_provider_fails_typed_at_request_time() {
        let cfg = test_config();
        let registry = ModelRegistry::build(&cfg.models, &cfg.providers);
        let router = ModelRouter::new(Vec::new(), registry, None, None);
        router
            .verify_capabilities()
            .expect("there is no adapter to contradict the registry");
        let error = router
            .complete(&ChatRequest::new("m1", vec![]))
            .await
            .expect_err("an unconfigured provider cannot serve");
        assert!(matches!(error, PhoenixError::Unavailable(_)), "{error}");
    }
}
