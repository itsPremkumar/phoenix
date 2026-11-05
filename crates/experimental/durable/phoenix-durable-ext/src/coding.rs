//! Built-in coding tools: `read`, `write`, `edit`, `bash`. Everything touches
//! files/processes only through the call's execution environment; without one
//! they fail with a clear error instead of reaching the host.

use std::sync::Arc;

use phoenix_durable_core::registry::{
    Callers, DurableTool, ExtensionSpec, ReplayPolicy, ToolApi, ToolControl, ToolEnv, ToolFailure,
    ToolFailureKind, ToolResult,
};
use phoenix_durable_core::Ctx;
use serde_json::json;

fn no_env() -> ToolFailure {
    ToolFailure {
        kind: ToolFailureKind::Error,
        message: "no execution environment configured: set HarnessOptions.env to enable coding \
                  tools"
            .into(),
        partial_output: None,
    }
}

/// The coding tools bundle (`CodingTools` analog).
pub fn coding_tools_extension() -> ExtensionSpec {
    ExtensionSpec {
        name: "phoenix.durable.coding".to_string(),
        tools: vec![
            Arc::new(read_tool()),
            Arc::new(write_tool()),
            Arc::new(edit_tool()),
            Arc::new(bash_tool()),
        ],
        sections: Vec::new(),
        hooks: Default::default(),
        tasks: Vec::new(),
    }
}

fn read_tool() -> DurableTool {
    DurableTool {
        name: "read".to_string(),
        description: "Read a file from the workspace. Returns the text content.".to_string(),
        parameters: json!({
            "type": "object",
            "properties": { "path": { "type": "string" } },
            "required": ["path"]
        }),
        replay: ReplayPolicy::Safe,
        callers: Callers::BOTH,
        deferred: false,
        structured_output_schema: None,
        execute: Arc::new(|env: ToolEnv, args, _api: ToolApi, ctx: Ctx| {
            Box::pin(async move {
                let Some(env) = env.env else {
                    return Err(no_env());
                };
                let path = args
                    .get("path")
                    .and_then(|p| p.as_str())
                    .ok_or(no_env())?
                    .to_string();
                let bytes = env.read_file(&path, &ctx).await.map_err(|e| ToolFailure {
                    kind: ToolFailureKind::Error,
                    message: e.to_string(),
                    partial_output: None,
                })?;
                let content = String::from_utf8_lossy(&bytes).to_string();
                Ok(ToolResult {
                    output: content,
                    structured: Some(json!({ "path": path, "bytes": bytes.len() })),
                    details: None,
                    control: ToolControl::default(),
                })
            })
        }),
    }
}

fn write_tool() -> DurableTool {
    DurableTool {
        name: "write".to_string(),
        description: "Create or overwrite a file in the workspace with the given content."
            .to_string(),
        parameters: json!({
            "type": "object",
            "properties": {
                "path": { "type": "string" },
                "content": { "type": "string" }
            },
            "required": ["path", "content"]
        }),
        // Repeating a full-content write after a crash converges to the same
        // state — but only when the file was not touched in between, so this
        // stays conservative by default.
        replay: ReplayPolicy::Unsafe,
        callers: Callers::BOTH,
        deferred: false,
        structured_output_schema: None,
        execute: Arc::new(|env: ToolEnv, args, _api: ToolApi, ctx: Ctx| {
            Box::pin(async move {
                let Some(env) = env.env else {
                    return Err(no_env());
                };
                let path = args
                    .get("path")
                    .and_then(|p| p.as_str())
                    .ok_or(no_env())?
                    .to_string();
                let content = args
                    .get("content")
                    .and_then(|c| c.as_str())
                    .ok_or(no_env())?
                    .to_string();
                env.write_file(&path, content.as_bytes(), &ctx)
                    .await
                    .map_err(|e| ToolFailure {
                        kind: ToolFailureKind::Error,
                        message: e.to_string(),
                        partial_output: None,
                    })?;
                Ok(ToolResult {
                    output: format!("wrote {path} ({} bytes)", content.len()),
                    structured: Some(json!({ "path": path, "bytes": content.len() })),
                    details: None,
                    control: ToolControl::default(),
                })
            })
        }),
    }
}

fn edit_tool() -> DurableTool {
    DurableTool {
        name: "edit".to_string(),
        description: "Replace an exact string in a file. The old text must appear exactly once."
            .to_string(),
        parameters: json!({
            "type": "object",
            "properties": {
                "path": { "type": "string" },
                "old_string": { "type": "string" },
                "new_string": { "type": "string" }
            },
            "required": ["path", "old_string", "new_string"]
        }),
        replay: ReplayPolicy::Unsafe,
        callers: Callers::BOTH,
        deferred: false,
        structured_output_schema: None,
        execute: Arc::new(|env: ToolEnv, args, _api: ToolApi, ctx: Ctx| {
            Box::pin(async move {
                let Some(env) = env.env else {
                    return Err(no_env());
                };
                let path = args
                    .get("path")
                    .and_then(|p| p.as_str())
                    .ok_or(no_env())?
                    .to_string();
                let old_string = args
                    .get("old_string")
                    .and_then(|o| o.as_str())
                    .ok_or(no_env())?
                    .to_string();
                let new_string = args
                    .get("new_string")
                    .and_then(|n| n.as_str())
                    .ok_or(no_env())?
                    .to_string();

                let bytes = env.read_file(&path, &ctx).await.map_err(|e| ToolFailure {
                    kind: ToolFailureKind::Error,
                    message: e.to_string(),
                    partial_output: None,
                })?;
                let content = String::from_utf8_lossy(&bytes).to_string();
                let count = content.matches(&old_string).count();
                if count == 0 {
                    return Err(ToolFailure {
                        kind: ToolFailureKind::Error,
                        message: format!("`old_string` not found in {path}"),
                        partial_output: None,
                    });
                }
                if count > 1 {
                    return Err(ToolFailure {
                        kind: ToolFailureKind::Error,
                        message: format!(
                            "`old_string` appears {count} times in {path}; it must be unique"
                        ),
                        partial_output: None,
                    });
                }
                let updated = content.replacen(&old_string, &new_string, 1);
                env.write_file(&path, updated.as_bytes(), &ctx)
                    .await
                    .map_err(|e| ToolFailure {
                        kind: ToolFailureKind::Error,
                        message: e.to_string(),
                        partial_output: None,
                    })?;
                Ok(ToolResult {
                    output: format!("edited {path}"),
                    structured: Some(json!({ "path": path, "replacements": 1 })),
                    details: None,
                    control: ToolControl::default(),
                })
            })
        }),
    }
}

fn bash_tool() -> DurableTool {
    DurableTool {
        name: "bash".to_string(),
        description: "Run a shell command in the workspace via `bash -lc`. Non-zero exits are \
                      error results carrying the exit code."
            .to_string(),
        parameters: json!({
            "type": "object",
            "properties": { "command": { "type": "string" } },
            "required": ["command"]
        }),
        replay: ReplayPolicy::Unsafe,
        callers: Callers::BOTH,
        deferred: false,
        structured_output_schema: None,
        execute: Arc::new(|env: ToolEnv, args, _api: ToolApi, ctx: Ctx| {
            Box::pin(async move {
                let Some(env) = env.env else {
                    return Err(no_env());
                };
                let command = args
                    .get("command")
                    .and_then(|c| c.as_str())
                    .ok_or(no_env())?
                    .to_string();
                let outcome = env
                    .exec(
                        vec!["bash".into(), "-lc".into(), command.clone()],
                        None,
                        &ctx,
                    )
                    .await
                    .map_err(|e| ToolFailure {
                        kind: ToolFailureKind::Error,
                        message: e.to_string(),
                        partial_output: None,
                    })?;
                let is_error = outcome.exit_code.unwrap_or(1) != 0;
                let mut output = outcome.stdout;
                if !outcome.stderr.is_empty() {
                    output.push_str(&outcome.stderr);
                }
                if outcome.truncated {
                    output.push_str("\n[output truncated]");
                }
                let text = format!(
                    "{output}\n[exit: {:?}, {} ms]",
                    outcome.exit_code, outcome.duration_ms
                );
                let structured = json!({
                    "output": output,
                    "exitCode": outcome.exit_code,
                    "truncated": outcome.truncated,
                    "duration_ms": outcome.duration_ms,
                });
                if is_error {
                    // Non-zero exits are error results carrying the exit code.
                    return Err(ToolFailure {
                        kind: ToolFailureKind::Error,
                        message: text,
                        partial_output: Some(structured),
                    });
                }
                Ok(ToolResult {
                    output: text,
                    structured: Some(structured),
                    details: None,
                    control: ToolControl::default(),
                })
            })
        }),
    }
}
