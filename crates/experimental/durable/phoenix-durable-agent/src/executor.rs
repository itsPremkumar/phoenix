//! The tool executor: resolves tools in the registry, validates arguments,
//! applies hooks, builds the call's execution environment, and runs the tool.

use std::sync::Arc;

use phoenix_durable_core::doc::AgentConfig;
use phoenix_durable_core::env::{EnvFactory, EnvSpec};
use phoenix_durable_core::registry::{
    DurableRuntime, Registry, ToolApi, ToolEnv, ToolFailure, ToolFailureKind, ToolResult,
};
use phoenix_durable_core::taskdef::TaskCtx;
use serde_json::Value;

#[derive(Clone)]
pub struct ToolExecutor {
    registry: Arc<Registry>,
    env: Option<Arc<dyn EnvFactory>>,
    /// Nested-call budget (unbounded depth by default; a cap guards recursion).
    pub max_depth: usize,
}

#[derive(Debug, Clone)]
pub struct ToolExecutorConfig {
    pub max_depth: usize,
}

impl Default for ToolExecutorConfig {
    fn default() -> Self {
        Self { max_depth: 16 }
    }
}

impl ToolExecutor {
    pub fn new(registry: Arc<Registry>, env: Option<Arc<dyn EnvFactory>>) -> Self {
        Self {
            registry,
            env,
            max_depth: 16,
        }
    }

    fn agent(&self, runtime: &dyn DurableRuntime) -> AgentConfig {
        runtime
            .doc(phoenix_durable_core::doc::DOC_AGENT)
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default()
    }

    /// Execute one tool call inside the context of a running `px.tool` task.
    pub async fn execute(
        &self,
        ctx: &TaskCtx,
        name: &str,
        arguments: Value,
        by_model: bool,
    ) -> Result<ToolResult, ToolFailure> {
        let runtime = ctx.runtime.clone();
        let agent = self.agent(runtime.as_ref());
        let hooks = self.registry.hooks(&agent.extensions);

        let Some((tool, _extension)) = self.registry.tool(name) else {
            return Err(ToolFailure {
                kind: ToolFailureKind::Error,
                message: format!("unknown tool `{name}`"),
                partial_output: None,
            });
        };
        if !tool.callers.allows(by_model) {
            return Err(ToolFailure {
                kind: ToolFailureKind::Error,
                message: format!("tool `{name}` is not callable by this caller"),
                partial_output: None,
            });
        }

        // Validate arguments against the tool's JSON Schema (required + types).
        if let Err(message) = validate(&tool.parameters, &arguments) {
            return Err(ToolFailure {
                kind: ToolFailureKind::InvalidArgs,
                message,
                partial_output: None,
            });
        }

        // before_tool hook may block or rewrite arguments.
        let mut arguments = arguments;
        if let Some(hook) = &hooks.before_tool {
            match hook(ctx.clone(), name.to_string(), arguments.clone()).await {
                Ok(Some(rewritten)) => arguments = rewritten,
                Ok(None) => {}
                Err(reason) => {
                    return Err(ToolFailure {
                        kind: ToolFailureKind::Error,
                        message: format!("tool `{name}` blocked by policy: {reason}"),
                        partial_output: None,
                    });
                }
            }
        }

        // Build the execution environment for this call.
        let conversation_id = runtime.conversation_id();
        let call_ctx = phoenix_durable_core::Ctx::with_cancel(ctx.cancel.child_token());
        let env = match &self.env {
            Some(factory) => match factory
                .build(
                    EnvSpec {
                        conversation_id: conversation_id.clone(),
                        cwd: agent.cwd.clone(),
                    },
                    &call_ctx,
                )
                .await
            {
                Ok(env) => Some(env),
                Err(e) => {
                    return Err(ToolFailure {
                        kind: ToolFailureKind::Error,
                        message: format!("environment unavailable: {e}"),
                        partial_output: None,
                    });
                }
            },
            None => None,
        };

        let tool_env = ToolEnv {
            env,
            conversation_id,
            cwd: agent.cwd.clone(),
        };
        let api = ToolApi::new(runtime.clone());

        let result = (tool.execute)(tool_env, arguments.clone(), api, call_ctx).await;

        let result = match result {
            Ok(result) => result,
            Err(failure) => return Err(failure),
        };

        // Structured output validation.
        if let (Some(schema), Some(structured)) = (&tool.structured_output_schema, &result.structured) {
            if let Err(message) = validate(schema, structured) {
                return Err(ToolFailure {
                    kind: ToolFailureKind::Error,
                    message: format!("invalid_structured_output: {message}"),
                    partial_output: Some(serde_json::json!({ "output": result.output })),
                });
            }
        }

        // after_tool hook may replace the result.
        let mut result = result;
        if let Some(hook) = &hooks.after_tool {
            match hook(ctx.clone(), name.to_string(), result.clone()).await {
                Ok(Some(replaced)) => result = replaced,
                Ok(None) => {}
                Err(reason) => {
                    return Err(ToolFailure {
                        kind: ToolFailureKind::Error,
                        message: format!("tool `{name}` result rejected: {reason}"),
                        partial_output: None,
                    });
                }
            }
        }

        Ok(result)
    }
}

/// Minimal JSON Schema validation: required properties plus primitive types.
/// Full draft-2020-12 validation is the policy layer's job; this keeps the
/// model honest without pulling a schema engine into the hot path.
pub fn validate(schema: &Value, value: &Value) -> Result<(), String> {
    let Some(schema) = schema.as_object() else {
        return Ok(());
    };
    if let Some(required) = schema.get("required").and_then(|r| r.as_array()) {
        for key in required {
            let key = key.as_str().unwrap_or_default();
            if value.get(key).map(|v| v.is_null()).unwrap_or(true) {
                return Err(format!("missing required argument `{key}`"));
            }
        }
    }
    if let Some(expected) = schema.get("type").and_then(|t| t.as_str()) {
        let object_type = schema
            .get("properties")
            .map(|_| "object")
            .unwrap_or(expected);
        let ok = match (object_type, value) {
            ("object", Value::Object(_)) => true,
            ("object", _) => expected == "object",
            ("string", Value::String(_)) => true,
            ("number", Value::Number(_)) => true,
            ("integer", Value::Number(n)) => n.is_i64() || n.is_u64(),
            ("boolean", Value::Bool(_)) => true,
            ("array", Value::Array(_)) => true,
            ("null", Value::Null) => true,
            _ => true, // unknown types pass; providers validate their own
        };
        if !ok {
            return Err(format!("expected `{expected}`, got `{value}`"));
        }
    }
    if let (Some(properties), Value::Object(map)) = (schema.get("properties"), value) {
        for (key, property_schema) in properties.as_object().expect("properties").iter() {
            if let Some(item) = map.get(key) {
                validate(property_schema, item)
                    .map_err(|e| format!("`{key}`: {e}"))?;
            }
        }
    }
    Ok(())
}
