use std::collections::BTreeSet;
use std::sync::Arc;

use phoenix_code_mode::catalog::unknown_tool;
use phoenix_code_mode::javascript::ToolCallback;
use phoenix_code_mode::{
    scan_script, CallableTool, CodeModeConfig, CodeModeMode, DynamicCallPolicy, ExecutionReport,
    ScriptScan,
};
use phoenix_core::{RiskLevel, ToolOutput, ToolSpec};
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use crate::lifecycle::{ApprovalState, InvocationContext, Origin, ToolInvocation};
use crate::ToolRegistry;

pub const CODE_MODE_TOOL: &str = "code_mode";

pub const OPERATION_LIST: &str = "list_functions";

pub const OPERATION_DETAILS: &str = "get_function_details";

pub const OPERATION_EXECUTE: &str = "execute_javascript";

pub const DIRECTLY_CALLABLE: &[&str] = &[CODE_MODE_TOOL, "update_plan", "skill"];

pub fn is_code_mode_tool(name: &str) -> bool {
    name == CODE_MODE_TOOL
}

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

pub(crate) fn dynamic_call_decision(
    policy: DynamicCallPolicy,
    scan: &ScriptScan,
    approved_once: bool,
) -> Result<(), String> {
    if !scan.dynamic_calls {
        return Ok(());
    }
    match policy {
        DynamicCallPolicy::Allow => Ok(()),
        DynamicCallPolicy::Deny => Err(format!(
            "the program computes tool names dynamically, which code_mode.dynamic_call_policy = {} forbids; call tools by literal name",
            policy.as_str()
        )),
        DynamicCallPolicy::RequireApproval => {
            if approved_once {
                Ok(())
            } else {
                Err(format!(
                    "the program computes tool names dynamically, which code_mode.dynamic_call_policy = {} requires an approved call; approve this call or call tools by literal name",
                    policy.as_str()
                ))
            }
        }
    }
}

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
    let approved = approval == ApprovalState::ApprovedOnce;
    if let Err(error) = dynamic_call_decision(config.dynamic_call_policy, &scan, approved) {
        return ToolOutput::error(error);
    }
    let named: BTreeSet<String> = scan.named_tools.clone();
    let callable: BTreeSet<String> = catalog.iter().map(|tool| tool.name.clone()).collect();
    let registry = registry.clone();
    let dispatch = cancellation.child_token();
    let call_dispatch = dispatch.clone();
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
    match phoenix_code_mode::execute_with_report(
        code.to_string(),
        callback,
        config,
        cancellation,
        dispatch.clone(),
    )
    .await
    {
        Ok((output, report)) => output_with_report(output, &report, config.report),
        Err(error) => ToolOutput::error(error),
    }
}

fn output_with_report(output: String, report: &ExecutionReport, enabled: bool) -> ToolOutput {
    let result = ToolOutput::ok(output);
    if enabled {
        result.with_structured(report.to_value())
    } else {
        result
    }
}

fn to_value(output: &ToolOutput) -> Value {
    if let Some(structured) = &output.structured {
        return structured.clone();
    }
    serde_json::from_str(&output.content).unwrap_or_else(|_| Value::String(output.content.clone()))
}

pub fn is_enabled(config: &CodeModeConfig) -> bool {
    config.mode.is_enabled()
}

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
    fn the_dynamic_call_policy_decides_before_running() {
        use phoenix_code_mode::DynamicCallPolicy;
        let dynamic = ScriptScan {
            dynamic_calls: true,
            call_count: 1,
            ..Default::default()
        };
        let literal = ScriptScan {
            named_tools: std::collections::BTreeSet::from(["exec".to_string()]),
            call_count: 1,
            ..Default::default()
        };
        assert!(dynamic_call_decision(DynamicCallPolicy::Allow, &dynamic, false).is_ok());
        assert!(dynamic_call_decision(DynamicCallPolicy::Deny, &dynamic, true).is_err());
        assert!(
            dynamic_call_decision(DynamicCallPolicy::RequireApproval, &dynamic, false).is_err()
        );
        assert!(dynamic_call_decision(DynamicCallPolicy::RequireApproval, &dynamic, true).is_ok());
        assert!(dynamic_call_decision(DynamicCallPolicy::Deny, &literal, false).is_ok());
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

    #[test]
    fn the_report_is_metadata_only_and_opt_in() {
        let report = phoenix_code_mode::ExecutionReport {
            scan: ScriptScan::default(),
            output_bytes: 2,
        };
        let plain = output_with_report("42".into(), &report, false);
        assert!(plain.structured.is_none());
        assert_eq!(plain.content, "42");
        let reported = output_with_report("42".into(), &report, true);
        assert_eq!(reported.structured, Some(report.to_value()));
        assert_eq!(reported.content, "42");
    }
}
