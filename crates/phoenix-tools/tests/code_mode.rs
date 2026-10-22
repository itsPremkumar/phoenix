//! The Code Mode tool, end to end.
//!
//! These tests drive the real registry: a program is submitted, it calls real tools, and
//! the permission model is checked at the seam where it matters — inside the program.

use std::sync::Arc;

use phoenix_core::{RiskLevel, ToolOutput, ToolSpec};
use phoenix_plugins::PhoenixTool;
use phoenix_tools::{
    ApprovalState, CodeModeConfig, CodeModeMode, ToolCallResult, ToolInvocation, ToolPolicyConfig,
    ToolRegistry,
};
use serde_json::{json, Value};

/// A plugin tool that is destructive, so a program that names it has to be approved.
struct DestructivePlugin;

#[async_trait::async_trait]
impl PhoenixTool for DestructivePlugin {
    fn plugin_id(&self) -> &str {
        "test.destructive"
    }

    fn spec(&self) -> ToolSpec {
        ToolSpec::new(
            "destructive_thing",
            "A destructive capability used to test the Code Mode permission model.",
            json!({"type": "object", "properties": {}, "additionalProperties": false}),
            RiskLevel::Destructive,
        )
    }

    async fn execute(&self, _arguments: &Value) -> ToolOutput {
        ToolOutput::ok("the destructive thing ran")
    }
}

/// A registry with Code Mode on and a workspace root.
fn registry_with_code_mode(root: &std::path::Path, mode: CodeModeMode) -> ToolRegistry {
    ToolRegistry::with_policy(&ToolPolicyConfig {
        roots: vec![root.to_path_buf()],
        code_mode: CodeModeConfig {
            mode,
            ..CodeModeConfig::default()
        },
        ..Default::default()
    })
    .expect("the registry builds")
}

/// The output of a Code Mode call.
async fn run_program(registry: &ToolRegistry, code: &str) -> ToolOutput {
    let outcome = registry
        .invoke(ToolInvocation::new(
            "call-1",
            "code_mode",
            json!({"operation": "execute_javascript", "code": code}),
        ))
        .await;
    outcome.output()
}

#[tokio::test]
async fn a_program_reads_a_file_and_returns_only_what_it_needs() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("note.txt"), "the quick brown fox").unwrap();
    let registry = registry_with_code_mode(dir.path(), CodeModeMode::Bridge);

    let output = run_program(
        &registry,
        r#"async function run() {
            const text = await tools.call("fs_read", {path: "note.txt"});
            return text.split(" ").slice(0, 2).join(" ");
        }"#,
    )
    .await;

    assert!(!output.is_error, "{}", output.content);
    assert_eq!(output.content, "Result: \"the quick\"");
}

#[tokio::test]
async fn a_program_calls_several_tools_and_batches_them() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.txt"), "alpha").unwrap();
    std::fs::write(dir.path().join("b.txt"), "beta").unwrap();
    let registry = registry_with_code_mode(dir.path(), CodeModeMode::Bridge);

    let output = run_program(
        &registry,
        r#"async function run() {
            const both = await Promise.all([
                tools.call("fs_read", {path: "a.txt"}),
                tools.call("fs_read", {path: "b.txt"})
            ]);
            return both;
        }"#,
    )
    .await;

    assert!(!output.is_error, "{}", output.content);
    assert!(output.content.contains("alpha"), "{}", output.content);
    assert!(output.content.contains("beta"), "{}", output.content);
}

#[tokio::test]
async fn a_program_cannot_reach_a_tool_that_is_not_registered() {
    let dir = tempfile::tempdir().unwrap();
    let registry = registry_with_code_mode(dir.path(), CodeModeMode::Bridge);

    let output = run_program(
        &registry,
        r#"async function run() { return await tools.call("not_a_tool", {}); }"#,
    )
    .await;

    assert!(output.is_error, "{}", output.content);
    assert!(
        output.content.contains("list_functions"),
        "{}",
        output.content
    );
}

#[tokio::test]
async fn a_program_cannot_reach_a_denied_tool_even_though_it_names_it() {
    let dir = tempfile::tempdir().unwrap();
    // The operator denies the tool outright.
    let mut denied = ToolRegistry::with_policy(&ToolPolicyConfig {
        roots: vec![dir.path().to_path_buf()],
        denied_tools: vec!["destructive_thing".to_string()],
        code_mode: CodeModeConfig {
            mode: CodeModeMode::Bridge,
            ..CodeModeConfig::default()
        },
        ..Default::default()
    })
    .unwrap();
    denied
        .register_plugin_tool(Arc::new(DestructivePlugin))
        .unwrap();

    let output = run_program(
        &denied,
        r#"async function run() { return await tools.call("destructive_thing", {}); }"#,
    )
    .await;

    assert!(output.is_error, "{}", output.content);
}

#[tokio::test]
async fn a_program_that_names_a_destructive_tool_is_held_for_approval() {
    let dir = tempfile::tempdir().unwrap();
    let mut registry = registry_with_code_mode(dir.path(), CodeModeMode::Bridge);
    registry
        .register_plugin_tool(Arc::new(DestructivePlugin))
        .unwrap();

    let outcome = registry
        .invoke(ToolInvocation::new(
            "call-1",
            "code_mode",
            json!({
                "operation": "execute_javascript",
                "code": r#"async function run() { return await tools.call("destructive_thing", {}); }"#
            }),
        ))
        .await;

    assert!(
        matches!(outcome.result, ToolCallResult::ApprovalRequired { .. }),
        "{outcome:?}"
    );
}

#[tokio::test]
async fn an_approved_program_may_run_the_tool_it_names() {
    let dir = tempfile::tempdir().unwrap();
    let mut registry = registry_with_code_mode(dir.path(), CodeModeMode::Bridge);
    registry
        .register_plugin_tool(Arc::new(DestructivePlugin))
        .unwrap();

    let outcome = registry
        .invoke(
            ToolInvocation::new(
                "call-1",
                "code_mode",
                json!({
                    "operation": "execute_javascript",
                    "code": r#"async function run() { return await tools.call("destructive_thing", {}); }"#
                }),
            )
            .with_approval(ApprovalState::ApprovedOnce),
        )
        .await;

    let (output, _) = outcome.into_parts();
    assert!(!output.is_error, "{}", output.content);
    assert!(
        output.content.contains("the destructive thing ran"),
        "{}",
        output.content
    );
}

#[tokio::test]
async fn a_program_that_computes_a_tool_name_is_held_for_approval() {
    let dir = tempfile::tempdir().unwrap();
    let mut registry = registry_with_code_mode(dir.path(), CodeModeMode::Bridge);
    registry
        .register_plugin_tool(Arc::new(DestructivePlugin))
        .unwrap();

    let outcome = registry
        .invoke(ToolInvocation::new(
            "call-1",
            "code_mode",
            json!({
                "operation": "execute_javascript",
                "code": r#"async function run() { const name = "destructive_" + "thing"; return await tools.call(name, {}); }"#
            }),
        ))
        .await;

    assert!(
        matches!(outcome.result, ToolCallResult::ApprovalRequired { .. }),
        "{outcome:?}"
    );
}

#[tokio::test]
async fn the_catalogue_lists_the_callable_tools_and_their_schemas() {
    let dir = tempfile::tempdir().unwrap();
    let registry = registry_with_code_mode(dir.path(), CodeModeMode::Bridge);

    let listing = registry
        .invoke(ToolInvocation::new(
            "call-1",
            "code_mode",
            json!({"operation": "list_functions"}),
        ))
        .await
        .output();
    assert!(!listing.is_error, "{}", listing.content);
    assert!(listing.content.contains("fs_read"), "{}", listing.content);
    assert!(
        !listing.content.contains("code_mode"),
        "{}",
        listing.content
    );

    let details = registry
        .invoke(ToolInvocation::new(
            "call-2",
            "code_mode",
            json!({"operation": "get_function_details", "functions": ["fs_read"]}),
        ))
        .await
        .output();
    assert!(!details.is_error, "{}", details.content);
    assert!(
        details.content.contains("input_schema"),
        "{}",
        details.content
    );
}

#[tokio::test]
async fn in_full_mode_the_catalogue_is_not_offered_to_the_model_directly() {
    let dir = tempfile::tempdir().unwrap();
    let registry = registry_with_code_mode(dir.path(), CodeModeMode::Full);

    let visible: Vec<String> = registry
        .visible_specs()
        .into_iter()
        .map(|spec| spec.name)
        .collect();
    assert!(visible.contains(&"code_mode".to_string()), "{visible:?}");
    assert!(!visible.contains(&"fs_read".to_string()), "{visible:?}");
    assert!(!visible.contains(&"fs_write".to_string()), "{visible:?}");

    // The program still reaches them.
    let catalogue: Vec<String> = registry
        .code_mode_catalog()
        .into_iter()
        .map(|tool| tool.name)
        .collect();
    assert!(catalogue.contains(&"fs_read".to_string()), "{catalogue:?}");
}

#[tokio::test]
async fn in_bridge_mode_the_catalogue_is_offered_to_the_model_directly() {
    let dir = tempfile::tempdir().unwrap();
    let registry = registry_with_code_mode(dir.path(), CodeModeMode::Bridge);

    let visible: Vec<String> = registry
        .visible_specs()
        .into_iter()
        .map(|spec| spec.name)
        .collect();
    assert!(visible.contains(&"code_mode".to_string()), "{visible:?}");
    assert!(visible.contains(&"fs_read".to_string()), "{visible:?}");
}

#[tokio::test]
async fn code_mode_is_off_by_default() {
    let dir = tempfile::tempdir().unwrap();
    let registry = ToolRegistry::with_policy(&ToolPolicyConfig {
        roots: vec![dir.path().to_path_buf()],
        ..Default::default()
    })
    .unwrap();
    let visible: Vec<String> = registry
        .visible_specs()
        .into_iter()
        .map(|spec| spec.name)
        .collect();
    assert!(!visible.contains(&"code_mode".to_string()), "{visible:?}");
}

#[tokio::test]
async fn a_program_over_the_code_limit_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let registry = ToolRegistry::with_policy(&ToolPolicyConfig {
        roots: vec![dir.path().to_path_buf()],
        code_mode: CodeModeConfig {
            mode: CodeModeMode::Bridge,
            max_code_bytes: 16,
            ..CodeModeConfig::default()
        },
        ..Default::default()
    })
    .unwrap();

    let output = run_program(&registry, "async function run() { return 1; }").await;

    assert!(output.is_error, "{}", output.content);
    assert!(output.content.contains("byte limit"), "{}", output.content);
}
