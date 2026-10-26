//! Golden-run tests: scripted model, memory storage, no live providers.
//! These are the acceptance tests for the durable agent loop (plan §28.3/28.4).

use std::sync::Arc;

use phoenix_durable_agent::executor::ToolExecutor;
use phoenix_durable_agent::model::{ModelClient, ScriptedModelClient, ScriptedStep, ScriptedToolCall};
use phoenix_durable_agent::{builtin_extension, tool_search_extension};
use phoenix_durable_core::conversation::SubmitInput;
use phoenix_durable_core::entry::Entry;
use phoenix_durable_core::harness::{Harness, HarnessOptions, RootOptions};
use phoenix_durable_core::registry::{
    Callers, DurableTool, ExtensionSpec, ReplayPolicy, ServiceMap,
};
use phoenix_durable_core::task::{SubmissionStatus, TaskStatus};
use phoenix_durable_core::{MemoryStorage, StorageBackend, Ctx};
use serde_json::json;
use std::collections::VecDeque;
use std::sync::Mutex;

fn ctx() -> Ctx {
    Ctx::background()
}

fn scripted(steps: Vec<ScriptedStep>) -> Arc<ScriptedModelClient> {
    Arc::new(ScriptedModelClient::new(steps))
}

fn step(content: &str) -> ScriptedStep {
    ScriptedStep {
        content: content.to_string(),
        tool_calls: Vec::new(),
    }
}

fn tool_step(name: &str, args: serde_json::Value) -> ScriptedStep {
    ScriptedStep {
        content: String::new(),
        tool_calls: vec![ScriptedToolCall {
            name: name.to_string(),
            arguments: args,
        }],
    }
}

fn echo_tool() -> DurableTool {
    DurableTool {
        name: "echo".to_string(),
        description: "Echo the input back.".into(),
        parameters: json!({
            "type": "object",
            "properties": { "text": { "type": "string" } },
            "required": ["text"]
        }),
        replay: ReplayPolicy::Unsafe,
        callers: Callers::BOTH,
        deferred: false,
        structured_output_schema: None,
        execute: Arc::new(|_env, args, _api, _ctx| {
            Box::pin(async move {
                let text = args
                    .get("text")
                    .and_then(|t| t.as_str())
                    .unwrap_or_default()
                    .to_string();
                Ok(phoenix_durable_core::ToolResult {
                    output: format!("echo: {text}"),
                    ..phoenix_durable_core::ToolResult::default()
                })
            })
        }),
    }
}

fn options(
    model: Arc<dyn ModelClient>,
    extra_extension: Option<ExtensionSpec>,
) -> HarnessOptions {
    let registry = Arc::new(phoenix_durable_core::Registry::new());
    registry.install(builtin_extension());
    registry.install(tool_search_extension());
    if let Some(ext) = extra_extension {
        registry.install(ext);
    }
    let services = ServiceMap::new();
    services.put::<Arc<dyn ModelClient>>(model.clone());
    services.put::<Arc<ToolExecutor>>(Arc::new(ToolExecutor::new(registry.clone(), None)));
    HarnessOptions {
        registry,
        services,
        ..HarnessOptions::default()
    }
}

async fn open(memory: Arc<dyn StorageBackend>, options: HarnessOptions) -> Arc<Harness> {
    let harness = Harness::open(memory, options, &ctx()).await.expect("open");
    harness.resume();
    harness
}

async fn wait_idle(harness: &Arc<Harness>, conversation_id: &str) {
    for _ in 0..3000 {
        if harness.active_generation_task(conversation_id).is_none() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("conversation did not go idle in time");
}

#[tokio::test]
async fn golden_run_tool_call_then_answer() {
    let model = scripted(vec![
        tool_step("echo", json!({ "text": "hello" })),
        step("The echo said hello."),
    ]);
    let harness = open(Arc::new(MemoryStorage::new()), options(model, None)).await;
    let root = harness
        .root(&ctx(), RootOptions::default())
        .await
        .expect("root");
    let submission = root
        .submit(
            SubmitInput {
                content: "run the echo tool".into(),
                attachments: Vec::new(),
                request_id: Some("golden-1".into()),
                when_busy: None,
            },
            &ctx(),
        )
        .await
        .expect("submit");
    let settled = submission.wait(&ctx()).await.expect("settled");

    match &settled.status {
        SubmissionStatus::Done { answer } => {
            assert_eq!(
                answer.get("answer").and_then(|a| a.as_str()),
                Some("The echo said hello.")
            );
        }
        other => panic!("expected done, got {other:?}"),
    }

    // Run shape: px.user → px.assistant(tool calls) → px.tool_result → px.assistant(answer).
    let entries = harness.entries_since_reset(root.id());
    let kinds: Vec<&str> = entries.iter().map(|e| e.kind.as_str()).collect();
    assert_eq!(kinds[0], Entry::USER);
    assert!(kinds.contains(&Entry::ASSISTANT));
    assert!(kinds.contains(&Entry::TOOL_RESULT));
    assert_eq!(*kinds.last().unwrap(), Entry::ASSISTANT);

    // Usage accumulated.
    assert!(root.usage().requests >= 2, "two model rounds recorded");
    assert!(root.usage().input_tokens > 0);
}

#[tokio::test]
async fn request_id_dedups_submissions() {
    let model = scripted(vec![step("only answer")]);
    let harness = open(Arc::new(MemoryStorage::new()), options(model, None)).await;
    let root = harness
        .root(&ctx(), RootOptions::default())
        .await
        .expect("root");
    let input = || SubmitInput {
        content: "same question".into(),
        attachments: Vec::new(),
        request_id: Some("incident-106".into()),
        when_busy: None,
    };
    let first = root.submit(input(), &ctx()).await.expect("first");
    let second = root.submit(input(), &ctx()).await.expect("second");
    assert_eq!(first.id(), second.id(), "same request_id returns the existing submission");
    first.wait(&ctx()).await.expect("settled");
}

#[tokio::test]
async fn steering_joins_at_tool_round_boundary() {
    // Round 1 calls the slow tool; round 2 answers using both inputs.
    let model = scripted(vec![
        tool_step("slow", json!({})),
        step("done with steering"),
    ]);
    // The slow tool waits until the steer input has been admitted, then returns.
    let joined = Arc::new(tokio::sync::Notify::new());
    let release = Arc::new(tokio::sync::Notify::new());
    let slow_tool = DurableTool {
        name: "slow".to_string(),
        description: "Waits a moment.".into(),
        parameters: json!({ "type": "object", "properties": {} }),
        replay: ReplayPolicy::Unsafe,
        callers: Callers::BOTH,
        deferred: false,
        structured_output_schema: None,
        execute: Arc::new({
            let joined = joined.clone();
            let release = release.clone();
            move |_env, _args, _api, _ctx| {
                let joined = joined.clone();
                let release = release.clone();
                Box::pin(async move {
                    joined.notify_one();
                    release.notified().await;
                    Ok(phoenix_durable_core::ToolResult {
                        output: "slow finished".into(),
                        ..phoenix_durable_core::ToolResult::default()
                    })
                })
            }
        }),
    };
    let ext = ExtensionSpec {
        name: "test.slow".into(),
        tools: vec![Arc::new(slow_tool)],
        sections: Vec::new(),
        hooks: Default::default(),
        tasks: Vec::new(),
    };
    let harness = open(Arc::new(MemoryStorage::new()), options(model, Some(ext))).await;
    let root = harness.root(&ctx(), RootOptions::default()).await.expect("root");
    let first = root
        .submit(
            SubmitInput {
                content: "start slow work".into(),
                attachments: Vec::new(),
                request_id: Some("s-1".into()),
                when_busy: None,
            },
            &ctx(),
        )
        .await
        .expect("submit first");

    // Wait until the slow tool is executing, then steer a second input in.
    joined.notified().await;
    let second = root
        .submit(
            SubmitInput {
                content: "steered question".into(),
                attachments: Vec::new(),
                request_id: Some("s-2".into()),
                when_busy: Some(phoenix_durable_core::WhenBusy::Steer),
            },
            &ctx(),
        )
        .await
        .expect("steer submit");
    release.notify_waiters();

    let settled_second = second.wait(&ctx()).await.expect("steered settles");
    match &settled_second.status {
        SubmissionStatus::Done { .. } => {}
        other => panic!("steered submission should settle done, got {other:?}"),
    }
    let settled_first = first.wait(&ctx()).await.expect("first settles");
    assert!(matches!(settled_first.status, SubmissionStatus::Done { .. }));

    // The steered user entry joined the same run (before the final answer).
    let entries = harness.entries_since_reset(root.id());
    let user_contents: Vec<String> = entries
        .iter()
        .filter(|e| e.kind == Entry::USER)
        .map(|e| match &e.data {
            phoenix_durable_core::entry::EntryData::User { content, .. } => content.clone(),
            _ => String::new(),
        })
        .collect();
    assert!(
        user_contents.contains(&"steered question".to_string()),
        "steered input joined the transcript: {user_contents:?}"
    );
}

#[tokio::test]
async fn crash_recovery_unsafe_tool_reports_interrupted() {
    // Process "A": seed a running tool task with an executed intent, then die.
    let storage: Arc<dyn StorageBackend> = Arc::new(MemoryStorage::new());
    {
        let harness = open(storage.clone(), options(scripted(vec![step("unused")]), None)).await;
        let root = harness.root(&ctx(), RootOptions::default()).await.expect("root");
        let tool_version = harness
            .registry()
            .task_spec("px.tool")
            .map(|s| s.version)
            .unwrap_or(1);
        let now = harness.clock().now();
        harness
            .spawn_task_record(
                "px.tool",
                phoenix_durable_core::Ownership::conversation(root.id().to_string()),
                Some(root.id().to_string()),
                json!({
                    "name": "echo",
                    "arguments": { "text": "interrupted work" },
                    "key": "call_1",
                    "by_model": true,
                    "executed": true,
                }),
                phoenix_durable_core::TaskOptions::default(),
                &ctx(),
            )
            .await
            .expect("seed tool task");
        let _ = tool_version;
        let _ = now;
        // "Kill": no close, just drop our handle and move on.
    }
    // The seeded task is Pending (spawn_task_record commits Pending), so to
    // simulate a true cut-off we flip it to Running on disk before "dying".
    {
        let reopen = Harness::open(storage.clone(), options(scripted(vec![step("unused")]), None))
            .await
            .expect("reopen");
        // Mark every seeded task Running (as a crashed process would leave it),
        // then really close so the next open performs recovery.
        for task in reopen.tasks() {
            if task.kind == "px.tool" && task.status != TaskStatus::Terminal {
                let mut running = task.clone();
                running.status = TaskStatus::Running;
                let _ = reopen
                    .commit(
                        Box::new(move |tx| {
                            tx.upsert_task(running.clone());
                            Ok(())
                        }),
                        &ctx(),
                    )
                    .await;
            }
        }
        reopen.close(&ctx()).await.expect("close");
    }

    // Process "B": reopen — recovery re-pends the cut-off task and the replay
    // decision marks the unsafe tool's result as interrupted.
    let harness = open(storage.clone(), options(scripted(vec![step("unused")]), None)).await;
    harness.resume();
    for _ in 0..2000 {
        let all_terminal = harness
            .tasks()
            .iter()
            .all(|t| t.status == TaskStatus::Terminal);
        if all_terminal {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let tool_results: Vec<_> = harness
        .tasks()
        .iter()
        .filter(|t| t.kind == "px.tool")
        .filter_map(|t| t.outcome.clone())
        .collect();
    assert!(!tool_results.is_empty(), "the cut-off tool task resumed");
    let interrupted = tool_results.iter().any(|outcome| {
        matches!(outcome, phoenix_durable_core::task::TaskOutcome::Completed { value }
            if value.get("interrupted").and_then(|b| b.as_bool()) == Some(true))
    });
    assert!(
        interrupted,
        "an unsafe tool with an executed intent must report interrupted, got {tool_results:?}"
    );
}

#[tokio::test]
async fn crash_recovery_safe_tool_reexecutes() {
    // A replay-safe tool that counts invocations in shared state.
    static CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let counter_tool = DurableTool {
        name: "counted".to_string(),
        description: "Counts calls.".into(),
        parameters: json!({ "type": "object", "properties": {} }),
        replay: ReplayPolicy::Safe,
        callers: Callers::BOTH,
        deferred: false,
        structured_output_schema: None,
        execute: Arc::new(|_env, _args, _api, _ctx| {
            Box::pin(async move {
                CALLS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                Ok(phoenix_durable_core::ToolResult {
                    output: "counted".into(),
                    ..phoenix_durable_core::ToolResult::default()
                })
            })
        }),
    };
    let ext = ExtensionSpec {
        name: "test.counted".into(),
        tools: vec![Arc::new(counter_tool)],
        sections: Vec::new(),
        hooks: Default::default(),
        tasks: Vec::new(),
    };

    let storage: Arc<dyn StorageBackend> = Arc::new(MemoryStorage::new());
    {
        let harness = open(storage.clone(), options(scripted(vec![step("unused")]), Some(ext.clone()))).await;
        let root = harness.root(&ctx(), RootOptions::default()).await.expect("root");
        harness
            .spawn_task_record(
                "px.tool",
                phoenix_durable_core::Ownership::conversation(root.id().to_string()),
                Some(root.id().to_string()),
                json!({
                    "name": "counted",
                    "arguments": {},
                    "key": "call_1",
                    "by_model": true,
                    "executed": true,
                }),
                phoenix_durable_core::TaskOptions::default(),
                &ctx(),
            )
            .await
            .expect("seed");
        for task in harness.tasks() {
            if task.kind == "px.tool" && task.status != TaskStatus::Terminal {
                let mut running = task.clone();
                running.status = TaskStatus::Running;
                let _ = harness
                    .commit(
                        Box::new(move |tx| {
                            tx.upsert_task(running.clone());
                            Ok(())
                        }),
                        &ctx(),
                    )
                    .await;
            }
        }
        harness.close(&ctx()).await.expect("close");
    }

    let harness = open(storage.clone(), options(scripted(vec![step("unused")]), Some(ext))).await;
    harness.resume();
    for _ in 0..2000 {
        if harness.tasks().iter().all(|t| t.status == TaskStatus::Terminal) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let calls = CALLS.load(std::sync::atomic::Ordering::SeqCst);
    assert_eq!(calls, 1, "a safe tool re-executes exactly once on recovery");
    let completed = harness
        .tasks()
        .iter()
        .filter(|t| t.kind == "px.tool")
        .any(|t| {
            matches!(
                &t.outcome,
                Some(phoenix_durable_core::task::TaskOutcome::Completed { value })
                    if value.get("interrupted").and_then(|b| b.as_bool()) != Some(true)
            )
        });
    assert!(completed, "the safe tool completed after re-execution");
}

#[tokio::test]
async fn compaction_task_summarizes_transcript() {
    let model = scripted(vec![step("compact summary")]);
    let harness = open(Arc::new(MemoryStorage::new()), options(model, None)).await;
    let root = harness.root(&ctx(), RootOptions::default()).await.expect("root");
    root.write_entry(
        Entry::USER,
        phoenix_durable_core::entry::EntryData::User {
            content: "fact one".into(),
            attachments: Vec::new(),
            request_id: None,
        },
        &ctx(),
    )
    .await
    .expect("write");
    root.write_entry(
        Entry::USER,
        phoenix_durable_core::entry::EntryData::User {
            content: "fact two".into(),
            attachments: Vec::new(),
            request_id: None,
        },
        &ctx(),
    )
    .await
    .expect("write");
    let task_id = root.compact(None, &ctx()).await.expect("compact");
    for _ in 0..2000 {
        if let Some(task) = harness.task(&task_id) {
            if task.status == TaskStatus::Terminal {
                break;
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let entries = harness.entries_since_reset(root.id());
    assert!(
        entries.iter().any(|e| e.kind == Entry::COMPACTION),
        "a compaction entry was committed"
    );
    let _ = VecDeque::<String>::new(); // silence unused import in some builds
}
