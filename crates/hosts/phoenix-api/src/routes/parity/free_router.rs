//! The keyless free-LLM router: a durable port of Alpha's
//! `models/free_router/catalog.py` core and its daily sync worker.
//!
//! Alpha's router ranks its configured keyless gateways by (target provider,
//! tri-state health, configured order), skips providers cooling down after
//! failures, prefers a gateway's documented models over whatever its live
//! catalog happens to list, and marks every chat attempt honestly: a success
//! resets health and cooldown, a real failure grows an exponential cooldown
//! (15 s base, 600 s ceiling, ±20% jitter), and a failed *probe* is
//! inconclusive — it never proves the chat path is dead. When nothing is
//! attemptable the router says exactly why: all candidates cooling down (with
//! the earliest retry instant), the requested model offered nowhere, or no
//! discovery success yet.
//!
//! Two structural differences from Alpha, both recorded:
//!
//! 1. **The provider list is Phoenix's own keyless configuration.** Alpha
//!    reads `config.yaml -> free_gateways`; Phoenix reads the enabled
//!    keyless providers from its resolved provider configuration, in that
//!    order. An operator adds or drops a gateway by config, exactly as in
//!    Alpha.
//! 2. **Router state is owner-scoped SurrealDB, not a cache file.** Alpha
//!    persists health and cooldown across restarts through a JSON cache;
//!    Phoenix persists the same fields in the capability ledger's
//!    `free_router_state` record, so restarts keep their cooldowns and one
//!    account's router never sees another's.
//!
//! The daily sync worker is Alpha's `free_models_sync_tick`: a forced
//! discovery refresh plus inconclusive probe marks, exposed at
//! `POST /api/models/free/sync`. There is no internal scheduler in Phoenix;
//! a durable scheduled job calling that endpoint is what makes the sync
//! daily, and the state record carries `last_sync_at` so the catalog can
//! report staleness.
//!
//! The chat call is a direct OpenAI-compatible POST to the provider's
//! `{base_url}/chat/completions` with no credentials, bounded like Alpha's
//! 60-second default, and always through providers the operator configured.

use std::collections::BTreeMap;
use std::time::Duration;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_util::StreamExt;
use phoenix_security::identity::{Action, Permission, Principal, Resource};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::{journal, ledger_for, map_error, ok, unprocessable};
use crate::AppState;

/// The ledger record holding one owner's router state.
const ROUTER_STATE: &str = "free_router_state";
const ROUTER_STATE_ID: &str = "router";

/// Alpha's cooldown curve: 15 s base doubling per consecutive failure, a
/// 600 s ceiling, and ±20% jitter over the computed window.
const COOLDOWN_BASE_SECONDS: f64 = 15.0;
const COOLDOWN_MAX_SECONDS: f64 = 600.0;
const COOLDOWN_JITTER: f64 = 0.2;

/// How long a discovery snapshot is trusted before a refresh is due.
const CATALOG_TTL_SECONDS: i64 = 300;

/// How stale a sync stamp may get before the catalog reports it due; Alpha's
/// autonomy loop drives this daily.
const DAILY_SYNC_SECONDS: i64 = 86_400;

/// The default chat timeout, matching Alpha's `DEFAULT_TIMEOUT`.
const CHAT_TIMEOUT_SECONDS: u64 = 60;

/// One provider's durable router state: Alpha's `ProviderState` fields.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FreeProviderState {
    /// Tri-state: `true` observed chat success, `false` observed chat failure,
    /// `None` not measured. A failed probe never flips `true` to `false`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub healthy: Option<bool>,
    #[serde(default)]
    pub consecutive_failures: u32,
    /// Epoch seconds until which the provider is skipped.
    #[serde(default)]
    pub cooldown_until: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_success: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latency_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_checked: Option<String>,
    /// The models discovery last saw, oldest entry first.
    #[serde(default)]
    pub models: Vec<String>,
    #[serde(default)]
    pub discovery_ok: Option<bool>,
}

/// The whole router state, persisted as one ledger record body.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FreeRouterState {
    #[serde(default)]
    pub providers: BTreeMap<String, FreeProviderState>,
    /// The last successful or attempted daily-sync stamp, epoch seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_sync_at: Option<i64>,
}

/// Why the router cannot serve a call. Alpha raises
/// `FreeLLMUnavailableError` with these three honest reasons.
#[derive(Debug, Clone)]
pub enum FreeRouterUnavailable {
    /// Every provider with models is cooling down; carries the earliest retry.
    AllCoolingDown {
        count: usize,
        retry_after_seconds: f64,
    },
    /// The requested model id is offered by no reachable provider.
    ModelNotOffered { model: String },
    /// No provider has discovered models yet.
    NoDiscovery,
}

/// The deterministic ±`COOLDOWN_JITTER` factor for one failure.
///
/// Alpha draws `random.uniform(-jitter, +jitter)`. Phoenix derives the draw
/// from a hash of (provider, failure count, second-resolution clock) so the
/// same interval is spanned without making cooldown growth untestable.
fn cooldown_jitter(provider: &str, failures: u32, now_secs: i64) -> f64 {
    let mut hash: u64 = 1_469_598_103_934_665_603; // FNV offset basis
    for byte in provider.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(1_099_511_628_211);
    }
    hash ^= u64::from(failures);
    hash = hash.wrapping_mul(1_099_511_628_211);
    hash ^= i64::abs(now_secs) as u64;
    hash = hash.wrapping_mul(1_099_511_628_211);
    // Map the top bits to [-1.0, 1.0).
    let unit = ((hash >> 11) as f64 / (1u64 << 53) as f64) * 2.0 - 1.0;
    1.0 + unit * COOLDOWN_JITTER
}

impl FreeRouterState {
    /// Record a chat success: health resets fully, like Alpha's
    /// `mark_success`.
    pub fn mark_success(&mut self, provider: &str, latency_ms: f64, now: f64) {
        let state = self.providers.entry(provider.to_string()).or_default();
        state.healthy = Some(true);
        state.consecutive_failures = 0;
        state.cooldown_until = 0.0;
        state.last_success = Some(now);
        state.last_error = None;
        state.latency_ms = Some((latency_ms * 100.0).round() / 100.0);
    }

    /// Record a chat failure with Alpha's exponential cooldown curve.
    pub fn mark_failure(&mut self, provider: &str, label: &str, now: f64, now_secs: i64) {
        let state = self.providers.entry(provider.to_string()).or_default();
        state.last_error = Some(label.to_string());
        state.healthy = Some(false);
        state.consecutive_failures = state.consecutive_failures.saturating_add(1);
        let exponent = state.consecutive_failures.saturating_sub(1).min(16);
        let window = COOLDOWN_BASE_SECONDS * 2.0_f64.powi(exponent as i32);
        let window = window.min(COOLDOWN_MAX_SECONDS);
        let jittered = window * cooldown_jitter(provider, state.consecutive_failures, now_secs);
        state.cooldown_until = now + jittered.min(COOLDOWN_MAX_SECONDS);
    }

    /// Record a discovery outcome. A failed probe is inconclusive: it never
    /// proves the chat path is dead, so health only drops to `None` when it
    /// was not already observed `true` (Alpha's `mark_failure(inconclusive)`).
    pub fn mark_discovery(
        &mut self,
        provider: &str,
        ok: bool,
        models: Vec<String>,
        error: Option<String>,
        checked_at: String,
    ) {
        let state = self.providers.entry(provider.to_string()).or_default();
        state.discovery_ok = Some(ok);
        state.last_checked = Some(checked_at);
        if ok {
            state.models = models;
            if state.healthy != Some(true) {
                state.healthy = None;
            }
        } else {
            if state.healthy != Some(true) {
                state.healthy = None;
            }
            if let Some(error) = error {
                state.last_error = Some(error);
            }
        }
    }

    /// Alpha's rank key: the targeted provider first, then observed health
    /// (healthy, unmeasured, unhealthy), then the configured order.
    fn rank_key(
        &self,
        provider: &str,
        now: f64,
        target: Option<&str>,
        order: &[String],
    ) -> (u8, u8, usize) {
        let target_rank = u8::from(target != Some(provider));
        let state = self.providers.get(provider);
        let healthy_rank = match state.and_then(|state| state.healthy) {
            Some(true) => 0,
            None => 1,
            Some(false) => 2,
        };
        let order_rank = order
            .iter()
            .position(|name| name == provider)
            .unwrap_or(usize::MAX);
        let _ = now;
        (target_rank, healthy_rank, order_rank)
    }

    /// The ordered `(provider, model_id)` pairs a chat call may attempt, or
    /// the honest unavailability. `model` may be `auto`, a bare model id, or
    /// Alpha's `free:provider:model` targeted form.
    pub fn candidates(
        &self,
        model: &str,
        target_provider: Option<&str>,
        order: &[String],
        documented: &BTreeMap<String, Vec<String>>,
        now: f64,
    ) -> Result<Vec<(String, String)>, FreeRouterUnavailable> {
        let mut model = model.to_string();
        let mut target_provider = target_provider.map(str::to_string);
        if let Some(rest) = model.strip_prefix("free:") {
            let mut parts = rest.splitn(2, ':');
            target_provider = target_provider.or_else(|| parts.next().map(str::to_string));
            model = parts.next().unwrap_or("auto").to_string();
            if model.is_empty() {
                model = "auto".to_string();
            }
        }
        let mut ordered: Vec<&String> = self
            .providers
            .keys()
            .chain(
                order
                    .iter()
                    .filter(|name| !self.providers.contains_key(*name)),
            )
            .collect();
        ordered.sort_by_key(|name| self.rank_key(name, now, target_provider.as_deref(), order));
        ordered.dedup();

        let mut pairs = Vec::new();
        let mut cooldown_skips = 0usize;
        let mut providers_with_models = 0usize;
        for name in &ordered {
            let state = self.providers.get(*name);
            if let Some(state) = state {
                if !state.models.is_empty() {
                    providers_with_models += 1;
                }
                if state.cooldown_until > now {
                    cooldown_skips += 1;
                    continue;
                }
            }
            // A provider with no discovery record yet is not attemptable; the
            // caller's own chat attempt would have nothing to address.
            let Some(state) = state else { continue };
            if state.models.is_empty() {
                continue;
            }
            let model_id = pick_model(state, documented.get(*name), &model);
            if let Some(model_id) = model_id {
                pairs.push(((*name).to_string(), model_id));
            }
        }
        if !pairs.is_empty() {
            return Ok(pairs);
        }
        if providers_with_models > 0 && cooldown_skips == providers_with_models {
            let retry_after = self
                .providers
                .values()
                .filter(|state| !state.models.is_empty() && state.cooldown_until > now)
                .map(|state| state.cooldown_until - now)
                .fold(f64::INFINITY, f64::min);
            return Err(FreeRouterUnavailable::AllCoolingDown {
                count: cooldown_skips,
                retry_after_seconds: if retry_after.is_finite() {
                    retry_after.max(0.0)
                } else {
                    0.0
                },
            });
        }
        if model != "auto" {
            return Err(FreeRouterUnavailable::ModelNotOffered { model });
        }
        Err(FreeRouterUnavailable::NoDiscovery)
    }
}

/// Alpha's `_pick_model`: an explicitly requested id must actually be offered
/// (an honest refusal otherwise), and otherwise a documented model outranks
/// the discovered order.
fn pick_model(
    state: &FreeProviderState,
    documented: Option<&Vec<String>>,
    requested: &str,
) -> Option<String> {
    if requested != "auto" {
        return state
            .models
            .iter()
            .find(|model| model.as_str() == requested)
            .cloned();
    }
    if let Some(documented) = documented {
        for model in documented {
            if state.models.iter().any(|offered| offered == model) {
                return Some(model.clone());
            }
        }
    }
    state.models.first().cloned()
}

/// Load the owner's durable router state, or the empty default.
async fn load_router_state(
    ledger: &std::sync::Arc<dyn phoenix_storage_surrealdb::CapabilityLedger>,
) -> Result<FreeRouterState, Response> {
    match ledger.get(ROUTER_STATE, ROUTER_STATE_ID).await {
        Ok(Some(record)) => Ok(serde_json::from_value(record.body).unwrap_or_default()),
        Ok(None) => Ok(FreeRouterState::default()),
        Err(error) => Err(map_error(error)),
    }
}

/// Persist the router state.
async fn save_router_state(
    ledger: &std::sync::Arc<dyn phoenix_storage_surrealdb::CapabilityLedger>,
    state: &FreeRouterState,
) -> Result<(), Response> {
    let existing = ledger
        .get(ROUTER_STATE, ROUTER_STATE_ID)
        .await
        .map_err(map_error)?;
    let version = existing.as_ref().map(|record| record.version);
    ledger
        .put(
            ROUTER_STATE,
            ROUTER_STATE_ID,
            "tracked",
            serde_json::to_value(state).unwrap_or_else(|_| json!({})),
            version,
        )
        .await
        .map_err(map_error)?;
    Ok(())
}

/// The owner's configured keyless providers, in configuration order: Alpha's
/// `free_gateways` equivalent.
fn keyless_providers(state: &AppState) -> Result<Vec<(String, String)>, Response> {
    let configured = state.config.resolve_providers().map_err(|error| {
        crate::api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            format!("the provider configuration could not be resolved: {error}"),
        )
    })?;
    Ok(configured
        .into_iter()
        .filter(|provider| provider.enabled && provider.api_key.is_empty())
        .map(|provider| (provider.id.clone(), provider.base_url))
        .collect())
}

/// One OpenAI-compatible chat attempt against one keyless provider.
///
/// No credentials are attached: these are the operator's keyless gateways.
/// The request is bounded by the 60-second default and the response must be
/// the standard Chat Completions shape.
async fn free_chat_completion(
    http: &reqwest::Client,
    base_url: &str,
    model_id: &str,
    messages: &[Value],
    max_tokens: Option<u32>,
    temperature: Option<f64>,
) -> Result<(String, Option<String>), String> {
    let base = base_url.trim_end_matches('/');
    let url = format!("{base}/chat/completions");
    let mut payload = json!({
        "model": model_id,
        "messages": messages,
    });
    if let Some(max_tokens) = max_tokens {
        payload["max_tokens"] = json!(max_tokens);
    }
    if let Some(temperature) = temperature {
        payload["temperature"] = json!(temperature);
    }
    let response = http
        .post(&url)
        .timeout(Duration::from_secs(CHAT_TIMEOUT_SECONDS))
        .json(&payload)
        .send()
        .await
        .map_err(|error| format!("request failed: {error}"))?;
    let status = response.status();
    let payload: Value = response
        .json()
        .await
        .map_err(|error| format!("HTTP {status}: the response was not JSON: {error}"))?;
    if !status.is_success() {
        let detail = payload
            .pointer("/error/message")
            .and_then(Value::as_str)
            .or_else(|| payload.get("message").and_then(Value::as_str))
            .unwrap_or("unspecified provider error");
        return Err(format!("HTTP {status}: {detail}"));
    }
    let text = payload
        .pointer("/choices/0/message/content")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    if text.is_empty() {
        return Err("the provider returned an empty completion".to_string());
    }
    let id = payload.get("id").and_then(Value::as_str).map(str::to_owned);
    Ok((text, id))
}

/// The body of `POST /api/models/free/chat`.
#[derive(Debug, Deserialize)]
pub struct FreeChatRequest {
    /// `auto`, a bare model id, or `free:provider:model` (Alpha's targeted
    /// form).
    #[serde(default = "default_free_model")]
    pub model: String,
    #[serde(default)]
    pub provider: Option<String>,
    pub messages: Vec<FreeChatMessage>,
    #[serde(default)]
    pub max_tokens: Option<u32>,
    #[serde(default)]
    pub temperature: Option<f64>,
}

fn default_free_model() -> String {
    "auto".to_string()
}

#[derive(Debug, Deserialize)]
pub struct FreeChatMessage {
    pub role: String,
    pub content: String,
}

/// `POST /api/models/free/chat` — try the eligible providers in ranked order
/// with honest per-attempt marks, and return the first success.
async fn free_chat(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<FreeChatRequest>,
) -> Response {
    if !state.auth.allows(
        &principal,
        Permission::new(Resource::Models, Action::Execute),
    ) {
        return crate::api_error(
            StatusCode::FORBIDDEN,
            "model execute permission is required to chat through the free router",
        );
    }
    if body.messages.is_empty() || body.messages.len() > 100 {
        return unprocessable("messages must contain between 1 and 100 entries");
    }
    for message in &body.messages {
        if message.content.len() > 32 * 1024 {
            return unprocessable("each message must be at most 32 KiB");
        }
        let role = message.role.trim().to_ascii_lowercase();
        if !matches!(role.as_str(), "system" | "user" | "assistant") {
            return unprocessable("message role must be system, user, or assistant");
        }
    }
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let gateways = match keyless_providers(&state) {
        Ok(gateways) => gateways,
        Err(response) => return response,
    };
    if gateways.is_empty() {
        return crate::api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "no keyless free providers are configured; add an enabled keyless provider to the configuration",
        );
    }
    let order: Vec<String> = gateways.iter().map(|(id, _)| id.clone()).collect();
    let documented = documented_models(&state, &gateways);
    let mut router = match load_router_state(&ledger).await {
        Ok(state) => state,
        Err(response) => return response,
    };
    // The router never loses a discovered model to a stale state record: the
    // live discovery is authoritative for what exists, the durable state for
    // what survived.
    let now = chrono::Utc::now().timestamp_millis() as f64 / 1000.0;
    let now_secs = chrono::Utc::now().timestamp();
    let candidates = match router.candidates(
        &body.model,
        body.provider.as_deref(),
        &order,
        &documented,
        now,
    ) {
        Ok(candidates) => candidates,
        Err(unavailable) => {
            let (message, retry_after) = match &unavailable {
                FreeRouterUnavailable::AllCoolingDown { count, retry_after_seconds } => (
                    format!(
                        "all {count} free provider candidate(s) are cooling down after failures"
                    ),
                    Some((retry_after_seconds * 1000.0).round() as u64),
                ),
                FreeRouterUnavailable::ModelNotOffered { model } => (
                    format!("model '{model}' is not offered by any reachable free provider"),
                    None,
                ),
                FreeRouterUnavailable::NoDiscovery => (
                    "no free provider candidates: discovery has not succeeded for any provider yet; run /api/models/free/sync".to_string(),
                    None,
                ),
            };
            let mut response = json!({
                "error": message,
                "attempts": [],
            });
            if let Some(retry_after_ms) = retry_after {
                response["retry_after_ms"] = json!(retry_after_ms);
            }
            return (StatusCode::SERVICE_UNAVAILABLE, Json(response)).into_response();
        }
    };

    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(CHAT_TIMEOUT_SECONDS))
        .build()
        .unwrap_or_default();
    let messages: Vec<Value> = body
        .messages
        .iter()
        .map(|message| json!({"role": message.role.trim(), "content": message.content}))
        .collect();
    let mut attempts: Vec<Value> = Vec::new();
    for (provider, model_id) in &candidates {
        let Some((_, base_url)) = gateways.iter().find(|(id, _)| id == provider) else {
            continue;
        };
        let started = std::time::Instant::now();
        match free_chat_completion(
            &http,
            base_url,
            model_id,
            &messages,
            body.max_tokens,
            body.temperature,
        )
        .await
        {
            Ok((text, completion_id)) => {
                let latency = started.elapsed().as_secs_f64() * 1000.0;
                router.mark_success(provider, latency, now);
                if let Err(error) = save_router_state(&ledger, &router).await {
                    return error;
                }
                let _ = journal(
                    &ledger,
                    ROUTER_STATE,
                    ROUTER_STATE_ID,
                    "free_chat_success",
                    json!({
                        "provider": provider,
                        "model": model_id,
                        "latency_ms": (latency * 100.0).round() / 100.0,
                    }),
                )
                .await;
                return ok(json!({
                    "text": text,
                    "provider": provider,
                    "model": model_id,
                    "completion_id": completion_id,
                    "latency_ms": (latency * 100.0).round() / 100.0,
                    "attempts": attempts,
                }));
            }
            Err(error) => {
                router.mark_failure(provider, &error, now, now_secs);
                attempts.push(json!({"provider": provider, "model": model_id, "error": error}));
            }
        }
    }
    if let Err(error) = save_router_state(&ledger, &router).await {
        return error;
    }
    let _ = journal(
        &ledger,
        ROUTER_STATE,
        ROUTER_STATE_ID,
        "free_chat_exhausted",
        json!({
            "attempts": attempts.len(),
        }),
    )
    .await;
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({
            "error": "every eligible free provider attempt failed; the cooldowns now reflect the observed failures",
            "attempts": attempts,
        })),
    )
        .into_response()
}

/// The documented model ids per provider, from Phoenix's bundled catalog
/// (Alpha carries the same list in its gateway specs).
fn documented_models(
    state: &AppState,
    gateways: &[(String, String)],
) -> BTreeMap<String, Vec<String>> {
    let mut documented = BTreeMap::new();
    if let Ok(catalog) = state.config.model_catalog() {
        for entry in catalog {
            if entry.category != "keyless_free" {
                continue;
            }
            documented.insert(
                entry.id.clone(),
                entry
                    .models
                    .iter()
                    .map(|model| model.model_id.clone())
                    .collect(),
            );
        }
    }
    for (id, _) in gateways {
        documented.entry(id.clone()).or_default();
    }
    documented
}

/// `POST /api/models/free/sync` — Alpha's `free_models_sync_tick`: a forced
/// discovery refresh for every configured keyless provider with inconclusive
/// probe marks, plus the durable sync stamp. Schedule this through a durable
/// scheduled job to make it daily.
async fn free_sync(State(state): State<AppState>, principal: Principal) -> Response {
    if !state
        .auth
        .allows(&principal, Permission::new(Resource::Models, Action::Admin))
    {
        return crate::api_error(
            StatusCode::FORBIDDEN,
            "provider administration permission is required to sync the free catalog",
        );
    }
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let gateways = match keyless_providers(&state) {
        Ok(gateways) => gateways,
        Err(response) => return response,
    };
    if gateways.is_empty() {
        return crate::api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "no keyless free providers are configured",
        );
    }
    let mut router = match load_router_state(&ledger).await {
        Ok(state) => state,
        Err(response) => return response,
    };
    let agent = state.agent.clone();
    // Owned ids: the probe futures must not borrow `gateways`, which is read
    // again for the response counts.
    let gateway_ids: Vec<String> = gateways.iter().map(|(id, _)| id.clone()).collect();
    let probes = futures_util::stream::iter(gateway_ids)
        .map(|id| {
            let agent = agent.clone();
            async move {
                let discovery = tokio::time::timeout(
                    Duration::from_secs(12),
                    agent.discover_provider_models_for(&id),
                )
                .await;
                (id, discovery)
            }
        })
        .buffer_unordered(8)
        .collect::<Vec<_>>()
        .await;
    let checked_at = crate::routes::iso_now();
    let mut discovered = 0usize;
    let mut errors = Vec::new();
    for (provider, result) in probes {
        let outcome = match result {
            Err(_) => (
                false,
                Vec::new(),
                Some("discovery timed out after 12 seconds".to_string()),
            ),
            Ok(None) => (
                false,
                Vec::new(),
                Some("provider is configured but absent from the active model router".to_string()),
            ),
            Ok(Some(discovery)) => {
                let models = discovery
                    .models
                    .into_iter()
                    .filter(|model| !model.id.is_empty() && model.id.len() <= 256)
                    .take(200)
                    .map(|model| model.id)
                    .collect::<Vec<_>>();
                let ok = discovery.ok;
                if let Some(error) = discovery.error.as_ref().filter(|_| !ok) {
                    errors.push(format!("{provider}: {error}"));
                }
                (ok, models, discovery.error.filter(|_| !ok))
            }
        };
        if outcome.0 {
            discovered += 1;
        }
        router.mark_discovery(
            &provider,
            outcome.0,
            outcome.1,
            outcome.2,
            checked_at.clone(),
        );
    }
    let now_secs = chrono::Utc::now().timestamp();
    router.last_sync_at = Some(now_secs);
    if let Err(error) = save_router_state(&ledger, &router).await {
        return error;
    }
    let _ = journal(
        &ledger,
        ROUTER_STATE,
        ROUTER_STATE_ID,
        "free_catalog_synced",
        json!({
            "discovered": discovered,
            "providers": gateways.len(),
            "errors": errors.len(),
        }),
    )
    .await;
    ok(json!({
        "ok": errors.is_empty(),
        "discovered": discovered,
        "providers": gateways.len(),
        "errors": errors,
        "last_sync_at": now_secs,
        "note": "schedule this endpoint through a durable scheduled job for a daily cadence; no internal scheduler runs it",
    }))
}

/// `GET /api/models/free/router` — the router's own view: ranked eligible
/// candidates under the current cooldowns, plus the `alpha-free`-style
/// available-models projection Alpha's model list augments with.
async fn free_router_view(State(state): State<AppState>, principal: Principal) -> Response {
    if !state
        .auth
        .allows(&principal, Permission::new(Resource::Models, Action::Read))
    {
        return crate::api_error(StatusCode::FORBIDDEN, "model read permission is required");
    }
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match router_projection(&state, &ledger).await {
        Ok(view) => ok(view),
        Err(response) => response,
    }
}

/// The router projection shared by the dedicated view and the free catalog:
/// per-provider health under the current cooldowns, the ranked eligible
/// candidates, and the sync stamp.
pub(super) async fn router_projection(
    state: &AppState,
    ledger: &std::sync::Arc<dyn phoenix_storage_surrealdb::CapabilityLedger>,
) -> Result<Value, Response> {
    let gateways = match keyless_providers(state) {
        Ok(gateways) => gateways,
        Err(response) => return Err(response),
    };
    let order: Vec<String> = gateways.iter().map(|(id, _)| id.clone()).collect();
    let documented = documented_models(state, &gateways);
    let router = match load_router_state(ledger).await {
        Ok(state) => state,
        Err(response) => return Err(response),
    };
    let now = chrono::Utc::now().timestamp_millis() as f64 / 1000.0;
    let candidates = match router.candidates("auto", None, &order, &documented, now) {
        Ok(candidates) => json!({
            "eligible_candidates": candidates
                .into_iter()
                .map(|(provider, model)| json!({"provider": provider, "model": model}))
                .collect::<Vec<_>>(),
        }),
        Err(unavailable) => {
            let (reason, retry_after_ms) = match &unavailable {
                FreeRouterUnavailable::AllCoolingDown {
                    count,
                    retry_after_seconds,
                } => (
                    format!(
                        "all {count} free provider candidate(s) are cooling down after failures"
                    ),
                    Some((retry_after_seconds * 1000.0).round() as u64),
                ),
                FreeRouterUnavailable::ModelNotOffered { model } => (
                    format!("model '{model}' is not offered by any reachable free provider"),
                    None,
                ),
                FreeRouterUnavailable::NoDiscovery => (
                    "no free provider candidates: discovery has not succeeded for any provider yet"
                        .to_string(),
                    None,
                ),
            };
            json!({
                "eligible_candidates": [],
                "unavailable_reason": reason,
                "retry_after_ms": retry_after_ms,
            })
        }
    };
    let due_for_sync = router
        .last_sync_at
        .is_none_or(|stamp| now_secs() - stamp >= DAILY_SYNC_SECONDS);
    let providers: Vec<Value> = order
        .iter()
        .map(|name| {
            let state = router.providers.get(name);
            json!({
                "name": name,
                "healthy": state.and_then(|state| state.healthy),
                "eligible": state
                    .map(|state| state.healthy != Some(false) && state.cooldown_until <= now && !state.models.is_empty())
                    .unwrap_or(false),
                "discovery_ok": state.and_then(|state| state.discovery_ok),
                "discovery_error": state.and_then(|state| state.last_error.clone()),
                "last_checked": state.and_then(|state| state.last_checked.clone()),
                "last_success": state.and_then(|state| state.last_success),
                "last_error": state.and_then(|state| state.last_error.clone()),
                "consecutive_failures": state.map(|state| state.consecutive_failures),
                "cooldown_until": state.map(|state| state.cooldown_until).filter(|until| *until > now),
                "latency_ms": state.and_then(|state| state.latency_ms),
                "model_count": state.map(|state| state.models.len()),
                "models": state.map(|state| state.models.iter().take(25).cloned().collect::<Vec<_>>()).unwrap_or_default(),
                "source_labels": ["live_discovery", "router_state"],
            })
        })
        .collect();
    Ok(json!({
        "provider_order": order,
        "router_providers": providers,
        "eligible_candidates": candidates.get("eligible_candidates").cloned().unwrap_or(json!([])),
        "unavailable_reason": candidates.get("unavailable_reason").cloned().unwrap_or(Value::Null),
        "retry_after_ms": candidates.get("retry_after_ms").cloned().unwrap_or(Value::Null),
        "last_sync_at": router.last_sync_at,
        "due_for_sync": due_for_sync,
        "sync_endpoint": "/api/models/free/sync",
        "chat_endpoint": "/api/models/free/chat",
        "ttl_seconds": CATALOG_TTL_SECONDS,
        "cooldown": {"base_seconds": COOLDOWN_BASE_SECONDS, "max_seconds": COOLDOWN_MAX_SECONDS, "jitter": COOLDOWN_JITTER},
        "health_values": "true=observed chat success, false=observed chat failure, null=not measured",
        "disclaimer": "Keyless provider discovery is not a promise of free pricing or availability. Do not send secrets to anonymous endpoints.",
    }))
}

fn now_secs() -> i64 {
    chrono::Utc::now().timestamp()
}

/// Absorb one round of discovery outcomes into the durable router state.
///
/// The legacy probe route and the sync route share this so both feed the same
/// cooldowns; a failed probe is inconclusive exactly like a failed sync pass.
pub(super) async fn absorb_discovery(
    ledger: &std::sync::Arc<dyn phoenix_storage_surrealdb::CapabilityLedger>,
    outcomes: &[(String, bool, Vec<String>, Option<String>)],
) -> Result<(), Response> {
    if outcomes.is_empty() {
        return Ok(());
    }
    let mut router = load_router_state(ledger).await?;
    let checked_at = crate::routes::iso_now();
    for (provider, ok, models, error) in outcomes {
        router.mark_discovery(
            provider,
            *ok,
            models.clone(),
            error.clone(),
            checked_at.clone(),
        );
    }
    save_router_state(ledger, &router).await
}

/// The free-router routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/models/free/chat", post(free_chat))
        .route("/api/models/free/sync", post(free_sync))
        .route("/api/models/free/router", get(free_router_view))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state_with(
        name: &str,
        healthy: Option<bool>,
        failures: u32,
        cooldown_until: f64,
        models: &[&str],
    ) -> FreeRouterState {
        let mut state = FreeRouterState::default();
        let entry = FreeProviderState {
            healthy,
            consecutive_failures: failures,
            cooldown_until,
            models: models.iter().map(|model| (*model).to_string()).collect(),
            ..Default::default()
        };
        state.providers.insert(name.to_string(), entry);
        state
    }

    fn order(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_string()).collect()
    }

    #[test]
    fn a_chat_success_resets_health_and_cooldown() {
        let mut state = state_with("a", Some(false), 3, 999.0, &["m1"]);
        state.mark_success("a", 123.456, 10.0);
        let entry = &state.providers["a"];
        assert_eq!(entry.healthy, Some(true));
        assert_eq!(entry.consecutive_failures, 0);
        assert_eq!(entry.cooldown_until, 0.0);
        assert_eq!(entry.latency_ms, Some(123.46));
    }

    #[test]
    fn failures_double_the_cooldown_up_to_the_ceiling() {
        let mut state = FreeRouterState::default();
        let now = 1000.0;
        state.mark_failure("a", "boom", now, now as i64);
        let first = state.providers["a"].cooldown_until - now;
        state.mark_failure("a", "boom", now, now as i64);
        let second = state.providers["a"].cooldown_until - now;
        assert!(first > 0.0 && first <= COOLDOWN_MAX_SECONDS);
        assert!(
            second > first * 1.5,
            "the window must grow: {first} then {second}"
        );
        for _ in 0..20 {
            state.mark_failure("a", "boom", now, now as i64);
        }
        let capped = state.providers["a"].cooldown_until - now;
        assert!(capped <= COOLDOWN_MAX_SECONDS * (1.0 + COOLDOWN_JITTER) + 1.0);
    }

    #[test]
    fn an_inconclusive_probe_never_proves_death() {
        let mut state = state_with("a", None, 0, 0.0, &["m1"]);
        state.mark_discovery(
            "a",
            false,
            Vec::new(),
            Some("catalog refused".into()),
            "t".into(),
        );
        assert_eq!(state.providers["a"].healthy, None);
        let mut state = state_with("a", Some(true), 0, 0.0, &["m1"]);
        state.mark_discovery("a", false, Vec::new(), None, "t".into());
        assert_eq!(
            state.providers["a"].healthy,
            Some(true),
            "an observed success is not revoked by a probe"
        );
    }

    #[test]
    fn candidates_rank_health_then_order_and_skip_cooldowns() {
        let mut state = FreeRouterState::default();
        let mut a = FreeProviderState {
            healthy: Some(false),
            cooldown_until: 10_000.0,
            ..Default::default()
        };
        a.models = vec!["am".to_string()];
        state.providers.insert("a".to_string(), a);
        let mut b = FreeProviderState {
            healthy: Some(true),
            ..Default::default()
        };
        b.models = vec!["bm".to_string()];
        state.providers.insert("b".to_string(), b);
        let mut c = FreeProviderState::default();
        c.models = vec!["cm".to_string()];
        state.providers.insert("c".to_string(), c);
        let order = order(&["a", "b", "c"]);
        let pairs = state
            .candidates("auto", None, &order, &BTreeMap::new(), 0.0)
            .expect("candidates");
        // `a` is cooling down and skipped; healthy `b` outranks unmeasured `c`
        // even though `a` is first in the configured order.
        assert_eq!(
            pairs,
            vec![
                ("b".to_string(), "bm".to_string()),
                ("c".to_string(), "cm".to_string()),
            ]
        );
    }

    #[test]
    fn all_cooling_down_reports_the_earliest_retry() {
        let mut state = FreeRouterState::default();
        let mut a = FreeProviderState {
            cooldown_until: 2_000.0,
            ..Default::default()
        };
        a.models = vec!["am".to_string()];
        state.providers.insert("a".to_string(), a);
        let mut b = FreeProviderState {
            cooldown_until: 1_500.0,
            ..Default::default()
        };
        b.models = vec!["bm".to_string()];
        state.providers.insert("b".to_string(), b);
        let order = order(&["a", "b"]);
        let error = state
            .candidates("auto", None, &order, &BTreeMap::new(), 1_000.0)
            .expect_err("everything is cooling down");
        match error {
            FreeRouterUnavailable::AllCoolingDown {
                count,
                retry_after_seconds,
            } => {
                assert_eq!(count, 2);
                assert!((retry_after_seconds - 500.0).abs() < 1.0);
            }
            other => panic!("wrong unavailability: {other:?}"),
        }
    }

    #[test]
    fn a_targeted_model_prefix_selects_the_provider() {
        let mut state = FreeRouterState::default();
        let mut a = FreeProviderState::default();
        a.models = vec!["am".to_string(), "am2".to_string()];
        state.providers.insert("a".to_string(), a);
        let order = order(&["a"]);
        let pairs = state
            .candidates("free:a:am2", None, &order, &BTreeMap::new(), 0.0)
            .expect("candidates");
        assert_eq!(pairs, vec![("a".to_string(), "am2".to_string())]);
    }

    #[test]
    fn an_unoffered_model_is_an_honest_refusal() {
        let state = state_with("a", None, 0, 0.0, &["am"]);
        let order = order(&["a"]);
        let error = state
            .candidates("nope", None, &order, &BTreeMap::new(), 0.0)
            .expect_err("the model is not offered");
        assert!(
            matches!(error, FreeRouterUnavailable::ModelNotOffered { model } if model == "nope")
        );
    }

    #[test]
    fn a_documented_model_outranks_the_discovered_order() {
        let state = state_with("a", None, 0, 0.0, &["first", "second", "third"]);
        let mut documented = BTreeMap::new();
        documented.insert("a".to_string(), vec!["third".to_string()]);
        let order = order(&["a"]);
        let pairs = state
            .candidates("auto", None, &order, &documented, 0.0)
            .expect("candidates");
        assert_eq!(pairs, vec![("a".to_string(), "third".to_string())]);
    }
}
