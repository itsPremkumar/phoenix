use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex as StdMutex};

use async_trait::async_trait;
use phoenix_core::{RiskLevel, ToolOutput, ToolSpec};
use phoenix_plugins::{PhoenixTool, PhoenixToolContext};
use serde::Serialize;
use serde_json::Value;
use tokio::sync::{mpsc, oneshot};

const DYNAMIC_TOOL_PLUGIN_ID: &str = "phoenix.app_server.dynamic_tools";
const DYNAMIC_TOOL_CHANNEL_CAPACITY: usize = 32;
pub const MAX_DYNAMIC_TOOLS: usize = 64;
const MAX_DYNAMIC_TOOL_DESCRIPTION_BYTES: usize = 8 * 1024;
const MAX_PENDING_DYNAMIC_CALLS: usize = 64;
const MAX_DYNAMIC_TOOL_SCHEMA_BYTES: usize = 64 * 1024;
const MAX_DYNAMIC_TOOL_OUTPUT_BYTES: usize = 256 * 1024;
const MAX_DYNAMIC_CALLBACK_ID_BYTES: usize = 128;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DynamicTool {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

impl DynamicTool {
    pub(super) fn spec(&self) -> ToolSpec {
        ToolSpec::new(
            self.name.clone(),
            self.description.clone(),
            self.input_schema.clone(),
            RiskLevel::External,
        )
        .with_max_output_bytes(MAX_DYNAMIC_TOOL_OUTPUT_BYTES)
    }
}

/// Parse and validate a complete registration batch before the caller mutates
/// its live tool registry. Tool schemas are later validated by ToolRegistry as
/// well, which remains the canonical plugin registration boundary.
pub fn parse_registration(params: &Value) -> Result<Vec<DynamicTool>, String> {
    let values = params
        .get("tools")
        .and_then(Value::as_array)
        .ok_or_else(|| "`params.tools` must be an array".to_string())?;
    if values.len() > MAX_DYNAMIC_TOOLS {
        return Err(format!(
            "a registration batch cannot contain more than {MAX_DYNAMIC_TOOLS} tools"
        ));
    }

    let mut names = HashSet::with_capacity(values.len());
    let mut tools = Vec::with_capacity(values.len());
    for (index, value) in values.iter().enumerate() {
        let name = value
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .ok_or_else(|| format!("tool at index {index} requires a non-empty string `name`"))?;
        if name.len() > 128 {
            return Err(format!("tool `{name}` exceeds the 128-byte name limit"));
        }
        if !names.insert(name.to_string()) {
            return Err(format!("tool `{name}` appears more than once in the batch"));
        }

        let description = value
            .get("description")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("tool `{name}` requires a string `description`"))?;
        if description.len() > MAX_DYNAMIC_TOOL_DESCRIPTION_BYTES {
            return Err(format!(
                "tool `{name}` description exceeds the {MAX_DYNAMIC_TOOL_DESCRIPTION_BYTES}-byte limit"
            ));
        }

        let input_schema = value
            .get("inputSchema")
            .filter(|schema| schema.is_object())
            .cloned()
            .ok_or_else(|| format!("tool `{name}` requires an object `inputSchema`"))?;
        let schema_bytes = serde_json::to_vec(&input_schema)
            .map_err(|error| format!("tool `{name}` schema cannot be encoded: {error}"))?;
        if schema_bytes.len() > MAX_DYNAMIC_TOOL_SCHEMA_BYTES {
            return Err(format!(
                "tool `{name}` schema exceeds the {MAX_DYNAMIC_TOOL_SCHEMA_BYTES}-byte limit"
            ));
        }

        let dynamic = DynamicTool {
            name: name.to_string(),
            description: description.to_string(),
            input_schema,
        };
        phoenix_plugins::validate_tool_spec(&dynamic.spec())
            .map_err(|error| format!("tool `{name}` is invalid: {error}"))?;
        tools.push(dynamic);
    }
    Ok(tools)
}

pub fn parse_response(params: &Value) -> Result<(String, ToolOutput), String> {
    let call_id = params
        .get("callId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|call_id| !call_id.is_empty())
        .ok_or_else(|| "`params.callId` must be a non-empty string".to_string())?;
    if call_id.len() > MAX_DYNAMIC_CALLBACK_ID_BYTES {
        return Err(format!(
            "`params.callId` exceeds the {MAX_DYNAMIC_CALLBACK_ID_BYTES}-byte limit"
        ));
    }
    let content = params
        .get("content")
        .and_then(Value::as_str)
        .ok_or_else(|| "`params.content` must be a string".to_string())?;
    if content.len() > MAX_DYNAMIC_TOOL_OUTPUT_BYTES {
        return Err(format!(
            "`params.content` exceeds the {MAX_DYNAMIC_TOOL_OUTPUT_BYTES}-byte output limit"
        ));
    }
    let is_error = match params.get("isError") {
        Some(value) => value
            .as_bool()
            .ok_or_else(|| "`params.isError` must be a boolean".to_string())?,
        None => false,
    };

    let mut output = if is_error {
        ToolOutput::error(content)
    } else {
        ToolOutput::ok(content)
    };
    if let Some(structured) = params.get("structured") {
        let encoded = serde_json::to_vec(structured)
            .map_err(|error| format!("`params.structured` cannot be encoded: {error}"))?;
        if content.len().saturating_add(encoded.len()) > MAX_DYNAMIC_TOOL_OUTPUT_BYTES {
            return Err(format!(
                "dynamic tool response exceeds the {MAX_DYNAMIC_TOOL_OUTPUT_BYTES}-byte output limit"
            ));
        }
        output = output.with_structured(structured.clone());
    }
    Ok((call_id.to_string(), output))
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DynamicToolCall {
    pub call_id: String,
    pub name: String,
    pub arguments: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
}

#[derive(Clone)]
pub struct DynamicToolBroker {
    calls: mpsc::Sender<DynamicToolCall>,
    pending: Arc<StdMutex<HashMap<String, oneshot::Sender<ToolOutput>>>>,
}

impl DynamicToolBroker {
    pub fn channel() -> (Self, mpsc::Receiver<DynamicToolCall>) {
        let (calls, receiver) = mpsc::channel(DYNAMIC_TOOL_CHANNEL_CAPACITY);
        (
            Self {
                calls,
                pending: Arc::new(StdMutex::new(HashMap::new())),
            },
            receiver,
        )
    }

    async fn invoke(
        &self,
        tool: &DynamicTool,
        arguments: &Value,
        context: &PhoenixToolContext,
    ) -> ToolOutput {
        let call_id = uuid::Uuid::new_v4().to_string();
        let (response_tx, response_rx) = oneshot::channel();
        {
            let mut pending = match self.pending.lock() {
                Ok(pending) => pending,
                Err(_) => return ToolOutput::error("dynamic tool callback registry is poisoned"),
            };
            if pending.len() >= MAX_PENDING_DYNAMIC_CALLS {
                return ToolOutput::error(format!(
                    "the app-server already has {MAX_PENDING_DYNAMIC_CALLS} pending dynamic tool calls"
                ));
            }
            match pending.entry(call_id.clone()) {
                std::collections::hash_map::Entry::Vacant(entry) => {
                    entry.insert(response_tx);
                }
                std::collections::hash_map::Entry::Occupied(_) => {
                    return ToolOutput::error(
                        "the dynamic tool callback ID collided with an active call",
                    );
                }
            }
        }
        let _cleanup = PendingCallGuard {
            call_id: call_id.clone(),
            pending: self.pending.clone(),
        };

        let call = DynamicToolCall {
            call_id: call_id.clone(),
            name: tool.name.clone(),
            arguments: arguments.clone(),
            thread_id: context
                .thread_id
                .as_ref()
                .map(std::string::ToString::to_string),
            run_id: context
                .run_id
                .as_ref()
                .map(std::string::ToString::to_string),
            tool_call_id: context.call_id.clone(),
        };
        if self.calls.send(call).await.is_err() {
            return ToolOutput::error(
                "the app-server connection closed before the dynamic tool call was sent",
            );
        }

        match response_rx.await {
            Ok(output) => output,
            Err(_) => ToolOutput::error("the dynamic tool response was cancelled or disconnected"),
        }
    }

    pub fn respond(&self, call_id: &str, output: ToolOutput) -> Result<(), String> {
        let sender = self
            .pending
            .lock()
            .map_err(|_| "dynamic tool callback registry is poisoned".to_string())?
            .remove(call_id)
            .ok_or_else(|| format!("dynamic tool call `{call_id}` is unknown or has expired"))?;
        sender.send(output).map_err(|_| {
            format!("dynamic tool call `{call_id}` is no longer waiting for a response")
        })
    }

    #[cfg(test)]
    fn pending_count(&self) -> Result<usize, String> {
        self.pending
            .lock()
            .map(|pending| pending.len())
            .map_err(|_| "dynamic tool callback registry is poisoned".to_string())
    }
}

struct PendingCallGuard {
    call_id: String,
    pending: Arc<StdMutex<HashMap<String, oneshot::Sender<ToolOutput>>>>,
}

impl Drop for PendingCallGuard {
    fn drop(&mut self) {
        match self.pending.lock() {
            Ok(mut pending) => {
                drop(pending.remove(&self.call_id));
            }
            Err(_) => {
                tracing::error!(call_id = %self.call_id, "dynamic tool callback cleanup failed because the registry is poisoned")
            }
        }
    }
}

pub struct DynamicToolProxy {
    tool: DynamicTool,
    broker: DynamicToolBroker,
}

impl DynamicToolProxy {
    pub fn new(tool: DynamicTool, broker: DynamicToolBroker) -> Self {
        Self { tool, broker }
    }
}

#[async_trait]
impl PhoenixTool for DynamicToolProxy {
    fn plugin_id(&self) -> &str {
        DYNAMIC_TOOL_PLUGIN_ID
    }

    fn spec(&self) -> ToolSpec {
        self.tool.spec()
    }

    async fn execute(&self, arguments: &Value) -> ToolOutput {
        self.broker
            .invoke(&self.tool, arguments, &PhoenixToolContext::default())
            .await
    }

    async fn execute_with_context(
        &self,
        arguments: &Value,
        context: &PhoenixToolContext,
    ) -> ToolOutput {
        self.broker.invoke(&self.tool, arguments, context).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool() -> DynamicTool {
        DynamicTool {
            name: "client_lookup".into(),
            description: "Look up a client-owned value".into(),
            input_schema: serde_json::json!({
                "type": "object",
                "properties": {"key": {"type": "string"}},
                "required": ["key"],
                "additionalProperties": false
            }),
        }
    }

    #[test]
    fn registration_requires_valid_unique_tools_and_object_schemas() {
        let valid = serde_json::json!({
            "tools": [{
                "name": "client_lookup",
                "description": "Look up a client-owned value",
                "inputSchema": {"type": "object"}
            }]
        });
        assert_eq!(parse_registration(&valid).map(|tools| tools.len()), Ok(1));

        for invalid in [
            serde_json::json!({}),
            serde_json::json!({"tools": [{"name": "", "description": "x", "inputSchema": {"type": "object"}}]}),
            serde_json::json!({"tools": [{"name": "x", "description": "x", "inputSchema": []}]}),
            serde_json::json!({"tools": [
                {"name": "same", "description": "x", "inputSchema": {"type": "object"}},
                {"name": "same", "description": "y", "inputSchema": {"type": "object"}}
            ]}),
        ] {
            assert!(parse_registration(&invalid).is_err(), "accepted {invalid}");
        }
    }

    #[test]
    fn dynamic_proxy_uses_the_plugin_tool_registry_and_external_risk() -> Result<(), String> {
        let (broker, _calls) = DynamicToolBroker::channel();
        let mut registry = phoenix_tools::ToolRegistry::new(&[], true, &[])?;
        registry.register_plugin_tool(Arc::new(DynamicToolProxy::new(tool(), broker)))?;

        assert!(registry.is_registered("client_lookup"));
        let spec = registry
            .specs()
            .into_iter()
            .find(|spec| spec.name == "client_lookup")
            .ok_or_else(|| "registered dynamic tool was not visible".to_string())?;
        assert_eq!(spec.risk, RiskLevel::External);
        Ok(())
    }

    #[tokio::test]
    async fn a_dynamic_tool_round_trips_through_the_client_callback() -> Result<(), String> {
        let (broker, mut calls) = DynamicToolBroker::channel();
        let proxy = DynamicToolProxy::new(tool(), broker.clone());
        let context = PhoenixToolContext {
            thread_id: Some(phoenix_core::ThreadId::new()),
            run_id: Some(phoenix_core::RunId::new()),
            call_id: Some("provider-call-1".into()),
            ..PhoenixToolContext::default()
        };
        let call_context = context.clone();
        let invocation = tokio::spawn(async move {
            proxy
                .execute_with_context(&serde_json::json!({"key": "value"}), &call_context)
                .await
        });

        let call = calls
            .recv()
            .await
            .ok_or_else(|| "dynamic tool call channel closed".to_string())?;
        assert_eq!(call.name, "client_lookup");
        assert_eq!(call.arguments, serde_json::json!({"key": "value"}));
        assert_eq!(call.thread_id, context.thread_id.map(|id| id.to_string()));
        assert_eq!(call.run_id, context.run_id.map(|id| id.to_string()));
        assert_eq!(call.tool_call_id.as_deref(), Some("provider-call-1"));
        broker.respond(&call.call_id, ToolOutput::ok("found"))?;

        let output = invocation
            .await
            .map_err(|error| format!("dynamic tool invocation task failed: {error}"))?;
        assert_eq!(output.content, "found");
        assert!(!output.is_error);
        assert_eq!(broker.pending_count()?, 0);
        Ok(())
    }

    #[tokio::test]
    async fn cancelling_a_dynamic_tool_call_cleans_up_its_pending_response() -> Result<(), String> {
        let (broker, mut calls) = DynamicToolBroker::channel();
        let proxy = DynamicToolProxy::new(tool(), broker.clone());
        let invocation =
            tokio::spawn(async move { proxy.execute(&serde_json::json!({"key": "value"})).await });
        let call = calls
            .recv()
            .await
            .ok_or_else(|| "dynamic tool call channel closed".to_string())?;
        assert_eq!(broker.pending_count()?, 1);

        invocation.abort();
        assert!(matches!(invocation.await, Err(error) if error.is_cancelled()));
        assert_eq!(broker.pending_count()?, 0);
        assert!(broker
            .respond(&call.call_id, ToolOutput::ok("late response"))
            .is_err());
        Ok(())
    }

    #[test]
    fn response_parsing_preserves_structured_output_and_error_status() -> Result<(), String> {
        let (call_id, output) = parse_response(&serde_json::json!({
            "callId": "call-1",
            "content": "client failed",
            "isError": true,
            "structured": {"code": "not_found"}
        }))?;
        assert_eq!(call_id, "call-1");
        assert!(output.is_error);
        assert_eq!(
            output.structured,
            Some(serde_json::json!({"code": "not_found"}))
        );
        Ok(())
    }
}
