//! Dynamic Plugin Scaffolding Engine.
//!
//! Generates ready-to-compile Phoenix Plugin structures, `phoenix.plugin.yaml` manifests,
//! and Rust/WASM boilerplate for newly required capabilities.

use crate::plugins::manifest::{
    CapabilityDeclaration, NetworkPermissions, PluginMetadata, PluginPermissions,
    PluginRuntimeType, PluginSpec, ResourceQuotas, RiskLevel, UniversalPluginManifest,
};

pub struct PluginScaffolder;

impl PluginScaffolder {
    /// Generates a valid `UniversalPluginManifest` for a new capability suite.
    pub fn scaffold_manifest(
        plugin_id: &str,
        name: &str,
        description: &str,
        category: &str,
        runtime_type: PluginRuntimeType,
        capabilities: Vec<(&str, &str, RiskLevel)>,
    ) -> UniversalPluginManifest {
        let meta = PluginMetadata {
            id: plugin_id.to_string(),
            name: name.to_string(),
            version: "0.1.0".to_string(),
            description: description.to_string(),
            publisher: "phoenix.evolution".to_string(),
            license: "Apache-2.0".to_string(),
        };

        let cap_decls = capabilities
            .into_iter()
            .map(|(id, desc, risk)| CapabilityDeclaration {
                id: id.to_string(),
                description: Some(desc.to_string()),
                risk,
                input_schema: None,
                output_schema: None,
            })
            .collect();

        UniversalPluginManifest {
            api_version: "phoenix.io/v1".to_string(),
            kind: "Plugin".to_string(),
            metadata: meta,
            spec: PluginSpec {
                category: category.to_string(),
                runtime_type,
                entrypoint: format!("dist/{plugin_id}.wasm"),
                timeout_seconds: 60,
                memory_mb: 256,
                capabilities: cap_decls,
                sources: Vec::new(),
                channels: Vec::new(),
                permissions: PluginPermissions {
                    network: NetworkPermissions {
                        mode: "allowlist".to_string(),
                        hosts: vec!["api.openai.com".into(), "api.deepseek.com".into()],
                    },
                    ..Default::default()
                },
                resources: ResourceQuotas::default(),
            },
        }
    }

    /// Emits minimal Rust WASM plugin starter code.
    pub fn scaffold_rust_wasm_template(plugin_name: &str) -> String {
        format!(
            r#"//! Synthesized Rust WASM Plugin: {plugin_name}

use phoenix_plugin_sdk::prelude::*;

#[phoenix_plugin]
pub struct GeneratedPlugin;

impl PhoenixPlugin for GeneratedPlugin {{
    fn name(&self) -> &'static str {{
        "{plugin_name}"
    }}

    async fn execute(&self, _ctx: PluginContext) -> Result<PluginResult, PluginError> {{
        Ok(PluginResult::success("Execution completed successfully."))
    }}
}}
"#
        )
    }
}
