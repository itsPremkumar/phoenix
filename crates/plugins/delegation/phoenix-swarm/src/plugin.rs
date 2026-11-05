//! Plugin-host adapter for the existing swarm domain implementation.
//!
//! This is intentionally an adapter, not a second swarm implementation: identity,
//! leases, messaging, planning, replay, and persistence remain the services in this
//! crate. Applications register this plugin with the normal Phoenix plugin host.

use std::sync::Arc;

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::Value;

use phoenix_plugins::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};

use crate::config::SwarmConfig;
use crate::storage::SwarmStore;

/// Typed plugin-host service carrying the configured swarm persistence contract.
///
/// The wrapper lets plugins retrieve the trait-object store through `PluginContext`
/// without exposing database credentials or a second connection factory.
pub struct SwarmStoreService(pub Arc<dyn SwarmStore>);

/// Validated operational limits for the host's Swarm API and services. Database
/// endpoint/namespace settings are intentionally excluded: storage is injected by
/// the application and remains on Phoenix's selected primary database.
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SwarmPluginSettings {
    pub worker_capacity: usize,
    pub provider_concurrency: usize,
    pub task_limit: usize,
    pub lease_ttl_secs: u64,
    pub credential_ttl_secs: u64,
    pub session_heartbeat_secs: u64,
    pub session_timeout_secs: u64,
    pub max_payload_bytes: usize,
    pub message_ttl_secs: u64,
    pub replay_batch: usize,
    pub operator_activation_required: bool,
}

impl Default for SwarmPluginSettings {
    fn default() -> Self {
        let config = SwarmConfig::default();
        Self {
            worker_capacity: config.worker_capacity,
            provider_concurrency: config.provider_concurrency,
            task_limit: config.task_limit,
            lease_ttl_secs: config.lease_ttl_secs,
            credential_ttl_secs: config.credential_ttl_secs,
            session_heartbeat_secs: config.session_heartbeat_secs,
            session_timeout_secs: config.session_timeout_secs,
            max_payload_bytes: config.max_payload_bytes,
            message_ttl_secs: config.message_ttl_secs,
            replay_batch: config.replay_batch,
            operator_activation_required: config.operator_activation_required,
        }
    }
}

impl SwarmPluginSettings {
    pub fn from_value(value: &Value) -> Result<Self, String> {
        let settings = if value.is_null() {
            Self::default()
        } else {
            serde_json::from_value(value.clone())
                .map_err(|error| format!("invalid Swarm plugin settings: {error}"))?
        };
        settings.runtime_config().validate()?;
        Ok(settings)
    }

    pub fn runtime_config(&self) -> SwarmConfig {
        SwarmConfig {
            worker_capacity: self.worker_capacity,
            provider_concurrency: self.provider_concurrency,
            task_limit: self.task_limit,
            lease_ttl_secs: self.lease_ttl_secs,
            credential_ttl_secs: self.credential_ttl_secs,
            session_heartbeat_secs: self.session_heartbeat_secs,
            session_timeout_secs: self.session_timeout_secs,
            max_payload_bytes: self.max_payload_bytes,
            message_ttl_secs: self.message_ttl_secs,
            replay_batch: self.replay_batch,
            operator_activation_required: self.operator_activation_required,
            enable_surrealdb: true,
            surrealdb_endpoint: None,
            surrealdb_namespace: None,
        }
    }
}

/// Typed host service containing validated Swarm configuration.
pub struct SwarmConfigService(pub Arc<SwarmConfig>);

/// Registers Phoenix's swarm store as a managed plugin capability.
pub struct SwarmPlugin {
    manifest: PluginManifest,
    store: Arc<dyn SwarmStore>,
}

impl SwarmPlugin {
    pub const ID: &'static str = "phoenix.swarm.core";
    pub const STORE_SERVICE: &'static str = "swarm.store";
    pub const CONFIG_SERVICE: &'static str = "swarm.config";

    pub fn new(store: Arc<dyn SwarmStore>) -> Self {
        let mut manifest = PluginManifest::new(Self::ID, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(PluginCategory::new("orchestration", "swarm"));
        manifest.capabilities.extend([
            "swarm.store".into(),
            "swarm.config".into(),
            "swarm.schema.migration".into(),
        ]);
        manifest
            .requested_permissions
            .insert("services.register".into());
        #[cfg(feature = "server")]
        manifest
            .requested_permissions
            .insert("routes.register".into());
        Self { manifest, store }
    }

    pub fn store(&self) -> &Arc<dyn SwarmStore> {
        &self.store
    }
}

#[async_trait]
impl PhoenixPlugin for SwarmPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    fn validate_settings(&self, settings: &Value) -> Result<(), String> {
        SwarmPluginSettings::from_value(settings).map(|_| ())
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        let settings = SwarmPluginSettings::from_value(context.settings())?;
        let config = Arc::new(settings.runtime_config());
        self.store
            .migrate()
            .await
            .map_err(|error| error.to_string())?;
        context
            .register_service(
                Self::STORE_SERVICE,
                Arc::new(SwarmStoreService(self.store.clone())),
            )
            .map_err(|error| error.to_string())?;
        context
            .register_service(
                Self::CONFIG_SERVICE,
                Arc::new(SwarmConfigService(config.clone())),
            )
            .map_err(|error| error.to_string())?;
        #[cfg(feature = "server")]
        context
            .register_required_route(
                "/api/plugins/phoenix.swarm/v1",
                self.api_router(config)?,
            )
            .map_err(|error| error.to_string())?;
        Ok(())
    }

    /// Verify the registered backend remains reachable after activation. This is a
    /// read-only probe against the event cursor, so health checks do not alter swarm
    /// history or issue credentials as a side effect.
    async fn health_check(&self) -> Result<(), String> {
        self.store
            .next_event_seq()
            .await
            .map(|_| ())
            .map_err(|error| format!("swarm store health probe failed: {error}"))
    }
}

#[cfg(feature = "server")]
impl SwarmPlugin {
    fn api_router(&self, config: Arc<SwarmConfig>) -> Result<axum::Router, String> {
        let operator_token = std::env::var("PHOENIX_SWARM_OPERATOR_TOKEN")
            .or_else(|error| match error {
                std::env::VarError::NotPresent => Ok(generated_swarm_secret()),
                other => Err(other),
            })
            .map_err(|error| {
                format!("PHOENIX_SWARM_OPERATOR_TOKEN is not valid Unicode: {error}")
            })?;
        let identity_secret = std::env::var("PHOENIX_SWARM_IDENTITY_SECRET")
            .or_else(|error| match error {
                std::env::VarError::NotPresent => Ok(generated_swarm_secret()),
                other => Err(other),
            })
            .map_err(|error| {
                format!("PHOENIX_SWARM_IDENTITY_SECRET is not valid Unicode: {error}")
            })?;
        if identity_secret.as_bytes().len() < 32 {
            return Err("PHOENIX_SWARM_IDENTITY_SECRET must contain at least 32 bytes".into());
        }

        let state = crate::api::SwarmApiState::new(
            self.store.clone(),
            config,
            identity_secret,
        )
        .with_operator_token(operator_token.as_str())
        .map_err(|error| format!("invalid PHOENIX_SWARM_OPERATOR_TOKEN: {error}"))?;
        Ok(crate::api::plugin_router(state))
    }
}

#[cfg(feature = "server")]
fn generated_swarm_secret() -> String {
    format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::MemorySwarmStore;

    #[tokio::test]
    async fn health_check_reads_the_configured_store_without_mutating_history() {
        let store = Arc::new(MemorySwarmStore::new());
        let plugin = SwarmPlugin::new(store.clone());

        plugin.health_check().await.unwrap();
        assert_eq!(store.next_event_seq().await.unwrap(), 0);
    }

    #[test]
    fn settings_are_backward_compatible_validated_and_storage_neutral() {
        let defaults = SwarmPluginSettings::from_value(&Value::Object(Default::default())).unwrap();
        assert_eq!(
            defaults.worker_capacity,
            SwarmConfig::default().worker_capacity
        );
        assert!(defaults.runtime_config().enable_surrealdb);
        assert!(defaults.runtime_config().surrealdb_endpoint.is_none());
        assert!(
            SwarmPluginSettings::from_value(&serde_json::json!({ "replay_batch": 0 })).is_err()
        );
        assert!(SwarmPluginSettings::from_value(
            &serde_json::json!({ "operator_token": "secret" })
        )
        .is_err());
    }
}
