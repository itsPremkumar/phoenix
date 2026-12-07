//! `phoenix.config.models` — plugin seam for the runtime model configuration.
//!
//! Wave 2 surface (docs/PROFESSIONAL_MODEL_CONFIG_ARCHITECTURE.md §5.4 and the
//! Hermes addendum in that section). This module owns no loader: the typed
//! service and its atomic snapshot live in `phoenix_config::model_config`; the
//! plugin publishes that handle and its HTTP/health surface to the host.
//!
//! Two deliberate constraints are documented here so they are not silently
//! "fixed" by creating a second source of truth:
//!
//! * The SDK only accepts route namespaces below
//!   `/api/plugins/<plugin-id>/` (`phoenix-plugin-sdk/src/routes.rs`:
//!   `ApiRouteContribution::describe`). The canonical operator-facing paths
//!   (`/api/config/models`, `/api/config/models/reload`) are therefore **not**
//!   registered through `PluginContext::register_route`; they are mounted by
//!   the CLI host with [`canonical_router`] (see
//!   `phoenix-cli/src/server/serve.rs`). Registering the canonical paths as a
//!   plugin namespace would be rejected at activation time and break startup.
//! * The route contribution carries a real `axum::Router`, not a descriptor.
//!   `phoenix-api-kernel::PluginApiRoutes::from_contribution` downcasts the
//!   contributed router to `axum::Router`, so an optional contribution with a
//!   foreign type would be reported as an unsupported router type and mark
//!   the plugin failed. The contribution is still optional: an unsupported
//!   backend never blocks host startup.

use std::sync::Arc;

use async_trait::async_trait;
use axum::{
    extract::State,
    http::StatusCode,
    routing::{get, post},
    Json, Router,
};
use serde_json::{json, Value};

use phoenix_config::model_config::{
    HealthStatus, LoadStatus, ModelConfigHandle, MODEL_CONFIG_SERVICE, MODEL_CONFIG_SERVICE_NAME,
};
use phoenix_plugins::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};

/// Stable plugin identity. Keep in sync with the plugin-format ledger.
pub const ID: &str = "phoenix.config.models";

/// Canonical read surface documented in §11 of the architecture plan.
pub const MODELS_ROUTE: &str = "/api/config/models";
/// Canonical reload surface documented in §5.3 and §11.
pub const RELOAD_ROUTE: &str = "/api/config/models/reload";

/// SDK-bound namespace. `phoenix_plugins::ApiRouteContribution` rejects any
/// namespace outside `/api/plugins/<plugin-id>/`, so this is the only namespace
/// this plugin may legally contribute.
pub const ROUTE_NAMESPACE: &str = "/api/plugins/phoenix.config.models/v1";

/// Read capability offered by the plugin manifest.
pub const CAPABILITY_READ: &str = "config.models.read";
/// Reload capability offered by the plugin manifest.
pub const CAPABILITY_RELOAD: &str = "config.models.reload";

/// Declaration of the two HTTP surfaces owned by this plugin. The router is
/// built from [`router`]; this struct is kept as the stable, typed declaration
/// used by the plugin-format ledger and by host-side route aliasing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelConfigRoutes {
    pub get_models: &'static str,
    pub post_reload: &'static str,
}

impl ModelConfigRoutes {
    pub const fn new() -> Self {
        Self {
            get_models: MODELS_ROUTE,
            post_reload: RELOAD_ROUTE,
        }
    }
}

impl Default for ModelConfigRoutes {
    fn default() -> Self {
        Self::new()
    }
}

/// Build the one runtime handle from the loader in `phoenix-config`.
///
/// The loader is memoized, so this reuses the snapshot `Config::load` already
/// built earlier in the same process instead of parsing the authority again.
/// A missing or invalid configuration is **never** fatal: the empty snapshot
/// stays installed and `LoadStatus` records `NoConfig`/`Rejected`, so legacy
/// configuration keeps serving requests while the operator fixes the files.
pub fn load_handle() -> Arc<ModelConfigHandle> {
    let handle = ModelConfigHandle::from_env_cached();
    if !handle.status().is_applied() {
        tracing::warn!(
            status = handle.status().as_str(),
            "runtime model config is not applied; continuing with legacy configuration"
        );
    }
    Arc::new(handle)
}

/// Plugin that publishes the additive runtime model-config service.
pub struct ModelConfigPlugin {
    manifest: PluginManifest,
    handle: Arc<ModelConfigHandle>,
}

impl ModelConfigPlugin {
    /// Build the service from discovery. Invalid or missing config is reported
    /// through `LoadStatus`/`HealthStatus` and never fails host startup.
    pub fn new() -> Self {
        Self::with_handle(load_handle())
    }

    /// Construct around an already-built handle (composition/test injection).
    /// `activate()` is the single place that registers this handle with the
    /// composition context through `register_service_key`.
    pub fn with_handle(handle: Arc<ModelConfigHandle>) -> Self {
        let mut manifest = PluginManifest::new(ID, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(PluginCategory::new("config", "models"));
        manifest.capabilities = vec![CAPABILITY_READ.into(), CAPABILITY_RELOAD.into()];
        manifest
            .requested_permissions
            .insert("services.register".into());
        manifest
            .requested_permissions
            .insert("routes.register".into());
        Self { manifest, handle }
    }

    pub fn handle(&self) -> &Arc<ModelConfigHandle> {
        &self.handle
    }
}

impl Default for ModelConfigPlugin {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone)]
struct ModelConfigState {
    handle: Arc<ModelConfigHandle>,
}

/// Router contributed at [`ROUTE_NAMESPACE`]. The three routes are relative to
/// that namespace (`/health`, `/models`, `/reload`).
pub fn router(handle: Arc<ModelConfigHandle>) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/models", get(models))
        .route("/reload", post(reload))
        .with_state(ModelConfigState { handle })
}

/// Canonical operator-facing aliases, mounted at the root of the API router by
/// the CLI host. The paths are absolute because the SDK forbids contributing
/// them as a plugin namespace.
pub fn canonical_router(handle: Arc<ModelConfigHandle>) -> Router {
    Router::new()
        .route(MODELS_ROUTE, get(models))
        .route(RELOAD_ROUTE, post(reload))
        .with_state(ModelConfigState { handle })
}

async fn health(State(state): State<ModelConfigState>) -> (StatusCode, Json<Value>) {
    let status = state.handle.status();
    let health = state.handle.health();
    let payload = json!({
        "plugin": ID,
        "status": status.as_str(),
        "health": health.as_str(),
        "generation": status.generation(),
    });
    (StatusCode::OK, Json(payload))
}

async fn models(State(state): State<ModelConfigState>) -> Json<Value> {
    let snapshot = state.handle.snapshot();
    let status = state.handle.status();
    let catalog = snapshot.catalog.as_ref();
    let issues = match &status {
        LoadStatus::Rejected { issues, .. } => issues.clone(),
        _ => Vec::new(),
    };
    Json(json!({
        "version": snapshot.version,
        "generation": snapshot.generation,
        "status": status.as_str(),
        "health": state.handle.health().as_str(),
        "model_count": catalog.len(),
        "models": catalog.models().values().collect::<Vec<_>>(),
        "aliases": catalog.aliases(),
        "providers": catalog.providers(),
        "provenance": snapshot.provenance,
        "issues": issues,
    }))
}

async fn reload(State(state): State<ModelConfigState>) -> Json<Value> {
    let report = state.handle.reload();
    let status = &report.status;
    let issues = match status {
        LoadStatus::Rejected { issues, .. } => issues.clone(),
        _ => Vec::new(),
    };
    Json(json!({
        "status": status.as_str(),
        "generation": report.generation,
        "changed_paths": report.changed_paths,
        "elapsed_ms": report.elapsed.as_millis() as u64,
        "issues": issues,
    }))
}

/// Pure mapping used by `health_check` so every status is testable without IO.
fn health_error(status: HealthStatus) -> Option<String> {
    match status {
        HealthStatus::Applied => None,
        HealthStatus::Degraded => {
            Some("model config is degraded; the last-good snapshot is still applied".into())
        }
        HealthStatus::NoConfig => Some("model config has no applicable configuration".into()),
    }
}

#[async_trait]
impl PhoenixPlugin for ModelConfigPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        // Typed service key. Equivalent to the string-key form
        // `context.register_service("phoenix.model-config", self.handle.clone());`
        // recorded in the plugin-format ledger: same name, same handle type.
        // This is the only registration of the service; composition calls it
        // once during plugin activation.
        context
            .register_service_key(&MODEL_CONFIG_SERVICE, self.handle.clone())
            .map_err(|error| error.to_string())?;

        // SDK-bound namespace only. Canonical paths are aliased by serve.rs
        // with `canonical_router`, not contributed here: `ApiRouteContribution`
        // rejects any namespace outside `/api/plugins/<plugin-id>/`.
        // The contribution stays optional so an unsupported router backend
        // cannot stop host startup.
        context
            .register_route(ROUTE_NAMESPACE, router(self.handle.clone()))
            .map_err(|error| error.to_string())
    }

    async fn health_check(&self) -> Result<(), String> {
        match health_error(self.handle.health()) {
            None => Ok(()),
            Some(reason) => Err(format!("{reason} ({})", self.handle.status().as_str())),
        }
    }
}

/// Service name as published in the ledger.
pub fn service_name() -> &'static str {
    MODEL_CONFIG_SERVICE_NAME
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, http::Request};
    use phoenix_config::model_config::ModelConfig;
    use phoenix_plugins::{
        ApiRouteContribution, ContextBackend, ErasedService, PluginActivation, PluginError,
    };
    use std::any::TypeId;
    use std::collections::BTreeSet;
    use std::sync::Mutex;
    use tokio_util::sync::CancellationToken;
    use tower::ServiceExt;

    fn plugin() -> ModelConfigPlugin {
        let handle = Arc::new(ModelConfigHandle::new(ModelConfig::empty()));
        ModelConfigPlugin::with_handle(handle)
    }

    /// Recording SDK backend: the SDK's `for_test` backend does not supervise
    /// route contributions, so a small backend is used to observe both seams.
    #[derive(Clone, Default)]
    struct RecordingBackend {
        services: Arc<Mutex<Vec<(String, TypeId, ErasedService)>>>,
        routes: Arc<Mutex<Vec<ApiRouteContribution>>>,
    }

    impl ContextBackend for RecordingBackend {
        fn register_service(
            &self,
            name: String,
            type_id: TypeId,
            value: ErasedService,
        ) -> Result<(), PluginError> {
            let mut services = self
                .services
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            if services.iter().any(|(registered, registered_type, _)| {
                registered == &name && *registered_type == type_id
            }) {
                return Err(PluginError::DuplicateService {
                    service: name,
                    owner: ID.into(),
                });
            }
            services.push((name, type_id, value));
            Ok(())
        }

        fn register_tool(
            &self,
            _tool: Arc<dyn phoenix_plugins::PhoenixTool>,
            _spec: phoenix_core::ToolSpec,
        ) -> Result<(), PluginError> {
            Err(PluginError::InvalidManifest(
                "the recording backend does not register tools".into(),
            ))
        }

        fn service(&self, name: &str, type_id: TypeId) -> Result<ErasedService, PluginError> {
            let services = self
                .services
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            services
                .iter()
                .find(|(registered, registered_type, _)| {
                    registered == name && *registered_type == type_id
                })
                .map(|(_, _, value)| value.clone())
                .ok_or_else(|| PluginError::MissingService {
                    service: name.into(),
                })
        }

        fn tool_names(&self) -> Vec<String> {
            Vec::new()
        }

        fn cancellation(&self) -> CancellationToken {
            CancellationToken::new()
        }

        fn register_route(&self, contribution: ApiRouteContribution) -> Result<(), PluginError> {
            self.routes
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .push(contribution);
            Ok(())
        }
    }

    #[test]
    fn plugin_id_and_manifest_surface_are_stable() {
        let manifest = plugin().manifest();
        assert_eq!(manifest.id, "phoenix.config.models");
        assert_eq!(manifest.category.as_ref().unwrap().category, "config");
        assert_eq!(manifest.category.as_ref().unwrap().subcategory, "models");
        assert_eq!(
            manifest.capabilities,
            vec!["config.models.read", "config.models.reload"]
        );
        assert_eq!(
            manifest.requested_permissions,
            ["services.register", "routes.register"]
                .into_iter()
                .map(String::from)
                .collect::<BTreeSet<_>>()
        );
    }

    #[test]
    fn routes_service_and_health_contract_do_not_drift() {
        assert_eq!(MODELS_ROUTE, "/api/config/models");
        assert_eq!(RELOAD_ROUTE, "/api/config/models/reload");
        assert_eq!(ROUTE_NAMESPACE, "/api/plugins/phoenix.config.models/v1");
        assert_eq!(MODEL_CONFIG_SERVICE.name(), "phoenix.model-config");
        assert_eq!(service_name(), "phoenix.model-config");
        let routes = ModelConfigRoutes::new();
        assert_eq!(routes.get_models, MODELS_ROUTE);
        assert_eq!(routes.post_reload, RELOAD_ROUTE);
        assert_eq!(routes, ModelConfigRoutes::default());
    }

    #[test]
    fn health_status_mapping_is_total() {
        assert_eq!(health_error(HealthStatus::Applied), None);
        assert!(health_error(HealthStatus::Degraded).is_some());
        assert!(health_error(HealthStatus::NoConfig).is_some());
    }

    #[tokio::test]
    async fn activate_registers_the_service_once_with_a_real_router() {
        let backend = Arc::new(RecordingBackend::default());
        let activation = PluginActivation {
            grants: ["services.register", "routes.register"]
                .into_iter()
                .map(String::from)
                .collect(),
            ..Default::default()
        };
        let context = PluginContext::from_backend(ID, activation, backend.clone());
        let plugin = plugin();

        plugin
            .activate(context.clone())
            .await
            .expect("first activation succeeds");

        let services = backend
            .services
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        assert_eq!(
            services
                .iter()
                .map(|(name, type_id, _)| (name.as_str(), *type_id))
                .collect::<Vec<_>>(),
            vec![(
                MODEL_CONFIG_SERVICE.name(),
                TypeId::of::<ModelConfigHandle>()
            )],
            "the typed service key must be registered exactly once"
        );
        drop(services);

        let routes = backend
            .routes
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        assert_eq!(routes.len(), 1);
        assert_eq!(routes[0].namespace(), ROUTE_NAMESPACE);
        assert!(
            routes[0].downcast_router::<Router>().is_some(),
            "phoenix-api-kernel must be able to downcast the contribution to axum::Router"
        );
        drop(routes);

        let second = plugin.activate(context).await;
        assert!(
            second.is_err(),
            "a second activation must not register the service twice"
        );
    }

    #[tokio::test]
    async fn plugin_router_serves_health_models_and_reload() {
        let handle = Arc::new(ModelConfigHandle::new(ModelConfig::empty()));
        let app = router(handle);

        let health = app
            .clone()
            .oneshot(
                Request::get("/health")
                    .body(Body::empty())
                    .expect("build health request"),
            )
            .await
            .expect("health response");
        assert_eq!(health.status(), StatusCode::OK);
        let health_body: Value = serde_json::from_slice(
            &axum::body::to_bytes(health.into_body(), 64 * 1024)
                .await
                .expect("health body"),
        )
        .expect("health json");
        assert_eq!(health_body["plugin"], ID);
        assert!(health_body["status"].is_string());

        let models = app
            .clone()
            .oneshot(
                Request::get("/models")
                    .body(Body::empty())
                    .expect("build models request"),
            )
            .await
            .expect("models response");
        assert_eq!(models.status(), StatusCode::OK);
        let models_body: Value = serde_json::from_slice(
            &axum::body::to_bytes(models.into_body(), 64 * 1024)
                .await
                .expect("models body"),
        )
        .expect("models json");
        assert!(models_body["models"].is_array());
        assert!(models_body["aliases"].is_object());

        let reload = app
            .oneshot(
                Request::post("/reload")
                    .body(Body::empty())
                    .expect("build reload request"),
            )
            .await
            .expect("reload response");
        assert_eq!(reload.status(), StatusCode::OK);
        let reload_body: Value = serde_json::from_slice(
            &axum::body::to_bytes(reload.into_body(), 64 * 1024)
                .await
                .expect("reload body"),
        )
        .expect("reload json");
        assert!(reload_body["status"].is_string());
    }

    #[tokio::test]
    async fn canonical_router_aliases_the_operator_paths() {
        let handle = Arc::new(ModelConfigHandle::new(ModelConfig::empty()));
        let app = canonical_router(handle);

        let models = app
            .clone()
            .oneshot(
                Request::get(MODELS_ROUTE)
                    .body(Body::empty())
                    .expect("build canonical models request"),
            )
            .await
            .expect("canonical models response");
        assert_eq!(models.status(), StatusCode::OK);

        let reload = app
            .oneshot(
                Request::post(RELOAD_ROUTE)
                    .body(Body::empty())
                    .expect("build canonical reload request"),
            )
            .await
            .expect("canonical reload response");
        assert_eq!(reload.status(), StatusCode::OK);
    }

    /// BUG-08: `Config::load` already parses the authority before serve starts,
    /// so the plugin handle must reuse that memoized snapshot instead of
    /// paying for a second full parse during boot. A fresh `reload()` on an
    /// empty handle builds a distinct catalog; the cached load shares it.
    #[test]
    fn load_handle_reuses_the_snapshot_loaded_at_boot() {
        let boot =
            phoenix_config::model_config::load().expect("the tracked model authority must load");
        let handle = load_handle();
        assert!(
            Arc::ptr_eq(&boot.catalog, &handle.snapshot().catalog),
            "load_handle must reuse the boot snapshot, not rebuild the authority"
        );
    }
}
