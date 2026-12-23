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

use std::convert::Infallible;
use std::sync::Arc;

use async_trait::async_trait;
use axum::{
    extract::{FromRequestParts, State},
    http::{request::Parts, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde_json::{json, Value};

use phoenix_config::model_config::{
    HealthStatus, LoadStatus, ModelConfigHandle, ReloadReport, MODEL_CONFIG_SERVICE,
    MODEL_CONFIG_SERVICE_NAME,
};
use phoenix_plugins::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};
use phoenix_security::identity::{Action, Permission, Principal, RbacPolicy, Resource};

/// Stable plugin identity. Keep in sync with the plugin-format ledger.
pub const ID: &str = "phoenix.config.models";

/// Host namespace of the canonical operator aliases.
///
/// The SDK only accepts `/api/plugins/<plugin-id>/...` contributions, so the
/// host mounts [`canonical_router`] under this prefix through the plugin-route
/// seam. The prefix keeps the aliases inside the API auth middleware.
pub const CANONICAL_NAMESPACE: &str = "/api/config";
/// Read surface relative to [`CANONICAL_NAMESPACE`].
pub const MODELS_SUBPATH: &str = "/models";
/// Reload surface relative to [`CANONICAL_NAMESPACE`].
pub const RELOAD_SUBPATH: &str = "/models/reload";

/// Canonical read surface documented in §11 of the architecture plan.
pub const MODELS_ROUTE: &str = "/api/config/models";
/// Canonical reload surface documented in §5.3 and §11.
pub const RELOAD_ROUTE: &str = "/api/config/models/reload";

/// Permission that authorizes reading the model configuration.
///
/// The default identity policy grants it to every role; a deployment may
/// narrow the grant in its RBAC table.
pub const READ_PERMISSION: Permission = Permission::new(Resource::Models, Action::Read);

/// Permission that authorizes reloading the model configuration.
///
/// This is the explicit config-admin grant: in the default identity policy
/// only the Owner role holds `models:admin` (Admin has every action except
/// `admin`, Operator gets `models:write` but not `models:admin`, Viewer gets
/// read only).
pub const RELOAD_PERMISSION: Permission = Permission::new(Resource::Models, Action::Admin);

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
    /// Canonical authorization policy for this surface, built once per
    /// router. The host's configured policy is not reachable from `activate()`,
    /// so the identity crate's default policy (what `AuthService` uses when no
    /// `[auth.roles]` override is configured) is the authority here.
    policy: Arc<RbacPolicy>,
}

fn config_state(handle: Arc<ModelConfigHandle>) -> ModelConfigState {
    ModelConfigState {
        handle,
        policy: Arc::new(RbacPolicy::default_policy()),
    }
}

/// Router contributed at [`ROUTE_NAMESPACE`]. The three routes are relative to
/// that namespace (`/health`, `/models`, `/reload`).
pub fn router(handle: Arc<ModelConfigHandle>) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/models", get(models))
        .route("/reload", post(reload))
        .with_state(config_state(handle))
}

/// Canonical operator-facing aliases, mounted under [`CANONICAL_NAMESPACE`] by
/// the CLI host. The paths are relative because the host nests this router at
/// that prefix; the absolute paths stay in [`MODELS_ROUTE`]/[`RELOAD_ROUTE`].
///
/// The host mounts this through the plugin-route seam so the API auth
/// middleware runs before the handlers. Each handler still authorizes the
/// caller: reading needs [`READ_PERMISSION`] and reloading the explicit
/// config-admin grant [`RELOAD_PERMISSION`].
pub fn canonical_router(handle: Arc<ModelConfigHandle>) -> Router {
    Router::new()
        .route(MODELS_SUBPATH, get(models))
        .route(RELOAD_SUBPATH, post(reload))
        .with_state(config_state(handle))
}

/// The caller resolved by the API auth middleware, or anonymous when no auth
/// layer ran (unit tests, embedded routers).
struct Caller(Principal);

impl<S: Send + Sync> FromRequestParts<S> for Caller {
    type Rejection = Infallible;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        Ok(Self(
            parts
                .extensions
                .get::<Principal>()
                .cloned()
                .unwrap_or_else(Principal::anonymous),
        ))
    }
}

/// A typed authorization failure for the model-config surface.
#[derive(Debug, Clone, PartialEq, Eq)]
enum AccessError {
    /// No authenticated principal reached the handler.
    AuthenticationRequired,
    /// The principal is authenticated but lacks the required permission.
    PermissionDenied(Permission),
}

impl IntoResponse for AccessError {
    fn into_response(self) -> Response {
        match self {
            Self::AuthenticationRequired => (
                StatusCode::UNAUTHORIZED,
                Json(json!({
                    "error": "authentication_required",
                    "detail": "authentication is required to access model configuration",
                })),
            )
                .into_response(),
            Self::PermissionDenied(permission) => (
                StatusCode::FORBIDDEN,
                Json(json!({
                    "error": "permission_denied",
                    "detail": format!("missing permission {permission}"),
                    "permission": permission.to_string(),
                })),
            )
                .into_response(),
        }
    }
}

/// Authorize one permission against the canonical RBAC policy.
///
/// [`RbacPolicy::allows`] is the same check the API host applies elsewhere: it
/// denies anonymous callers and honors both role grants and per-token scope
/// narrowing (a token scoped to `models:read` cannot inherit its owner's
/// `models:admin` grant). The deployment's configured policy is not in scope
/// where this plugin's router is built, so the default policy is used.
fn authorize(
    policy: &RbacPolicy,
    principal: &Principal,
    permission: Permission,
) -> Result<(), AccessError> {
    if !principal.is_authenticated() {
        return Err(AccessError::AuthenticationRequired);
    }
    if policy.allows(principal, permission) {
        Ok(())
    } else {
        Err(AccessError::PermissionDenied(permission))
    }
}

fn authorize_read(policy: &RbacPolicy, principal: &Principal) -> Result<(), AccessError> {
    authorize(policy, principal, READ_PERMISSION)
}

fn authorize_reload(policy: &RbacPolicy, principal: &Principal) -> Result<(), AccessError> {
    authorize(policy, principal, RELOAD_PERMISSION)
}

fn health_payload(status: &LoadStatus, health: HealthStatus, generation: u64) -> Value {
    json!({
        "plugin": ID,
        "status": status.as_str(),
        "health": health.as_str(),
        "generation": generation,
    })
}

async fn health(State(state): State<ModelConfigState>) -> (StatusCode, Json<Value>) {
    // The live snapshot generation, not the status's copy: NoConfig keeps the
    // last-good snapshot serving but carries no generation of its own.
    (
        StatusCode::OK,
        Json(health_payload(
            &state.handle.status(),
            state.handle.health(),
            state.handle.generation(),
        )),
    )
}

async fn models(State(state): State<ModelConfigState>, Caller(caller): Caller) -> Response {
    if let Err(error) = authorize_read(&state.policy, &caller) {
        return error.into_response();
    }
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
    .into_response()
}

/// What a reload request achieved, in operator terms.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReloadState {
    /// The candidate was validated and installed; the generation advanced.
    Applied,
    /// The candidate was not installed but a last-good snapshot keeps
    /// serving; the change is pending a corrected candidate.
    Pending,
    /// The candidate was not installed and no last-good snapshot exists: the
    /// process still serves its boot configuration, so a restart after the
    /// authority is fixed is the reliable recovery.
    RestartRequired,
}

impl ReloadState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Applied => "applied",
            Self::Pending => "pending",
            Self::RestartRequired => "restart_required",
        }
    }

    pub const fn restart_required(self) -> bool {
        matches!(self, Self::RestartRequired)
    }
}

/// Truthful state of a reload attempt.
///
/// `previous_generation` is the generation the handle served before the
/// attempt; a rejected candidate keeps it. A failed reload with a last-good
/// snapshot is `Pending` (the snapshot keeps serving), while one without any
/// snapshot is `RestartRequired` (only the boot configuration is live).
fn reload_state(status: &LoadStatus, previous_generation: u64) -> ReloadState {
    match status {
        LoadStatus::Applied { .. } => ReloadState::Applied,
        LoadStatus::Rejected {
            kept_generation, ..
        } if *kept_generation > 0 => ReloadState::Pending,
        LoadStatus::Rejected { .. } => ReloadState::RestartRequired,
        LoadStatus::NoConfig { .. } if previous_generation > 0 => ReloadState::Pending,
        LoadStatus::NoConfig { .. } => ReloadState::RestartRequired,
    }
}

/// Build the reload response. `status`/`generation`/`changed_paths`/`issues`
/// keep their existing meaning; `state` and `restart_required` add the
/// truthful outcome, and `previous_generation` makes a kept generation
/// explicit.
fn reload_payload(report: &ReloadReport, previous_generation: u64) -> Value {
    let state = reload_state(&report.status, previous_generation);
    let issues = match &report.status {
        LoadStatus::Rejected { issues, .. } => issues.clone(),
        LoadStatus::NoConfig { reason } => vec![reason.clone()],
        LoadStatus::Applied { .. } => Vec::new(),
    };
    json!({
        "status": report.status.as_str(),
        "state": state.as_str(),
        "restart_required": state.restart_required(),
        "generation": report.generation,
        "previous_generation": previous_generation,
        "changed_paths": report.changed_paths,
        "elapsed_ms": report.elapsed.as_millis() as u64,
        "issues": issues,
    })
}

/// `dry_run` from an optional JSON body. An absent or shapeless body means a
/// real reload, so the existing bodyless POST keeps its meaning.
fn dry_run_requested(body: Option<&Json<Value>>) -> bool {
    body.and_then(|Json(value)| value.get("dry_run"))
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// Validation-only reload response.
///
/// The candidate was exercised on a detached probe, so the live handle was
/// never written: the live generation is echoed unchanged and "applied" is
/// never claimed, whatever the probe's own status says.
fn dry_run_payload(report: &ReloadReport, generation: u64) -> Value {
    let (state, issues) = match &report.status {
        LoadStatus::Applied { .. } => ("validated", Vec::new()),
        LoadStatus::Rejected { issues, .. } => ("rejected", issues.clone()),
        LoadStatus::NoConfig { reason } => ("rejected", vec![reason.clone()]),
    };
    json!({
        "status": state,
        "state": state,
        "dry_run": true,
        "applied": false,
        "restart_required": false,
        "generation": generation,
        "previous_generation": generation,
        "changed_paths": report.changed_paths,
        "elapsed_ms": report.elapsed.as_millis() as u64,
        "issues": issues,
    })
}

async fn reload(
    State(state): State<ModelConfigState>,
    Caller(caller): Caller,
    body: Option<Json<Value>>,
) -> Response {
    if let Err(error) = authorize_reload(&state.policy, &caller) {
        return error.into_response();
    }
    let previous_generation = state.handle.generation();
    if dry_run_requested(body.as_ref()) {
        // Validate on a probe seeded with the live snapshot: the candidate
        // goes through the same discovery/parse/validate path, but the live
        // handle is never written, so a validation request cannot mutate the
        // served configuration.
        let probe = ModelConfigHandle::new(state.handle.snapshot());
        let report = probe.reload();
        return Json(dry_run_payload(&report, previous_generation)).into_response();
    }
    let report = state.handle.reload();
    Json(reload_payload(&report, previous_generation)).into_response()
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
    use axum::{
        body::Body,
        http::{Method, Request},
    };
    use phoenix_config::model_config::ModelConfig;
    use phoenix_plugins::{
        ApiRouteContribution, ContextBackend, ErasedService, PluginActivation, PluginError,
    };
    use phoenix_security::identity::Role;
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

        {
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
        }

        {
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
        }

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
                    .extension(Principal::local_operator())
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
                    .extension(Principal::local_operator())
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
        assert!(reload_body["state"].is_string());
    }

    #[tokio::test]
    async fn canonical_router_aliases_the_operator_paths() {
        let handle = Arc::new(ModelConfigHandle::new(ModelConfig::empty()));
        let app = Router::new().nest(CANONICAL_NAMESPACE, canonical_router(handle));

        let models = app
            .clone()
            .oneshot(
                Request::get(MODELS_ROUTE)
                    .extension(Principal::local_operator())
                    .body(Body::empty())
                    .expect("build canonical models request"),
            )
            .await
            .expect("canonical models response");
        assert_eq!(models.status(), StatusCode::OK);

        let reload = app
            .oneshot(
                Request::post(RELOAD_ROUTE)
                    .extension(Principal::local_operator())
                    .body(Body::empty())
                    .expect("build canonical reload request"),
            )
            .await
            .expect("canonical reload response");
        assert_eq!(reload.status(), StatusCode::OK);
    }

    fn principal_with(roles: &[Role]) -> Principal {
        Principal::user(
            phoenix_security::identity::UserId::new(),
            "user@example.invalid",
            roles.iter().copied().collect(),
        )
    }

    fn policy() -> RbacPolicy {
        RbacPolicy::default_policy()
    }

    /// Mount both published reload aliases: the canonical operator path and the
    /// SDK namespace contributed by the plugin.
    fn both_surfaces(handle: Arc<ModelConfigHandle>) -> Router {
        Router::new()
            .nest(CANONICAL_NAMESPACE, canonical_router(handle.clone()))
            .nest(ROUTE_NAMESPACE, router(handle))
    }

    async fn call(
        app: &Router,
        method: Method,
        path: &str,
        principal: Option<Principal>,
    ) -> StatusCode {
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .body(Body::empty())
            .expect("build request");
        if let Some(principal) = principal {
            request.extensions_mut().insert(principal);
        }
        app.clone()
            .oneshot(request)
            .await
            .expect("router response")
            .status()
    }

    #[test]
    fn reload_requires_the_explicit_config_admin_grant() {
        let policy = policy();
        assert_eq!(
            authorize_reload(&policy, &Principal::anonymous()),
            Err(AccessError::AuthenticationRequired)
        );
        for role in [Role::Viewer, Role::Operator, Role::Admin] {
            assert_eq!(
                authorize_reload(&policy, &principal_with(&[role])),
                Err(AccessError::PermissionDenied(RELOAD_PERMISSION)),
                "{role} must not reload model configuration: only models:admin may"
            );
        }
        assert_eq!(
            authorize_reload(&policy, &principal_with(&[Role::Owner])),
            Ok(()),
            "the owner holds the config-admin grant"
        );
    }

    #[test]
    fn reading_requires_authentication_but_no_admin_grant() {
        let policy = policy();
        assert_eq!(
            authorize_read(&policy, &Principal::anonymous()),
            Err(AccessError::AuthenticationRequired)
        );
        for role in [Role::Owner, Role::Admin, Role::Operator, Role::Viewer] {
            assert_eq!(
                authorize_read(&policy, &principal_with(&[role])),
                Ok(()),
                "{role} may read the model configuration in the default policy"
            );
        }
    }

    #[test]
    fn a_scope_narrowed_token_cannot_reload() {
        let policy = policy();
        let mut principal = principal_with(&[Role::Owner]);
        principal.scopes.insert("models:read".to_string());
        assert_eq!(authorize_read(&policy, &principal), Ok(()));
        assert_eq!(
            authorize_reload(&policy, &principal),
            Err(AccessError::PermissionDenied(RELOAD_PERMISSION)),
            "a token scoped to read must not inherit the owner's reload grant"
        );
    }

    #[tokio::test]
    async fn every_reload_alias_denies_anonymous_and_readers_without_changing_the_models() {
        for path in [
            RELOAD_ROUTE.to_string(),
            format!("{ROUTE_NAMESPACE}/reload"),
        ] {
            let handle = Arc::new(ModelConfigHandle::new(ModelConfig::empty()));
            let app = both_surfaces(handle.clone());
            let before = handle.generation();

            assert_eq!(
                call(&app, Method::POST, &path, None).await,
                StatusCode::UNAUTHORIZED,
                "{path}: anonymous"
            );
            for role in [Role::Viewer, Role::Operator, Role::Admin] {
                assert_eq!(
                    call(&app, Method::POST, &path, Some(principal_with(&[role]))).await,
                    StatusCode::FORBIDDEN,
                    "{path}: {role} is not a config-admin"
                );
            }
            assert_eq!(
                handle.generation(),
                before,
                "{path}: a denied caller must not change the model configuration"
            );
            assert_eq!(handle.status(), LoadStatus::Applied { generation: before });
        }
    }

    #[tokio::test]
    async fn every_models_read_alias_requires_authentication_but_not_admin() {
        let handle = Arc::new(ModelConfigHandle::new(ModelConfig::empty()));
        let app = both_surfaces(handle);
        for path in [
            MODELS_ROUTE.to_string(),
            format!("{ROUTE_NAMESPACE}/models"),
        ] {
            assert_eq!(
                call(&app, Method::GET, &path, None).await,
                StatusCode::UNAUTHORIZED,
                "{path}: anonymous"
            );
            for role in [Role::Owner, Role::Admin, Role::Operator, Role::Viewer] {
                assert_eq!(
                    call(&app, Method::GET, &path, Some(principal_with(&[role]))).await,
                    StatusCode::OK,
                    "{path}: {role} may read"
                );
            }
        }
    }

    #[tokio::test]
    async fn config_admin_reload_advances_the_generation() {
        let handle = Arc::new(ModelConfigHandle::new(ModelConfig::empty()));
        let before = handle.generation();
        let app = router(handle.clone());

        let reload = app
            .oneshot(
                Request::post("/reload")
                    .extension(principal_with(&[Role::Owner]))
                    .body(Body::empty())
                    .expect("build owner reload request"),
            )
            .await
            .expect("owner reload response");
        assert_eq!(reload.status(), StatusCode::OK);
        let body: Value = serde_json::from_slice(
            &axum::body::to_bytes(reload.into_body(), 64 * 1024)
                .await
                .expect("reload body"),
        )
        .expect("reload json");

        assert_eq!(body["status"], "applied");
        assert_eq!(body["state"], "applied");
        assert_eq!(body["previous_generation"], before);
        assert_eq!(body["generation"], before + 1);
        assert_eq!(handle.generation(), before + 1);
        assert_eq!(
            handle.snapshot().generation,
            before + 1,
            "the served snapshot, not only the report, must carry the new generation"
        );
    }

    #[tokio::test]
    async fn a_dry_run_validates_without_changing_the_live_generation() {
        let handle = Arc::new(ModelConfigHandle::new(ModelConfig::empty()));
        let before = handle.generation();
        let app = router(handle.clone());

        let response = app
            .oneshot(
                Request::post("/reload")
                    .extension(principal_with(&[Role::Owner]))
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"dry_run":true}"#))
                    .expect("build dry-run request"),
            )
            .await
            .expect("dry-run response");
        assert_eq!(response.status(), StatusCode::OK);
        let body: Value = serde_json::from_slice(
            &axum::body::to_bytes(response.into_body(), 64 * 1024)
                .await
                .expect("dry-run body"),
        )
        .expect("dry-run json");

        assert_eq!(body["dry_run"], true);
        assert_eq!(body["applied"], false);
        assert_eq!(
            body["generation"], before,
            "the live generation is echoed unchanged"
        );
        assert!(
            matches!(body["state"].as_str(), Some("validated" | "rejected")),
            "a dry run reports validation only: {}",
            body["state"]
        );
        assert_eq!(
            handle.generation(),
            before,
            "a dry run must never change the served configuration"
        );
        assert_eq!(handle.status(), LoadStatus::Applied { generation: before });
    }

    #[test]
    fn a_dry_run_payload_never_claims_applied() {
        let paths = vec![std::path::PathBuf::from("models.toml")];
        let now = std::time::SystemTime::now();

        let validated =
            ReloadReport::new(LoadStatus::Applied { generation: 5 }, paths.clone(), now);
        let payload = dry_run_payload(&validated, 4);
        assert_eq!(payload["state"], "validated");
        assert_eq!(payload["status"], "validated");
        assert_eq!(payload["applied"], false);
        assert_eq!(payload["dry_run"], true);
        assert_eq!(
            payload["generation"], 4,
            "the live generation is echoed unchanged"
        );

        let rejected = ReloadReport::new(
            LoadStatus::Rejected {
                issues: vec!["alias collision".into()],
                kept_generation: 4,
            },
            paths,
            now,
        );
        let payload = dry_run_payload(&rejected, 4);
        assert_eq!(payload["state"], "rejected");
        assert_eq!(payload["applied"], false);
        assert_eq!(payload["issues"][0], "alias collision");
    }

    #[test]
    fn health_reports_the_live_generation_not_the_status_copy() {
        // NoConfig carries no generation of its own, but the last-good
        // snapshot is still serving: health must report the live generation.
        let payload = health_payload(
            &LoadStatus::NoConfig {
                reason: "gone".into(),
            },
            HealthStatus::NoConfig,
            7,
        );
        assert_eq!(payload["status"], "no_config");
        assert_eq!(payload["generation"], 7);
    }

    #[test]
    fn reload_reporting_covers_pending_applied_and_restart_required() {
        let paths = vec![std::path::PathBuf::from("models.toml")];
        let now = std::time::SystemTime::now();

        let applied = ReloadReport::new(LoadStatus::Applied { generation: 3 }, paths.clone(), now);
        let payload = reload_payload(&applied, 2);
        assert_eq!(payload["state"], "applied");
        assert_eq!(payload["status"], "applied");
        assert_eq!(payload["generation"], 3);
        assert_eq!(payload["previous_generation"], 2);
        assert_eq!(payload["restart_required"], false);
        assert_eq!(payload["issues"], json!([]));

        let rejected = ReloadReport::new(
            LoadStatus::Rejected {
                issues: vec!["alias collision".into()],
                kept_generation: 2,
            },
            paths.clone(),
            now,
        );
        let payload = reload_payload(&rejected, 2);
        assert_eq!(payload["state"], "pending");
        assert_eq!(payload["status"], "rejected");
        assert_eq!(payload["generation"], 2, "the last-good generation stays");
        assert_eq!(payload["issues"][0], "alias collision");
        assert_eq!(payload["restart_required"], false);
        assert_eq!(payload["changed_paths"][0], "models.toml");

        let rejected_without_snapshot = ReloadReport::new(
            LoadStatus::Rejected {
                issues: vec!["alias collision".into()],
                kept_generation: 0,
            },
            paths.clone(),
            now,
        );
        let payload = reload_payload(&rejected_without_snapshot, 0);
        assert_eq!(payload["state"], "restart_required");
        assert_eq!(payload["restart_required"], true);

        let unavailable = ReloadReport::new(
            LoadStatus::NoConfig {
                reason: "no source found".into(),
            },
            paths,
            now,
        );
        assert_eq!(
            reload_payload(&unavailable, 4)["state"],
            "pending",
            "a last-good snapshot keeps serving"
        );
        assert_eq!(
            reload_payload(&unavailable, 0)["state"],
            "restart_required",
            "without any snapshot only the boot configuration is live"
        );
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
