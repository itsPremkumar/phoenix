//! The plugin manifest and activation.

use std::sync::Arc;

use async_trait::async_trait;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};

use crate::backend::fake::FakeBackend;
use crate::backend::native::NativeBackend;
use crate::backend::{DesktopBackend, UnavailableBackend};
use crate::error::ComputerError;
use crate::router::create_router;
use crate::tools::{ComputerActTool, ComputerObserveTool};
use crate::{BackendKind, ComputerUseSettings};

/// The plugin identity, shared by the manifest, the tools and the route
/// namespace.
pub const PLUGIN_ID: &str = "phoenix.computer_use.core";

/// The plugin's HTTP namespace.
pub const ROUTER_NAMESPACE: &str = "/api/plugins/phoenix.computer_use.core/v1";

/// The computer-use plugin.
#[derive(Debug, Default)]
pub struct ComputerUsePlugin {
    settings: ComputerUseSettings,
}

impl ComputerUsePlugin {
    pub const ID: &'static str = PLUGIN_ID;

    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn with_settings(settings: ComputerUseSettings) -> Self {
        Self { settings }
    }
}

/// Build the backend described by the settings.
///
/// This never fails: a disabled, unconfigured or unstartable plugin gets an
/// [`UnavailableBackend`] that reports its typed state, so the host can boot
/// and the capability report stays honest.
#[must_use]
pub fn build_backend(settings: &ComputerUseSettings) -> Arc<dyn DesktopBackend> {
    if !settings.enabled {
        return Arc::new(UnavailableBackend::new(ComputerError::NotConfigured));
    }
    match settings.backend {
        BackendKind::Fake => Arc::new(FakeBackend::new(settings.policy(), settings.limits())),
        BackendKind::Native => match settings.resolve_binary() {
            Ok(binary) => {
                match NativeBackend::spawn(&binary, &settings.policy(), &settings.limits()) {
                    Ok(backend) => Arc::new(backend),
                    Err(error) => Arc::new(UnavailableBackend::new(error)),
                }
            }
            Err(error) => Arc::new(UnavailableBackend::new(error)),
        },
    }
}

#[async_trait]
impl PhoenixPlugin for ComputerUsePlugin {
    fn manifest(&self) -> PluginManifest {
        let mut manifest = PluginManifest::new(PLUGIN_ID, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(PluginCategory::new("computer_use", "desktop"));
        manifest
            .capabilities
            .extend(["computer.observe".into(), "computer.act".into()]);
        manifest
            .requested_permissions
            .insert("routes.register".into());
        manifest
            .requested_permissions
            .insert("tools.register".into());
        manifest
    }

    fn validate_settings(&self, settings: &serde_json::Value) -> Result<(), String> {
        serde_json::from_value::<ComputerUseSettings>(settings.clone())
            .map(|_| ())
            .map_err(|error| error.to_string())
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        let settings = match context.settings() {
            serde_json::Value::Null => self.settings.clone(),
            value => serde_json::from_value(value.clone())
                .map_err(|error| format!("invalid computer-use settings: {error}"))?,
        };
        let backend = build_backend(&settings);
        context
            .register_route(ROUTER_NAMESPACE, create_router(Arc::clone(&backend)))
            .map_err(|error| error.to_string())?;
        context
            .register_tool(Arc::new(ComputerObserveTool::new(
                Arc::clone(&backend),
                &settings,
            )))
            .map_err(|error| error.to_string())?;
        context
            .register_tool(Arc::new(ComputerActTool::new(backend, &settings)))
            .map_err(|error| error.to_string())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::any::TypeId;
    use std::sync::{Mutex, PoisonError};

    use phoenix_core::ToolSpec;
    use phoenix_plugin_sdk::{
        ApiRouteContribution, ContextBackend, ErasedService, PhoenixTool, PluginActivation,
        PluginError,
    };
    use tokio_util::sync::CancellationToken;

    use super::*;
    use crate::backend::CapabilityState;
    use crate::policy::Target;

    #[derive(Debug, Default)]
    struct RecordingBackend {
        tools: Mutex<Vec<String>>,
        routes: Mutex<Vec<String>>,
    }

    impl ContextBackend for RecordingBackend {
        fn register_service(
            &self,
            _name: String,
            _type_id: TypeId,
            _value: ErasedService,
        ) -> Result<(), PluginError> {
            Ok(())
        }

        fn register_tool(
            &self,
            _tool: Arc<dyn PhoenixTool>,
            spec: ToolSpec,
        ) -> Result<(), PluginError> {
            self.tools
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(spec.name);
            Ok(())
        }

        fn service(&self, name: &str, _type_id: TypeId) -> Result<ErasedService, PluginError> {
            Err(PluginError::MissingService {
                service: name.to_owned(),
            })
        }

        fn tool_names(&self) -> Vec<String> {
            self.tools
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone()
        }

        fn cancellation(&self) -> CancellationToken {
            CancellationToken::new()
        }

        fn register_route(&self, contribution: ApiRouteContribution) -> Result<(), PluginError> {
            self.routes
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(contribution.namespace().to_owned());
            Ok(())
        }
    }

    fn fake_settings() -> ComputerUseSettings {
        ComputerUseSettings {
            enabled: true,
            backend: BackendKind::Fake,
            allowlist: vec!["notepad.exe".into()],
            ..ComputerUseSettings::default()
        }
    }

    #[test]
    fn the_manifest_declares_its_identity_and_permissions() {
        let manifest = ComputerUsePlugin::new().manifest();
        assert_eq!(manifest.id, PLUGIN_ID);
        assert_eq!(manifest.category.unwrap().category, "computer_use");
        assert!(manifest.requested_permissions.contains("routes.register"));
        assert!(manifest.requested_permissions.contains("tools.register"));
        assert!(manifest
            .capabilities
            .contains(&"computer.observe".to_owned()));
    }

    #[test]
    fn settings_validate_against_the_typed_struct() {
        let plugin = ComputerUsePlugin::new();
        assert!(plugin.validate_settings(&serde_json::json!({})).is_ok());
        assert!(plugin
            .validate_settings(&serde_json::json!({"enabled": true, "allowlist": ["notepad.exe"]}))
            .is_ok());
        assert!(plugin
            .validate_settings(&serde_json::json!({"max_tree_nodes": "many"}))
            .is_err());
    }

    #[test]
    fn a_disabled_plugin_builds_a_named_unavailable_backend() {
        let backend = build_backend(&ComputerUseSettings::default());
        let doctor = backend.doctor().unwrap();
        assert_eq!(doctor.state, CapabilityState::NotConfigured);
        assert!(!doctor.permissions_ok);
        assert!(matches!(
            backend.observe(&Target::new("notepad.exe")),
            Err(ComputerError::NotConfigured)
        ));
    }

    #[test]
    fn an_enabled_native_plugin_without_a_binary_is_not_configured() {
        let settings = ComputerUseSettings {
            enabled: true,
            ..ComputerUseSettings::default()
        };
        let doctor = build_backend(&settings).doctor().unwrap();
        assert_eq!(doctor.state, CapabilityState::NotConfigured);
    }

    #[test]
    fn an_enabled_native_plugin_with_a_missing_binary_is_not_installed() {
        let settings = ComputerUseSettings {
            enabled: true,
            binary: "phoenix-definitely-missing-computer-use-binary".into(),
            ..ComputerUseSettings::default()
        };
        let doctor = build_backend(&settings).doctor().unwrap();
        assert_eq!(doctor.state, CapabilityState::NotInstalled);
    }

    #[tokio::test]
    async fn a_fake_plugin_registers_both_tools_and_the_router() {
        let plugin = ComputerUsePlugin::with_settings(fake_settings());
        let recording = Arc::new(RecordingBackend::default());
        let grants = ["routes.register".to_owned(), "tools.register".to_owned()]
            .into_iter()
            .collect();
        let context = PluginContext::from_backend(
            PLUGIN_ID,
            PluginActivation {
                grants,
                ..PluginActivation::default()
            },
            recording.clone(),
        );
        plugin.activate(context).await.unwrap();
        assert_eq!(recording.tool_names(), ["computer_observe", "computer_act"]);
        assert_eq!(
            *recording.routes.lock().unwrap(),
            [ROUTER_NAMESPACE.to_owned()]
        );
    }

    #[tokio::test]
    async fn activation_reads_settings_from_the_context() {
        let plugin = ComputerUsePlugin::new();
        let recording = Arc::new(RecordingBackend::default());
        let grants = ["routes.register".to_owned(), "tools.register".to_owned()]
            .into_iter()
            .collect();
        let context = PluginContext::from_backend(
            PLUGIN_ID,
            PluginActivation {
                grants,
                settings: serde_json::to_value(fake_settings()).unwrap(),
                ..PluginActivation::default()
            },
            recording.clone(),
        );
        plugin.activate(context).await.unwrap();
        assert_eq!(recording.tool_names().len(), 2);
    }
}
