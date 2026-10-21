//! Model router: resolves model ids to providers, applies circuit breakers, retries with
//! backoff, and falls back to configured alternates. All accounting flows through an optional
//! [`UsageSink`] so the runtime stays the single owner of persistence and metrics.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use async_stream::stream;
use async_trait::async_trait;
use futures_util::StreamExt;
use phoenix_core::{PhoenixError, ProviderKind, Result as PResult, Usage};
use phoenix_observability::Metrics;

use crate::adapters::ProviderAdapter;
use crate::auxiliary::{AuxiliaryConfig, AuxiliaryRoute, AuxiliaryRouter};
use crate::circuit::CircuitBreaker;
use crate::provider::{ChatProvider, UsageRecord, UsageSink};
use crate::registry::{adapter_configs, ModelRegistry};
use crate::types::{ChatRequest, ChatResponse, ChatStream, UpstreamModel};

struct ProviderEntry {
    adapter: Arc<dyn ChatProvider>,
    max_retries: u32,
}

/// Routes normalized requests to the correct provider with resilience and fallback.
#[derive(Clone)]
pub struct ModelRouter {
    providers: Arc<HashMap<String, ProviderEntry>>,
    registry: Arc<ModelRegistry>,
    breakers: Arc<HashMap<String, CircuitBreaker>>,
    usage_sink: Option<Arc<dyn UsageSink>>,
    metrics: Option<Arc<Metrics>>,
    default_model: Option<String>,
    /// Which model each complexity tier uses.
    ///
    /// Optional: without it the router uses the default model for everything, which is
    /// the behaviour Phoenix has always had.
    tier_selection: Option<crate::smart_routing::TierSelection>,
    /// The chain an auxiliary request walks.
    auxiliary: AuxiliaryRouter,
}

impl ModelRouter {
    /// The auxiliary router.
    pub fn auxiliary(&self) -> &AuxiliaryRouter {
        &self.auxiliary
    }

    /// Ask an auxiliary model, walking the chain in order.
    ///
    /// A side task — compaction, the approval reviewer, the goal judge — is not the
    /// conversation. It gets its own route, so a cheap model can answer it, and a route
    /// that fails does not fail the turn: the chain simply moves on. The main model is
    /// the last resort, so a side task is answered even when nothing cheaper works.
    pub async fn complete_auxiliary(
        &self,
        request: &crate::types::ChatRequest,
        primary_model: Option<&str>,
    ) -> PResult<crate::types::ChatResponse> {
        let mut failed: Vec<String> = Vec::new();
        for route in self.auxiliary.chain_without(primary_model, &failed) {
            // The model this hop asks. A named provider route names its own model; the
            // `main` pseudo-route asks for the model the caller wanted.
            let asked_model = if route.model.is_empty() {
                request.model.clone()
            } else {
                route.model.clone()
            };
            let adapter = match self.providers.get(&route.provider) {
                Some(entry) => entry.adapter.clone(),
                None if route.provider == "main" || route.provider == "fallback" => {
                    // The pseudo-provider means "the provider that serves this model".
                    match self.provider_for(&asked_model) {
                        Some(adapter) => adapter,
                        None => {
                            failed.push(route.provider.clone());
                            continue;
                        }
                    }
                }
                None => {
                    // A route whose provider is not configured is skipped, not failed: the
                    // operator's route may name a provider they have not set up yet.
                    failed.push(route.provider.clone());
                    continue;
                }
            };
            let mut attempt = request.clone();
            attempt.model = asked_model;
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

    /// The provider that serves a model.
    ///
    /// The model is looked up in the registry, so the provider that answers a model is the
    /// one the operator configured for it.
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
    /// Construct from configuration. `usage_sink`/`metrics` may be supplied by the runtime.
    pub fn build(
        config: &phoenix_config::Config,
        usage_sink: Option<Arc<dyn UsageSink>>,
        metrics: Option<Arc<Metrics>>,
    ) -> PResult<Self> {
        Self::build_with_capture(config, usage_sink, metrics, None)
    }

    /// Build a router that also records the provider traffic.
    ///
    /// The capture sink is optional and the redactor is built from the configured
    /// credentials, so a capture never holds a credential even when the provider put one in
    /// a header, a URL or a body.
    pub fn build_with_capture(
        config: &phoenix_config::Config,
        usage_sink: Option<Arc<dyn UsageSink>>,
        metrics: Option<Arc<Metrics>>,
        capture: Option<(
            Arc<dyn crate::capture::CaptureSink>,
            phoenix_security::redact::Redactor,
        )>,
    ) -> PResult<Self> {
        // The provider profiles are resolved first: a provider that names a profile takes
        // its base URL and wire protocol from it.
        let resolved = config
            .resolve_providers()
            .map_err(|error| PhoenixError::Config(error))?;
        let mut providers = HashMap::new();
        let mut breakers = HashMap::new();
        for cfg in adapter_configs(&resolved) {
            let mut adapter = ProviderAdapter::new(cfg.clone())?;
            if let Some((sink, redactor)) = capture.as_ref() {
                adapter = adapter.with_capture(sink.clone(), redactor.clone());
            }
            let adapter = Arc::new(adapter);
            let id = cfg.id.clone();
            providers.insert(
                id.clone(),
                ProviderEntry {
                    adapter,
                    max_retries: cfg.max_retries,
                },
            );
            breakers.insert(id, CircuitBreaker::new(3, Duration::from_secs(30)));
        }
        let registry = Arc::new(ModelRegistry::build(&config.models, &resolved));
        Ok(Self {
            providers: Arc::new(providers),
            registry,
            breakers: Arc::new(breakers),
            usage_sink,
            metrics,
            default_model: config.default_model.clone(),
            tier_selection: None,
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
        })
    }

    /// Construct directly from components (used by tests and the runtime builder).
    pub fn new(
        providers: Vec<Arc<dyn ChatProvider>>,
        registry: ModelRegistry,
        usage_sink: Option<Arc<dyn UsageSink>>,
        metrics: Option<Arc<Metrics>>,
    ) -> Self {
        let mut pmap = HashMap::new();
        let mut bmap = HashMap::new();
        for p in providers {
            let id = p.id().to_string();
            let max_retries = match p.kind() {
                ProviderKind::Ollama => 0,
                _ => 2,
            };
            bmap.insert(id.clone(), CircuitBreaker::new(3, Duration::from_secs(30)));
            pmap.insert(
                id,
                ProviderEntry {
                    adapter: p,
                    max_retries,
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
            auxiliary: AuxiliaryRouter::new(AuxiliaryConfig::default()),
        }
    }

    pub fn registry(&self) -> &ModelRegistry {
        &self.registry
    }

    /// Use a tier selection when a request names no model.
    ///
    /// The tier is chosen by how hard the request is, so a simple request goes to a
    /// cheap model and a reasoning request goes to the strongest one. A request that
    /// names its model is never overridden: an explicit choice is an explicit choice.
    pub fn with_tier_selection(mut self, selection: crate::smart_routing::TierSelection) -> Self {
        self.tier_selection = Some(selection);
        self
    }

    /// The model a request would use, and why.
    ///
    /// The reason is returned so the choice can be explained. A routing decision that
    /// cannot be explained is a routing decision nobody can debug when the bill
    /// arrives.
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

    /// Generate images with the provider that serves `model_id`.
    ///
    /// The request goes through the same registry and circuit breaker as a chat completion,
    /// so an unknown model or an open breaker fails the same way.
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

    /// One non-streaming completion, with retry, backoff, breaker and fallback.
    pub async fn complete(&self, req: &ChatRequest) -> PResult<ChatResponse> {
        self.complete_with(req, None).await
    }

    pub async fn complete_with(
        &self,
        req: &ChatRequest,
        run_id: Option<String>,
    ) -> PResult<ChatResponse> {
        let (model_id, _tier) = self.resolve_model(req);
        if model_id.is_empty() {
            return Err(PhoenixError::Invalid(
                "no model specified and no default configured".into(),
            ));
        }
        match self.try_model(&model_id, req, run_id.clone(), true).await {
            Ok(resp) => Ok(resp),
            Err(first_err) => {
                // Try configured fallbacks (single hop, no recursive fan-out).
                if let Some(desc) = self.registry.get(&model_id) {
                    for fb in &desc.fallbacks {
                        if let Ok(resp) = self.try_model(fb, req, run_id.clone(), false).await {
                            return Ok(resp);
                        }
                    }
                }
                Err(first_err)
            }
        }
    }

    async fn try_model(
        &self,
        model_id: &str,
        req: &ChatRequest,
        run_id: Option<String>,
        allow_retry: bool,
    ) -> PResult<ChatResponse> {
        let desc = self
            .registry
            .get(model_id)
            .ok_or_else(|| PhoenixError::Invalid(format!("unknown model id `{model_id}`")))?
            .clone();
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
        // Translate request to upstream model name.
        let mut upstream = req.clone();
        upstream.model = desc.upstream_model.clone();

        let max_retries = if allow_retry { entry.max_retries } else { 0 };
        let mut attempt = 0u32;
        loop {
            match entry.adapter.complete(&upstream).await {
                Ok(mut resp) => {
                    resp.model = desc.display_name.clone();
                    if let Some(est) = self.registry.estimate_cost(model_id, &resp.usage) {
                        resp.usage.estimated_cost_usd = Some(est);
                    }
                    self.record_usage(
                        &desc.provider,
                        &desc.upstream_model,
                        run_id.clone(),
                        &resp.usage,
                        true,
                        None,
                    );
                    if let Some(b) = breaker {
                        b.record_success();
                    }
                    if let Some(m) = &self.metrics {
                        m.incr(phoenix_observability::names::MODEL_REQUESTS, 1);
                    }
                    return Ok(resp);
                }
                Err(e) => {
                    let retryable = e.is_retryable();
                    if let Some(b) = breaker {
                        if !retryable {
                            b.trip();
                        } else {
                            b.record_failure();
                        }
                    }
                    if let Some(m) = &self.metrics {
                        m.incr(phoenix_observability::names::MODEL_FAILURES, 1);
                    }
                    if !retryable || attempt >= max_retries {
                        let kind = e.class().as_str().to_string();
                        self.record_usage(
                            &desc.provider,
                            &desc.upstream_model,
                            run_id,
                            &Usage::default(),
                            false,
                            Some(kind),
                        );
                        return Err(e);
                    }
                    attempt += 1;
                    let backoff = Duration::from_millis(250 * 2u64.pow(attempt.saturating_sub(1)));
                    tokio::time::sleep(backoff).await;
                }
            }
        }
    }

    /// Streaming completion. Returns a stream whose items are deltas; final usage is recorded at
    /// stream end when the provider emits it.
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
        let desc = self
            .registry
            .get(&model_id)
            .ok_or_else(|| PhoenixError::Invalid(format!("unknown model id `{model_id}`")))?
            .clone();
        let entry = self.providers.get(&desc.provider).ok_or_else(|| {
            PhoenixError::Unavailable(format!("provider `{}` is not configured", desc.provider))
        })?;
        if let Some(b) = self.breakers.get(&desc.provider) {
            if !b.allow() {
                return Err(PhoenixError::Unavailable(format!(
                    "provider `{}` circuit breaker is open",
                    desc.provider
                )));
            }
        }
        let mut upstream = req;
        upstream.model = desc.upstream_model.clone();
        let base = entry.adapter.stream(upstream).await?;

        // Wrap to record usage from the final chunk.
        let sink = self.usage_sink.clone();
        let provider = desc.provider.clone();
        let upstream_model = desc.upstream_model.clone();
        let self_metrics = self.metrics.clone();
        let rid = run_id.clone();
        let registry = self.registry.clone();
        let requested_model = model_id.clone();
        let s = stream! {
            let mut b = base;
            let mut last_usage: Option<Usage> = None;
            while let Some(item) = b.next().await {
                if let Ok(ref c) = item {
                    if c.usage.is_some() {
                        last_usage = c.usage;
                    }
                }
                yield item;
            }
            if let Some(mut u) = last_usage {
                // Mirror the non-streaming path: attach the pricing-table estimate when the
                // provider did not report its own cost.
                if u.estimated_cost_usd.is_none() {
                    if let Some(est) = registry.estimate_cost(&requested_model, &u) {
                        u.estimated_cost_usd = Some(est);
                    }
                }
                if let Some(sink) = sink.as_ref() {
                    sink.record(UsageRecord {
                        provider: provider.clone(),
                        model: upstream_model.clone(),
                        run_id: rid.clone(),
                        latency_ms: 0,
                        ok: true,
                        error_kind: None,
                        usage: u,
                    }).await;
                }
                if let Some(m) = self_metrics.as_ref() {
                    m.incr(phoenix_observability::names::MODEL_REQUESTS, 1);
                }
            }
        };
        Ok(Box::pin(s))
    }

    fn record_usage(
        &self,
        provider: &str,
        model: &str,
        run_id: Option<String>,
        usage: &Usage,
        ok: bool,
        error_kind: Option<String>,
    ) {
        if let Some(sink) = self.usage_sink.as_ref() {
            let sink = sink.clone();
            let rec = UsageRecord {
                provider: provider.to_string(),
                model: model.to_string(),
                run_id,
                latency_ms: 0,
                ok,
                error_kind,
                usage: *usage,
            };
            // Fire-and-forget; the sink is expected to be cheap and non-blocking.
            tokio::spawn(async move { sink.record(rec).await });
        }
    }

    /// Discover models across all configured providers.
    pub async fn list_models(&self) -> Vec<UpstreamModel> {
        let mut out = Vec::new();
        for entry in self.providers.values() {
            if let Ok(mut models) = entry.adapter.list_models().await {
                out.append(&mut models);
            }
        }
        out
    }

    /// Embedding vectors for the given texts using the named model id.
    pub async fn embeddings(&self, model_id: &str, texts: &[String]) -> PResult<Vec<Vec<f32>>> {
        let desc = self
            .registry
            .get(model_id)
            .ok_or_else(|| PhoenixError::Invalid(format!("unknown model id `{model_id}`")))?;
        let entry = self.providers.get(&desc.provider).ok_or_else(|| {
            PhoenixError::Unavailable(format!("provider `{}` is not configured", desc.provider))
        })?;
        entry.adapter.embeddings(&desc.upstream_model, texts).await
    }

    /// Whether the given model id supports tool calling (per the registry, not inference).
    pub fn supports_tools(&self, model_id: &str) -> bool {
        self.registry.supports_tools(model_id)
    }
}

// Allow tests to construct a router against a mock provider implementing ChatProvider.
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
    use phoenix_core::{FinishReason, ProviderKind};

    struct EchoProvider {
        id: String,
        should_fail: std::sync::atomic::AtomicBool,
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
            if self.should_fail.load(std::sync::atomic::Ordering::SeqCst) {
                return Err(PhoenixError::provider("echo", "forced failure"));
            }
            Ok(ChatResponse {
                content: format!("echo:{}", req.model),
                tool_calls: Vec::new(),
                reasoning_content: None,
                finish_reason: FinishReason::Stop,
                usage: Usage::default(),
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
            ..Default::default()
        });
        cfg.default_model = Some("m1".into());
        cfg
    }

    #[tokio::test]
    async fn router_resolves_and_calls_provider() {
        let cfg = test_config();
        let reg = ModelRegistry::build(&cfg.models, &cfg.providers);
        let provider = Arc::new(EchoProvider {
            id: "echo".into(),
            should_fail: std::sync::atomic::AtomicBool::new(false),
        });
        let router = ModelRouter::new(vec![provider], reg, None, None);
        let req = ChatRequest::new("m1", vec![]);
        let resp = router.complete(&req).await.unwrap();
        assert_eq!(resp.content, "echo:upstream-m1");
    }

    #[tokio::test]
    async fn router_records_failure_on_error() {
        let cfg = test_config();
        let reg = ModelRegistry::build(&cfg.models, &cfg.providers);
        let provider = Arc::new(EchoProvider {
            id: "echo".into(),
            should_fail: std::sync::atomic::AtomicBool::new(true),
        });
        let router = ModelRouter::new(vec![provider], reg, None, None);
        let req = ChatRequest::new("m1", vec![]);
        assert!(router.complete(&req).await.is_err());
    }
}
