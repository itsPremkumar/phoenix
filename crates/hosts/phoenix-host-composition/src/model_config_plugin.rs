//! `phoenix.config.models` — plugin seam for the runtime model configuration.
//!
//! Additive Wave 1 surface (docs/PROFESSIONAL_MODEL_CONFIG_ARCHITECTURE.md
//! §5.4 and the Hermes addendum in that section). This module owns no loader:
//! the typed service and its atomic snapshot live in
//! `phoenix_config::model_config`; the plugin only publishes that handle and
//! the HTTP/health surface to the host.
//!
//! Two deliberate constraints are documented here so they are not silently
//! "fixed" by creating a second source of truth:
//!
//! * The plugin SDK only accepts route namespaces below
//!   `/api/plugins/<plugin-id>/`. The canonical operator-facing paths
//!   (`/api/config/models`, `/api/config/models/reload`) are therefore carried
//!   as declarations on [`ModelConfigRoutes`] and must be aliased/mounted by
//!   the API host in a later wave. Registering the canonical paths as a plugin
//!   namespace would be rejected by `ApiRouteContribution::describe` at
//!   activation time and would break host startup.
//! * The route contribution carries a typed descriptor rather than an axum
//!   `Router` because `phoenix-host-composition` does not depend on axum. A
//!   later wave must replace the descriptor with a real router (and add the
//!   axum dependency) before the endpoints can answer over HTTP. The
//!   contribution is optional so this seam never blocks host startup.

use std::sync::Arc;

use async_trait::async_trait;

use phoenix_config::model_config::{
    HealthStatus, ModelConfig, ModelConfigHandle, MODEL_CONFIG_SERVICE, MODEL_CONFIG_SERVICE_NAME,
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

/// Declaration of the two HTTP surfaces owned by this plugin. It is carried by
/// the optional route contribution and is the single place a later wave reads
/// when it builds the real axum router.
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

/// Plugin that publishes the additive runtime model-config service.
pub struct ModelConfigPlugin {
    manifest: PluginManifest,
    handle: Arc<ModelConfigHandle>,
}

impl ModelConfigPlugin {
    /// Build the service from discovery. Invalid or missing config is reported
    /// through `LoadStatus`/`HealthStatus` and never fails host startup.
    pub fn new() -> Self {
        let handle = ModelConfigHandle::new(Self::empty_snapshot());
        // Reconcile the initial `Applied { generation: 0 }` status with the
        // real discovery outcome. This reuses the one loader in phoenix-config;
        // it does not parse config here.
        let _report = handle.reload();
        Self::with_handle(Arc::new(handle))
    }

    /// Construct around an already-built handle (composition/test injection).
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

    /// Empty, non-authoritative snapshot used only as the initial placeholder
    /// before `reload()` reconciles the status. No model facts are encoded in
    /// Rust.
    fn empty_snapshot() -> ModelConfig {
        ModelConfig {
            version: 0,
            catalog: Arc::new(Default::default()),
            operator: Arc::new(Default::default()),
            provenance: Default::default(),
            generation: 0,
        }
    }
}

impl Default for ModelConfigPlugin {
    fn default() -> Self {
        Self::new()
    }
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
        // Typed service key. This is equivalent to the string-key form
        // `context.register_service("phoenix.model-config", self.handle.clone());`
        // recorded in the plugin-format ledger: same name, same handle type.
        context
            .register_service_key(&MODEL_CONFIG_SERVICE, self.handle.clone())
            .map_err(|error| error.to_string())?;

        // Wave 2 wiring plan (recorded in the plugin-format ledger; these are
        // documentation only, not executed here):
        //   context.register_required_route("/api/config/models", get_router);
        //   context.register_required_route("/api/config/models/reload", post_router);
        //   context.register_required_route(ROUTE_NAMESPACE, router);
        // The SDK binds plugin surfaces under /api/plugins/<id>/, so the
        // canonical GET /api/config/models and POST /api/config/models/reload
        // paths are declared on the contribution and aliased by the host later.
        // Optional contribution: an unsupported router type must never stop the
        // host from starting while this seam is being wired.
        context
            .register_route(ROUTE_NAMESPACE, ModelConfigRoutes::new())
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

    fn plugin() -> ModelConfigPlugin {
        let handle = Arc::new(ModelConfigHandle::new(ModelConfigPlugin::empty_snapshot()));
        ModelConfigPlugin::with_handle(handle)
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
                .collect::<std::collections::BTreeSet<_>>()
        );
    }

    #[test]
    fn routes_service_and_health_contract_do_not_drift() {
        assert_eq!(MODELS_ROUTE, "/api/config/models");
        assert_eq!(RELOAD_ROUTE, "/api/config/models/reload");
        assert_eq!(
            ROUTE_NAMESPACE,
            "/api/plugins/phoenix.config.models/v1"
        );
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
}
