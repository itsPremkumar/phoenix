use std::sync::Arc;

use async_trait::async_trait;
use axum::{
    extract::{Extension, Path, State},
    http::StatusCode,
    routing::get,
    Json, Router,
};
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};
use phoenix_security::identity::{Action, Permission, Principal, RbacPolicy, Resource};
use serde_json::{json, Value};

use crate::{registry::ModelRegistry, ModelRouter};

pub struct ModelCatalogPlugin {
    manifest: PluginManifest,
    router: Arc<ModelRouter>,
    policy: Arc<RbacPolicy>,
    /// Resolved default id via `Config::default_model_id()`; adapter only.
    default_model: Option<String>,
    model_catalog: Vec<phoenix_config::ModelCatalogProvider>,
    model_configs: Vec<phoenix_config::ModelConfig>,
    configured_providers: Vec<String>,
}

impl ModelCatalogPlugin {
    pub const ID: &'static str = "phoenix.models.catalog";
    pub const SERVICE: &'static str = "phoenix.models.catalog.registry";

    pub fn new(
        config: &phoenix_config::Config,
        router: Arc<ModelRouter>,
        policy: RbacPolicy,
    ) -> Result<Self, String> {
        let mut manifest = PluginManifest::new(Self::ID, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(PluginCategory::new("models", "catalog"));
        manifest.capabilities.extend([
            "models.catalog.read".into(),
            "models.diagnostics.read".into(),
        ]);
        manifest
            .requested_permissions
            .insert("services.register".into());
        manifest
            .requested_permissions
            .insert("routes.register".into());
        Ok(Self {
            manifest,
            router,
            policy: Arc::new(policy),
            default_model: config.default_model_id().map(str::to_string),
            model_catalog: config.model_catalog()?,
            model_configs: config.models.clone(),
            configured_providers: config
                .providers
                .iter()
                .filter(|provider| provider.enabled)
                .map(|provider| provider.id.clone())
                .collect(),
        })
    }
}

#[async_trait]
impl PhoenixPlugin for ModelCatalogPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        self.router
            .verify_capabilities()
            .map_err(|mismatch| mismatch.to_string())?;
        context
            .register_service(Self::SERVICE, Arc::new(self.router.registry().clone()))
            .map_err(|error| error.to_string())?;
        context
            .register_required_route(
                "/api/plugins/phoenix.models.catalog/v1",
                create_router(
                    self.router.registry().clone(),
                    self.policy.clone(),
                    self.default_model.clone(),
                    self.model_catalog.clone(),
                    self.model_configs.clone(),
                    self.configured_providers.clone(),
                ),
            )
            .map_err(|error| error.to_string())
    }

    async fn deactivate(&self) -> Result<(), String> {
        Ok(())
    }
    async fn health_check(&self) -> Result<(), String> {
        Ok(())
    }
}

#[derive(Clone)]
struct CatalogState {
    registry: ModelRegistry,
    policy: Arc<RbacPolicy>,
    /// Resolved default id passed in by the plugin; adapter only.
    default_model: Option<String>,
    model_catalog: Arc<Vec<phoenix_config::ModelCatalogProvider>>,
    model_configs: Arc<Vec<phoenix_config::ModelConfig>>,
    configured_providers: Arc<std::collections::BTreeSet<String>>,
}

/// `default_model` is an adapter argument: callers pass the id returned by
/// `Config::default_model_id()` so the catalog never re-resolves or redefines it.
pub fn create_router(
    registry: ModelRegistry,
    policy: Arc<RbacPolicy>,
    default_model: Option<String>,
    model_catalog: Vec<phoenix_config::ModelCatalogProvider>,
    model_configs: Vec<phoenix_config::ModelConfig>,
    configured_providers: Vec<String>,
) -> Router {
    let state = CatalogState {
        registry,
        policy,
        default_model,
        model_catalog: Arc::new(model_catalog),
        model_configs: Arc::new(model_configs),
        configured_providers: Arc::new(configured_providers.into_iter().collect()),
    };
    Router::new()
        .route("/models", get(list_models))
        .route("/models/{model_id}", get(model_detail))
        .route("/providers/diagnostics", get(provider_diagnostics))
        .with_state(state)
}

fn authorized(policy: &RbacPolicy, principal: &Principal) -> bool {
    policy.allows(principal, Permission::new(Resource::Models, Action::Read))
}

async fn list_models(
    State(state): State<CatalogState>,
    Extension(principal): Extension<Principal>,
) -> Result<Json<Value>, StatusCode> {
    if !authorized(&state.policy, &principal) {
        return Err(StatusCode::FORBIDDEN);
    }
    let categories = state
        .model_catalog
        .iter()
        .map(|provider| (provider.id.as_str(), provider.category.as_str()))
        .collect::<std::collections::HashMap<_, _>>();
    let models = state.registry.all().into_iter().map(|model| {
        let configured_model = state.model_configs.iter().find(|item| item.id == model.id);
        let category = categories.get(model.provider.as_str()).copied();
        let is_free = category.is_some_and(|category| matches!(category, "keyless_free" | "recurring_free" | "free_gateway" | "trial_credits")) || model.tags.iter().any(|tag| tag.eq_ignore_ascii_case("free"));
        let input_price = (model.pricing.input_per_million.is_finite() && model.pricing.input_per_million > 0.0).then_some(model.pricing.input_per_million).or_else(|| is_free.then_some(0.0));
        let output_price = (model.pricing.output_per_million.is_finite() && model.pricing.output_per_million > 0.0).then_some(model.pricing.output_per_million).or_else(|| is_free.then_some(0.0));
        json!({
            "id": model.id, "name": model.id, "provider": model.provider,
            "model": model.upstream_model, "display_name": model.display_name,
            "description": Value::Null, "supports_thinking": configured_model.is_some_and(|item| item.supports_thinking),
            "supports_reasoning_effort": false,
            "supports_tools": match model.capabilities.tool_calling { phoenix_core::CapabilityState::Supported => Some(true), phoenix_core::CapabilityState::Unsupported => Some(false), _ => None },
            "supports_vision": match model.capabilities.image_input { phoenix_core::CapabilityState::Supported => Some(true), phoenix_core::CapabilityState::Unsupported => Some(false), _ => None },
            "context_window": model.context_window, "max_output_tokens": model.max_output_tokens,
            "input_price_per_million": input_price, "output_price_per_million": output_price,
            "reasoning_efforts": [], "default_reasoning_effort": Value::Null,
            "is_free": is_free, "quota_type": category,
            "capabilities": model.capabilities, "pricing": model.pricing, "tags": model.tags,
            "default": state.default_model.as_deref() == Some(model.id.as_str()),
            "runtime_applied": true,
        })
    }).collect::<Vec<_>>();
    Ok(Json(json!({
        "models": models, "data": models, "default_model": state.default_model,
        "reasoning_effort_levels": ["none", "minimal", "low", "medium", "high"],
        "reasoning_effort_labels": {"none":"None", "minimal":"Minimal", "low":"Low", "medium":"Medium", "high":"High"}
    })))
}

async fn model_detail(
    State(state): State<CatalogState>,
    Extension(principal): Extension<Principal>,
    Path(model_id): Path<String>,
) -> Result<Json<Value>, StatusCode> {
    if !authorized(&state.policy, &principal) {
        return Err(StatusCode::FORBIDDEN);
    }
    let model = state
        .registry
        .resolve(&model_id)
        .ok_or(StatusCode::NOT_FOUND)?;
    Ok(Json(json!({
        "id": model.id, "provider": model.provider, "model": model.upstream_model,
        "display_name": model.display_name, "context_window": model.context_window,
        "max_output_tokens": model.max_output_tokens, "capabilities": model.capabilities,
        "pricing": model.pricing, "tags": model.tags,
        "default": state.default_model.as_deref() == Some(model.id.as_str()),
        "runtime_applied": true
    })))
}

async fn provider_diagnostics(
    State(state): State<CatalogState>,
    Extension(principal): Extension<Principal>,
) -> Result<Json<Value>, StatusCode> {
    if !authorized(&state.policy, &principal) {
        return Err(StatusCode::FORBIDDEN);
    }
    let data = state.registry.all().into_iter().map(|model| json!({
        "model_id": model.id, "provider": model.provider, "upstream_model": model.upstream_model,
        "display_name": model.display_name,
        "configured": state.configured_providers.contains(&model.provider),
        "capabilities": model.capabilities, "context_window": model.context_window,
        "max_output_tokens": model.max_output_tokens, "fallbacks": model.fallbacks,
        "fallback_mode": model.fallback_mode, "pricing_configured": !model.pricing.is_zero()
    })).collect::<Vec<_>>();
    Ok(Json(
        json!({"data": data, "default_model": state.default_model}),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, http::Request};
    use phoenix_security::identity::{Principal, Role, UserId};
    use std::collections::BTreeSet;
    use tower::ServiceExt;

    fn state() -> CatalogState {
        let config = phoenix_config::Config::default();
        let providers = config.resolve_providers().unwrap();
        let model_catalog = config.model_catalog().unwrap();
        let configured_providers = config
            .providers
            .iter()
            .filter(|provider| provider.enabled)
            .map(|provider| provider.id.clone())
            .collect();
        CatalogState {
            registry: ModelRegistry::build(&config.models, &providers),
            policy: Arc::new(RbacPolicy::default_policy()),
            default_model: config.default_model_id().map(str::to_string),
            model_catalog: Arc::new(model_catalog),
            model_configs: Arc::new(config.models.clone()),
            configured_providers: Arc::new(configured_providers),
        }
    }

    #[tokio::test]
    async fn model_catalog_enforces_read_permission_and_preserves_list_contract() {
        let app = create_router(
            state().registry,
            Arc::new(RbacPolicy::default_policy()),
            None,
            phoenix_config::Config::default().model_catalog().unwrap(),
            phoenix_config::Config::default().models,
            vec![],
        );
        let forbidden = app
            .clone()
            .oneshot(
                Request::get("/models")
                    .extension(Principal::anonymous())
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(forbidden.status(), StatusCode::FORBIDDEN);

        let mut roles = BTreeSet::new();
        roles.insert(Role::Viewer);
        let allowed = app
            .oneshot(
                Request::get("/models")
                    .extension(Principal::user(UserId::new(), "viewer@example.test", roles))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(allowed.status(), StatusCode::OK);
        let body: Value = serde_json::from_slice(
            &axum::body::to_bytes(allowed.into_body(), 64 * 1024)
                .await
                .unwrap(),
        )
        .unwrap();
        assert!(body["models"].is_array());
        assert_eq!(body["models"], body["data"]);
    }

    #[tokio::test]
    async fn model_detail_returns_not_found_for_unconfigured_models() {
        let state = state();
        let app = create_router(
            state.registry,
            state.policy,
            state.default_model,
            (*state.model_catalog).clone(),
            (*state.model_configs).clone(),
            state.configured_providers.iter().cloned().collect(),
        );
        let response = app
            .oneshot(
                Request::get("/models/not-configured")
                    .extension(Principal::local_operator())
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn activation_refuses_a_registry_claim_the_adapter_refuses() {
        let mut config = phoenix_config::Config::default();
        config.providers.push(phoenix_config::ProviderConfig {
            id: "google".into(),
            kind: phoenix_core::ProviderKind::OpenAiCompatible,
            ..Default::default()
        });
        config.models.push(phoenix_config::ModelConfig {
            id: "gemini".into(),
            provider: "google".into(),
            model: "gemini-2.0-flash".into(),
            // The registry keeps this configured streaming claim, but the
            // native Gemini adapter paired below has no streaming path.
            capabilities: Some(phoenix_core::Capabilities {
                streaming: phoenix_core::CapabilityState::Supported,
                ..Default::default()
            }),
            ..Default::default()
        });
        let registry = ModelRegistry::build(&config.models, &config.providers);
        let adapter =
            crate::adapters::ProviderAdapter::new(crate::adapters::AdapterConfig::from_parts(
                "google",
                phoenix_core::ProviderKind::Gemini,
                phoenix_config::WireApi::ChatCompletions,
                "http://127.0.0.1:9",
                phoenix_security::Secret::new(""),
                1_000,
                0,
                std::collections::HashMap::new(),
            ))
            .expect("the adapter builds without a network");
        let router = Arc::new(ModelRouter::new(
            vec![Arc::new(adapter)],
            registry,
            None,
            None,
        ));
        let plugin = ModelCatalogPlugin::new(&config, router, RbacPolicy::default_policy())
            .expect("the plugin builds");

        let mut grants = BTreeSet::new();
        grants.insert("services.register".to_string());
        grants.insert("routes.register".to_string());
        let error = plugin
            .activate(PluginContext::for_test(ModelCatalogPlugin::ID, grants))
            .await
            .expect_err("activation must refuse the contradiction");
        assert!(error.contains("streaming"), "{error}");
        assert!(error.contains("google"), "{error}");
    }
}
