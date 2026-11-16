use super::cooldown::CooldownRegistry;
use super::error::{ProviderError, Result};
use super::r#trait::{Provider, ProviderStream};
use super::types::{LLMRequest, LLMResponse};
use async_trait::async_trait;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

#[derive(Debug, Clone)]
pub struct SwapEvent {
    pub from_name: String,
    pub from_model: String,
    pub to_name: String,
    pub to_model: String,
    pub reason: String,
}

pub struct FallbackProvider {
    primary: Arc<dyn Provider>,
    fallbacks: Vec<Arc<dyn Provider>>,
    active: AtomicUsize,
    served: AtomicUsize,
    pending_swap: Mutex<Option<SwapEvent>>,
    cooldowns: CooldownRegistry,
}

impl FallbackProvider {
    pub fn new(primary: Arc<dyn Provider>, fallbacks: Vec<Arc<dyn Provider>>) -> Self {
        Self {
            primary,
            fallbacks,
            active: AtomicUsize::new(0),
            served: AtomicUsize::new(0),
            pending_swap: Mutex::new(None),
            cooldowns: CooldownRegistry::default(),
        }
    }

    fn entry_at(&self, idx: usize) -> &dyn Provider {
        if idx == 0 {
            self.primary.as_ref()
        } else {
            self.fallbacks[idx - 1].as_ref()
        }
    }

    fn candidate_order(&self, start_idx: usize) -> Vec<usize> {
        let total = 1 + self.fallbacks.len();
        let eligible = (0..total)
            .filter(|&i| i >= start_idx || self.cooldowns.has_record(self.entry_at(i).name()));
        let (cool, warm): (Vec<usize>, Vec<usize>) =
            eligible.partition(|&i| self.cooldowns.is_cooling(self.entry_at(i).name()));
        warm.into_iter().chain(cool).collect()
    }

    fn park_if_declared(&self, idx: usize, err: &ProviderError) {
        if let Some(window) = err.declared_cooldown()
            && let Some(until) = Instant::now().checked_add(window)
        {
            self.cooldowns.park(self.entry_at(idx).name(), until);
        }
    }

    fn label_at(&self, idx: usize) -> String {
        if idx == 0 {
            format!("primary '{}'", self.primary.name())
        } else {
            format!("fallback #{} '{}'", idx, self.fallbacks[idx - 1].name())
        }
    }

    fn attempt_label(&self, idx: usize, start_idx: usize) -> String {
        if idx == start_idx {
            self.label_at(idx)
        } else {
            self.entry_at(idx).name().to_string()
        }
    }

    fn reason_for(last_err: &Option<ProviderError>) -> String {
        last_err
            .as_ref()
            .map(super::error::user_facing_reason)
            .unwrap_or_else(|| "cooldown".into())
    }

    fn serving_provider(&self) -> Arc<dyn Provider> {
        let idx = self.served.load(Ordering::Acquire);
        if idx == 0 {
            self.primary.clone()
        } else {
            self.fallbacks[idx - 1].clone()
        }
    }

    fn settle_success(
        &self,
        idx: usize,
        start_idx: usize,
        hard_failure: bool,
        last_err: &Option<ProviderError>,
        requested: &str,
        served_model: &str,
    ) {
        self.served.store(idx, Ordering::Release);
        if idx < start_idx || (idx != start_idx && hard_failure) {
            self.promote(idx, &Self::reason_for(last_err), requested, served_model);
        }
    }

    fn promote(&self, new_idx: usize, reason: &str, from_model: &str, to_model: &str) {
        let old_idx = self.active.swap(new_idx, Ordering::AcqRel);
        self.served.store(new_idx, Ordering::Release);
        if old_idx == new_idx {
            return;
        }
        let from = if old_idx == 0 {
            &self.primary
        } else {
            &self.fallbacks[old_idx - 1]
        };
        let to = if new_idx == 0 {
            &self.primary
        } else {
            &self.fallbacks[new_idx - 1]
        };
        let event = SwapEvent {
            from_name: from.name().to_string(),
            from_model: from_model.to_string(),
            to_name: to.name().to_string(),
            to_model: to_model.to_string(),
            reason: reason.to_string(),
        };
        tracing::warn!(
            "Sticky fallback: '{}/{}' → '{}/{}' (reason: {})",
            event.from_name,
            event.from_model,
            event.to_name,
            event.to_model,
            event.reason
        );
        if let Ok(mut slot) = self.pending_swap.lock() {
            *slot = Some(event);
        }
    }

    fn model_for(provider: &dyn Provider, requested: &str) -> String {
        let supported = provider.supported_models();
        if !supported.is_empty() && !supported.iter().any(|m| m == requested) {
            provider.default_model().to_string()
        } else {
            requested.to_string()
        }
    }

    fn remap_request_for_fallback(fb: &dyn Provider, request: &LLMRequest) -> LLMRequest {
        let mut fb_request = request.clone();
        let new_model = Self::model_for(fb, &fb_request.model);
        if new_model != fb_request.model {
            tracing::info!(
                "Fallback '{}': model '{}' not supported — remapping to '{}'",
                fb.name(),
                fb_request.model,
                new_model
            );
            fb_request.model = new_model;
        }
        fb_request
    }

    fn should_try_next(err: &ProviderError) -> bool {
        super::error::should_try_next_provider(err)
    }

    fn exhausted(
        last_err: Option<ProviderError>,
        primary_name: &str,
        tried: &[String],
    ) -> ProviderError {
        let err = last_err.unwrap_or_else(|| {
            ProviderError::Internal("FallbackProvider: all providers exhausted".into())
        });
        let summary = super::error::chain_exhausted_summary(
            primary_name,
            &super::error::short_error_reason(&err),
            tried,
        );
        tracing::error!("Fallback chain exhausted: {summary}");
        super::error::with_chain_summary(err, summary)
    }
}

#[async_trait]
impl Provider for FallbackProvider {
    async fn complete(&self, request: LLMRequest) -> Result<LLMResponse> {
        let start_idx = self.active.load(Ordering::Acquire);
        let mut last_err: Option<ProviderError> = None;
        let mut tried: Vec<String> = Vec::new();
        let mut hard_failure = false;

        for idx in self.candidate_order(start_idx) {
            let entry = self.entry_at(idx);
            let req = if idx == start_idx {
                Self::remap_request_for_fallback(entry, &request)
            } else {
                substitute_request(entry, &request)
            };
            let to_model = req.model.clone();
            match entry.complete(req).await {
                Ok(resp) => {
                    self.settle_success(
                        idx,
                        start_idx,
                        hard_failure,
                        &last_err,
                        &request.model,
                        &to_model,
                    );
                    return Ok(resp);
                }
                Err(e) if idx == start_idx && !Self::should_try_next(&e) => return Err(e),
                Err(e) => {
                    tracing::warn!(
                        "Chain entry {} failed: {} — trying next in chain",
                        self.label_at(idx),
                        e
                    );
                    hard_failure |= e.declared_cooldown().is_none();
                    self.park_if_declared(idx, &e);
                    tried.push(self.attempt_label(idx, start_idx));
                    last_err = Some(e);
                }
            }
        }

        Err(Self::exhausted(last_err, self.primary.name(), &tried))
    }

    async fn stream(&self, request: LLMRequest) -> Result<ProviderStream> {
        let start_idx = self.active.load(Ordering::Acquire);
        let mut last_err: Option<ProviderError> = None;
        let mut tried: Vec<String> = Vec::new();
        let mut hard_failure = false;

        for idx in self.candidate_order(start_idx) {
            let entry = self.entry_at(idx);
            let req = if idx == start_idx {
                Self::remap_request_for_fallback(entry, &request)
            } else {
                substitute_request(entry, &request)
            };
            let to_model = req.model.clone();
            match entry.stream(req).await {
                Ok(stream) => {
                    self.settle_success(
                        idx,
                        start_idx,
                        hard_failure,
                        &last_err,
                        &request.model,
                        &to_model,
                    );
                    return Ok(stream);
                }
                Err(e) if idx == start_idx && !Self::should_try_next(&e) => return Err(e),
                Err(e) => {
                    tracing::warn!(
                        "Chain entry {} stream failed: {} — trying next in chain",
                        self.label_at(idx),
                        e
                    );
                    hard_failure |= e.declared_cooldown().is_none();
                    self.park_if_declared(idx, &e);
                    tried.push(self.attempt_label(idx, start_idx));
                    last_err = Some(e);
                }
            }
        }

        Err(Self::exhausted(last_err, self.primary.name(), &tried))
    }

    fn supports_streaming(&self) -> bool {
        self.primary.supports_streaming()
    }

    fn supports_tools(&self) -> bool {
        self.primary.supports_tools()
    }

    fn supports_vision(&self) -> bool {
        self.primary.supports_vision()
    }

    fn cli_handles_tools(&self) -> bool {
        self.serving_provider().cli_handles_tools()
    }

    fn cli_manages_context(&self) -> bool {
        self.serving_provider().cli_manages_context()
    }

    fn name(&self) -> &str {
        self.primary.name()
    }

    fn is_fallback_chain(&self) -> bool {
        true
    }

    fn base_url(&self) -> Option<&str> {
        self.primary.base_url()
    }

    fn default_model(&self) -> &str {
        self.primary.default_model()
    }

    fn supported_models(&self) -> Vec<String> {
        self.primary.supported_models()
    }

    async fn fetch_models(&self) -> Vec<String> {
        self.primary.fetch_models().await
    }

    fn context_window(&self, model: &str) -> Option<u32> {
        self.primary.context_window(model)
    }

    fn configured_context_window(&self) -> Option<u32> {
        self.primary.configured_context_window()
    }

    fn request_timeout(&self) -> Option<std::time::Duration> {
        self.serving_provider().request_timeout()
    }

    fn stream_idle_timeout(&self) -> Option<std::time::Duration> {
        self.serving_provider().stream_idle_timeout()
    }

    fn thinking_loop_timeout(&self) -> Option<u64> {
        self.serving_provider().thinking_loop_timeout()
    }

    fn calculate_cost(&self, model: &str, input_tokens: u32, output_tokens: u32) -> f64 {
        self.primary
            .calculate_cost(model, input_tokens, output_tokens)
    }

    fn force_next_fallback(&self, reason: &str, current_model: &str) -> bool {
        let current = self.active.load(Ordering::Acquire);
        let next = current + 1;
        let total = 1 + self.fallbacks.len();
        if next >= total {
            tracing::warn!(
                "force_next_fallback: no more fallbacks (current={}, total={})",
                current,
                total,
            );
            return false;
        }
        let to_model = self.fallbacks[next - 1].default_model().to_string();
        self.promote(next, reason, current_model, &to_model);
        tracing::info!(
            "force_next_fallback: promoted index {} → {} (reason: {})",
            current,
            next,
            reason,
        );
        true
    }

    fn take_swap_event(&self) -> Option<SwapEvent> {
        self.pending_swap.lock().ok().and_then(|mut s| s.take())
    }

    fn take_retry_notices(&self) -> Vec<(u32, u32, String)> {
        let mut out = self.primary.take_retry_notices();
        for fb in &self.fallbacks {
            out.extend(fb.take_retry_notices());
        }
        out
    }

    fn active_subprovider_name(&self) -> Option<String> {
        let idx = self.active.load(Ordering::Acquire);
        if idx == 0 {
            None
        } else {
            Some(self.fallbacks[idx - 1].name().to_string())
        }
    }

    fn active_subprovider_model(&self) -> Option<String> {
        let idx = self.active.load(Ordering::Acquire);
        if idx == 0 {
            None
        } else {
            Some(self.fallbacks[idx - 1].default_model().to_string())
        }
    }

    fn provenance_label(&self) -> String {
        let idx = self.active.load(Ordering::Acquire);
        if idx == 0 {
            format!("primary '{}'", self.primary.name())
        } else {
            format!("fallback #{} '{}'", idx, self.fallbacks[idx - 1].name())
        }
    }

    fn served_model(&self, requested: &str) -> String {
        let idx = self.active.load(Ordering::Acquire);
        if idx == 0 {
            requested.to_string()
        } else {
            Self::model_for(self.fallbacks[idx - 1].as_ref(), requested)
        }
    }
}

pub(crate) fn substitute_model(fb: &dyn Provider, requested: &str) -> String {
    let default = fb.default_model().trim();
    if default.is_empty() {
        requested.to_string()
    } else {
        default.to_string()
    }
}

pub(crate) fn substitute_request(fb: &dyn Provider, request: &LLMRequest) -> LLMRequest {
    let mut fb_request = request.clone();
    let new_model = substitute_model(fb, &fb_request.model);
    if new_model != fb_request.model {
        tracing::info!(
            "Fallback '{}': running its configured model '{}' instead of the carried '{}'",
            fb.name(),
            new_model,
            fb_request.model
        );
        fb_request.model = new_model;
    }
    fb_request
}
