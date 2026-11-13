//! Built-in task definitions: the durable agent loop.
//!
//! Run shape (all committed): `px.user` → `px.generation` → [`px.system`]
//! → `px.assistant` (tool calls) → `px.tool` × n → `px.tool_result` × n
//! → … → `px.assistant` (final answer) → submission settles `done`.
//! A turn is one model response plus its tool calls; a run spans turns from
//! input to final answer. Every phase boundary is a commit boundary.

use std::sync::Arc;

use phoenix_durable_core::doc::{AgentConfig, UsageDoc, DOC_AGENT, DOC_PROVIDER, DOC_USAGE};
use phoenix_durable_core::entry::{Entry, EntryData, ToolCallRecord};
use phoenix_durable_core::registry::{ExtensionSpec, Registry, ReplayPolicy, SectionCtx};
use phoenix_durable_core::task::{Ownership, TaskOutcome, TaskRecord, TaskStatus};
use phoenix_durable_core::taskdef::{Phase, PhaseResult, TaskCtx, TaskFailure, TaskSpec};
use phoenix_durable_core::watch::StreamEventKind;
use phoenix_durable_core::{Ctx, ToolFailureKind};
use serde_json::Value;

use crate::executor::ToolExecutor;
use crate::model::{GenerateRequest, ModelClient, ToolDef};
use crate::prompt;

pub const GENERATION: &str = "px.generation";
pub const TOOL: &str = "px.tool";
pub const COMPACTION: &str = "px.compaction";

/// Fresh cancellable call context derived from the task's token.
fn call_ctx(ctx: &TaskCtx) -> Ctx {
    Ctx::with_cancel(ctx.cancel.child_token())
}

/// The built-in extension carrying `px.generation`, `px.tool`, and
/// `px.compaction`. Install it in every host.
pub fn builtin_extension() -> ExtensionSpec {
    ExtensionSpec {
        name: "phoenix.durable.builtins".to_string(),
        tools: Vec::new(),
        sections: Vec::new(),
        hooks: Default::default(),
        tasks: vec![
            Arc::new(generation_spec()),
            Arc::new(tool_spec()),
            Arc::new(compaction_spec()),
        ],
    }
}

fn spec_version(registry: Option<Arc<Registry>>, kind: &str) -> u32 {
    registry
        .and_then(|r| r.task_spec(kind))
        .map(|s| s.version)
        .unwrap_or(1)
}

// ---------------------------------------------------------------------------
// px.generation — prepare → request → collect → (wrap to prepare)
// ---------------------------------------------------------------------------

pub fn generation_spec() -> TaskSpec {
    TaskSpec {
        name: GENERATION.to_string(),
        version: 1,
        initial: serde_json::json!({ "round": 0 }),
        phases: vec![
            Phase {
                name: "prepare",
                run: Arc::new(|ctx| Box::pin(async move { prepare(ctx).await })),
            },
            Phase {
                name: "request",
                run: Arc::new(|ctx| Box::pin(async move { request(ctx).await })),
            },
            Phase {
                name: "collect",
                run: Arc::new(|ctx| Box::pin(async move { collect(ctx).await })),
            },
        ],
        abort: None,
    }
}

struct RunPlan {
    agent: AgentConfig,
    session_id: String,
    tools: Vec<ToolDef>,
    section_texts: Vec<String>,
    submission_id: String,
}

async fn load_plan(ctx: &TaskCtx) -> Result<RunPlan, TaskFailure> {
    let agent: AgentConfig = ctx
        .runtime
        .doc(DOC_AGENT)
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default();
    let session_id = ctx
        .runtime
        .doc(DOC_PROVIDER)
        .and_then(|v| {
            v.get("session_id")
                .and_then(|s| s.as_str())
                .map(String::from)
        })
        .unwrap_or_default();
    let submission_id = ctx
        .checkpoint
        .get("submission_id")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    if submission_id.is_empty() {
        return Err(TaskFailure::new(
            "generation checkpoint missing submission_id",
        ));
    }

    let registry = ctx
        .runtime
        .registry()
        .ok_or_else(|| TaskFailure::new("no registry available"))?;

    let mut section_texts = Vec::new();
    for section in registry.sections(&agent.extensions) {
        let sctx = SectionCtx {
            agent: agent.clone(),
            conversation_id: ctx.runtime.conversation_id(),
            tools: registry.model_tools(&agent),
            now: ctx.clock.now(),
        };
        match (section.render)(sctx).await {
            Ok(text) if !text.trim().is_empty() => section_texts.push(text),
            Ok(_) => {}
            Err(e) => {
                return Err(TaskFailure::new(format!(
                    "section `{}` failed: {e}",
                    section.name
                )));
            }
        }
    }

    let tools = registry
        .model_tools(&agent)
        .into_iter()
        .map(|t| ToolDef {
            name: t.name.clone(),
            description: t.description.clone(),
            parameters: t.parameters.clone(),
        })
        .collect();

    Ok(RunPlan {
        agent,
        session_id,
        tools,
        section_texts,
        submission_id,
    })
}

async fn prepare(ctx: TaskCtx) -> Result<PhaseResult, TaskFailure> {
    let conversation_id = ctx.runtime.conversation_id();

    // Steering joins the current run at the tool-round boundary: drain any
    // steer-marked inbox items — their px.user entries land in this run.
    let steered = ctx
        .runtime
        .drain_inbox("steer", &call_ctx(&ctx))
        .await
        .map_err(|e| TaskFailure::new(format!("steer drain failed: {e}")))?;
    if !steered.is_empty() {
        tracing::info!(
            count = steered.len(),
            "durable: steering inputs joined the run"
        );
    }

    let plan = load_plan(&ctx).await?;
    let mut checkpoint = ctx.checkpoint.clone();

    // Positional prompt delta: only commit a px.system entry when the prompt
    // signature changed, keeping provider prompt caches warm.
    let signature = serde_json::json!({
        "tools": plan.tools.iter().map(|t| t.name.clone()).collect::<Vec<_>>(),
        "sections": plan.section_texts.len(),
        "instructions": plan.agent.instructions.is_some(),
    });
    let old_signature = checkpoint.get("prompt_signature").cloned();
    if old_signature != Some(signature.clone()) {
        let cid = conversation_id.clone();
        let sig = signature.clone();
        ctx.runtime
            .commit_fn(
                Box::new(move |tx| {
                    tx.entry(
                        &cid,
                        Entry::SYSTEM,
                        EntryData::System {
                            about: "prompt".into(),
                            detail: sig,
                        },
                    );
                    Ok(())
                }),
                &call_ctx(&ctx),
            )
            .await
            .map_err(|e| TaskFailure::new(format!("prompt delta commit failed: {e}")))?;
        checkpoint["prompt_signature"] = signature;
    }

    checkpoint["submission_id"] = serde_json::json!(plan.submission_id);
    Ok(PhaseResult::Continue { checkpoint })
}

async fn request(ctx: TaskCtx) -> Result<PhaseResult, TaskFailure> {
    let conversation_id = ctx.runtime.conversation_id();
    let plan = load_plan(&ctx).await?;
    let registry = ctx
        .runtime
        .registry()
        .ok_or_else(|| TaskFailure::new("no registry available"))?;
    let model_client = ctx.services.get::<Arc<dyn ModelClient>>().ok_or_else(|| {
        TaskFailure::new(
            "no model client configured: install a ModelClient service (the phoenix-models \
             adapter or a scripted client) into HarnessOptions.services",
        )
    })?;

    // Rebuild the messages deterministically from committed entries.
    let entries = ctx.runtime.entries_since_reset();
    let mut messages = prompt::assemble(
        &entries,
        &plan.section_texts,
        plan.agent.instructions.as_deref(),
    );

    // before_request hook may replace the messages.
    let hooks = registry.hooks(&plan.agent.extensions);
    if let Some(hook) = &hooks.before_request {
        let value = serde_json::to_value(&messages)
            .map_err(|e| TaskFailure::new(format!("message serialization failed: {e}")))?;
        let replaced = hook(ctx.clone(), value)
            .await
            .map_err(|e| TaskFailure::new(format!("before_request failed: {e}")))?;
        messages = serde_json::from_value(replaced).map_err(|e| {
            TaskFailure::new(format!("before_request returned invalid messages: {e}"))
        })?;
    }

    let request = GenerateRequest {
        model: plan.agent.model.clone(),
        messages,
        tools: plan.tools.clone(),
        session_id: plan.session_id.clone(),
        max_tokens: None,
        thinking_level: plan.agent.thinking_level.clone(),
    };

    // Stream with bounded retries; partials stream as ephemeral updates while
    // the authoritative result is only committed once complete.
    let noop = |_delta: String| {};
    let mut completed = None;
    let mut last_error = String::new();
    for attempt in 0..=3usize {
        let attempt_ctx = call_ctx(&ctx);
        tokio::select! {
            _ = ctx.cancel.cancelled() => return Err(TaskFailure::cancelled()),
            result = model_client.generate(request.clone(), &noop, &attempt_ctx) => {
                match result {
                    Ok(outcome) => {
                        completed = Some(outcome);
                        break;
                    }
                    Err(e) => {
                        last_error = e;
                        tracing::warn!(attempt, "generation attempt failed: {last_error}");
                        tokio::time::sleep(std::time::Duration::from_millis(
                            250 * (attempt as u64 + 1),
                        ))
                        .await;
                    }
                }
            }
        }
    }
    let Some(completed) = completed else {
        return Err(TaskFailure::new(format!(
            "model request failed after retries: {last_error}"
        )));
    };

    ctx.runtime
        .emit_progress(
            serde_json::json!({ "type": "message_update", "text": completed.content }),
            &call_ctx(&ctx),
        )
        .await;

    update_usage(&ctx, completed.usage).await;

    if completed.tool_calls.is_empty() {
        // Final answer: commit the assistant entry and settle the run.
        let content = completed.content.clone();
        let usage = completed.usage;
        let model = completed.model.clone();
        let cid = conversation_id.clone();
        let entry_content = content.clone();
        ctx.runtime
            .commit_fn(
                Box::new(move |tx| {
                    tx.entry(
                        &cid,
                        Entry::ASSISTANT,
                        EntryData::Assistant {
                            content: entry_content,
                            tool_calls: Vec::new(),
                            aborted: false,
                            model: model.clone(),
                            usage: usage
                                .map(|(i, o)| serde_json::json!({ "input": i, "output": o })),
                        },
                    );
                    Ok(())
                }),
                &call_ctx(&ctx),
            )
            .await
            .map_err(|e| TaskFailure::new(format!("assistant commit failed: {e}")))?;
        let answer = serde_json::json!({
            "answer": completed.content,
            "submission_id": plan.submission_id,
        });
        return Ok(PhaseResult::Terminal(TaskOutcome::Completed {
            value: answer,
        }));
    }

    // Tool calls: commit the assistant entry and one px.tool child per call,
    // all atomically, then wait for the children.
    let tool_version = spec_version(ctx.runtime.registry(), TOOL);
    let owner = Ownership::Task {
        id: ctx.task.id.clone(),
    };
    let now = ctx.clock.now();
    let calls: Vec<ToolCallRecord> = completed
        .tool_calls
        .iter()
        .map(|c| ToolCallRecord {
            id: c.id.clone(),
            name: c.name.clone(),
            arguments: c.arguments.clone(),
            task_id: None,
        })
        .collect();

    let cid = conversation_id.clone();
    let mut tool_task_ids: Vec<String> = Vec::new();
    let mut records: Vec<TaskRecord> = Vec::new();
    for call in &calls {
        let record = TaskRecord {
            id: phoenix_durable_core::new_id(),
            kind: TOOL.to_string(),
            kind_version: tool_version,
            owner: owner.clone(),
            conversation_id: Some(cid.clone()),
            status: TaskStatus::Pending,
            checkpoint: serde_json::json!({
                "name": call.name,
                "arguments": call.arguments,
                "key": call.id,
                "by_model": true,
                "executed": false,
            }),
            current_phase: None,
            background: false,
            abandon_on_restart: false,
            restarts: 0,
            outcome: None,
            trace: None,
            created_at: now,
            updated_at: now,
        };
        tool_task_ids.push(record.id.clone());
        records.push(record);
    }

    let calls_for_entry = calls.clone();
    let content = completed.content.clone();
    let model = completed.model.clone();
    ctx.runtime
        .commit_fn(
            Box::new(move |tx| {
                tx.entry(
                    &cid,
                    Entry::ASSISTANT,
                    EntryData::Assistant {
                        content,
                        tool_calls: calls_for_entry,
                        aborted: false,
                        model,
                        usage: None,
                    },
                );
                for record in records {
                    tx.upsert_task(record);
                }
                Ok(())
            }),
            &call_ctx(&ctx),
        )
        .await
        .map_err(|e| TaskFailure::new(format!("turn commit failed: {e}")))?;

    ctx.runtime.emit_stream_event(
        StreamEventKind::ToolExecutionStart,
        serde_json::json!({ "tools": tool_task_ids }),
    );

    let mut checkpoint = ctx.checkpoint.clone();
    checkpoint["tool_task_ids"] = serde_json::json!(tool_task_ids);
    checkpoint["last_content"] = serde_json::json!(completed.content);
    Ok(PhaseResult::Wait {
        on: tool_task_ids,
        checkpoint,
    })
}

async fn collect(ctx: TaskCtx) -> Result<PhaseResult, TaskFailure> {
    let conversation_id = ctx.runtime.conversation_id();
    let tool_task_ids: Vec<String> = ctx
        .checkpoint
        .get("tool_task_ids")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();

    let mut results: Vec<(String, Value)> = Vec::new();
    for task_id in &tool_task_ids {
        let Some(record) = ctx.runtime.lookup_task(task_id) else {
            continue;
        };
        let mut value = match &record.outcome {
            Some(TaskOutcome::Completed { value }) => value.clone(),
            Some(TaskOutcome::Failed { error }) => serde_json::json!({
                "output": error, "is_error": true, "interrupted": false,
            }),
            Some(TaskOutcome::Aborted { .. }) => serde_json::json!({
                "output": "tool call aborted", "is_error": true, "interrupted": true,
            }),
            None => serde_json::json!({
                "output": "tool call produced no outcome", "is_error": true, "interrupted": false,
            }),
        };
        // Keep the tool name for the transcript entry.
        if let Some(key) = record.checkpoint.get("name").and_then(|n| n.as_str()) {
            value["name"] = serde_json::json!(key);
        }
        results.push((task_id.clone(), value));
    }

    if results.is_empty() {
        return Err(TaskFailure::new("tool round produced no results"));
    }

    let cid = conversation_id.clone();
    let commit_results = results.clone();
    ctx.runtime
        .commit_fn(
            Box::new(move |tx| {
                for (task_id, value) in &commit_results {
                    tx.entry(
                        &cid,
                        Entry::TOOL_RESULT,
                        EntryData::ToolResult {
                            tool_call_id: task_id.clone(),
                            tool_name: value
                                .get("name")
                                .and_then(|n| n.as_str())
                                .unwrap_or("tool")
                                .to_string(),
                            task_id: task_id.clone(),
                            output: value
                                .get("output")
                                .and_then(|o| o.as_str())
                                .unwrap_or_default()
                                .to_string(),
                            structured: value.get("structured").cloned(),
                            is_error: value
                                .get("is_error")
                                .and_then(|b| b.as_bool())
                                .unwrap_or(false),
                            interrupted: value
                                .get("interrupted")
                                .and_then(|b| b.as_bool())
                                .unwrap_or(false),
                        },
                    );
                }
                Ok(())
            }),
            &call_ctx(&ctx),
        )
        .await
        .map_err(|e| TaskFailure::new(format!("tool result commit failed: {e}")))?;

    // Control flow: terminate (every call) ends the run; handoff writes a
    // reset but lets the run continue.
    let all_terminate = results.iter().all(|(_, v)| {
        v.get("control")
            .and_then(|c| c.get("terminate"))
            .and_then(|t| t.as_bool())
            .unwrap_or(false)
    });
    let handoff_note = results.iter().find_map(|(_, v)| {
        v.get("control")
            .and_then(|c| c.get("handoff"))
            .and_then(|h| h.as_str())
            .map(String::from)
    });

    if all_terminate {
        let content = ctx
            .checkpoint
            .get("last_content")
            .and_then(|c| c.as_str())
            .unwrap_or_default()
            .to_string();
        let submission_id = ctx
            .checkpoint
            .get("submission_id")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        return Ok(PhaseResult::Terminal(TaskOutcome::Completed {
            value: serde_json::json!({ "answer": content, "submission_id": submission_id }),
        }));
    }

    if let Some(note) = handoff_note {
        let cid = conversation_id.clone();
        ctx.runtime
            .commit_fn(
                Box::new(move |tx| {
                    tx.entry(&cid, Entry::RESET, EntryData::Reset { note: Some(note) });
                    Ok(())
                }),
                &call_ctx(&ctx),
            )
            .await
            .map_err(|e| TaskFailure::new(format!("handoff reset failed: {e}")))?;
    }

    // Next round wraps to prepare (cyclic machine).
    let mut checkpoint = ctx.checkpoint.clone();
    let round = checkpoint
        .get("round")
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    checkpoint["round"] = serde_json::json!(round + 1);
    if let Some(obj) = checkpoint.as_object_mut() {
        obj.remove("tool_task_ids");
    }
    Ok(PhaseResult::Continue { checkpoint })
}

async fn update_usage(ctx: &TaskCtx, usage: Option<(u64, u64)>) {
    let Some((input, output)) = usage else { return };
    let conversation_id = ctx.runtime.conversation_id();
    let mut updated: UsageDoc = ctx
        .runtime
        .doc(DOC_USAGE)
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default();
    updated.add(input, output);
    let cid = conversation_id;
    let doc = serde_json::to_value(&updated).expect("usage doc");
    let _ = ctx
        .runtime
        .commit_fn(
            Box::new(move |tx| {
                tx.doc_set(&cid, DOC_USAGE, doc);
                Ok(())
            }),
            &call_ctx(ctx),
        )
        .await;
}

// ---------------------------------------------------------------------------
// px.tool — intent committed at spawn; execute (or replay decision); outcome.
// ---------------------------------------------------------------------------

pub fn tool_spec() -> TaskSpec {
    TaskSpec {
        name: TOOL.to_string(),
        version: 1,
        initial: serde_json::json!({}),
        phases: vec![Phase {
            name: "execute",
            run: Arc::new(|ctx| Box::pin(async move { tool_execute(ctx).await })),
        }],
        abort: None,
    }
}

async fn tool_execute(ctx: TaskCtx) -> Result<PhaseResult, TaskFailure> {
    let name = ctx
        .checkpoint
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    if name.is_empty() {
        return Err(TaskFailure::new("tool checkpoint missing name"));
    }
    let arguments = ctx
        .checkpoint
        .get("arguments")
        .cloned()
        .unwrap_or(serde_json::json!({}));
    let by_model = ctx
        .checkpoint
        .get("by_model")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let executed = ctx
        .checkpoint
        .get("executed")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let conversation_id = ctx.runtime.conversation_id();

    let executor = ctx
        .services
        .get::<Arc<ToolExecutor>>()
        .ok_or_else(|| TaskFailure::new("no ToolExecutor service installed"))?;
    let registry = ctx
        .runtime
        .registry()
        .ok_or_else(|| TaskFailure::new("no registry available"))?;

    // Replay decision: an interrupted intent re-executes only when the tool
    // declares `replay: safe`; otherwise the model gets an interrupted result
    // with any committed partial output retained.
    if executed && ctx.resumed_after_restart {
        let replay_safe = registry
            .tool(&name)
            .map(|(tool, _)| tool.replay == ReplayPolicy::Safe)
            .unwrap_or(false);
        if !replay_safe {
            let retained = ctx.runtime.retained_output();
            let cid = conversation_id.clone();
            let output = retained
                .as_ref()
                .and_then(|r| r.get("output").and_then(|o| o.as_str()).map(String::from))
                .unwrap_or_else(|| "tool call was interrupted by a restart".to_string());
            let tool_name = name.clone();
            let task_id = ctx.task.id.clone();
            ctx.runtime
                .commit_fn(
                    Box::new(move |tx| {
                        tx.entry(
                            &cid,
                            Entry::TOOL_RESULT,
                            EntryData::ToolResult {
                                tool_call_id: task_id.clone(),
                                tool_name: tool_name.clone(),
                                task_id,
                                output,
                                structured: None,
                                is_error: true,
                                interrupted: true,
                            },
                        );
                        Ok(())
                    }),
                    &call_ctx(&ctx),
                )
                .await
                .map_err(|e| TaskFailure::new(format!("interrupted result commit failed: {e}")))?;
            return Ok(PhaseResult::Terminal(TaskOutcome::Completed {
                value: serde_json::json!({ "interrupted": true, "output": "interrupted", "name": name }),
            }));
        }
        tracing::info!(task = %ctx.task.id, tool = %name, "durable: replaying safe tool after restart");
    }

    // Commit the executed flag with the task's own record before running.
    if !executed {
        let mut task = ctx.task.clone();
        task.checkpoint["executed"] = serde_json::json!(true);
        let _ = ctx
            .runtime
            .commit_fn(
                Box::new(move |tx| {
                    tx.upsert_task(task);
                    Ok(())
                }),
                &call_ctx(&ctx),
            )
            .await;
    }

    let result = executor.execute(&ctx, &name, arguments, by_model).await;
    match result {
        Ok(result) => {
            let cid = conversation_id.clone();
            let value = serde_json::json!({
                "output": result.output,
                "structured": result.structured,
                "is_error": false,
                "interrupted": false,
                "control": {
                    "terminate": result.control.terminate,
                    "handoff": result.control.handoff,
                },
                "name": name,
            });
            let value_for_entry = value.clone();
            let task_id = ctx.task.id.clone();
            let tool_name = name.clone();
            ctx.runtime
                .commit_fn(
                    Box::new(move |tx| {
                        tx.entry(
                            &cid,
                            Entry::TOOL_RESULT,
                            EntryData::ToolResult {
                                tool_call_id: task_id.clone(),
                                tool_name: tool_name.clone(),
                                task_id,
                                output: value_for_entry
                                    .get("output")
                                    .and_then(|o| o.as_str())
                                    .unwrap_or_default()
                                    .to_string(),
                                structured: value_for_entry.get("structured").cloned(),
                                is_error: false,
                                interrupted: false,
                            },
                        );
                        Ok(())
                    }),
                    &call_ctx(&ctx),
                )
                .await
                .map_err(|e| TaskFailure::new(format!("tool result commit failed: {e}")))?;
            Ok(PhaseResult::Terminal(TaskOutcome::Completed { value }))
        }
        Err(failure) => {
            if failure.kind == ToolFailureKind::Interrupted {
                return Err(TaskFailure::cancelled());
            }
            // Tool failures go back to the model as error results — the run
            // continues; only phase faults fail the task.
            let cid = conversation_id.clone();
            let message = failure.message.clone();
            let partial = failure.partial_output.clone();
            let task_id = ctx.task.id.clone();
            let tool_name = name.clone();
            ctx.runtime
                .commit_fn(
                    Box::new(move |tx| {
                        tx.entry(
                            &cid,
                            Entry::TOOL_RESULT,
                            EntryData::ToolResult {
                                tool_call_id: task_id.clone(),
                                tool_name: tool_name.clone(),
                                task_id,
                                output: message.clone(),
                                structured: partial,
                                is_error: true,
                                interrupted: false,
                            },
                        );
                        Ok(())
                    }),
                    &call_ctx(&ctx),
                )
                .await
                .map_err(|e| TaskFailure::new(format!("tool error commit failed: {e}")))?;
            Ok(PhaseResult::Terminal(TaskOutcome::Completed {
                value: serde_json::json!({
                    "output": failure.message,
                    "structured": failure.partial_output,
                    "is_error": true,
                    "interrupted": false,
                    "name": name,
                }),
            }))
        }
    }
}

// ---------------------------------------------------------------------------
// px.compaction — summarize older entries into a px.compaction entry.
// ---------------------------------------------------------------------------

pub fn compaction_spec() -> TaskSpec {
    TaskSpec {
        name: COMPACTION.to_string(),
        version: 1,
        initial: serde_json::json!({}),
        phases: vec![Phase {
            name: "summarize",
            run: Arc::new(|ctx| Box::pin(async move { summarize(ctx).await })),
        }],
        abort: None,
    }
}

async fn summarize(ctx: TaskCtx) -> Result<PhaseResult, TaskFailure> {
    let conversation_id = ctx.runtime.conversation_id();
    let instructions = ctx
        .checkpoint
        .get("instructions")
        .and_then(|v| v.as_str())
        .map(String::from);

    let entries = ctx.runtime.entries_since_reset();
    let summarizable: Vec<&phoenix_durable_core::entry::Entry> = entries
        .iter()
        .filter(|e| {
            matches!(
                e.data,
                EntryData::User { .. } | EntryData::Assistant { .. } | EntryData::ToolResult { .. }
            )
        })
        .collect();
    if summarizable.len() < 2 {
        return Ok(PhaseResult::Terminal(TaskOutcome::Completed {
            value: serde_json::json!({ "compacted": false, "reason": "nothing to summarize" }),
        }));
    }

    let registry = ctx
        .runtime
        .registry()
        .ok_or_else(|| TaskFailure::new("no registry available"))?;
    let agent: AgentConfig = ctx
        .runtime
        .doc(DOC_AGENT)
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default();
    let hooks = registry.hooks(&agent.extensions);
    if let Some(hook) = &hooks.before_compact {
        if let Err(reason) = hook(
            ctx.clone(),
            serde_json::json!({ "entries": summarizable.len() }),
        )
        .await
        {
            return Ok(PhaseResult::Terminal(TaskOutcome::Completed {
                value: serde_json::json!({ "compacted": false, "reason": reason }),
            }));
        }
    }

    let model_client = ctx
        .services
        .get::<Arc<dyn ModelClient>>()
        .ok_or_else(|| TaskFailure::new("no model client configured for compaction"))?;

    ctx.runtime.emit_stream_event(
        StreamEventKind::CompactionStart,
        serde_json::json!({ "entries": summarizable.len() }),
    );

    let transcript: String = summarizable
        .iter()
        .filter_map(|e| e.model_text())
        .map(|t| format!("- {t}"))
        .collect::<Vec<_>>()
        .join("\n");
    let prompt_text = format!(
        "Summarize the following conversation so far, preserving every fact, decision, \
         file path, and open question. Be concise but complete.\n\n{transcript}\n\n{}",
        instructions.unwrap_or_default()
    );

    let request = GenerateRequest {
        model: None,
        messages: vec![phoenix_core::Message::new(
            phoenix_core::Role::User,
            prompt_text,
        )],
        tools: Vec::new(),
        session_id: format!("compaction-{}", ctx.task.id),
        max_tokens: Some(2048),
        thinking_level: None,
    };
    let noop = |_delta: String| {};
    let outcome = model_client
        .generate(request, &noop, &call_ctx(&ctx))
        .await
        .map_err(|e| TaskFailure::new(format!("compaction model call failed: {e}")))?;

    let covers: Vec<String> = summarizable.iter().map(|e| e.id.clone()).collect();
    let summary = outcome.content.clone();
    let model = outcome.model.clone();
    let cid = conversation_id.clone();
    ctx.runtime
        .commit_fn(
            Box::new(move |tx| {
                tx.entry(
                    &cid,
                    Entry::COMPACTION,
                    EntryData::Compaction {
                        summary,
                        covers,
                        model,
                    },
                );
                Ok(())
            }),
            &call_ctx(&ctx),
        )
        .await
        .map_err(|e| TaskFailure::new(format!("compaction commit failed: {e}")))?;

    ctx.runtime.emit_stream_event(
        StreamEventKind::CompactionEnd,
        serde_json::json!({ "summary_chars": outcome.content.len() }),
    );

    Ok(PhaseResult::Terminal(TaskOutcome::Completed {
        value: serde_json::json!({ "compacted": true, "summary": outcome.content }),
    }))
}
