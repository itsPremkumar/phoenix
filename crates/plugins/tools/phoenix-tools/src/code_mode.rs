//! The Code Mode tool: the model writes a program that calls Phoenix tools.
//!
//! Code Mode gives the model one tool instead of the whole catalogue. The model writes a
//! JavaScript program, the program calls the tools it needs, filters their results and
//! shapes the answer, and only what the program returns reaches the model's context.
//!
//! The tool has three operations:
//!
//! * `list_functions` — the names of the tools the program may call.
//! * `get_function_details` — one tool's description and argument schema.
//! * `execute_javascript` — run a program.
//!
//! Every call the program makes goes back through [`crate::ToolRegistry::invoke`], so the
//! inner tool's own risk, policy, approval, timeout and output bounds all apply. The
//! program never gains a capability the model did not already have.
//!
//! An approval given to a program authorizes the tools the program *names*. A program
//! that computes a tool name at run time earns no approval at all: it is held for a
//! decision instead, and each of its calls is then judged on its own.

use std::collections::BTreeSet;
use std::sync::Arc;

use phoenix_code_mode::catalog::unknown_tool;
use phoenix_code_mode::javascript::ToolCallback;
use phoenix_code_mode::{scan_script, CallableTool, CodeModeConfig, CodeModeMode};
use phoenix_core::{RiskLevel, ToolOutput, ToolSpec};
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use crate::lifecycle::{ApprovalState, InvocationContext, Origin, ToolInvocation};
use crate::ToolRegistry;

/// The name of the Code Mode tool.
pub const CODE_MODE_TOOL: &str = "code_mode";

/// The operation that lists the callable tools.
pub const OPERATION_LIST: &str = "list_functions";

/// The operation that describes the named tools.
pub const OPERATION_DETAILS: &str = "get_function_details";

/// The operation that runs a program.
pub const OPERATION_EXECUTE: &str = "execute_javascript";

/// The tools that stay directly callable when Code Mode replaces the catalogue.
///
/// A program can do everything the catalogue can do, but two things are not *work* and
/// belong to the turn rather than to the program: publishing the plan the turn is
/// following, and loading a skill. They stay where the agent can see them.
pub const DIRECTLY_CALLABLE: &[&str] = &[CODE_MODE_TOOL, "update_plan", "skill"];

/// Whether a tool name is the Code Mode tool.
pub fn is_code_mode_tool(name: &str) -> bool {
    name == CODE_MODE_TOOL
}

/// The tool's description.
pub fn spec(config: &CodeModeConfig) -> ToolSpec {
    ToolSpec::new(
        CODE_MODE_TOOL,
        format!(
            "Call Phoenix tools from a JavaScript program. {} Operations: `{}` lists the callable tools, `{}` describes them, `{}` runs a program.",
            phoenix_code_mode::INSTRUCTIONS,
            OPERATION_LIST,
            OPERATION_DETAILS,
            OPERATION_EXECUTE,
        ),
        json!({
            "type": "object",
            "properties": {
                "operation": {
                    "type": "string",
                    "enum": [OPERATION_LIST, OPERATION_DETAILS, OPERATION_EXECUTE],
                    "description": "What the tool does."
                },
                "code": {
                    "type": "string",
                    "description": "JavaScript that defines an async function run(). Call tools with `await tools.call(\"name\", { ... })`."
                },
                "functions": {
                    "type": "array",
                    "items": {"type": "string"},
                    "description": "The exact tool names to describe, as returned by list_functions."
                }
            },
            "required": ["operation"],
            "additionalProperties": false
        }),
        RiskLevel::ReadOnly,
    )
    .with_timeout_ms(config.timeout_ms.saturating_add(1_000))
    .with_categories(&["code", "orchestration"])
}

/// The catalogue a program may reach.
///
/// The catalogue is every registered tool the policy does not deny, minus the tools that
/// only make sense for the agent: the program tool itself, the discovery bridge and the
/// permission request. A tool the policy would *ask* about is still offered, because the
/// program is the thing the operator reviews before it runs.
pub fn catalog(specs: &[ToolSpec]) -> Vec<CallableTool> {
    specs
        .iter()
        .filter(|spec| {
            !crate::is_bridge_tool(&spec.name)
                && !is_code_mode_tool(&spec.name)
                && spec.name != crate::REQUEST_PERMISSIONS_TOOL
        })
        .map(|spec| {
            CallableTool::new(
                spec.name.clone(),
                spec.description.clone(),
                spec.input_schema.clone(),
                spec.risk,
            )
        })
        .collect()
}

/// Run the Code Mode tool.
pub async fn execute(
    registry: &ToolRegistry,
    arguments: &Value,
    approval: ApprovalState,
    cancellation: CancellationToken,
    origin: Origin,
    context: InvocationContext,
    config: &CodeModeConfig,
) -> ToolOutput {
    let Some(operation) = arguments.get("operation").and_then(Value::as_str) else {
        return ToolOutput::error("`operation` is required");
    };
    let catalog = registry.code_mode_catalog();
    match operation {
        OPERATION_LIST => {
            let listing = phoenix_code_mode::list_functions(&catalog);
            ToolOutput::ok(listing.to_string()).with_structured(listing)
        }
        OPERATION_DETAILS => {
            let Some(functions) = arguments.get("functions").and_then(Value::as_array) else {
                return ToolOutput::error("`functions` is required for this operation");
            };
            let names: Vec<String> = functions
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect();
            if names.is_empty() {
                return ToolOutput::error("`functions` must name at least one tool");
            }
            match phoenix_code_mode::function_details(&catalog, &names) {
                Ok(details) => ToolOutput::ok(details.to_string()).with_structured(details),
                Err(error) => ToolOutput::error(error),
            }
        }
        OPERATION_EXECUTE => {
            let Some(code) = arguments.get("code").and_then(Value::as_str) else {
                return ToolOutput::error("`code` is required for this operation");
            };
            run_program(
                registry,
                catalog,
                code,
                approval,
                cancellation,
                origin,
                context,
                config,
            )
            .await
        }
        other => ToolOutput::error(format!(
            "unknown operation `{other}`; use {OPERATION_LIST}, {OPERATION_DETAILS} or {OPERATION_EXECUTE}"
        )),
    }
}

/// Run one program.
#[allow(clippy::too_many_arguments)]
async fn run_program(
    registry: &ToolRegistry,
    catalog: Vec<CallableTool>,
    code: &str,
    approval: ApprovalState,
    cancellation: CancellationToken,
    origin: Origin,
    context: InvocationContext,
    config: &CodeModeConfig,
) -> ToolOutput {
    let scan = scan_script(code);
    let named: BTreeSet<String> = scan.named_tools.clone();
    let callable: BTreeSet<String> = catalog.iter().map(|tool| tool.name.clone()).collect();
    let approved = approval == ApprovalState::ApprovedOnce;
    let registry = registry.clone();
    // One token for the calls the program makes and for the program itself. The runtime
    // cancels it when the program ends, so a call the program abandoned does not outlive
    // it, and the outer cancellation cancels it too, so the calls stop with the program.
    let dispatch = cancellation.child_token();
    let call_dispatch = dispatch.clone();
    // Every call the program makes is its own invocation, with its own call id, so the
    // audit trail and the spilled output can tell them apart.
    let counter = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let callback: ToolCallback = Arc::new(move |name, arguments| {
        let registry = registry.clone();
        let named = named.clone();
        let callable = callable.clone();
        let dispatch = call_dispatch.clone();
        let counter = counter.clone();
        let invocation_context = context.clone();
        Box::pin(async move {
            if !callable.contains(&name) {
                return Err(unknown_tool(&name));
            }
            // An approval covers the tools the program names in plain sight. A name the
            // program computed earns nothing, so the call is judged on its own.
            let inner_approval = if approved && named.contains(&name) {
                ApprovalState::ApprovedOnce
            } else {
                ApprovalState::NotRequired
            };
            let call_id = format!(
                "{CODE_MODE_TOOL}.{name}.{}",
                counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
            );
            let outcome = Box::pin(
                registry.invoke(
                    ToolInvocation::new(call_id, name.clone(), arguments)
                        .with_approval(inner_approval)
                        .with_cancellation(dispatch.child_token())
                        .with_context(invocation_context.thread_id, invocation_context.run_id)
                        .with_owner_id(invocation_context.owner_id)
                        .with_origin(origin),
                ),
            )
            .await;
            let (output, _) = outcome.into_parts();
            if output.is_error {
                return Err(output.content);
            }
            Ok(to_value(&output))
        })
    });
    match phoenix_code_mode::execute(
        code.to_string(),
        callback,
        config,
        cancellation,
        dispatch.clone(),
    )
    .await
    {
        Ok(output) => ToolOutput::ok(output),
        Err(error) => ToolOutput::error(error),
    }
}

/// The JSON value a tool's result becomes inside a program.
///
/// A structured result is used as it is. A textual result that happens to be JSON is
/// parsed, so a tool that answers with a JSON document does not have to be wrapped in a
/// string first. Anything else is a string.
fn to_value(output: &ToolOutput) -> Value {
    if let Some(structured) = &output.structured {
        return structured.clone();
    }
    serde_json::from_str(&output.content).unwrap_or_else(|_| Value::String(output.content.clone()))
}

/// Whether the Code Mode tool is offered.
pub fn is_enabled(config: &CodeModeConfig) -> bool {
    config.mode.is_enabled()
}

/// Whether the Code Mode tool replaces the catalogue.
pub fn replaces_catalogue(config: &CodeModeConfig) -> bool {
    matches!(config.mode, CodeModeMode::Full)
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_core::RiskLevel;

    fn spec_of(name: &str, risk: RiskLevel) -> ToolSpec {
        ToolSpec::new(
            name,
            format!("The {name} tool.\nA second line."),
            json!({"type": "object"}),
            risk,
        )
    }

    #[test]
    fn the_catalogue_leaves_out_the_bridge_and_the_program_tool() {
        let specs = vec![
            spec_of("fs_read", RiskLevel::ReadOnly),
            spec_of("tool_call", RiskLevel::ReadOnly),
            spec_of("tool_search", RiskLevel::ReadOnly),
            spec_of("request_permissions", RiskLevel::ReadOnly),
            spec_of(CODE_MODE_TOOL, RiskLevel::ReadOnly),
        ];
        let catalogue = catalog(&specs);
        let names: Vec<&str> = catalogue.iter().map(|tool| tool.name.as_str()).collect();
        assert_eq!(names, ["fs_read"]);
    }

    #[test]
    fn a_catalogue_entry_carries_the_schema_and_the_risk() {
        let catalogue = catalog(&[spec_of("fs_write", RiskLevel::Mutating)]);
        assert_eq!(catalogue[0].risk, RiskLevel::Mutating);
        assert_eq!(catalogue[0].input_schema["type"], "object");
    }

    #[test]
    fn a_structured_result_is_used_as_it_is() {
        let output = ToolOutput::ok("ignored").with_structured(json!({"a": 1}));
        assert_eq!(to_value(&output), json!({"a": 1}));
    }

    #[test]
    fn a_json_text_result_is_parsed() {
        let output = ToolOutput::ok("{\"a\": 1}");
        assert_eq!(to_value(&output), json!({"a": 1}));
    }

    #[test]
    fn a_plain_text_result_stays_a_string() {
        let output = ToolOutput::ok("hello");
        assert_eq!(to_value(&output), json!("hello"));
    }
}
