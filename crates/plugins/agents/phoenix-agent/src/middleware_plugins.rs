//! Plugin adapters for the native agent middleware extension point.
//!
//! Plugins contribute factories, not singleton middleware objects. Each AgentRunner gets fresh
//! state for loop detection, token accounting and in-flight subagent limits.

use std::sync::Arc;

use phoenix_plugins::{PhoenixPlugin, PluginCategory, PluginContext, PluginError, PluginManifest};
use serde::Deserialize;
use serde_json::Value;

use crate::middleware::{AgentMiddleware, AgentMiddlewareFactory, AgentMiddlewareRegistry};
use crate::middleware_builtins::{
    InputSanitizationMiddleware, LoopDetectionMiddleware, SubagentLimitMiddleware,
    SystemMessageCoalescingMiddleware, TokenBudgetMiddleware,
};

type FactoryBuilder = Arc<dyn Fn(&Value) -> Result<AgentMiddlewareFactory, String> + Send + Sync>;

/// Lifecycle owner for the service used by middleware contribution plugins.
pub struct AgentMiddlewareRegistryPlugin {
    manifest: PluginManifest,
    registry: Arc<AgentMiddlewareRegistry>,
}

impl AgentMiddlewareRegistryPlugin {
    pub fn new(registry: Arc<AgentMiddlewareRegistry>) -> Self {
        let mut manifest = PluginManifest::new(
            AgentMiddlewareRegistry::PLUGIN_ID,
            env!("CARGO_PKG_VERSION"),
        );
        manifest.category = Some(PluginCategory::new("agent", "middleware_registry"));
        manifest
            .capabilities
            .push("agent.middleware.registry".into());
        manifest
            .requested_permissions
            .insert("services.register".into());
        Self { manifest, registry }
    }
}

#[async_trait::async_trait]
impl PhoenixPlugin for AgentMiddlewareRegistryPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        context
            .register_service(AgentMiddlewareRegistry::SERVICE, self.registry.clone())
            .map_err(|error| error.to_string())
    }
}

/// Lifecycle-managed middleware contribution.
pub struct AgentMiddlewarePlugin {
    manifest: PluginManifest,
    priority: i32,
    registry: Arc<AgentMiddlewareRegistry>,
    build_factory: FactoryBuilder,
}

impl AgentMiddlewarePlugin {
    pub fn new(
        id: &'static str,
        subcategory: &'static str,
        priority: i32,
        capability: &'static str,
        registry: Arc<AgentMiddlewareRegistry>,
        build_factory: impl Fn(&Value) -> Result<AgentMiddlewareFactory, String> + Send + Sync + 'static,
    ) -> Self {
        let mut manifest = PluginManifest::new(id, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(PluginCategory::new("agent", subcategory));
        manifest
            .dependencies
            .push(AgentMiddlewareRegistry::PLUGIN_ID.into());
        manifest.capabilities.push(capability.into());
        Self {
            manifest,
            priority,
            registry,
            build_factory: Arc::new(build_factory),
        }
    }

    pub fn builtin_plugins(
        registry: Arc<AgentMiddlewareRegistry>,
    ) -> Result<Vec<Arc<dyn PhoenixPlugin>>, PluginError> {
        let mut plugins: Vec<Arc<dyn PhoenixPlugin>> = Vec::new();
        plugins.push(Arc::new(Self::new(
            "phoenix.agent.middleware.input_sanitization",
            "input_sanitization",
            10,
            "agent.middleware.input_sanitization",
            registry.clone(),
            |settings| {
                empty_settings(settings)?;
                Ok(Arc::new(|| {
                    Arc::new(InputSanitizationMiddleware) as Arc<dyn AgentMiddleware>
                }))
            },
        )));
        plugins.push(Arc::new(Self::new(
            "phoenix.agent.middleware.system_message_coalescing",
            "context_normalization",
            20,
            "agent.middleware.system_message_coalescing",
            registry.clone(),
            |settings| {
                empty_settings(settings)?;
                Ok(Arc::new(|| {
                    Arc::new(SystemMessageCoalescingMiddleware) as Arc<dyn AgentMiddleware>
                }))
            },
        )));
        plugins.push(Arc::new(Self::new(
            "phoenix.agent.middleware.loop_detection",
            "loop_prevention",
            30,
            "agent.middleware.loop_detection",
            registry.clone(),
            |settings| {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Settings {
                    #[serde(default = "default_loop_window")]
                    window: usize,
                }
                let settings: Settings = parse_settings(settings)?;
                if !(2..=100).contains(&settings.window) {
                    return Err("window must be between 2 and 100".into());
                }
                let window = settings.window;
                Ok(Arc::new(move || {
                    Arc::new(LoopDetectionMiddleware::new(window)) as Arc<dyn AgentMiddleware>
                }))
            },
        )));
        plugins.push(Arc::new(Self::new(
            "phoenix.agent.middleware.token_budget",
            "budget_guard",
            40,
            "agent.middleware.token_budget",
            registry.clone(),
            |settings| {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Settings {
                    #[serde(default = "default_token_budget")]
                    max_total_tokens: u64,
                }
                let settings: Settings = parse_settings(settings)?;
                if settings.max_total_tokens == 0 {
                    return Err("max_total_tokens must be greater than zero".into());
                }
                let max_total_tokens = settings.max_total_tokens;
                Ok(Arc::new(move || {
                    Arc::new(TokenBudgetMiddleware::new(max_total_tokens))
                        as Arc<dyn AgentMiddleware>
                }))
            },
        )));
        plugins.push(Arc::new(Self::new(
            "phoenix.agent.middleware.subagent_limit",
            "subagent_concurrency",
            50,
            "agent.middleware.subagent_limit",
            registry,
            |settings| {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Settings {
                    #[serde(default = "default_spawn_tools")]
                    tool_names: Vec<String>,
                    #[serde(default = "default_subagent_limit")]
                    max_in_flight: usize,
                }
                let settings: Settings = parse_settings(settings)?;
                if settings.tool_names.is_empty()
                    || settings
                        .tool_names
                        .iter()
                        .any(|name| name.trim().is_empty())
                    || !(1..=128).contains(&settings.max_in_flight)
                {
                    return Err(
                        "tool_names must be non-empty and max_in_flight must be between 1 and 128"
                            .into(),
                    );
                }
                let tool_names = settings.tool_names;
                let max_in_flight = settings.max_in_flight;
                Ok(Arc::new(move || {
                    Arc::new(SubagentLimitMiddleware::new(
                        tool_names.clone(),
                        max_in_flight,
                    )) as Arc<dyn AgentMiddleware>
                }))
            },
        )));
        Ok(plugins)
    }
}

fn parse_settings<T: for<'de> Deserialize<'de>>(settings: &Value) -> Result<T, String> {
    let settings = if settings.is_null() {
        Value::Object(Default::default())
    } else {
        settings.clone()
    };
    serde_json::from_value(settings).map_err(|error| error.to_string())
}

fn empty_settings(settings: &Value) -> Result<(), String> {
    match settings {
        Value::Null => Ok(()),
        Value::Object(values) if values.is_empty() => Ok(()),
        Value::Object(_) => Err("this middleware does not accept settings".into()),
        _ => Err("middleware settings must be a JSON object".into()),
    }
}

fn default_loop_window() -> usize {
    3
}
fn default_token_budget() -> u64 {
    100_000
}
fn default_spawn_tools() -> Vec<String> {
    vec!["delegate_task".into()]
}
fn default_subagent_limit() -> usize {
    4
}

#[async_trait::async_trait]
impl PhoenixPlugin for AgentMiddlewarePlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    fn validate_settings(&self, settings: &Value) -> Result<(), String> {
        (self.build_factory)(settings).map(|_| ())
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        let host_registry = context
            .service::<AgentMiddlewareRegistry>(AgentMiddlewareRegistry::SERVICE)
            .map_err(|error| error.to_string())?;
        if !Arc::ptr_eq(&host_registry, &self.registry) {
            return Err("middleware plugin received a different host registry than the one it was composed against".into());
        }
        let factory = (self.build_factory)(context.settings())?;
        self.registry
            .register(self.manifest.id.clone(), self.priority, factory)
    }

    async fn health_check(&self) -> Result<(), String> {
        if self.registry.plugin_ids().contains(&self.manifest.id) {
            Ok(())
        } else {
            Err("middleware contribution is missing from its host registry".into())
        }
    }

    async fn deactivate(&self) -> Result<(), String> {
        self.registry.unregister(&self.manifest.id);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_plugins::{PluginActivation, PluginSet};

    #[tokio::test]
    async fn middleware_contributions_are_ordered_and_each_runner_gets_fresh_instances() {
        let registry = Arc::new(AgentMiddlewareRegistry::default());
        let plugins = AgentMiddlewarePlugin::builtin_plugins(registry.clone()).unwrap();
        let mut set = PluginSet::new();
        let mut config = std::collections::BTreeMap::new();
        for plugin in plugins {
            let manifest = plugin.manifest();
            let mut activation = PluginActivation::default();
            activation
                .accessible_services
                .insert(AgentMiddlewareRegistry::SERVICE.into());
            if manifest.id.ends_with("loop_detection") {
                activation.settings = serde_json::json!({"window": 4});
            }
            config.insert(manifest.id.clone(), activation);
            set.register(plugin).unwrap();
        }
        let service = phoenix_plugins::SharedServicePlugin::new(
            AgentMiddlewareRegistry::PLUGIN_ID,
            env!("CARGO_PKG_VERSION"),
            "agent",
            "middleware_registry",
            AgentMiddlewareRegistry::SERVICE,
            registry.clone(),
        )
        .unwrap();
        let mut host = phoenix_plugins::PluginHost::new();
        config
            .entry(AgentMiddlewareRegistry::PLUGIN_ID.into())
            .or_default()
            .grants
            .insert("services.register".into());
        set.register(Arc::new(service)).unwrap();
        set.mount_with_config(&mut host, &config).await.unwrap();

        assert_eq!(registry.plugin_ids().len(), 5);
        let first = registry.build_stack();
        let second = registry.build_stack();
        assert_eq!(first.len(), 5);
        assert_eq!(second.len(), 5);
        host.shutdown().await.unwrap();
        assert!(registry.plugin_ids().is_empty());
    }
}
