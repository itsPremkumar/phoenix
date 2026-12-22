use async_trait::async_trait;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};

#[derive(Debug)]
pub struct SecurityPlugin {
    manifest: PluginManifest,
    egress: crate::EgressPolicy,
}

impl Default for SecurityPlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl SecurityPlugin {
    pub const ID: &'static str = "phoenix.security.core";

    #[must_use]
    pub fn new() -> Self {
        Self::with_egress(crate::EgressPolicy::default())
    }

    /// Carries the operator's `[security] egress_*` policy into the SSRF check
    /// route this plugin serves.
    #[must_use]
    pub fn with_egress(egress: crate::EgressPolicy) -> Self {
        let mut manifest = PluginManifest::new(Self::ID, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(PluginCategory::new("security", "governance"));
        manifest.capabilities.extend([
            "security.redaction".into(),
            "security.scan".into(),
            "security.ssrf".into(),
            "security.taint".into(),
        ]);
        manifest
            .requested_permissions
            .insert("routes.register".into());
        Self { manifest, egress }
    }
}

#[async_trait]
impl PhoenixPlugin for SecurityPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        context
            .register_required_route(
                "/api/plugins/phoenix.security.core/v1",
                crate::router::create_router_with_egress(self.egress.clone()),
            )
            .map_err(|error| error.to_string())
    }
}
