//! Model capability routes that compose the configured model router.

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use std::time::Instant;

use crate::{AppState, Principal};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/models/moa", get(moa_status))
        .route("/api/models/moa/run", post(run_moa))
        .route("/api/models/discovery", get(discover_models))
        .route("/api/models/discovery/refresh", post(refresh_models))
}

#[derive(Debug, Deserialize)]
struct MoaRequest {
    prompt: String,
    candidate_models: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct DiscoveryQuery {
    provider: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RefreshRequest {
    provider: Option<String>,
}

async fn discover_models(
    State(state): State<AppState>,
    principal: Principal,
    Query(query): Query<DiscoveryQuery>,
) -> Response {
    if !state.auth.allows(
        &principal,
        phoenix_security::identity::Permission::new(
            phoenix_security::identity::Resource::Models,
            phoenix_security::identity::Action::Read,
        ),
    ) {
        return crate::api_error(StatusCode::FORBIDDEN, "model read permission is required");
    }
    if let Some(provider) = query.provider.as_deref() {
        let Some(configured) = state
            .config
            .providers
            .iter()
            .find(|item| item.id == provider)
        else {
            return crate::api_error(StatusCode::BAD_REQUEST, "configured provider not found");
        };
        if !configured.enabled {
            return crate::api_error(StatusCode::CONFLICT, "configured provider is disabled");
        }
    }
    let discovered = if let Some(provider) = query.provider.as_deref() {
        state
            .agent
            .discover_provider_models_for(provider)
            .await
            .into_iter()
            .collect()
    } else {
        state.agent.discover_provider_models().await
    };
    let providers = discovered
        .into_iter()
        .filter(|item| {
            query
                .provider
                .as_deref()
                .is_none_or(|provider| item.provider == provider)
        })
        .map(|item| provider_discovery_json(&state, item))
        .collect::<Vec<_>>();
    Json(json!({"providers": providers, "supported": discovery_supported_fields()})).into_response()
}

async fn refresh_models(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<RefreshRequest>,
) -> Response {
    if !state.auth.allows(
        &principal,
        phoenix_security::identity::Permission::new(
            phoenix_security::identity::Resource::Providers,
            phoenix_security::identity::Action::Admin,
        ),
    ) {
        return crate::api_error(
            StatusCode::FORBIDDEN,
            "provider administration permission is required",
        );
    }
    if let Some(provider) = body.provider.as_deref() {
        if !state
            .config
            .providers
            .iter()
            .any(|item| item.id == provider && item.enabled)
        {
            return crate::api_error(
                StatusCode::BAD_REQUEST,
                "enabled configured provider not found",
            );
        }
    }
    let discovered = if let Some(provider) = body.provider.as_deref() {
        state
            .agent
            .discover_provider_models_for(provider)
            .await
            .into_iter()
            .collect()
    } else {
        state.agent.discover_provider_models().await
    };
    let providers = discovered
        .into_iter()
        .filter(|item| {
            body.provider
                .as_deref()
                .is_none_or(|provider| item.provider == provider)
        })
        .map(|item| provider_discovery_json(&state, item))
        .collect::<Vec<_>>();
    Json(json!({"providers": providers, "supported": discovery_supported_fields()})).into_response()
}

/// Adapt the provider's real catalog fields without guessing capabilities, pricing, or
/// endpoint limits that its discovery protocol did not return.
fn provider_discovery_json(
    state: &AppState,
    item: phoenix_models::ProviderModelDiscovery,
) -> Value {
    let fetched_at = item.ok.then(|| chrono::Utc::now().to_rfc3339());
    let models = item
        .models
        .iter()
        .map(|model| {
            let config = state.config.models.iter().find(|config| {
                config.provider == item.provider
                    && (config.model == model.id
                        || config.id == model.id
                        || config.aliases.iter().any(|alias| alias == &model.id))
            });
            let has_capability = |names: &[&str]| {
                model.capabilities.iter().any(|capability| {
                    names
                        .iter()
                        .any(|name| capability.eq_ignore_ascii_case(name))
                })
            };
            let configured_capability =
                |select: fn(&phoenix_core::Capabilities) -> phoenix_core::CapabilityState| {
                    config
                        .and_then(|config| config.capabilities.as_ref())
                        .and_then(|capabilities| match select(capabilities) {
                            phoenix_core::CapabilityState::Supported => Some(true),
                            phoenix_core::CapabilityState::Unsupported => Some(false),
                            phoenix_core::CapabilityState::Unknown
                            | phoenix_core::CapabilityState::NotVerified => None,
                        })
                };
            let vision = configured_capability(|caps| caps.image_input)
                .or_else(|| has_capability(&["vision", "image_input"]).then_some(true));
            let thinking = configured_capability(|caps| caps.reasoning)
                .or_else(|| has_capability(&["reasoning", "thinking"]).then_some(true));
            let configured_input_price = config
                .map(|config| config.pricing.input_per_million)
                .filter(|price| price.is_finite() && *price > 0.0);
            let configured_output_price = config
                .map(|config| config.pricing.output_per_million)
                .filter(|price| price.is_finite() && *price > 0.0);
            let is_free = if configured_input_price.is_some() || configured_output_price.is_some() {
                Some(false)
            } else {
                None
            };
            json!({
                "id": model.id,
                "name": config
                    .filter(|config| !config.display_name.trim().is_empty())
                    .map(|config| config.display_name.as_str()),
                "context_length": model.context_window,
                "endpoint_context_length": Value::Null,
                "endpoint_max_completion_tokens": Value::Null,
                "supports_vision": vision,
                "supports_thinking": thinking,
                "reasoning_efforts": Value::Null,
                "supported_parameters": Value::Null,
                "input_price_per_million": configured_input_price,
                "output_price_per_million": configured_output_price,
                "is_free": is_free,
                "configured": config.is_some(),
            })
        })
        .collect::<Vec<_>>();
    let error = item.error;
    json!({
        "provider": item.provider,
        "ok": item.ok,
        "error": error,
        // Discovery currently performs a live query per request; the timestamp is therefore
        // the actual observation time, not a cache timestamp.
        "fetched_at": fetched_at,
        "age_seconds": if item.ok { Some(0) } else { None::<u64> },
        "stale": false,
        "source_url": Value::Null,
        "model_count": if item.ok { Some(models.len()) } else { None::<usize> },
        // Current provider adapters do not return authoritative free-tier metadata.
        "free_count": Value::Null,
        "models": models,
    })
}

fn discovery_supported_fields() -> Value {
    json!({
        "catalog": "Live provider model-list endpoint",
        "context_length": "Returned only when the provider endpoint publishes it",
        "capabilities": "Returned only when the provider endpoint publishes recognized capability flags",
        "pricing": "Current provider adapters do not publish pricing; positive operator-configured model rates are returned when available. Zero/unset rates remain unknown",
        "cache": "No catalog cache is configured; fetched_at is the live observation time",
    })
}

async fn moa_status(State(state): State<AppState>, principal: Principal) -> Response {
    if !state.auth.allows(
        &principal,
        phoenix_security::identity::Permission::new(
            phoenix_security::identity::Resource::Models,
            phoenix_security::identity::Action::Read,
        ),
    ) {
        return crate::api_error(StatusCode::FORBIDDEN, "model read permission is required");
    }
    Json(json!({
        "capability_id": "moa_engine",
        "engine": {
            "name": "Phoenix MixtureEngine",
            "enabled": true,
            "max_advisors": 8,
            "aggregation": "redacted independent perspectives followed by a synthesis call",
        },
        "engine_error": null,
        "command": null,
        "command_error": "The /moa command handler is not registered in Phoenix; use POST /api/models/moa/run.",
        "limits": {"max_advisors": 8, "max_reference_chars": 32768},
        "limits_error": null,
        "orchestrator": {
            "name": "Phoenix MixtureEngine",
            "mode": "parallel_independent_candidates_then_synthesis",
            "candidate_calls_are_independent": true,
            "preserves_failed_candidates": true,
        },
        "redaction": {
            "enabled": true,
            "implementation": "phoenix_core::redact",
            "applied_to_prompt_candidates_synthesis_and_provider_errors": true,
        },
        "tool": {
            "name": "moa_multi_model_reasoning",
            "registered": state.tools.specs().iter().any(|tool| tool.name == "moa_multi_model_reasoning"),
        },
        "default_model": state.config.default_model,
    }))
    .into_response()
}

async fn run_moa(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<MoaRequest>,
) -> Response {
    if !state.auth.allows(
        &principal,
        phoenix_security::identity::Permission::new(
            phoenix_security::identity::Resource::Models,
            phoenix_security::identity::Action::Execute,
        ),
    ) {
        return crate::api_error(
            StatusCode::FORBIDDEN,
            "model execution permission is required",
        );
    }
    if body.prompt.trim().is_empty() {
        return crate::api_error(StatusCode::BAD_REQUEST, "prompt must not be empty");
    }
    let agent = state
        .agent
        .clone()
        .with_memory_owner(&crate::memory_owner_for_principal(&principal));
    let started = Instant::now();
    match agent
        .run_mixture(&body.prompt, &body.candidate_models)
        .await
    {
        Ok((mixture, consensus, synthesis_error)) => {
            let candidates = mixture
                .perspectives
                .iter()
                .map(|perspective| {
                    json!({
                        "model_name": perspective.model,
                        "success": perspective.ok,
                        "response": perspective.content,
                        "error": perspective.error,
                        "duration_ms": perspective.duration_ms,
                    })
                })
                .collect::<Vec<_>>();
            let evidence_kind = if mixture.answered == 0 {
                "failed"
            } else {
                "real"
            };
            let evidence_note = if mixture.answered == 0 {
                "Every configured model call failed; no generated perspectives or consensus are available."
            } else if synthesis_error.is_some() {
                "Phoenix generated and redacted perspectives, but the synthesis call failed; consensus_response is empty."
            } else if mixture.failed > 0 {
                "Phoenix generated the successful perspectives and synthesis; failed perspectives remain visible in the response."
            } else {
                "Phoenix generated all perspectives and the synthesis using configured providers."
            };
            Json(json!({
                "prompt": mixture.question,
                "consensus_response": consensus.unwrap_or_default(),
                "candidates": candidates,
                "candidate_models": mixture.perspectives.iter().map(|item| item.model.clone()).collect::<Vec<_>>(),
                "total_duration_ms": started.elapsed().as_millis().min(u64::MAX as u128) as u64,
                "evidence_kind": evidence_kind,
                "evidence_note": evidence_note,
                "synthesis_error": synthesis_error,
                "answered": mixture.answered,
                "failed": mixture.failed,
                "redactions": mixture.redactions,
            }))
            .into_response()
        }
        Err(error) => {
            let status = match &error {
                phoenix_core::PhoenixError::Invalid(_) => StatusCode::BAD_REQUEST,
                phoenix_core::PhoenixError::Unavailable(_) => StatusCode::SERVICE_UNAVAILABLE,
                _ => StatusCode::BAD_GATEWAY,
            };
            crate::api_error(status, error.public_message())
        }
    }
}
