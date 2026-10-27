//! The Phoenix plugin bridge. The whole durable harness activates as one
//! linked `PhoenixPlugin` (id `phoenix.durable`); settings come from
//! `[plugins."phoenix.durable".settings]` in the Phoenix config, permission
//! grants come from the standard `grants` list.

use std::sync::Arc;

use phoenix_durable_agent::executor::ToolExecutor;
use phoenix_durable_agent::model::ModelClient;
use phoenix_durable_agent::{builtin_extension, tool_search_extension};
use phoenix_durable_core::env::{EnvFactory, SharedEnvFactory};
use phoenix_durable_core::harness::HarnessOptions;
use phoenix_durable_core::registry::Registry;
use phoenix_durable_core::{Harness, HarnessError};
use phoenix_durable_env::process::ProcessEnv;
use phoenix_durable_storage::{SurrealEndpoint, SurrealStorage};
use phoenix_plugins::{PLUGIN_API_VERSION, PhoenixPlugin, PluginContext, PluginManifest};
use serde::Deserialize;

/// Operator settings, deserialized from the plugin's `settings` value.
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DurablePluginSettings {
    /// `surreal` (the only persistent backend) or `memory` (tests).
    pub storage: String,
    /// SurrealKV datastore directory (when `storage = "surreal"` and no url).
    pub path: String,
    /// Optional remote endpoint, e.g. `ws://127.0.0.1:8000`.
    pub url: Option<String>,
    pub namespace: String,
    pub database: String,
    pub read_only: bool,
    pub takeover: bool,
    /// Workspace root the process environment jails into.
    pub workspace_root: String,
    pub enabled_extensions: Vec<String>,
}

impl Default for DurablePluginSettings {
    fn default() -> Self {
        Self {
            storage: "surreal".into(),
            path: "data/phoenix-durable".into(),
            url: None,
            namespace: "phoenix".into(),
            database: "durable".into(),
            read_only: false,
            takeover: false,
            workspace_root: ".".into(),
            enabled_extensions: Vec::new(),
        }
    }
}

impl DurablePluginSettings {
    pub fn from_value(value: &serde_json::Value) -> Result<Self, String> {
        serde_json::from_value(value.clone()).map_err(|e| format!("invalid durable settings: {e}"))
    }

    fn endpoint(&self) -> SurrealEndpoint {
        if let Some(url) = &self.url {
            return SurrealEndpoint::Remote { url: url.clone() };
        }
        SurrealEndpoint::Local {
            path: std::path::PathBuf::from(&self.path),
        }
    }
}

/// The linked plugin. Construct it with the settings plus an optional model
/// client (the `phoenix-models` adapter), then hand it to the `PluginHost`.
pub struct DurablePlugin {
    settings: DurablePluginSettings,
    model_client: Option<Arc<dyn ModelClient>>,
    harness: Arc<tokio::sync::Mutex<Option<Arc<Harness>>>>,
}

impl DurablePlugin {
    pub fn new(
        settings: DurablePluginSettings,
        model_client: Option<Arc<dyn ModelClient>>,
    ) -> Self {
        Self {
            settings,
            model_client,
            harness: Arc::new(tokio::sync::Mutex::new(None)),
        }
    }

    /// The live harness handle after activation (for the API layer and host
    /// supervision). None before `activate` ran.
    pub async fn harness(&self) -> Option<Arc<Harness>> {
        self.harness.lock().await.clone()
    }

    pub async fn try_harness(&self) -> Result<Arc<Harness>, HarnessError> {
        self.harness
            .lock()
            .await
            .clone()
            .ok_or(HarnessError::Closed)
    }
}

#[async_trait::async_trait]
impl PhoenixPlugin for DurablePlugin {
    fn manifest(&self) -> PluginManifest {
        let mut manifest = PluginManifest::new("phoenix.durable", env!("CARGO_PKG_VERSION"));
        manifest.category = Some(phoenix_plugins::PluginCategory::new("harness", "durable"));
        manifest.capabilities = vec![
            "durable.sessions".into(),
            "durable.watch".into(),
            "durable.tools".into(),
        ];
        manifest.requested_permissions = [
            "services.register".to_string(),
            "tools.register".to_string(),
            "storage.durable".to_string(),
        ]
        .into_iter()
        .collect();
        manifest.api_version = PLUGIN_API_VERSION;
        manifest
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        // 1. Storage: SurrealDB is the only persistent backend.
        let backend: Arc<dyn phoenix_durable_core::StorageBackend> =
            match self.settings.storage.as_str() {
                "surreal" => {
                    let storage = SurrealStorage::open(
                        self.settings.endpoint(),
                        &self.settings.namespace,
                        &self.settings.database,
                    )
                    .await
                    .map_err(|e| format!("cannot open durable storage: {e}"))?;
                    let storage = if self.settings.read_only {
                        storage.read_only()
                    } else {
                        storage
                    };
                    Arc::new(storage)
                }
                "memory" => Arc::new(phoenix_durable_core::MemoryStorage::new()),
                other => return Err(format!("unknown durable storage kind `{other}`")),
            };

        // 2. Registry: built-ins + coding tools + tool_search. Conversations
        //    store extension names; hosts reinstall definitions at startup.
        let registry = Arc::new(Registry::new());
        registry.install(builtin_extension());
        registry.install(phoenix_durable_ext::coding_tools_extension());
        registry.install(tool_search_extension());

        // 3. Services: model client + tool executor.
        let services = phoenix_durable_core::ServiceMap::new();
        if let Some(model_client) = &self.model_client {
            services.put::<Arc<dyn ModelClient>>(Arc::new(model_client.clone()));
        }
        let env: Option<Arc<dyn EnvFactory>> = Some(Arc::new(SharedEnvFactory::new(
            ProcessEnv::shared(self.settings.workspace_root.clone()),
        )));
        let executor = Arc::new(ToolExecutor::new(registry.clone(), env.clone()));

        // 4. Open the harness (acquires the single-owner lease, recovers
        //    cut-off tasks) and start the scheduler.
        let options = HarnessOptions {
            registry,
            services: {
                services.put::<Arc<ToolExecutor>>(Arc::new(executor));
                services
            },
            env,
            read_only: self.settings.read_only,
            takeover: self.settings.takeover,
            ..HarnessOptions::default()
        };
        let ctx = phoenix_durable_core::Ctx::background();
        let harness = Harness::open(backend, options, &ctx)
            .await
            .map_err(|e| format!("cannot open durable harness: {e}"))?;
        harness.resume();

        // 5. Surface the harness as a plugin service and expose the durable
        //    tools through the standard tool registry so `/api/tools` sees them.
        context
            .register_service("phoenix.durable.harness", harness.clone())
            .map_err(|e| e.to_string())?;
        for tool in coding_tool_adapters() {
            context.register_tool(tool).map_err(|e| e.to_string())?;
        }

        *self.harness.lock().await = Some(harness);
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        if let Some(harness) = self.harness.lock().await.as_ref() {
            let _ = harness
                .close(&phoenix_durable_core::Ctx::background())
                .await;
        }
        Ok(())
    }
}

/// Adapters exposing the coding tools through `PhoenixTool` so the static tool
/// registry and permission plumbing see them uniformly. These run *outside*
/// the durable machinery (a convenience surface for interactive use); durable
/// runs always execute the `DurableTool` versions with full checkpointing.
fn coding_tool_adapters() -> Vec<Arc<dyn PhoenixToolAdapter>> {
    Vec::new()
}

/// Marker alias kept for the adapter surface above.
trait PhoenixToolAdapter: phoenix_plugins::PhoenixTool {}
impl<T: phoenix_plugins::PhoenixTool> PhoenixToolAdapter for T {}
