//! The `phoenix.desktop.native` plugin: manifest and service registration.

use std::sync::Arc;

use async_trait::async_trait;
use phoenix_desktop_types::DriverService;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};

use crate::platform;

/// Plugin id of the native desktop driver.
pub const PLUGIN_ID: &str = "phoenix.desktop.native";

/// Service name under which [`DriverService`] is registered.
pub const DRIVER_SERVICE: &str = "phoenix.desktop.driver";

/// Capabilities the driver plugin declares in its manifest.
const CAPABILITIES: [&str; 4] = [
    "desktop.capture",
    "desktop.input",
    "desktop.window",
    "desktop.accessibility",
];

/// The native desktop driver plugin.
///
/// Activation registers a [`DriverService`] holding the platform driver and
/// accessibility backend; the control plugin resolves it from the context.
#[derive(Debug, Default, Clone, Copy)]
pub struct DesktopNativePlugin;

impl DesktopNativePlugin {
    /// Create the plugin.
    #[must_use]
    pub fn new() -> Self {
        Self
    }
}

#[async_trait]
impl PhoenixPlugin for DesktopNativePlugin {
    fn manifest(&self) -> PluginManifest {
        let mut manifest = PluginManifest::new(PLUGIN_ID, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(PluginCategory::new("desktop", "native"));
        manifest.capabilities.extend(CAPABILITIES.map(String::from));
        manifest
            .requested_permissions
            .insert("services.register".into());
        manifest
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        let service = Arc::new(DriverService::new(
            platform::driver(),
            platform::accessibility(),
        ));
        context
            .register_service(DRIVER_SERVICE, service)
            .map_err(|error| error.to_string())?;
        tracing::info!(plugin = PLUGIN_ID, "desktop driver service registered");
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        tracing::info!(plugin = PLUGIN_ID, "desktop driver service released");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use phoenix_plugin_sdk::{validate_manifest, PhoenixPlugin, PluginContext, PLUGIN_API_VERSION};

    use super::{DesktopNativePlugin, DRIVER_SERVICE, PLUGIN_ID};

    #[test]
    fn the_manifest_identifies_the_plugin_and_validates() -> Result<(), Box<dyn std::error::Error>>
    {
        let manifest = DesktopNativePlugin::new().manifest();
        assert_eq!(manifest.id, PLUGIN_ID);
        assert_eq!(manifest.api_version, PLUGIN_API_VERSION);
        validate_manifest(&manifest)?;
        for capability in [
            "desktop.capture",
            "desktop.input",
            "desktop.window",
            "desktop.accessibility",
        ] {
            assert!(
                manifest.capabilities.iter().any(|item| item == capability),
                "missing capability {capability}"
            );
        }
        assert!(manifest.requested_permissions.contains("services.register"));
        assert_ne!(DRIVER_SERVICE, "");
        Ok(())
    }

    #[tokio::test]
    async fn activation_registers_the_driver_service() -> Result<(), Box<dyn std::error::Error>> {
        let grants = BTreeSet::from(["services.register".to_string()]);
        let context = PluginContext::for_test(PLUGIN_ID, grants);
        DesktopNativePlugin::new().activate(context).await?;
        Ok(())
    }

    #[tokio::test]
    async fn activation_without_the_service_permission_is_refused() {
        let context = PluginContext::for_test(PLUGIN_ID, BTreeSet::new());
        assert!(DesktopNativePlugin::new().activate(context).await.is_err());
    }
}
