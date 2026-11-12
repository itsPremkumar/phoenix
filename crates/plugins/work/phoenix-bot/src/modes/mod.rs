//! Plugin contributions for bot focus modes.
//!
//! A focus mode contributes bounded focus instructions selected by a bot
//! profile's `metadata.behavior_mode` or ordered `metadata.behavior_modes`
//! fields. A host may configure the plugin's default instruction through
//! validated plugin settings. Neither path changes tools, permissions, model
//! routing, budgets, approvals, or lifecycle state. Session permission modes
//! remain owned by `phoenix-trust`.
//!
//! The modes used to be called *behaviour* modes and lived in `phoenix-agent`.
//! A mode is a property of a bot — the thing that shapes what the bot thinks
//! about — so it belongs with the bot, and the name says what it is: a focus.

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, RwLock},
};

use async_trait::async_trait;
use phoenix_plugins::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};

const MAX_MODE_ID_BYTES: usize = 64;
const MAX_MODE_INSTRUCTION_BYTES: usize = 4096;

pub trait BotFocusMode: Send + Sync {
    fn id(&self) -> &str;
    fn instruction(&self) -> &str;
}

/// A bounded, descriptive mode suitable for small built-in focus modes or operator extensions.
pub struct StaticBotFocusMode {
    id: String,
    instruction: String,
}

impl StaticBotFocusMode {
    pub fn new(id: impl Into<String>, instruction: impl Into<String>) -> Result<Self, String> {
        let id = id.into();
        let instruction = instruction.into();
        validate_mode(&id, &instruction)?;
        Ok(Self { id, instruction })
    }
}

impl BotFocusMode for StaticBotFocusMode {
    fn id(&self) -> &str {
        &self.id
    }

    fn instruction(&self) -> &str {
        &self.instruction
    }
}

#[derive(Default)]
pub struct BotFocusModeRegistry {
    modes: RwLock<BTreeMap<String, Arc<dyn BotFocusMode>>>,
}

impl BotFocusModeRegistry {
    pub const PLUGIN_ID: &'static str = "phoenix.bots.mode_registry";
    pub const SERVICE: &'static str = "phoenix.bots.mode_registry";

    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&self, mode: Arc<dyn BotFocusMode>) -> Result<(), String> {
        validate_mode(mode.id(), mode.instruction())?;
        let mut modes = self
            .modes
            .write()
            .map_err(|_| "bot behavior mode registry lock is poisoned".to_string())?;
        if modes.contains_key(mode.id()) {
            return Err(format!(
                "bot behavior mode `{}` is already registered",
                mode.id()
            ));
        }
        modes.insert(mode.id().to_owned(), mode);
        Ok(())
    }

    pub fn unregister(&self, id: &str, expected: &Arc<dyn BotFocusMode>) -> bool {
        let Ok(mut modes) = self.modes.write() else {
            return false;
        };
        let owned = modes
            .get(id)
            .is_some_and(|current| Arc::ptr_eq(current, expected));
        if owned {
            modes.remove(id);
        }
        owned
    }

    pub fn instruction(&self, id: &str) -> Option<String> {
        self.modes
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .get(id)
            .map(|mode| mode.instruction().to_owned())
    }

    pub fn ids(&self) -> Vec<String> {
        self.modes
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .keys()
            .cloned()
            .collect()
    }
}

/// Lifecycle owner for the host-local bot behavior mode catalog.
pub struct BotFocusModeRegistryPlugin {
    manifest: PluginManifest,
    registry: Arc<BotFocusModeRegistry>,
}

impl BotFocusModeRegistryPlugin {
    pub fn new(registry: Arc<BotFocusModeRegistry>) -> Self {
        let mut manifest = PluginManifest::new(
            BotFocusModeRegistry::PLUGIN_ID,
            env!("CARGO_PKG_VERSION"),
        );
        manifest.category = Some(PluginCategory::new("bots", "mode_registry"));
        manifest.capabilities.push("bots.mode_registry".into());
        manifest
            .requested_permissions
            .insert("services.register".into());
        Self { manifest, registry }
    }
}

#[async_trait]
impl PhoenixPlugin for BotFocusModeRegistryPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        context
            .register_service(BotFocusModeRegistry::SERVICE, self.registry.clone())
            .map_err(|error| error.to_string())
    }
}

pub struct BotFocusModePlugin {
    default_mode: Arc<dyn BotFocusMode>,
    registry: Arc<BotFocusModeRegistry>,
    active_mode: Mutex<Option<Arc<dyn BotFocusMode>>>,
    manifest: PluginManifest,
}

impl BotFocusModePlugin {
    pub fn new(
        mode: Arc<dyn BotFocusMode>,
        registry: Arc<BotFocusModeRegistry>,
    ) -> Result<Self, String> {
        validate_mode(mode.id(), mode.instruction())?;
        let mut manifest = PluginManifest::new(
            format!("phoenix.bots.modes.{}", mode.id()),
            env!("CARGO_PKG_VERSION"),
        );
        manifest.category = Some(phoenix_plugins::PluginCategory::new("bots", "mode"));
        manifest
            .dependencies
            .push("phoenix.bots.mode_registry".into());
        manifest
            .capabilities
            .push(format!("bot.behavior_mode.{}", mode.id()));
        Ok(Self {
            default_mode: mode,
            registry,
            active_mode: Mutex::new(None),
            manifest,
        })
    }
}

#[async_trait]
impl PhoenixPlugin for BotFocusModePlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    fn validate_settings(&self, settings: &serde_json::Value) -> Result<(), String> {
        let settings = parse_mode_settings(settings)?;
        if let Some(instruction) = settings.instruction {
            validate_mode(self.default_mode.id(), &instruction)?;
        }
        Ok(())
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        let settings = parse_mode_settings(context.settings())?;
        let mode: Arc<dyn BotFocusMode> = match settings.instruction {
            Some(instruction) => Arc::new(StaticBotFocusMode::new(
                self.default_mode.id(),
                instruction,
            )?),
            None => self.default_mode.clone(),
        };
        self.registry.register(mode.clone())?;
        let mut active = match self.active_mode.lock() {
            Ok(active) => active,
            Err(_) => {
                self.registry.unregister(mode.id(), &mode);
                return Err("bot behavior mode lifecycle lock is poisoned".into());
            }
        };
        if active.is_some() {
            self.registry.unregister(mode.id(), &mode);
            return Err(format!(
                "bot behavior mode plugin `{}` is already active",
                mode.id()
            ));
        }
        *active = Some(mode);
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        let mode = self
            .active_mode
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take();
        if let Some(mode) = mode {
            self.registry.unregister(mode.id(), &mode);
        }
        Ok(())
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct BotFocusModeSettings {
    #[serde(default)]
    instruction: Option<String>,
}

fn parse_mode_settings(settings: &serde_json::Value) -> Result<BotFocusModeSettings, String> {
    let settings = if settings.is_null() {
        serde_json::Value::Object(Default::default())
    } else {
        settings.clone()
    };
    serde_json::from_value(settings)
        .map_err(|error| format!("invalid bot behavior mode settings: {error}"))
}

fn validate_mode(id: &str, instruction: &str) -> Result<(), String> {
    if id.is_empty()
        || id.len() > MAX_MODE_ID_BYTES
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
        || !id.as_bytes()[0].is_ascii_lowercase()
    {
        return Err(
            "bot behavior mode ID must be 1..=64 lowercase snake_case ASCII characters".into(),
        );
    }
    if instruction.trim().is_empty() || instruction.len() > MAX_MODE_INSTRUCTION_BYTES {
        return Err(format!(
            "bot behavior mode instruction must be 1..={MAX_MODE_INSTRUCTION_BYTES} bytes"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn behavior_mode_plugin_registers_and_unregisters_without_policy_grants() {
        let registry = Arc::new(BotFocusModeRegistry::new());
        let mode = Arc::new(
            StaticBotFocusMode::new("planning", "Write a checkable plan first.").unwrap(),
        );
        let plugin = BotFocusModePlugin::new(mode, registry.clone()).unwrap();
        let manifest = plugin.manifest();
        let plugin_id = manifest.id.clone();
        assert!(manifest.requested_permissions.is_empty());
        let mut set = phoenix_plugins::PluginSet::new();
        let registry_plugin = phoenix_plugins::SharedServicePlugin::new(
            "phoenix.bots.mode_registry",
            "1.0.0",
            "bots",
            "mode_registry",
            "phoenix.bots.mode_registry",
            registry.clone(),
        )
        .unwrap();
        set.register(Arc::new(registry_plugin)).unwrap();
        set.register(Arc::new(plugin)).unwrap();
        let mut registry_activation = phoenix_plugins::PluginActivation::default();
        registry_activation
            .grants
            .insert("services.register".into());
        set.configure("phoenix.bots.mode_registry", registry_activation)
            .unwrap();
        let mut mode_activation = phoenix_plugins::PluginActivation::default();
        mode_activation.settings = serde_json::json!({
            "instruction": "Use the operator-configured planning focus."
        });
        set.configure(&plugin_id, mode_activation).unwrap();

        let mut host = phoenix_plugins::PluginHost::new();
        set.mount(&mut host).await.unwrap();
        assert_eq!(
            registry.instruction("planning").as_deref(),
            Some("Use the operator-configured planning focus.")
        );
        // The mode plugin must be granted nothing. The status is looked up by
        // id rather than by position: the host mounts plugins in id order, and
        // a registry plugin may sit either side of this one.
        let mode_status = host
            .statuses()
            .into_iter()
            .find(|status| status.id == plugin_id)
            .expect("the mode plugin is mounted");
        assert!(
            mode_status.granted_permissions.is_empty(),
            "a focus mode must not ask for a policy grant, but it was granted {:?}",
            mode_status.granted_permissions
        );
        host.shutdown().await.unwrap();
        assert!(registry.instruction("planning").is_none());
    }

    #[test]
    fn mode_registry_rejects_duplicate_and_invalid_contributions() {
        let registry = BotFocusModeRegistry::new();
        let first = Arc::new(StaticBotFocusMode::new("review", "Review evidence.").unwrap());
        registry.register(first.clone()).unwrap();
        assert!(registry
            .register(Arc::new(
                StaticBotFocusMode::new("review", "Different behavior.").unwrap()
            ))
            .is_err());
        assert!(StaticBotFocusMode::new("Invalid Mode", "Instruction").is_err());
        assert!(StaticBotFocusMode::new("empty", " ").is_err());
    }

    #[test]
    fn mode_plugin_settings_are_bounded_and_reject_unknown_fields() {
        let registry = Arc::new(BotFocusModeRegistry::new());
        let mode = Arc::new(StaticBotFocusMode::new("review", "Review evidence.").unwrap());
        let plugin = BotFocusModePlugin::new(mode, registry).unwrap();

        assert!(plugin
            .validate_settings(&serde_json::json!({
                "instruction": "A valid replacement focus."
            }))
            .is_ok());
        assert!(plugin
            .validate_settings(&serde_json::json!({
                "instruction": " ".repeat(MAX_MODE_INSTRUCTION_BYTES + 1)
            }))
            .is_err());
        assert!(plugin
            .validate_settings(&serde_json::json!({
                "instruction": "Review evidence.",
                "permissions": ["tools.register"]
            }))
            .is_err());
    }
}
