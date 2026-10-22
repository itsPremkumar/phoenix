//! The plugin process host.
//!
//! An external plugin runs as its own process. The host starts it, speaks a small JSON-RPC
//! protocol over its stdio, and proxies the plugin's tool calls into Phoenix.
//!
//! Why a process and not a library: a `dylib` is arbitrary code in the server's address
//! space, and there is no way to revoke it once it is loaded. A process can be killed, and
//! the tools it exposes can be gated by the same policy that gates Phoenix's own.
//!
//! The protocol is deliberately small:
//!
//! ```text
//! -> {"jsonrpc":"2.0","id":1,"method":"initialize","params":{"apiVersion":1}}
//! <- {"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1}}
//! -> {"jsonrpc":"2.0","id":2,"method":"tools/list"}
//! <- {"jsonrpc":"2.0","id":2,"result":{"tools":[{"name":"...","description":"..."}]}}
//! -> {"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"...","arguments":{}}}
//! <- {"jsonrpc":"2.0","id":3,"result":{"content":[{"type":"text","text":"..."}],"isError":false}}
//! ```
//!
//! Every frame is one line. A frame that is not valid JSON is a protocol error, not a
//! silent skip: a plugin that speaks nonsense is a plugin the operator needs to know about.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use phoenix_core::{RiskLevel, ToolOutput, ToolSpec};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::manifest::ExternalPluginManifest;

/// The protocol version the host speaks.
pub const HOST_PROTOCOL_VERSION: u32 = 1;

/// How long a single plugin call may take.
pub const CALL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);

/// A host failure.
#[derive(Debug, thiserror::Error)]
pub enum HostError {
    #[error("the plugin `{0}` could not be started")]
    Unavailable(String),
    #[error("the plugin `{plugin}` did not answer `{method}`: {reason}")]
    Protocol {
        plugin: String,
        method: String,
        reason: String,
    },
    #[error("the plugin `{0}` does not provide a tool named `{1}`")]
    UnknownTool(String, String),
    #[error("the plugin `{0}` failed: {1}")]
    Failed(String, String),
}

/// How the host reaches a plugin.
pub trait PluginTransport: Send + Sync {
    /// Make one call and return its result.
    fn call(&self, method: &str, params: Value) -> Result<Value, HostError>;

    /// Close the plugin.
    fn close(&self) {}
}

/// A transport that speaks JSON-RPC over a plugin's stdio.
pub struct StdioTransport {
    plugin: String,
    child: Mutex<Child>,
    stdin: Mutex<ChildStdin>,
    stdout: Mutex<BufReader<ChildStdout>>,
    next_id: AtomicU64,
}

impl StdioTransport {
    /// Start the plugin process.
    pub fn start(
        plugin: &str,
        command: &str,
        args: &[String],
        env: &BTreeMap<String, String>,
    ) -> Result<Self, HostError> {
        let mut child = Command::new(command)
            .args(args)
            .envs(env)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| HostError::Unavailable(plugin.to_string()))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| HostError::Unavailable(plugin.to_string()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| HostError::Unavailable(plugin.to_string()))?;
        Ok(Self {
            plugin: plugin.to_string(),
            child: Mutex::new(child),
            stdin: Mutex::new(stdin),
            stdout: Mutex::new(BufReader::new(stdout)),
            next_id: AtomicU64::new(1),
        })
    }

    fn read_frame(&self) -> Result<Value, HostError> {
        let mut line = String::new();
        let read = {
            let mut stdout = self
                .stdout
                .lock()
                .map_err(|_| HostError::Unavailable(self.plugin.clone()))?;
            stdout
                .read_line(&mut line)
                .map_err(|error| HostError::Protocol {
                    plugin: self.plugin.clone(),
                    method: "read".into(),
                    reason: error.to_string(),
                })?
        };
        if read == 0 {
            return Err(HostError::Protocol {
                plugin: self.plugin.clone(),
                method: "read".into(),
                reason: "the plugin closed its output".into(),
            });
        }
        serde_json::from_str(line.trim()).map_err(|error| HostError::Protocol {
            plugin: self.plugin.clone(),
            method: "read".into(),
            reason: error.to_string(),
        })
    }
}

impl PluginTransport for StdioTransport {
    fn call(&self, method: &str, params: Value) -> Result<Value, HostError> {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let frame = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        });
        {
            let mut stdin = self
                .stdin
                .lock()
                .map_err(|_| HostError::Unavailable(self.plugin.clone()))?;
            let line = format!("{frame}\n");
            stdin
                .write_all(line.as_bytes())
                .map_err(|error| HostError::Protocol {
                    plugin: self.plugin.clone(),
                    method: method.to_string(),
                    reason: error.to_string(),
                })?;
            stdin.flush().map_err(|error| HostError::Protocol {
                plugin: self.plugin.clone(),
                method: method.to_string(),
                reason: error.to_string(),
            })?;
        }
        let response = self.read_frame()?;
        if let Some(error) = response.get("error") {
            let reason = error
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("the plugin reported an error")
                .to_string();
            return Err(HostError::Protocol {
                plugin: self.plugin.clone(),
                method: method.to_string(),
                reason,
            });
        }
        response
            .get("result")
            .cloned()
            .ok_or_else(|| HostError::Protocol {
                plugin: self.plugin.clone(),
                method: method.to_string(),
                reason: "the reply carried no result".into(),
            })
    }

    fn close(&self) {
        if let Ok(mut child) = self.child.lock() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// A tool the host learned from a plugin.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HostedTool {
    pub name: String,
    pub description: String,
    /// The tool's argument schema.
    ///
    /// The protocol spells it `inputSchema`, like every other protocol field. The snake-case
    /// spelling is accepted too, so a plugin written either way works.
    #[serde(rename = "inputSchema", alias = "input_schema", default)]
    pub input_schema: Value,
    /// The tool's risk, as the plugin declared it.
    #[serde(default)]
    pub risk: String,
}

impl HostedTool {
    /// The tool's spec, as Phoenix sees it.
    pub fn spec(&self, plugin_id: &str) -> ToolSpec {
        let risk = RiskLevel::parse(&self.risk).unwrap_or(RiskLevel::Mutating);
        ToolSpec::new(
            format!("{plugin_id}.{}", self.name),
            format!("[{}] {}", plugin_id, self.description),
            self.input_schema.clone(),
            risk,
        )
        .with_timeout_ms(60_000)
        .with_max_output_bytes(64 * 1024)
        .with_categories(&["plugin"])
    }
}

/// A running plugin.
pub struct HostedPlugin {
    /// The plugin's manifest.
    pub manifest: ExternalPluginManifest,
    /// The transport the host reaches it through.
    transport: Box<dyn PluginTransport>,
    /// The tools it provides.
    pub tools: Vec<HostedTool>,
}

impl HostedPlugin {
    /// Start a plugin and learn what it provides.
    pub fn start(manifest: ExternalPluginManifest) -> Result<Self, HostError> {
        let transport = StdioTransport::start(
            &manifest.id,
            &manifest.command,
            &manifest.args,
            &manifest.env,
        )?;
        let mut plugin = Self {
            transport: Box::new(transport),
            tools: Vec::new(),
            manifest,
        };
        plugin.initialize()?;
        plugin.load_tools()?;
        Ok(plugin)
    }

    /// Build a plugin over an existing transport. This is how a plugin is tested, and how a
    /// transport that is not a process can be plugged in.
    pub fn with_transport(
        manifest: ExternalPluginManifest,
        transport: Box<dyn PluginTransport>,
    ) -> Result<Self, HostError> {
        let mut plugin = Self {
            transport,
            tools: Vec::new(),
            manifest,
        };
        plugin.initialize()?;
        plugin.load_tools()?;
        Ok(plugin)
    }

    fn initialize(&mut self) -> Result<(), HostError> {
        self.transport
            .call("initialize", json!({ "apiVersion": HOST_PROTOCOL_VERSION }))?;
        Ok(())
    }

    fn load_tools(&mut self) -> Result<(), HostError> {
        let result = self.transport.call("tools/list", json!({}))?;
        let tools = result
            .get("tools")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        self.tools = tools
            .into_iter()
            .filter_map(|tool| serde_json::from_value::<HostedTool>(tool).ok())
            .collect();
        Ok(())
    }

    /// Call one of the plugin's tools.
    pub fn call(&self, name: &str, arguments: &Value) -> Result<ToolOutput, HostError> {
        if !self.tools.iter().any(|tool| tool.name == name) {
            return Err(HostError::UnknownTool(
                self.manifest.id.clone(),
                name.to_string(),
            ));
        }
        let result = self.transport.call(
            "tools/call",
            json!({ "name": name, "arguments": arguments }),
        )?;
        let is_error = result
            .get("isError")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let text = result
            .get("content")
            .and_then(Value::as_array)
            .map(|blocks| {
                blocks
                    .iter()
                    .filter_map(|block| block.get("text").and_then(Value::as_str))
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_default();
        let output = if is_error {
            ToolOutput::error(text)
        } else {
            ToolOutput::ok(text)
        };
        Ok(output)
    }

    /// Stop the plugin.
    pub fn shutdown(&self) {
        self.transport.close();
    }
}

impl std::fmt::Debug for HostedPlugin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HostedPlugin")
            .field("id", &self.manifest.id)
            .field("tools", &self.tools.len())
            .finish()
    }
}

/// The external plugins a process is running.
#[derive(Default)]
pub struct ExternalPluginHost {
    plugins: Vec<HostedPlugin>,
}

impl ExternalPluginHost {
    /// An empty host.
    pub fn new() -> Self {
        Self::default()
    }

    /// Start a plugin and add it to the host.
    pub fn mount(&mut self, manifest: ExternalPluginManifest) -> Result<(), HostError> {
        let plugin = HostedPlugin::start(manifest)?;
        self.plugins.push(plugin);
        Ok(())
    }

    /// Add a plugin that is already running.
    ///
    /// This is how a plugin built over an existing transport joins the host: a transport that
    /// is not a process, or a plugin that was negotiated elsewhere.
    pub fn mount_plugin(&mut self, plugin: HostedPlugin) {
        self.plugins.push(plugin);
    }

    /// The running plugins.
    pub fn plugins(&self) -> &[HostedPlugin] {
        &self.plugins
    }

    /// The tools every running plugin provides.
    pub fn tools(&self) -> Vec<ToolSpec> {
        self.plugins
            .iter()
            .flat_map(|plugin| {
                plugin
                    .tools
                    .iter()
                    .map(|tool| tool.spec(&plugin.manifest.id))
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// Call a tool on the plugin that owns it.
    pub fn call(&self, qualified_name: &str, arguments: &Value) -> Result<ToolOutput, HostError> {
        for plugin in &self.plugins {
            for tool in &plugin.tools {
                if qualified_name == format!("{}.{}", plugin.manifest.id, tool.name) {
                    return plugin.call(&tool.name, arguments);
                }
            }
        }
        Err(HostError::UnknownTool(
            "phoenix".to_string(),
            qualified_name.to_string(),
        ))
    }

    /// Stop every plugin.
    pub fn shutdown(&self) {
        for plugin in &self.plugins {
            plugin.shutdown();
        }
    }
}

/// The directory the external plugins live in.
pub fn default_plugin_directory() -> Option<PathBuf> {
    if let Some(explicit) = std::env::var_os("PHOENIX_PLUGIN_DIR") {
        if !explicit.is_empty() {
            return Some(PathBuf::from(explicit));
        }
    }
    if let Some(home) = std::env::var_os("PHOENIX_HOME") {
        if !home.is_empty() {
            return Some(PathBuf::from(home).join("plugins"));
        }
    }
    if let Some(appdata) = std::env::var_os("APPDATA") {
        return Some(PathBuf::from(appdata).join("phoenix").join("plugins"));
    }
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
        return Some(PathBuf::from(xdg).join("phoenix").join("plugins"));
    }
    std::env::var_os("HOME").map(|home| {
        PathBuf::from(home)
            .join(".config")
            .join("phoenix")
            .join("plugins")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    /// A transport that answers from a table. It stands in for a plugin process.
    struct FakeTransport {
        plugin: String,
        calls: Mutex<Vec<String>>,
        fail: bool,
    }

    impl FakeTransport {
        fn new(plugin: &str) -> Self {
            Self {
                plugin: plugin.to_string(),
                calls: Mutex::new(Vec::new()),
                fail: false,
            }
        }
    }

    impl PluginTransport for FakeTransport {
        fn call(&self, method: &str, params: Value) -> Result<Value, HostError> {
            self.calls.lock().unwrap().push(method.to_string());
            if self.fail {
                return Err(HostError::Failed(
                    self.plugin.clone(),
                    "asked to fail".into(),
                ));
            }
            match method {
                "initialize" => Ok(json!({ "protocolVersion": HOST_PROTOCOL_VERSION })),
                "tools/list" => Ok(json!({
                    "tools": [
                        { "name": "echo", "description": "Echoes.", "inputSchema": {"type":"object"} },
                        { "name": "boom", "description": "Fails.", "inputSchema": {"type":"object"}, "risk": "destructive" }
                    ]
                })),
                "tools/call" => {
                    let name = params.get("name").and_then(Value::as_str).unwrap_or("");
                    if name == "boom" {
                        return Ok(json!({
                            "content": [{ "type": "text", "text": "it broke" }],
                            "isError": true
                        }));
                    }
                    Ok(json!({
                        "content": [{ "type": "text", "text": "echoed" }],
                        "isError": false
                    }))
                }
                other => Err(HostError::Protocol {
                    plugin: self.plugin.clone(),
                    method: other.to_string(),
                    reason: "unknown method".into(),
                }),
            }
        }
    }

    fn manifest() -> ExternalPluginManifest {
        ExternalPluginManifest {
            id: "demo".into(),
            version: "1.0.0".into(),
            api_version: crate::manifest::SUPPORTED_API_VERSION,
            description: "A demo plugin.".into(),
            command: "demo-server".into(),
            args: Vec::new(),
            env: BTreeMap::new(),
            tools: Vec::new(),
            permissions: vec!["tools.register".into()],
        }
    }

    #[test]
    fn a_plugin_is_started_and_its_tools_are_learned() {
        let transport = FakeTransport::new("demo");
        let plugin = HostedPlugin::with_transport(manifest(), Box::new(transport)).unwrap();
        assert_eq!(plugin.tools.len(), 2);
        assert_eq!(plugin.tools[0].name, "echo");
    }

    #[test]
    fn a_tool_is_called_through_the_plugin() {
        let transport = FakeTransport::new("demo");
        let plugin = HostedPlugin::with_transport(manifest(), Box::new(transport)).unwrap();
        let output = plugin.call("echo", &json!({})).unwrap();
        assert!(!output.is_error);
        assert_eq!(output.content, "echoed");
    }

    #[test]
    fn a_failing_tool_reports_its_error() {
        let transport = FakeTransport::new("demo");
        let plugin = HostedPlugin::with_transport(manifest(), Box::new(transport)).unwrap();
        let output = plugin.call("boom", &json!({})).unwrap();
        assert!(output.is_error);
        assert_eq!(output.content, "it broke");
    }

    #[test]
    fn an_unknown_tool_is_refused() {
        let transport = FakeTransport::new("demo");
        let plugin = HostedPlugin::with_transport(manifest(), Box::new(transport)).unwrap();
        let error = plugin.call("nope", &json!({})).unwrap_err();
        assert!(matches!(error, HostError::UnknownTool(_, _)));
    }

    #[test]
    fn the_host_qualifies_the_tool_names() {
        let mut host = ExternalPluginHost::new();
        let transport = FakeTransport::new("demo");
        let plugin = HostedPlugin::with_transport(manifest(), Box::new(transport)).unwrap();
        host.mount_plugin(plugin);
        let tools = host.tools();
        assert!(tools.iter().any(|spec| spec.name == "demo.echo"));
    }

    #[test]
    fn the_host_routes_a_call_to_the_owning_plugin() {
        let mut host = ExternalPluginHost::new();
        let transport = FakeTransport::new("demo");
        let plugin = HostedPlugin::with_transport(manifest(), Box::new(transport)).unwrap();
        host.mount_plugin(plugin);
        let output = host.call("demo.echo", &json!({})).unwrap();
        assert_eq!(output.content, "echoed");
    }

    #[test]
    fn a_plugin_that_cannot_be_started_is_reported() {
        let mut broken = manifest();
        broken.command = "a-command-that-does-not-exist-anywhere".into();
        let error = HostedPlugin::start(broken).unwrap_err();
        assert!(matches!(error, HostError::Unavailable(_)));
    }

    #[test]
    fn a_plugin_that_fails_to_negotiate_is_reported() {
        let transport = FakeTransport {
            plugin: "demo".into(),
            calls: Mutex::new(Vec::new()),
            fail: true,
        };
        let error = HostedPlugin::with_transport(manifest(), Box::new(transport)).unwrap_err();
        assert!(matches!(error, HostError::Failed(_, _)));
    }

    #[test]
    fn a_plugin_tool_carries_the_plugin_id_in_its_name() {
        let tool = HostedTool {
            name: "echo".into(),
            description: "Echoes.".into(),
            input_schema: json!({"type":"object"}),
            risk: "read_only".into(),
        };
        let spec = tool.spec("demo");
        assert_eq!(spec.name, "demo.echo");
        assert!(spec.description.contains("demo"));
    }
}
