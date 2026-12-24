use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex, TryLockError};
use std::time::Instant;

use phoenix_core::{RiskLevel, ToolOutput, ToolSource, ToolSpec};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::manifest::ExternalPluginManifest;

pub const HOST_PROTOCOL_VERSION: u32 = 1;

pub const CALL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);

pub const MAX_PROTOCOL_FRAME_BYTES: usize = 1024 * 1024;

pub const MAX_HOSTED_TOOLS: usize = 256;

pub const MAX_HOSTED_TOOL_OUTPUT_BYTES: usize = 64 * 1024;

pub const MAX_PLUGIN_STDERR_CHUNK_BYTES: usize = 4096;

#[derive(Debug, thiserror::Error)]
pub enum HostError {
    #[error("plugin unavailable: {0}")]
    Unavailable(String),
    #[error("the plugin `{plugin}` could not be contained: {reason}")]
    ProcessContainment { plugin: String, reason: String },
    #[error("the plugin manifest is invalid: {0}")]
    InvalidManifest(String),
    #[error("the plugin `{plugin}` did not answer `{method}`: {reason}")]
    Protocol {
        plugin: String,
        method: String,
        reason: String,
    },
    #[error("the plugin `{plugin}` timed out during `{method}` after {timeout_ms} ms")]
    Timeout {
        plugin: String,
        method: String,
        timeout_ms: u64,
    },
    #[error("the plugin `{0}` does not provide a tool named `{1}`")]
    UnknownTool(String, String),
    #[error("a plugin with id `{0}` is already mounted")]
    DuplicatePlugin(String),
    #[error("external plugin `{plugin}` requires `{dependency}` to be mounted first")]
    MissingDependency { plugin: String, dependency: String },
    #[error(
        "external plugin `{plugin}` requires `{dependency}`, but that dependency failed: {reason}"
    )]
    DependencyFailed {
        plugin: String,
        dependency: String,
        reason: String,
    },
    #[error("external plugin `{plugin}` is part of a dependency cycle")]
    DependencyCycle { plugin: String },
    #[error("the catalog entry could not be verified before launch: {0}")]
    CatalogVerification(#[from] crate::CatalogError),
    #[error("the plugin `{0}` was not verified against the catalog and cannot be mounted")]
    UnverifiedMount(String),
    #[error("the plugin `{0}` failed: {1}")]
    Failed(String, String),
}

pub trait PluginTransport: Send + Sync {
    /// Send one JSON-RPC request to the plugin and return its result.
    ///
    /// # Errors
    ///
    /// Returns [`HostError`] when the request cannot be written, the plugin
    /// does not answer in time, or the reply is not a valid result.
    fn call(&self, method: &str, params: Value) -> Result<Value, HostError>;

    /// Probe whether the plugin behind this transport is healthy.
    ///
    /// # Errors
    ///
    /// Returns [`HostError`] when the plugin has failed or the transport does
    /// not provide a health probe.
    fn health_check(&self, plugin_id: &str) -> Result<(), HostError> {
        Err(HostError::Failed(
            plugin_id.to_owned(),
            "this transport does not provide a health probe".into(),
        ))
    }

    fn close(&self) {}
}

pub struct StdioTransport {
    plugin: String,
    child: Mutex<Child>,
    process_tree: Mutex<Option<phoenix_unified_exec::process::ProcessTree>>,
    stdin: Arc<Mutex<ChildStdin>>,
    responses: Mutex<Receiver<Result<Value, String>>>,
    request_lock: Mutex<()>,
    next_id: AtomicU64,
}

impl std::fmt::Debug for StdioTransport {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("StdioTransport")
            .field("plugin", &self.plugin)
            .field("child", &self.child)
            .field("process_tree", &format_args!("Mutex<Option<ProcessTree>>"))
            .field("stdin", &format_args!("Arc<Mutex<ChildStdin>>"))
            .field(
                "responses",
                &format_args!("Mutex<Receiver<Result<Value, String>>>"),
            )
            .field("request_lock", &self.request_lock)
            .field("next_id", &self.next_id)
            .finish()
    }
}

/// The per-call timeout in milliseconds, saturated if it ever exceeds `u64`.
fn call_timeout_ms() -> u64 {
    u64::try_from(CALL_TIMEOUT.as_millis()).unwrap_or(u64::MAX)
}

fn decode_protocol_frame(line: &str) -> Result<Value, String> {
    if line.len() > MAX_PROTOCOL_FRAME_BYTES || !line.ends_with('\n') {
        return Err(format!(
            "the plugin frame exceeds {MAX_PROTOCOL_FRAME_BYTES} bytes or has no line terminator"
        ));
    }
    serde_json::from_str(line.trim()).map_err(|error| error.to_string())
}

/// One stderr chunk as it may be logged.
///
/// A plugin's stderr is arbitrary text from a child process that receives
/// credentials through its environment, so it passes through the standard
/// [`phoenix_security::Redactor`] before it reaches the log.
fn redact_stderr(redactor: &phoenix_security::Redactor, chunk: &[u8]) -> String {
    redactor.redact(&String::from_utf8_lossy(chunk))
}

fn validate_response_envelope(response: &Value, expected_id: u64) -> Result<(), String> {
    if response.get("jsonrpc").and_then(Value::as_str) != Some("2.0")
        || response.get("id").and_then(Value::as_u64) != Some(expected_id)
    {
        return Err("the response version or request id did not match".into());
    }
    Ok(())
}

impl StdioTransport {
    /// Start a plugin process in the current directory.
    ///
    /// # Errors
    ///
    /// Returns [`HostError`] when the id or command is empty, the process cannot
    /// be launched or contained, or its pipes are unavailable.
    pub fn start(
        plugin: &str,
        command: &str,
        args: &[String],
        env: &BTreeMap<String, String>,
    ) -> Result<Self, HostError> {
        Self::start_in(plugin, command, args, env, None)
    }

    /// Start a plugin process in `working_directory` (or the current one).
    ///
    /// # Errors
    ///
    /// Returns [`HostError`] when the id or command is empty, the process cannot
    /// be launched or contained, or its pipes are unavailable.
    pub fn start_in(
        plugin: &str,
        command: &str,
        args: &[String],
        env: &BTreeMap<String, String>,
        working_directory: Option<&Path>,
    ) -> Result<Self, HostError> {
        if plugin.trim().is_empty() || command.trim().is_empty() {
            return Err(HostError::InvalidManifest(
                "a process plugin needs a non-empty id and command".into(),
            ));
        }
        let mut process = Command::new(command);
        process
            .args(args)
            .envs(env)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(directory) = working_directory {
            process.current_dir(directory);
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            process.process_group(0);
        }
        let mut child = process.spawn().map_err(|error| {
            HostError::Unavailable(format!("{plugin}: could not launch `{command}`: {error}"))
        })?;
        let process_tree = match phoenix_unified_exec::process::ProcessTree::attach(child.id()) {
            Ok(tree) => tree,
            Err(error) => {
                drop(child.kill());
                drop(child.wait());
                return Err(HostError::ProcessContainment {
                    plugin: plugin.to_string(),
                    reason: error.to_string(),
                });
            }
        };
        let Some(stdin) = child.stdin.take() else {
            process_tree.terminate();
            drop(child.kill());
            drop(child.wait());
            return Err(HostError::Unavailable(format!(
                "{plugin}: child process did not provide stdin"
            )));
        };
        let Some(stdout) = child.stdout.take() else {
            process_tree.terminate();
            drop(child.kill());
            drop(child.wait());
            return Err(HostError::Unavailable(format!(
                "{plugin}: child process did not provide stdout"
            )));
        };
        let Some(stderr) = child.stderr.take() else {
            process_tree.terminate();
            drop(child.kill());
            drop(child.wait());
            return Err(HostError::Unavailable(format!(
                "{plugin}: child process did not provide stderr"
            )));
        };
        let (response_tx, response_rx) = mpsc::sync_channel(16);
        let reader = std::thread::Builder::new()
            .name("phoenix-plugin-stdio-reader".into())
            .spawn(move || {
                let mut stdout = BufReader::new(stdout);
                loop {
                    let mut line = String::new();
                    let read = (&mut stdout)
                        .take(u64::try_from(MAX_PROTOCOL_FRAME_BYTES + 1).unwrap_or(u64::MAX))
                        .read_line(&mut line);
                    match read {
                        Ok(0) => break,
                        Ok(_) => {
                            let frame = decode_protocol_frame(&line);
                            let invalid = frame.is_err();
                            if response_tx.try_send(frame).is_err() || invalid {
                                break;
                            }
                        }
                        Err(error) => {
                            drop(response_tx.try_send(Err(error.to_string())));
                            break;
                        }
                    }
                }
            });
        if let Err(error) = reader {
            process_tree.terminate();
            drop(child.kill());
            drop(child.wait());
            return Err(HostError::Unavailable(format!(
                "{plugin}: could not start stdout reader: {error}"
            )));
        }
        let stderr_plugin = plugin.to_string();
        let stderr_redactor = phoenix_security::Redactor::new();
        let stderr_reader = std::thread::Builder::new()
            .name("phoenix-plugin-stderr-reader".into())
            .spawn(move || {
                let mut stderr = BufReader::new(stderr);
                loop {
                    let mut chunk = Vec::with_capacity(512);
                    let read = (&mut stderr)
                        .take(u64::try_from(MAX_PLUGIN_STDERR_CHUNK_BYTES).unwrap_or(u64::MAX))
                        .read_until(b'\n', &mut chunk);
                    match read {
                        Ok(0) => break,
                        Ok(_) => {
                            let truncated = chunk.len() == MAX_PLUGIN_STDERR_CHUNK_BYTES
                                && chunk.last() != Some(&b'\n');
                            let output = redact_stderr(&stderr_redactor, &chunk);
                            tracing::debug!(
                                plugin = %stderr_plugin,
                                output = ?output.trim_end_matches(|character| {
                                    character == '\r' || character == '\n'
                                }),
                                truncated,
                                "external plugin stderr"
                            );
                        }
                        Err(error) => {
                            tracing::debug!(
                                plugin = %stderr_plugin,
                                %error,
                                "failed to read external plugin stderr"
                            );
                            break;
                        }
                    }
                }
            });
        if let Err(error) = stderr_reader {
            process_tree.terminate();
            drop(child.kill());
            drop(child.wait());
            return Err(HostError::Unavailable(format!(
                "{plugin}: could not start stderr reader: {error}"
            )));
        }
        Ok(Self {
            plugin: plugin.to_string(),
            child: Mutex::new(child),
            process_tree: Mutex::new(Some(process_tree)),
            stdin: Arc::new(Mutex::new(stdin)),
            responses: Mutex::new(response_rx),
            request_lock: Mutex::new(()),
            next_id: AtomicU64::new(1),
        })
    }

    fn terminate(&self) {
        if let Some(tree) = self
            .process_tree
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
        {
            tree.terminate();
        }
        let mut child = self
            .child
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        drop(child.kill());
        drop(child.wait());
    }
}

impl PluginTransport for StdioTransport {
    fn call(&self, method: &str, params: Value) -> Result<Value, HostError> {
        let deadline = Instant::now() + CALL_TIMEOUT;
        let _request = loop {
            match self.request_lock.try_lock() {
                Ok(guard) => break guard,
                Err(TryLockError::Poisoned(_)) => {
                    return Err(HostError::Unavailable(self.plugin.clone()));
                }
                Err(TryLockError::WouldBlock) if Instant::now() < deadline => {
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                Err(TryLockError::WouldBlock) => {
                    return Err(HostError::Timeout {
                        plugin: self.plugin.clone(),
                        method: method.to_string(),
                        timeout_ms: call_timeout_ms(),
                    });
                }
            }
        };
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let frame = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        });
        let encoded = format!("{frame}\n");
        if encoded.len() > MAX_PROTOCOL_FRAME_BYTES {
            return Err(HostError::Protocol {
                plugin: self.plugin.clone(),
                method: method.to_string(),
                reason: format!("the request frame exceeds {MAX_PROTOCOL_FRAME_BYTES} bytes"),
            });
        }
        let writer = self.stdin.clone();
        let (write_tx, write_rx) = mpsc::sync_channel(1);
        let write_task = std::thread::Builder::new()
            .name("phoenix-plugin-stdio-writer".into())
            .spawn(move || {
                let result = (|| {
                    let mut stdin = writer
                        .lock()
                        .map_err(|_| "the plugin input lock is poisoned".to_string())?;
                    stdin
                        .write_all(encoded.as_bytes())
                        .and_then(|()| stdin.flush())
                        .map_err(|error| error.to_string())
                })();
                drop(write_tx.send(result));
            });
        if write_task.is_err() {
            self.terminate();
            return Err(HostError::Unavailable(self.plugin.clone()));
        }
        match write_rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(Ok(())) => {}
            Ok(Err(reason)) => {
                self.terminate();
                return Err(HostError::Protocol {
                    plugin: self.plugin.clone(),
                    method: method.to_string(),
                    reason,
                });
            }
            Err(RecvTimeoutError::Timeout) => {
                self.terminate();
                return Err(HostError::Timeout {
                    plugin: self.plugin.clone(),
                    method: method.to_string(),
                    timeout_ms: call_timeout_ms(),
                });
            }
            Err(RecvTimeoutError::Disconnected) => {
                self.terminate();
                return Err(HostError::Protocol {
                    plugin: self.plugin.clone(),
                    method: method.to_string(),
                    reason: "the plugin input worker stopped before writing the request".into(),
                });
            }
        }
        let response = self
            .responses
            .lock()
            .map_err(|_| HostError::Unavailable(self.plugin.clone()))?
            .recv_timeout(deadline.saturating_duration_since(Instant::now()));
        let response = match response {
            Ok(Ok(response)) => response,
            Ok(Err(reason)) => {
                self.terminate();
                return Err(HostError::Protocol {
                    plugin: self.plugin.clone(),
                    method: method.to_string(),
                    reason,
                });
            }
            Err(RecvTimeoutError::Timeout) => {
                self.terminate();
                return Err(HostError::Timeout {
                    plugin: self.plugin.clone(),
                    method: method.to_string(),
                    timeout_ms: call_timeout_ms(),
                });
            }
            Err(RecvTimeoutError::Disconnected) => {
                self.terminate();
                return Err(HostError::Protocol {
                    plugin: self.plugin.clone(),
                    method: method.to_string(),
                    reason: "the plugin closed its output".into(),
                });
            }
        };
        if let Err(reason) = validate_response_envelope(&response, id) {
            self.terminate();
            return Err(HostError::Protocol {
                plugin: self.plugin.clone(),
                method: method.to_string(),
                reason,
            });
        }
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

    fn health_check(&self, plugin_id: &str) -> Result<(), HostError> {
        let mut child = self
            .child
            .lock()
            .map_err(|_| HostError::Unavailable(plugin_id.to_owned()))?;
        match child.try_wait() {
            Ok(None) => Ok(()),
            Ok(Some(status)) => Err(HostError::Failed(
                plugin_id.to_owned(),
                format!("process exited with {status}"),
            )),
            Err(error) => Err(HostError::Failed(
                plugin_id.to_owned(),
                format!("could not inspect process state: {error}"),
            )),
        }
    }

    fn close(&self) {
        self.terminate();
    }
}

impl Drop for StdioTransport {
    fn drop(&mut self) {
        if let Some(tree) = self
            .process_tree
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
        {
            tree.terminate();
        }
        let child = self
            .child
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        drop(child.kill());
        drop(child.wait());
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HostedTool {
    pub name: String,
    pub description: String,
    #[serde(rename = "inputSchema", alias = "input_schema", default)]
    pub input_schema: Value,
    #[serde(default)]
    pub risk: String,
}

impl HostedTool {
    #[must_use]
    pub fn spec(&self, plugin_id: &str) -> ToolSpec {
        let declared_risk = RiskLevel::parse(&self.risk).unwrap_or(RiskLevel::Privileged);
        let risk = declared_risk.max(RiskLevel::Privileged);
        ToolSpec::new(
            format!("{plugin_id}.{}", self.name),
            format!("[{}] {}", plugin_id, self.description),
            self.input_schema.clone(),
            risk,
        )
        .with_source(ToolSource::Plugin {
            plugin: plugin_id.to_string(),
        })
        .with_timeout_ms(call_timeout_ms())
        .with_max_output_bytes(MAX_HOSTED_TOOL_OUTPUT_BYTES)
        .with_categories(&["plugin"])
    }
}

fn validate_hosted_tool(tool: &HostedTool) -> Result<(), String> {
    if tool.name.is_empty()
        || tool.name.len() > 128
        || !tool
            .name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
    {
        return Err("name must be 1..=128 ASCII letters, digits, underscores, or hyphens".into());
    }
    if tool.description.len() > 16 * 1024 {
        return Err("description exceeds 16 KiB".into());
    }
    if !tool.input_schema.is_object()
        || serde_json::to_vec(&tool.input_schema).map_or(true, |schema| schema.len() > 64 * 1024)
    {
        return Err("input schema must be an object no larger than 64 KiB".into());
    }
    if !tool.risk.is_empty() && crate::risk_level(&tool.risk).is_none() {
        return Err(format!("risk label `{}` is not supported", tool.risk));
    }
    Ok(())
}

pub struct HostedPlugin {
    pub manifest: ExternalPluginManifest,
    transport: Arc<dyn PluginTransport>,
    pub tools: Vec<HostedTool>,
}

impl HostedPlugin {
    /// Start a plugin process from `manifest`.
    ///
    /// # Errors
    ///
    /// Returns [`HostError`] when the manifest is invalid, the process cannot be
    /// started, or the initialize or tool-list exchange fails.
    pub fn start(manifest: ExternalPluginManifest) -> Result<Self, HostError> {
        Self::start_in(manifest, None)
    }

    /// Start a plugin process from `manifest` in `working_directory`.
    ///
    /// # Errors
    ///
    /// Returns [`HostError`] when the manifest is invalid, the process cannot be
    /// started, or the initialize or tool-list exchange fails.
    pub fn start_in(
        manifest: ExternalPluginManifest,
        working_directory: Option<&Path>,
    ) -> Result<Self, HostError> {
        crate::validate_external_manifest(&manifest, None)
            .map_err(|error| HostError::InvalidManifest(error.to_string()))?;
        let transport = StdioTransport::start_in(
            &manifest.id,
            &manifest.command,
            &manifest.args,
            &manifest.env,
            working_directory,
        )?;
        let mut plugin = Self {
            transport: Arc::new(transport),
            tools: Vec::new(),
            manifest,
        };
        plugin.initialize()?;
        plugin.load_tools()?;
        Ok(plugin)
    }

    /// Build a hosted plugin over an already started `transport`.
    ///
    /// # Errors
    ///
    /// Returns [`HostError`] when the manifest is invalid or the initialize or
    /// tool-list exchange fails.
    pub fn with_transport(
        manifest: ExternalPluginManifest,
        transport: Box<dyn PluginTransport>,
    ) -> Result<Self, HostError> {
        crate::validate_external_manifest(&manifest, None)
            .map_err(|error| HostError::InvalidManifest(error.to_string()))?;
        let mut plugin = Self {
            transport: Arc::from(transport),
            tools: Vec::new(),
            manifest,
        };
        plugin.initialize()?;
        plugin.load_tools()?;
        Ok(plugin)
    }

    fn initialize(&mut self) -> Result<(), HostError> {
        let result = self
            .transport
            .call("initialize", json!({ "apiVersion": HOST_PROTOCOL_VERSION }))?;
        if result.get("protocolVersion").and_then(Value::as_u64)
            != Some(u64::from(HOST_PROTOCOL_VERSION))
        {
            return Err(HostError::Protocol {
                plugin: self.manifest.id.clone(),
                method: "initialize".into(),
                reason: format!(
                    "the plugin did not negotiate protocol version {HOST_PROTOCOL_VERSION}"
                ),
            });
        }
        Ok(())
    }

    fn load_tools(&mut self) -> Result<(), HostError> {
        let result = self.transport.call("tools/list", json!({}))?;
        let tools = result
            .get("tools")
            .and_then(Value::as_array)
            .ok_or_else(|| HostError::Protocol {
                plugin: self.manifest.id.clone(),
                method: "tools/list".into(),
                reason: "the response must contain a tools array".into(),
            })?;
        if tools.len() > MAX_HOSTED_TOOLS {
            return Err(HostError::Protocol {
                plugin: self.manifest.id.clone(),
                method: "tools/list".into(),
                reason: format!("the plugin advertised more than {MAX_HOSTED_TOOLS} tools"),
            });
        }
        let mut names = std::collections::BTreeSet::new();
        let mut parsed_tools = Vec::with_capacity(tools.len());
        for (index, value) in tools.iter().enumerate() {
            let tool = serde_json::from_value::<HostedTool>(value.clone()).map_err(|error| {
                HostError::Protocol {
                    plugin: self.manifest.id.clone(),
                    method: "tools/list".into(),
                    reason: format!("tool at index {index} is malformed: {error}"),
                }
            })?;
            validate_hosted_tool(&tool).map_err(|reason| HostError::Protocol {
                plugin: self.manifest.id.clone(),
                method: "tools/list".into(),
                reason: format!("tool at index {index} is invalid: {reason}"),
            })?;
            if !names.insert(tool.name.clone()) {
                return Err(HostError::Protocol {
                    plugin: self.manifest.id.clone(),
                    method: "tools/list".into(),
                    reason: format!("the tool name `{}` is declared more than once", tool.name),
                });
            }
            parsed_tools.push(tool);
        }
        self.tools = parsed_tools;
        Ok(())
    }

    /// Call one advertised tool through the plugin.
    ///
    /// # Errors
    ///
    /// Returns [`HostError::UnknownTool`] when the plugin does not advertise
    /// `name`, or [`HostError`] when the call fails.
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

    pub fn shutdown(&self) {
        self.transport.close();
    }
}

impl std::fmt::Debug for HostedPlugin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HostedPlugin")
            .field("manifest", &self.manifest)
            .field("transport", &format_args!("Arc<dyn PluginTransport>"))
            .field("tools", &self.tools.len())
            .finish()
    }
}

#[derive(Debug, Default)]
pub struct ExternalPluginHost {
    plugins: Vec<HostedPlugin>,
    failed_plugins: Vec<crate::PluginStatus>,
    /// Ids whose tree passed SHA-256 catalog verification in this host.
    verified_ids: std::collections::BTreeSet<String>,
    /// When set, only catalog-verified plugins may be mounted. Host startup
    /// enables this so the old unverified discovery path fails closed (PA-03).
    catalog_required: bool,
}

impl Drop for ExternalPluginHost {
    fn drop(&mut self) {
        // Last-resort cleanup: process-backed plugins must not be left running
        // if a caller forgets to call `shutdown()` explicitly (PA-03).
        self.shutdown();
    }
}

impl ExternalPluginHost {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Refuse any plugin that has not been verified against the SHA-256
    /// catalog. Production startup calls this before mounting so the legacy
    /// discovery-only mount path cannot launch unverified code (PA-03).
    pub fn require_verified_mounts(&mut self) -> &mut Self {
        self.catalog_required = true;
        self
    }

    /// Mount one plugin process.
    ///
    /// # Errors
    ///
    /// Returns [`HostError`] when the plugin id is already mounted, its
    /// manifest is invalid, a dependency is missing or failed, the process
    /// cannot start, or the mount is refused.
    pub fn mount(&mut self, manifest: ExternalPluginManifest) -> Result<(), HostError> {
        self.mount_with_working_directory(manifest, None)
    }

    /// Mount one plugin process whose files live in `plugin_directory`.
    ///
    /// # Errors
    ///
    /// Returns [`HostError`] when the plugin id is already mounted, its
    /// manifest is invalid, a dependency is missing or failed, the process
    /// cannot start, or the mount is refused.
    pub fn mount_in(
        &mut self,
        manifest: ExternalPluginManifest,
        plugin_directory: &Path,
    ) -> Result<(), HostError> {
        self.mount_with_working_directory(manifest, Some(plugin_directory))
    }

    fn mount_with_working_directory(
        &mut self,
        manifest: ExternalPluginManifest,
        working_directory: Option<&Path>,
    ) -> Result<(), HostError> {
        self.ensure_plugin_id_available(&manifest.id)?;
        if let Err(error) = crate::manifest::validate_manifest(&manifest, None) {
            let error = HostError::InvalidManifest(error.to_string());
            self.record_failure(&manifest, error.to_string());
            return Err(error);
        }
        if let Err(error) = self.ensure_dependencies_available(&manifest) {
            self.record_failure(&manifest, error.to_string());
            return Err(error);
        }
        // The error path still needs the manifest after the process start has
        // consumed it, so keep one clone for that path only.
        let failure_manifest = manifest.clone();
        let plugin = match HostedPlugin::start_in(manifest, working_directory) {
            Ok(plugin) => plugin,
            Err(error) => {
                self.record_failure(&failure_manifest, error.to_string());
                return Err(error);
            }
        };
        self.try_mount_plugin(plugin)
    }

    /// Mount one catalog-verified plugin.
    ///
    /// # Errors
    ///
    /// Returns [`HostError`] when the plugin id is already mounted, catalog
    /// verification fails, a dependency is missing or failed, the process
    /// cannot start, or the mount is refused.
    pub fn mount_verified(
        &mut self,
        catalog: &crate::Catalog,
        plugin_root: &Path,
        plugin_id: &str,
    ) -> Result<(), HostError> {
        self.ensure_plugin_id_available(plugin_id)?;
        let verified = match catalog.verify_installed(plugin_root, plugin_id) {
            Ok(verified) => verified,
            Err(error) => {
                let error = HostError::CatalogVerification(error);
                self.record_plugin_failure(plugin_id.to_string(), error.to_string());
                return Err(error);
            }
        };
        if let Err(error) = self.ensure_dependencies_available(&verified.manifest) {
            self.record_failure(&verified.manifest, error.to_string());
            return Err(error);
        }
        let plugin = match HostedPlugin::start_in(
            verified.manifest.clone(),
            Some(&verified.plugin_directory),
        ) {
            Ok(plugin) => plugin,
            Err(error) => {
                self.record_failure(&verified.manifest, error.to_string());
                return Err(error);
            }
        };
        // Only mark the id after verification and a successful process start.
        self.verified_ids.insert(plugin_id.to_string());
        self.try_mount_plugin(plugin)
    }

    /// Mount every pinned plugin in the catalog, in dependency order. Any
    /// entry that cannot be verified is recorded as a failure and surfaced to
    /// the caller; no discovered-but-unpinned plugin is ever launched.
    pub fn mount_all_verified(
        &mut self,
        catalog: &crate::Catalog,
        plugin_root: &Path,
    ) -> Vec<HostError> {
        let mut errors = Vec::new();
        let mut verified = BTreeMap::new();
        for id in catalog.plugins.keys() {
            match catalog.verify_installed(plugin_root, id) {
                Ok(entry) => {
                    verified.insert(id.clone(), entry);
                }
                Err(error) => {
                    let error = HostError::CatalogVerification(error);
                    self.record_plugin_failure(id.clone(), error.to_string());
                    errors.push(error);
                }
            }
        }

        let pending = verified
            .iter()
            .map(|(id, entry)| (id.clone(), entry.manifest.clone()))
            .collect::<BTreeMap<_, _>>();
        let active = self
            .plugins
            .iter()
            .map(|plugin| plugin.manifest.id.clone())
            .collect::<std::collections::BTreeSet<_>>();
        let previously_failed = self
            .failed_plugins
            .iter()
            .map(|status| {
                (
                    status.id.clone(),
                    status
                        .failure_reason
                        .clone()
                        .unwrap_or_else(|| "startup failed without a recorded cause".into()),
                )
            })
            .collect::<BTreeMap<_, _>>();
        let (order, failures) = external_activation_plan(&pending, &active, &previously_failed);
        for (id, error) in failures {
            self.record_plugin_failure(id, error.to_string());
            errors.push(error);
        }
        for id in order {
            if verified.contains_key(&id) {
                if let Err(error) = self.mount_verified(catalog, plugin_root, &id) {
                    errors.push(error);
                }
            }
        }
        errors
    }

    pub fn mount_all_in(
        &mut self,
        manifests: Vec<ExternalPluginManifest>,
        plugin_root: &Path,
    ) -> Vec<HostError> {
        let mut pending = BTreeMap::new();
        let mut errors = Vec::new();
        let mut duplicate_ids = std::collections::BTreeSet::new();
        for manifest in manifests {
            if self
                .plugins
                .iter()
                .any(|plugin| plugin.manifest.id == manifest.id)
            {
                errors.push(HostError::DuplicatePlugin(manifest.id));
                continue;
            }
            if duplicate_ids.contains(&manifest.id) {
                errors.push(HostError::DuplicatePlugin(manifest.id));
                continue;
            }
            if pending.remove(&manifest.id).is_some() {
                let id = manifest.id;
                duplicate_ids.insert(id.clone());
                let reason = "duplicate external plugin ID in discovery set";
                self.record_plugin_failure(id.clone(), reason);
                errors.push(HostError::DuplicatePlugin(id));
                continue;
            }
            if let Err(error) = crate::manifest::validate_manifest(&manifest, None) {
                let error = HostError::InvalidManifest(error.to_string());
                self.record_failure(&manifest, error.to_string());
                errors.push(error);
                continue;
            }
            pending.insert(manifest.id.clone(), manifest);
        }

        let active = self
            .plugins
            .iter()
            .map(|plugin| plugin.manifest.id.clone())
            .collect::<std::collections::BTreeSet<_>>();
        let previously_failed = self
            .failed_plugins
            .iter()
            .map(|status| {
                (
                    status.id.clone(),
                    status
                        .failure_reason
                        .clone()
                        .unwrap_or_else(|| "startup failed without a recorded cause".into()),
                )
            })
            .collect::<BTreeMap<_, _>>();
        let (order, failures) = external_activation_plan(&pending, &active, &previously_failed);
        for (id, error) in failures {
            if let Some(manifest) = pending.get(&id) {
                self.record_failure(manifest, error.to_string());
            }
            errors.push(error);
        }
        for id in order {
            if let Some(manifest) = pending.remove(&id) {
                let plugin_directory = plugin_root.join(&manifest.id);
                if let Err(error) = self.mount_in(manifest, &plugin_directory) {
                    errors.push(error);
                }
            }
        }
        errors
    }

    fn ensure_dependencies_available(
        &self,
        manifest: &ExternalPluginManifest,
    ) -> Result<(), HostError> {
        for dependency in &manifest.dependencies {
            if !self
                .plugins
                .iter()
                .any(|plugin| plugin.manifest.id == *dependency)
            {
                if let Some(status) = self
                    .failed_plugins
                    .iter()
                    .find(|status| status.id == *dependency)
                {
                    return Err(HostError::DependencyFailed {
                        plugin: manifest.id.clone(),
                        dependency: dependency.clone(),
                        reason: status
                            .failure_reason
                            .clone()
                            .unwrap_or_else(|| "startup failed without a recorded cause".into()),
                    });
                }
                return Err(HostError::MissingDependency {
                    plugin: manifest.id.clone(),
                    dependency: dependency.clone(),
                });
            }
        }
        Ok(())
    }

    fn record_failure(&mut self, manifest: &ExternalPluginManifest, reason: String) {
        self.failed_plugins
            .retain(|status| status.id != manifest.id);
        self.failed_plugins.push(external_plugin_status(
            manifest,
            crate::PluginState::Failed,
            Some(reason),
        ));
    }

    pub fn record_plugin_failure(
        &mut self,
        plugin_id: impl Into<String>,
        reason: impl Into<String>,
    ) {
        let plugin_id = plugin_id.into();
        self.failed_plugins.retain(|status| status.id != plugin_id);
        self.failed_plugins.push(crate::PluginStatus {
            id: plugin_id,
            version: "unknown".into(),
            category: None,
            dependencies: Vec::new(),
            capabilities: Vec::new(),
            requested_permissions: Vec::new(),
            granted_permissions: Vec::new(),
            state: crate::PluginState::Failed,
            failure_reason: Some(reason.into()),
        });
    }

    fn ensure_plugin_id_available(&self, plugin_id: &str) -> Result<(), HostError> {
        if self
            .plugins
            .iter()
            .any(|plugin| plugin.manifest.id == plugin_id)
        {
            return Err(HostError::DuplicatePlugin(plugin_id.to_string()));
        }
        Ok(())
    }

    pub fn mount_plugin(&mut self, plugin: HostedPlugin) {
        if let Err(error) = self.try_mount_plugin(plugin) {
            tracing::error!(%error, "external plugin was refused by the host");
        }
    }

    /// Mount one already started plugin.
    ///
    /// # Errors
    ///
    /// Returns [`HostError`] when the plugin is unverified under a
    /// verification-required host, the id is already mounted, or a dependency
    /// is missing or failed.
    pub fn try_mount_plugin(&mut self, plugin: HostedPlugin) -> Result<(), HostError> {
        if self.catalog_required && !self.verified_ids.contains(&plugin.manifest.id) {
            let error = HostError::UnverifiedMount(plugin.manifest.id.clone());
            plugin.shutdown();
            self.record_plugin_failure(plugin.manifest.id.clone(), error.to_string());
            return Err(error);
        }
        if let Err(error) = self.ensure_plugin_id_available(&plugin.manifest.id) {
            plugin.shutdown();
            return Err(error);
        }
        if let Err(error) = self.ensure_dependencies_available(&plugin.manifest) {
            let manifest = plugin.manifest.clone();
            plugin.shutdown();
            self.record_failure(&manifest, error.to_string());
            return Err(error);
        }
        self.failed_plugins
            .retain(|status| status.id != plugin.manifest.id);
        self.plugins.push(plugin);
        Ok(())
    }

    #[must_use]
    pub fn plugins(&self) -> &[HostedPlugin] {
        &self.plugins
    }

    #[must_use]
    pub fn statuses(&self) -> Vec<crate::PluginStatus> {
        let active = self.plugins.iter().map(|plugin| {
            let mut status =
                external_plugin_status(&plugin.manifest, crate::PluginState::Active, None);
            status.capabilities = plugin
                .tools
                .iter()
                .map(|tool| format!("tool.{}", tool.name))
                .collect();
            status
        });
        active.chain(self.failed_plugins.iter().cloned()).collect()
    }

    #[must_use]
    pub fn health_checker(&self) -> crate::PluginHealthChecker {
        crate::PluginHealthChecker::default().with_external_transports(
            self.plugins
                .iter()
                .map(|plugin| (plugin.manifest.id.clone(), plugin.transport.clone()))
                .collect(),
        )
    }

    #[must_use]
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

    /// Call a qualified tool name (`plugin_id.tool_name`) on a mounted plugin.
    ///
    /// # Errors
    ///
    /// Returns [`HostError::UnknownTool`] when no mounted plugin provides that
    /// name, or [`HostError`] when the call fails.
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

    pub fn shutdown(&self) {
        for plugin in &self.plugins {
            plugin.shutdown();
        }
    }
}

fn external_activation_plan(
    pending: &BTreeMap<String, ExternalPluginManifest>,
    active: &std::collections::BTreeSet<String>,
    previously_failed: &BTreeMap<String, String>,
) -> (Vec<String>, Vec<(String, HostError)>) {
    let mut blocked = BTreeMap::<String, HostError>::new();
    loop {
        let newly_blocked = pending.iter().find_map(|(id, manifest)| {
            if blocked.contains_key(id) {
                return None;
            }
            manifest.dependencies.iter().find_map(|dependency| {
                if active.contains(dependency) {
                    return None;
                }
                if let Some(dependency_error) = blocked.get(dependency) {
                    return Some((
                        id.clone(),
                        HostError::DependencyFailed {
                            plugin: id.clone(),
                            dependency: dependency.clone(),
                            reason: dependency_error.to_string(),
                        },
                    ));
                }
                if pending.contains_key(dependency) {
                    None
                } else if let Some(reason) = previously_failed.get(dependency) {
                    Some((
                        id.clone(),
                        HostError::DependencyFailed {
                            plugin: id.clone(),
                            dependency: dependency.clone(),
                            reason: reason.clone(),
                        },
                    ))
                } else {
                    Some((
                        id.clone(),
                        HostError::MissingDependency {
                            plugin: id.clone(),
                            dependency: dependency.clone(),
                        },
                    ))
                }
            })
        });
        let Some((id, error)) = newly_blocked else {
            break;
        };
        blocked.insert(id, error);
    }

    let mut indegree = BTreeMap::<String, usize>::new();
    let mut dependents = BTreeMap::<String, Vec<String>>::new();
    for (id, manifest) in pending {
        if blocked.contains_key(id) {
            continue;
        }
        let unresolved = manifest
            .dependencies
            .iter()
            .filter(|dependency| !active.contains(*dependency));
        let mut count = 0;
        for dependency in unresolved {
            count += 1;
            dependents
                .entry(dependency.clone())
                .or_default()
                .push(id.clone());
        }
        indegree.insert(id.clone(), count);
    }

    let mut ready = indegree
        .iter()
        .filter_map(|(id, degree)| (*degree == 0).then_some(id.clone()))
        .collect::<std::collections::BTreeSet<_>>();
    let mut order = Vec::with_capacity(indegree.len());
    while let Some(id) = ready.iter().next().cloned() {
        ready.remove(&id);
        order.push(id.clone());
        if let Some(children) = dependents.get(&id) {
            for child in children {
                if let Some(degree) = indegree.get_mut(child) {
                    *degree -= 1;
                    if *degree == 0 {
                        ready.insert(child.clone());
                    }
                }
            }
        }
    }

    let ordered = order
        .iter()
        .cloned()
        .collect::<std::collections::BTreeSet<_>>();
    let unresolved = indegree
        .keys()
        .filter(|id| !ordered.contains(*id))
        .cloned()
        .collect::<std::collections::BTreeSet<_>>();
    let cycle_nodes = external_dependency_cycle_nodes(&unresolved, pending);
    for id in &unresolved {
        let error = if cycle_nodes.contains(id) {
            HostError::DependencyCycle { plugin: id.clone() }
        } else {
            let dependency = pending[id]
                .dependencies
                .iter()
                .find(|dependency| unresolved.contains(*dependency))
                .cloned()
                .unwrap_or_else(|| "unknown".into());
            HostError::DependencyFailed {
                plugin: id.clone(),
                dependency,
                reason: "its prerequisite is blocked by a dependency cycle".into(),
            }
        };
        blocked.insert(id.clone(), error);
    }
    let failures = blocked.into_iter().collect();
    (order, failures)
}

fn external_dependency_cycle_nodes(
    unresolved: &std::collections::BTreeSet<String>,
    pending: &BTreeMap<String, ExternalPluginManifest>,
) -> std::collections::BTreeSet<String> {
    let mut graph = BTreeMap::<String, Vec<String>>::new();
    let mut reverse = BTreeMap::<String, Vec<String>>::new();
    for id in unresolved {
        let dependencies = pending[id]
            .dependencies
            .iter()
            .filter(|dependency| unresolved.contains(*dependency))
            .cloned()
            .collect::<Vec<_>>();
        for dependency in &dependencies {
            reverse
                .entry(dependency.clone())
                .or_default()
                .push(id.clone());
        }
        graph.insert(id.clone(), dependencies);
    }

    let mut visited = std::collections::BTreeSet::new();
    let mut finished = Vec::with_capacity(unresolved.len());
    for root in unresolved {
        if !visited.insert(root.clone()) {
            continue;
        }
        let mut stack = vec![(root.clone(), 0usize)];
        while let Some((node, next_neighbor)) = stack.last_mut() {
            let neighbors = graph.get(node).map(Vec::as_slice).unwrap_or_default();
            match neighbors.get(*next_neighbor) {
                Some(neighbor) => {
                    let neighbor = neighbor.clone();
                    *next_neighbor += 1;
                    if visited.insert(neighbor.clone()) {
                        stack.push((neighbor, 0));
                    }
                }
                None => {
                    if let Some((node, _)) = stack.pop() {
                        finished.push(node);
                    }
                }
            }
        }
    }

    visited.clear();
    let mut cycle_nodes = std::collections::BTreeSet::new();
    for root in finished.into_iter().rev() {
        if !visited.insert(root.clone()) {
            continue;
        }
        let mut component = Vec::new();
        let mut stack = vec![root];
        while let Some(node) = stack.pop() {
            component.push(node.clone());
            if let Some(neighbors) = reverse.get(&node) {
                for neighbor in neighbors {
                    if visited.insert(neighbor.clone()) {
                        stack.push(neighbor.clone());
                    }
                }
            }
        }
        let self_cycle = match component.as_slice() {
            [only] => graph
                .get(only)
                .is_some_and(|neighbors| neighbors.contains(only)),
            _ => false,
        };
        if component.len() > 1 || self_cycle {
            cycle_nodes.extend(component);
        }
    }
    cycle_nodes
}

fn external_plugin_status(
    manifest: &ExternalPluginManifest,
    state: crate::PluginState,
    failure_reason: Option<String>,
) -> crate::PluginStatus {
    crate::PluginStatus {
        id: manifest.id.clone(),
        version: manifest.version.clone(),
        category: manifest
            .category
            .as_ref()
            .zip(manifest.subcategory.as_ref())
            .map(|(category, subcategory)| {
                crate::PluginCategory::new(category.clone(), subcategory.clone())
            }),
        dependencies: manifest.dependencies.clone(),
        capabilities: manifest
            .tools
            .iter()
            .map(|tool| format!("tool.{}", tool.name))
            .collect(),
        requested_permissions: manifest.permissions.clone(),
        granted_permissions: Vec::new(),
        state,
        failure_reason,
    }
}

#[must_use]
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

    #[test]
    fn protocol_frames_are_bounded_and_response_envelopes_are_correlated() {
        let valid =
            decode_protocol_frame("{\"jsonrpc\":\"2.0\",\"id\":7,\"result\":{}}\n").unwrap();
        assert_eq!(valid["id"], 7);
        assert!(decode_protocol_frame("{}").is_err());
        let oversized = format!("{}\n", "x".repeat(MAX_PROTOCOL_FRAME_BYTES));
        assert!(decode_protocol_frame(&oversized).is_err());

        let response = json!({"jsonrpc":"2.0", "id":7, "result":{}});
        assert!(validate_response_envelope(&response, 7).is_ok());
        assert!(validate_response_envelope(&response, 8).is_err());
        assert!(validate_response_envelope(&json!({"id":7}), 7).is_err());
    }

    #[test]
    fn plugin_stderr_is_redacted_before_it_is_logged() {
        let redactor = phoenix_security::Redactor::new();
        let output = redact_stderr(
            &redactor,
            b"upstream rejected key sk-abcdefghijklmnopqrstuvwxyz123456\n",
        );
        assert!(
            !output.contains("sk-abcdefghijklmnopqrstuvwxyz123456"),
            "{output}"
        );
        assert!(output.contains("[REDACTED]"), "{output}");
        assert!(
            output.contains("upstream rejected key"),
            "the diagnostic is kept: {output}"
        );
    }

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

    struct InvalidToolsTransport;

    impl PluginTransport for InvalidToolsTransport {
        fn call(&self, method: &str, _params: Value) -> Result<Value, HostError> {
            match method {
                "initialize" => Ok(json!({"protocolVersion": HOST_PROTOCOL_VERSION})),
                "tools/list" => Ok(json!({
                    "tools": [
                        {"name":"valid", "description":"valid", "inputSchema":{"type":"object"}},
                        {"name":"invalid.name", "description":"must not be silently skipped", "inputSchema":{"type":"object"}}
                    ]
                })),
                other => Err(HostError::Protocol {
                    plugin: "demo".into(),
                    method: other.into(),
                    reason: "unexpected method".into(),
                }),
            }
        }
    }

    struct WrongHandshakeTransport;

    impl PluginTransport for WrongHandshakeTransport {
        fn call(&self, method: &str, _params: Value) -> Result<Value, HostError> {
            match method {
                "initialize" => Ok(json!({"protocolVersion": HOST_PROTOCOL_VERSION + 1})),
                other => Err(HostError::Protocol {
                    plugin: "demo".into(),
                    method: other.into(),
                    reason: "initialization should have stopped discovery".into(),
                }),
            }
        }
    }

    fn manifest() -> ExternalPluginManifest {
        ExternalPluginManifest {
            id: "demo".into(),
            version: "1.0.0".into(),
            api_version: crate::manifest::SUPPORTED_API_VERSION,
            dependencies: Vec::new(),
            category: None,
            subcategory: None,
            description: "A demo plugin.".into(),
            command: "demo-server".into(),
            args: Vec::new(),
            env: BTreeMap::new(),
            tools: Vec::new(),
            permissions: vec!["tools.register".into()],
        }
    }

    #[test]
    fn external_activation_plan_orders_dependencies_before_dependents() {
        let dependency = manifest();
        let mut dependent = manifest();
        dependent.id = "demo.addon".into();
        dependent.dependencies.push("demo".into());
        let pending = BTreeMap::from([
            (dependent.id.clone(), dependent),
            (dependency.id.clone(), dependency),
        ]);

        let (order, failures) = external_activation_plan(
            &pending,
            &std::collections::BTreeSet::new(),
            &BTreeMap::new(),
        );

        assert!(failures.is_empty());
        assert_eq!(order, vec!["demo", "demo.addon"]);
    }

    #[test]
    fn duplicate_discovered_ids_are_all_refused_and_reported_failed() {
        let mut first = manifest();
        first.id = "demo.duplicate".into();
        let mut second = first.clone();
        second.version = "2.0.0".into();
        let mut host = ExternalPluginHost::new();

        let errors = host.mount_all_in(vec![first, second], Path::new("unused"));

        assert_eq!(errors.len(), 1);
        assert!(matches!(
            &errors[0],
            HostError::DuplicatePlugin(id) if id == "demo.duplicate"
        ));
        assert!(host.plugins().is_empty());
        let statuses = host.statuses();
        assert_eq!(statuses.len(), 1);
        assert_eq!(statuses[0].id, "demo.duplicate");
        assert_eq!(statuses[0].state, crate::PluginState::Failed);
        assert!(statuses[0]
            .failure_reason
            .as_deref()
            .is_some_and(|reason| reason.contains("duplicate")));
    }

    #[test]
    fn external_activation_plan_blocks_missing_and_transitive_dependencies() {
        let mut root = manifest();
        root.id = "demo.root".into();
        root.dependencies.push("missing.provider".into());
        let mut dependent = manifest();
        dependent.id = "demo.dependent".into();
        dependent.dependencies.push("demo.root".into());
        let pending = BTreeMap::from([(root.id.clone(), root), (dependent.id.clone(), dependent)]);

        let (order, failures) = external_activation_plan(
            &pending,
            &std::collections::BTreeSet::new(),
            &BTreeMap::new(),
        );

        assert_eq!(order.len(), 0);
        assert_eq!(failures.len(), 2);
        assert!(failures
            .iter()
            .any(|(id, error)| id == "demo.root"
                && matches!(error, HostError::MissingDependency { .. })));
        assert!(failures.iter().any(|(id, error)| id == "demo.dependent"
            && matches!(error, HostError::DependencyFailed { .. })));
    }

    #[test]
    fn external_activation_plan_reports_previously_failed_prerequisites() {
        let mut dependent = manifest();
        dependent.id = "demo.consumer".into();
        dependent.dependencies.push("demo.provider".into());
        let pending = BTreeMap::from([(dependent.id.clone(), dependent)]);
        let previous_failures = BTreeMap::from([(
            "demo.provider".to_string(),
            "plugin handshake timed out".to_string(),
        )]);

        let (order, failures) = external_activation_plan(
            &pending,
            &std::collections::BTreeSet::new(),
            &previous_failures,
        );

        assert_eq!(order.len(), 0);
        assert_eq!(failures.len(), 1);
        assert!(failures.iter().any(|(id, error)| {
            id == "demo.consumer"
                && matches!(error, HostError::DependencyFailed { dependency, reason, .. }
                    if dependency == "demo.provider" && reason == "plugin handshake timed out")
        }));
    }

    #[test]
    fn external_activation_plan_marks_cycles_without_blocking_independent_plugins() {
        let mut first = manifest();
        first.id = "demo.first".into();
        first.dependencies.push("demo.second".into());
        let mut second = manifest();
        second.id = "demo.second".into();
        second.dependencies.push("demo.first".into());
        let independent = manifest();
        let mut dependent_on_cycle = manifest();
        dependent_on_cycle.id = "demo.after-cycle".into();
        dependent_on_cycle.dependencies.push("demo.first".into());
        let pending = BTreeMap::from([
            (first.id.clone(), first),
            (second.id.clone(), second),
            (independent.id.clone(), independent),
            (dependent_on_cycle.id.clone(), dependent_on_cycle),
        ]);

        let (order, failures) = external_activation_plan(
            &pending,
            &std::collections::BTreeSet::new(),
            &BTreeMap::new(),
        );

        assert_eq!(order, vec!["demo"]);
        assert_eq!(failures.len(), 3);
        assert!(failures
            .iter()
            .all(|(id, _)| id == "demo.first" || id == "demo.second" || id == "demo.after-cycle"));
        assert!(failures.iter().any(|(id, error)| {
            id == "demo.first" && matches!(error, HostError::DependencyCycle { .. })
        }));
        assert!(failures.iter().any(|(id, error)| {
            id == "demo.after-cycle" && matches!(error, HostError::DependencyFailed { .. })
        }));
    }

    #[test]
    fn cycle_detection_separates_multiple_cycles_from_dependents() {
        let mut first_a = manifest();
        first_a.id = "demo.first_a".into();
        first_a.dependencies.push("demo.first_b".into());
        let mut first_b = manifest();
        first_b.id = "demo.first_b".into();
        first_b.dependencies.push("demo.first_a".into());
        let mut second_a = manifest();
        second_a.id = "demo.second_a".into();
        second_a.dependencies.push("demo.second_b".into());
        let mut second_b = manifest();
        second_b.id = "demo.second_b".into();
        second_b.dependencies.push("demo.second_a".into());
        let mut dependent = manifest();
        dependent.id = "demo.dependent".into();
        dependent.dependencies.push("demo.second_a".into());
        let independent = manifest();
        let pending = BTreeMap::from([
            (first_a.id.clone(), first_a),
            (first_b.id.clone(), first_b),
            (second_a.id.clone(), second_a),
            (second_b.id.clone(), second_b),
            (dependent.id.clone(), dependent),
            (independent.id.clone(), independent),
        ]);
        let unresolved = pending
            .keys()
            .cloned()
            .collect::<std::collections::BTreeSet<_>>();

        let cycle_nodes = external_dependency_cycle_nodes(&unresolved, &pending);

        assert_eq!(
            cycle_nodes,
            [
                "demo.first_a".to_string(),
                "demo.first_b".to_string(),
                "demo.second_a".to_string(),
                "demo.second_b".to_string(),
            ]
            .into_iter()
            .collect()
        );
    }

    #[test]
    fn a_plugin_is_started_and_its_tools_are_learned() {
        let transport = FakeTransport::new("demo");
        let plugin = HostedPlugin::with_transport(manifest(), Box::new(transport)).unwrap();
        assert_eq!(plugin.tools.len(), 2);
        assert_eq!(plugin.tools[0].name, "echo");
    }

    #[test]
    fn malformed_advertised_tools_fail_plugin_activation_instead_of_being_dropped() {
        let error = HostedPlugin::with_transport(manifest(), Box::new(InvalidToolsTransport))
            .expect_err("invalid tool declarations should fail discovery");
        assert!(matches!(
            error,
            HostError::Protocol {
                method,
                ..
            } if method == "tools/list"
        ));
    }

    #[test]
    fn a_plugin_must_negotiate_the_host_protocol_version() {
        let error = HostedPlugin::with_transport(manifest(), Box::new(WrongHandshakeTransport))
            .expect_err("a mismatched protocol version should fail initialization");
        assert!(matches!(
            error,
            HostError::Protocol {
                method,
                ..
            } if method == "initialize"
        ));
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
    fn duplicate_plugin_ids_are_rejected_before_starting_another_process() {
        let mut host = ExternalPluginHost::new();
        let plugin =
            HostedPlugin::with_transport(manifest(), Box::new(FakeTransport::new("demo"))).unwrap();
        host.mount_plugin(plugin);
        let mut duplicate = manifest();
        duplicate.command = "nonexistent-plugin-command".into();

        assert!(matches!(
            host.mount(duplicate),
            Err(HostError::DuplicatePlugin(id)) if id == "demo"
        ));
        assert_eq!(host.plugins().len(), 1);
    }

    #[test]
    fn a_plugin_that_cannot_be_started_is_reported() {
        let mut broken = manifest();
        broken.command = "a-command-that-does-not-exist-anywhere".into();
        let error = HostedPlugin::start(broken).unwrap_err();
        match error {
            HostError::Unavailable(details) => {
                assert!(details.contains("demo"));
                assert!(details.contains("could not launch"));
            }
            other => panic!("expected an unavailable startup error, got {other:?}"),
        }
    }

    #[test]
    fn external_plugin_startup_failure_is_available_in_shared_inventory() {
        let mut broken = manifest();
        broken.command = "a-command-that-does-not-exist-anywhere".into();
        let mut host = ExternalPluginHost::new();

        assert!(host.mount(broken).is_err());

        let statuses = host.statuses();
        assert_eq!(statuses.len(), 1);
        assert_eq!(statuses[0].id, "demo");
        assert_eq!(statuses[0].state, crate::PluginState::Failed);
        assert!(statuses[0]
            .failure_reason
            .as_deref()
            .is_some_and(|reason| reason.contains("could not launch")));
        assert_eq!(
            statuses[0].requested_permissions,
            vec!["tools.register".to_string()]
        );
        assert_eq!(statuses[0].granted_permissions.len(), 0);
    }

    #[test]
    fn failed_prerequisite_blocks_mount_and_carries_startup_diagnostic() {
        let mut provider = manifest();
        provider.command = "a-command-that-does-not-exist-anywhere".into();
        let mut dependent = manifest();
        dependent.id = "demo.consumer".into();
        dependent.dependencies.push("demo".into());
        let mut host = ExternalPluginHost::new();

        assert!(host.mount(provider).is_err());
        let error = host.mount(dependent).unwrap_err();

        assert!(matches!(
            error,
            HostError::DependencyFailed {
                plugin,
                dependency,
                reason,
            } if plugin == "demo.consumer"
                && dependency == "demo"
                && reason.contains("could not launch")
        ));
        let statuses = host.statuses();
        assert_eq!(statuses.len(), 2);
        assert!(statuses.iter().any(|status| {
            status.id == "demo.consumer"
                && status.state == crate::PluginState::Failed
                && status
                    .failure_reason
                    .as_deref()
                    .is_some_and(|reason| reason.contains("could not launch"))
        }));
    }

    #[test]
    fn discovery_failure_is_visible_to_dependents_without_launching_them() {
        let mut dependent = manifest();
        dependent.id = "demo.consumer".into();
        dependent.dependencies.push("demo.provider".into());
        let mut host = ExternalPluginHost::new();
        host.record_plugin_failure("demo.provider", "manifest could not be parsed".to_string());

        let errors = host.mount_all_in(vec![dependent], Path::new("unused"));

        assert_eq!(errors.len(), 1);
        assert!(matches!(
            &errors[0],
            HostError::DependencyFailed { dependency, reason, .. }
                if dependency == "demo.provider" && reason.contains("manifest could not be parsed")
        ));
        let statuses = host.statuses();
        assert_eq!(statuses.len(), 2);
        assert!(statuses.iter().any(|status| {
            status.id == "demo.consumer"
                && status.state == crate::PluginState::Failed
                && status
                    .failure_reason
                    .as_deref()
                    .is_some_and(|reason| reason.contains("demo.provider"))
        }));
    }

    #[test]
    fn active_external_plugins_use_the_shared_inventory_shape() {
        let mut active = manifest();
        active.category = Some("integrations".into());
        active.subcategory = Some("status".into());
        let plugin =
            HostedPlugin::with_transport(active, Box::new(FakeTransport::new("demo"))).unwrap();
        let mut host = ExternalPluginHost::new();
        host.mount_plugin(plugin);

        let statuses = host.statuses();
        assert_eq!(statuses.len(), 1);
        assert_eq!(statuses[0].state, crate::PluginState::Active);
        assert_eq!(
            statuses[0].category,
            Some(crate::PluginCategory::new("integrations", "status"))
        );
        assert!(statuses[0]
            .capabilities
            .iter()
            .any(|capability| capability == "tool.echo"));
        assert_eq!(statuses[0].granted_permissions.len(), 0);
    }

    #[test]
    fn injected_transport_plugins_must_satisfy_dependencies_and_can_retry() {
        let mut dependent_manifest = manifest();
        dependent_manifest.id = "demo.consumer".into();
        dependent_manifest.dependencies.push("demo.provider".into());
        let mut host = ExternalPluginHost::new();
        let blocked = HostedPlugin::with_transport(
            dependent_manifest.clone(),
            Box::new(FakeTransport::new("demo.consumer")),
        )
        .unwrap();

        assert!(matches!(
            host.try_mount_plugin(blocked),
            Err(HostError::MissingDependency { .. })
        ));
        assert!(host.plugins().is_empty());
        assert!(host.statuses().iter().any(|status| {
            status.id == "demo.consumer" && status.state == crate::PluginState::Failed
        }));

        let mut provider_manifest = manifest();
        provider_manifest.id = "demo.provider".into();
        let provider = HostedPlugin::with_transport(
            provider_manifest,
            Box::new(FakeTransport::new("demo.provider")),
        )
        .unwrap();
        host.try_mount_plugin(provider).unwrap();
        let dependent = HostedPlugin::with_transport(
            dependent_manifest,
            Box::new(FakeTransport::new("demo.consumer")),
        )
        .unwrap();
        host.try_mount_plugin(dependent).unwrap();

        assert_eq!(host.plugins().len(), 2);
        assert!(host.statuses().iter().any(
            |status| status.id == "demo.consumer" && status.state == crate::PluginState::Active
        ));
    }

    #[cfg(unix)]
    #[test]
    fn stdio_transport_health_reports_child_process_liveness() {
        let transport = StdioTransport::start(
            "health-test",
            "sh",
            &["-c".into(), "sleep 5".into()],
            &BTreeMap::new(),
            None,
        )
        .unwrap();

        assert!(transport.health_check("health-test").is_ok());
        transport.terminate();
        assert!(transport.health_check("health-test").is_err());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn external_health_checker_reports_process_exit_in_shared_health_shape() {
        let transport = Arc::new(
            StdioTransport::start(
                "health-test",
                "sh",
                &["-c".into(), "sleep 5".into()],
                &BTreeMap::new(),
                None,
            )
            .unwrap(),
        );
        let checker = crate::PluginHealthChecker::default()
            .with_external_transports(vec![("health-test".into(), transport.clone())]);
        assert_eq!(
            checker.check().await,
            vec![crate::PluginHealth {
                id: "health-test".into(),
                healthy: true,
                message: None,
            }]
        );

        transport.terminate();
        let result = checker.check().await;
        assert_eq!(result.len(), 1);
        assert!(!result[0].healthy);
        assert!(result[0]
            .message
            .as_deref()
            .is_some_and(|message| message.contains("process exited")));
    }

    #[cfg(unix)]
    #[test]
    fn closing_a_plugin_kills_its_descendant_processes() {
        let directory = tempfile::tempdir().unwrap();
        let marker = directory.path().join("descendant-survived");
        let mut env = BTreeMap::new();
        env.insert(
            "PHOENIX_TEST_MARKER".into(),
            marker.to_string_lossy().into_owned(),
        );
        let script = r#"
            (sleep 0.5; printf survived > "$PHOENIX_TEST_MARKER") &
            printf '{"jsonrpc":"2.0","id":1,"result":{"ready":true}}\n'
            wait
        "#;
        let transport =
            StdioTransport::start("tree-test", "sh", &["-c".into(), script.into()], &env, None)
                .unwrap();
        assert_eq!(
            transport.call("initialize", json!({})).unwrap()["ready"],
            true
        );

        transport.close();
        transport.close();
        std::thread::sleep(std::time::Duration::from_millis(800));
        assert!(!marker.exists(), "a descendant outlived plugin shutdown");
    }

    #[test]
    fn verified_mount_refuses_a_changed_tree_before_starting_a_process() {
        let root = tempfile::tempdir().unwrap();
        let tree = root.path().join("demo");
        std::fs::create_dir_all(&tree).unwrap();
        std::fs::write(
            tree.join(crate::manifest::MANIFEST_FILE),
            "id = \"demo\"\nversion = \"1.0.0\"\ncommand = \"nonexistent-plugin-command\"\n",
        )
        .unwrap();
        let entry = crate::CatalogEntry {
            id: "demo".into(),
            source: "https://example.invalid/demo".into(),
            sha256: "a".repeat(64),
            subdir: None,
        };
        let catalog = crate::Catalog {
            plugins: BTreeMap::from([("demo".into(), entry)]),
        };
        let mut host = ExternalPluginHost::new();

        let error = host
            .mount_verified(&catalog, root.path(), "demo")
            .unwrap_err();
        assert!(matches!(
            error,
            HostError::CatalogVerification(crate::CatalogError::PinMismatch { .. })
        ));
        assert!(host.plugins().is_empty());
    }

    #[test]
    fn an_unverified_plugin_mount_fails_closed_when_the_catalog_is_required() {
        let mut host = ExternalPluginHost::new();
        host.require_verified_mounts();
        let plugin =
            HostedPlugin::with_transport(manifest(), Box::new(FakeTransport::new("demo"))).unwrap();
        let error = host.try_mount_plugin(plugin).unwrap_err();
        assert!(matches!(error, HostError::UnverifiedMount(id) if id == "demo"));
        assert!(host.plugins().is_empty());
        assert!(host.statuses().iter().any(|status| {
            status.id == "demo"
                && status
                    .failure_reason
                    .as_deref()
                    .is_some_and(|reason| reason.contains("not verified"))
        }));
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
        assert_eq!(spec.risk, RiskLevel::Privileged);
        assert_eq!(
            spec.source,
            ToolSource::Plugin {
                plugin: "demo".into()
            }
        );
        assert_eq!(spec.timeout_ms, call_timeout_ms());
        assert_eq!(spec.max_output_bytes, MAX_HOSTED_TOOL_OUTPUT_BYTES);
    }

    #[test]
    fn unsandboxed_external_plugin_risk_is_hosted_as_privileged() {
        let make_tool = |risk: &str| HostedTool {
            name: "action".into(),
            description: "An external action.".into(),
            input_schema: json!({"type":"object"}),
            risk: risk.into(),
        };

        assert_eq!(
            make_tool("read_only").spec("demo").risk,
            RiskLevel::Privileged
        );
        assert_eq!(
            make_tool("mutating").spec("demo").risk,
            RiskLevel::Privileged
        );
        assert_eq!(
            make_tool("destructive").spec("demo").risk,
            RiskLevel::Privileged
        );
        assert_eq!(
            make_tool("external").spec("demo").risk,
            RiskLevel::Privileged
        );
        assert_eq!(
            make_tool("privileged").spec("demo").risk,
            RiskLevel::Privileged
        );
        assert_eq!(make_tool("").spec("demo").risk, RiskLevel::Privileged);
    }
}
