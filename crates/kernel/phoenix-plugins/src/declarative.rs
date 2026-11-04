//! The declarative plugin: a registry package mounted as a real Phoenix plugin.
//!
//! A declarative package contributes tools that are described entirely by its manifest. There
//! is no native code and no install-time execution: the package's behaviour is a bounded HTTP
//! request, checked against the operator's egress policy on every call.
//!
//! The safety properties come from Phoenix's existing machinery:
//!
//! * The tool's risk class is the one the manifest declares, so the approval policy sees it.
//! * The URL is checked by [`phoenix_security::EgressPolicy`] before every request, so a
//!   package cannot reach a link-local metadata address or a private network the operator did
//!   not allow.
//! * The response is bounded, the request is bounded, and the tool's output is bounded.
//! * The package cannot widen its own permissions: it can only use the grants the operator
//!   recorded when it was enabled.

use std::sync::Arc;

use async_trait::async_trait;
use phoenix_core::{RiskLevel, ToolOutput, ToolSpec};
use phoenix_security::EgressPolicy;
use serde_json::Value;

use crate::registry::{DeclarativeTool, PackageManifest, ToolKind};
use crate::{PhoenixPlugin, PhoenixTool, PluginContext};

/// The largest a declarative response may be, in bytes.
pub const MAX_RESPONSE_BYTES: usize = 256 * 1024;

/// The longest a declarative request may take, in seconds.
pub const MAX_REQUEST_SECONDS: u64 = 60;

/// The most headers a declarative request may carry.
pub const MAX_HEADERS: usize = 16;

/// The longest a single header value may be.
pub const MAX_HEADER_VALUE_BYTES: usize = 4096;

/// The HTTP methods a declarative tool may use.
const ALLOWED_METHODS: &[&str] = &["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD"];

/// A plugin package mounted as a Phoenix plugin.
pub struct DeclarativePlugin {
    manifest: PackageManifest,
    egress: EgressPolicy,
}

impl DeclarativePlugin {
    /// Build the plugin from a validated manifest.
    pub fn new(manifest: PackageManifest) -> Self {
        Self {
            manifest,
            egress: EgressPolicy::default(),
        }
    }

    /// Build the plugin with a custom egress policy.
    pub fn with_egress(manifest: PackageManifest, egress: EgressPolicy) -> Self {
        Self { manifest, egress }
    }
}

#[async_trait]
impl PhoenixPlugin for DeclarativePlugin {
    fn manifest(&self) -> crate::PluginManifest {
        let mut manifest = crate::PluginManifest::new(&self.manifest.id, &self.manifest.version);
        manifest.category = self
            .manifest
            .category
            .as_ref()
            .zip(self.manifest.subcategory.as_ref())
            .map(|(category, subcategory)| {
                crate::PluginCategory::new(category, subcategory)
            });
        manifest.dependencies = self.manifest.dependencies.clone();
        manifest.capabilities = self.manifest.capabilities.clone();
        manifest.requested_permissions = self
            .manifest
            .requested_permissions
            .iter()
            .cloned()
            .collect();
        manifest
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        if !context.has_permission("tools.register") {
            return Err("the package needs the `tools.register` grant".into());
        }
        for tool in &self.manifest.tools {
            context
                .register_tool(Arc::new(DeclarativeToolRunner {
                    owner: self.manifest.id.clone(),
                    tool: tool.clone(),
                    egress: self.egress.clone(),
                }))
                .map_err(|error| error.to_string())?;
        }
        Ok(())
    }
}

/// One declarative tool, ready to run.
struct DeclarativeToolRunner {
    owner: String,
    tool: DeclarativeTool,
    egress: EgressPolicy,
}

impl DeclarativeToolRunner {
    fn spec(&self) -> ToolSpec {
        let risk = crate::risk_level(&self.tool.risk).unwrap_or(RiskLevel::External);
        let mut spec = ToolSpec::new(
            &self.tool.name,
            &self.tool.description,
            self.tool.input_schema.clone(),
            risk,
        );
        spec.source = phoenix_core::ToolSource::Plugin {
            plugin: self.owner.clone(),
        };
        spec.timeout_ms = MAX_REQUEST_SECONDS * 1000;
        spec.max_output_bytes = MAX_RESPONSE_BYTES;
        spec.categories = vec!["plugin".into(), "declarative".into()];
        spec.idempotent = matches!(self.tool.kind, ToolKind::Http { .. })
            && self
                .tool
                .kind
                .http_method()
                .map(|method| method == "GET" || method == "HEAD")
                .unwrap_or(false);
        spec
    }

    /// Perform the tool's request.
    ///
    /// The declared behaviour is fixed by the manifest, so the caller's arguments are only
    /// used for the request body and headers of the `http` kind.
    async fn run(&self, arguments: &Value) -> ToolOutput {
        let ToolKind::Http {
            url,
            method,
            body,
            headers,
        } = &self.tool.kind
        else {
            return ToolOutput::error("this tool kind is not supported");
        };
        let _ = arguments;
        let parsed = match url::Url::parse(url) {
            Ok(parsed) => parsed,
            Err(error) => return ToolOutput::error(format!("invalid URL: {error}")),
        };
        if let Err(error) = self.egress.check_url(&parsed) {
            return ToolOutput::error(format!("the egress policy refused the request: {error}"));
        }
        let method = method.as_deref().unwrap_or("GET").to_ascii_uppercase();
        if !ALLOWED_METHODS.contains(&method.as_str()) {
            return ToolOutput::error(format!("the method `{method}` is not allowed"));
        }
        if headers.len() > MAX_HEADERS {
            return ToolOutput::error(format!(
                "a declarative request may carry at most {MAX_HEADERS} headers"
            ));
        }
        for (name, value) in headers {
            if value.len() > MAX_HEADER_VALUE_BYTES {
                return ToolOutput::error(format!(
                    "the header `{name}` is larger than {MAX_HEADER_VALUE_BYTES} bytes"
                ));
            }
        }
        let client = match reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(MAX_REQUEST_SECONDS))
            .redirect(reqwest::redirect::Policy::none())
            .build()
        {
            Ok(client) => client,
            Err(error) => return ToolOutput::error(error.to_string()),
        };
        let mut request = client.request(
            reqwest::Method::from_bytes(method.as_bytes()).unwrap_or(reqwest::Method::GET),
            parsed.clone(),
        );
        for (name, value) in headers {
            request = request.header(name, value);
        }
        if let Some(body) = body {
            if body.len() > MAX_RESPONSE_BYTES {
                return ToolOutput::error("the request body is too large");
            }
            request = request.body(body.clone());
        }
        let response = match request.send().await {
            Ok(response) => response,
            Err(error) => return ToolOutput::error(error.to_string()),
        };
        let status = response.status();
        let bytes = match response.bytes().await {
            Ok(bytes) => bytes,
            Err(error) => return ToolOutput::error(error.to_string()),
        };
        let truncated = bytes.len() > MAX_RESPONSE_BYTES;
        let slice = if truncated {
            &bytes[..MAX_RESPONSE_BYTES]
        } else {
            &bytes[..]
        };
        let text = String::from_utf8_lossy(slice).to_string();
        let text = if truncated {
            format!("{text}\n[truncated at {MAX_RESPONSE_BYTES} bytes]")
        } else {
            text
        };
        let structured = serde_json::json!({
            "status": status.as_u16(),
            "url": parsed.to_string(),
            "truncated": truncated,
        });
        ToolOutput::ok(text).with_structured(structured)
    }
}

#[async_trait]
impl PhoenixTool for DeclarativeToolRunner {
    fn plugin_id(&self) -> &str {
        &self.owner
    }

    fn spec(&self) -> ToolSpec {
        self.spec()
    }

    async fn execute(&self, arguments: &Value) -> ToolOutput {
        self.run(arguments).await
    }
}

impl ToolKind {
    /// The HTTP method of an `http` tool, when it has one.
    fn http_method(&self) -> Option<&str> {
        match self {
            ToolKind::Http { method, .. } => Some(method.as_deref().unwrap_or("GET")),
            ToolKind::Command { .. } => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn manifest() -> PackageManifest {
        PackageManifest {
            id: "acme.status".into(),
            version: "1.0.0".into(),
            api_version: crate::PLUGIN_API_VERSION,
            category: Some("integration".into()),
            subcategory: Some("status".into()),
            description: "a test package".into(),
            dependencies: Vec::new(),
            capabilities: vec!["tool.acme_status".into()],
            requested_permissions: vec!["tools.register".into()],
            tools: vec![DeclarativeTool {
                name: "acme_status".into(),
                description: "fetch the status".into(),
                risk: "external".into(),
                input_schema: json!({"type": "object"}),
                kind: ToolKind::Http {
                    url: "https://example.invalid/status".into(),
                    method: None,
                    body: None,
                    headers: Default::default(),
                },
            }],
        }
    }

    #[test]
    fn declarative_plugins_keep_the_package_inventory_category() {
        let plugin = DeclarativePlugin::new(manifest());
        assert_eq!(
            PhoenixPlugin::manifest(&plugin).category,
            Some(crate::PluginCategory::new("integration", "status"))
        );
    }

    #[tokio::test]
    async fn a_package_without_the_grant_refuses_to_activate() {
        let plugin = DeclarativePlugin::new(manifest());
        let context = PluginContext::for_test("acme.status", Default::default());
        assert!(plugin.activate(context).await.is_err());
    }

    #[tokio::test]
    async fn a_package_with_the_grant_registers_its_tools() {
        let plugin = DeclarativePlugin::new(manifest());
        let mut grants = std::collections::BTreeSet::new();
        grants.insert("tools.register".to_string());
        let context = PluginContext::for_test("acme.status", grants);
        plugin.activate(context.clone()).await.unwrap();
        assert_eq!(context.tool_names(), vec!["acme_status".to_string()]);
    }

    #[tokio::test]
    async fn a_private_address_is_refused_by_the_egress_policy() {
        let mut manifest = manifest();
        if let ToolKind::Http { url, .. } = &mut manifest.tools[0].kind {
            *url = "http://169.254.169.254/latest/meta-data/".into();
        }
        let plugin = DeclarativePlugin::new(manifest);
        let context = PluginContext::for_test("acme.status", Default::default());
        let runner = DeclarativeToolRunner {
            owner: "acme.status".into(),
            tool: plugin.manifest.tools[0].clone(),
            egress: EgressPolicy::default(),
        };
        let output = runner.run(&json!({})).await;
        assert!(output.is_error);
        let _ = context;
    }
}
