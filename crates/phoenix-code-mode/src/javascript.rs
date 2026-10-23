//! The sandboxed JavaScript runtime that backs Code Mode.
//!
//! The runtime evaluates one script on a dedicated worker thread and gives it exactly two
//! host capabilities:
//!
//! * `tools.call(name, arguments)` — a promise that resolves with the tool's JSON result.
//! * `console.log(...)` — a bounded capture buffer that becomes part of the tool output.
//!
//! There is no filesystem, no shell, no network, no module loader and no timer. Everything
//! the script can reach, it reaches through `tools.call`, and every one of those calls is
//! dispatched by the host under the host's own policy, approval and timeout rules.
//!
//! The implementation is adapted from the Goose `code_execution` platform extension
//! (`crates/goose/src/agents/platform_extensions/javascript.rs`), which is Copyright 2026
//! Block, Inc. and licensed under the Apache License 2.0. The adaptation keeps the sandbox
//! shape — a fresh Boa context per script, a bounded instruction budget, a separate worker
//! thread and an explicit drain on cancellation — and replaces the host plumbing with
//! Phoenix's. See `THIRD_PARTY_NOTICES.md` and `licenses/Apache-2.0-Goose.txt`.

use std::cell::RefCell;
use std::collections::{HashSet, VecDeque};
use std::future::Future;
use std::io::{self, Write};
use std::pin::Pin;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use boa_engine::builtins::promise::PromiseState;
use boa_engine::job::{Job, JobExecutor};
use boa_engine::js_string;
use boa_engine::module::IdleModuleLoader;
use boa_engine::object::{builtins::JsPromise, ObjectInitializer};
use boa_engine::property::{Attribute, PropertyKey};
use boa_engine::{
    Context, JsArgs, JsError, JsNativeError, JsResult, JsValue, NativeFunction, Script, Source,
};
use futures_util::stream::FuturesUnordered;
use futures_util::{FutureExt, StreamExt};
use serde_json::Value;
use tokio_util::sync::CancellationToken;

/// The future a host tool dispatch returns.
pub type ToolFuture = Pin<Box<dyn Future<Output = Result<Value, String>> + Send>>;

/// The callback a script uses to reach a host tool.
///
/// The callback is the whole trust boundary: it receives the tool name and the arguments
/// the script chose, and it is the host's job to decide whether that call may run.
pub type ToolCallback = Arc<dyn Fn(String, Value) -> ToolFuture + Send + Sync>;

/// The number of instructions one script may execute.
///
/// The counter is context-wide, so it also bounds the synchronous promise continuations
/// that a per-loop limit would let run forever.
pub const INSTRUCTION_LIMIT: usize = 2_000_000;

/// The number of loop iterations one script may run.
pub const LOOP_ITERATION_LIMIT: u64 = 100_000;

/// The deepest call chain one script may build.
pub const RECURSION_LIMIT: usize = 128;

/// The largest JSON value that may cross the host boundary, in bytes.
pub const OUTPUT_LIMIT: usize = 1_000_000;

/// The deepest JSON value that may cross the host boundary.
pub const JSON_DEPTH_LIMIT: usize = 64;

/// The largest number of JSON items that may cross the host boundary.
pub const JSON_ITEM_LIMIT: usize = 10_000;

/// The promise budget one script evaluation may consume.
pub const PROMISE_BUDGET: u32 = 1_024;

/// How long a cancelled script may take to release its in-flight calls.
pub const DRAIN_TIMEOUT: Duration = Duration::from_millis(500);

/// How long a cancelled or timed-out script may take to release its worker.
pub const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(1);

/// The message shown when a script produces more output than the limit allows.
pub const OUTPUT_LIMIT_ERROR: &str =
    "Output limit exceeded; return or log only information needed for the next step";

/// The marker appended to an error that was cut short by the output limit.
const ERROR_TRUNCATED: &str = "\n[Error truncated: output limit exceeded]";

/// The path reported in JavaScript stack traces.
pub const SCRIPT_PATH: &str = "code_mode.js";

/// Cut an error down to the output limit, marking that it was cut.
pub fn limit_error(mut error: String) -> String {
    if error.len() > OUTPUT_LIMIT {
        let mut end = OUTPUT_LIMIT - ERROR_TRUNCATED.len();
        while !error.is_char_boundary(end) {
            end -= 1;
        }
        error.truncate(end);
        error.push_str(ERROR_TRUNCATED);
    }
    error
}

/// A bounded byte buffer. Writes past the limit fail instead of growing.
#[derive(Default)]
struct Output {
    bytes: Vec<u8>,
    limit: usize,
}

impl Output {
    fn new(limit: usize) -> Self {
        Self {
            bytes: Vec::new(),
            limit,
        }
    }
}

impl Write for Output {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > self.limit - self.bytes.len() {
            return Err(io::Error::other(OUTPUT_LIMIT_ERROR));
        }
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The host state a script reaches through its globals.
struct HostState {
    callback: ToolCallback,
    output: Output,
}

/// The microtask queue. Boa hands jobs to the executor; the worker drains them.
#[derive(Default)]
struct Jobs(RefCell<VecDeque<Job>>);

impl JobExecutor for Jobs {
    fn enqueue_job(self: Rc<Self>, job: Job, _: &mut Context) {
        self.0.borrow_mut().push_back(job);
    }

    fn run_jobs(self: Rc<Self>, _: &mut Context) -> JsResult<()> {
        Err(JsNativeError::error()
            .with_message("Jobs must run on the JavaScript worker")
            .into())
    }
}

/// Convert a JavaScript value into JSON.
///
/// Functions, symbols and cyclic objects have no JSON form, and a deep or wide value would
/// cost the host more context than it is worth, so each of those is an error rather than a
/// silent truncation.
fn json_value(value: &JsValue, context: &mut Context) -> JsResult<Option<Value>> {
    fn convert(
        value: &JsValue,
        context: &mut Context,
        seen: &mut HashSet<boa_engine::JsObject>,
        remaining: &mut usize,
        depth: usize,
    ) -> JsResult<Option<Value>> {
        if depth > JSON_DEPTH_LIMIT || *remaining == 0 {
            return Err(JsNativeError::range()
                .with_message("JSON value exceeds the depth or item limit")
                .into());
        }
        *remaining -= 1;
        if value.is_callable() {
            return Err(JsNativeError::typ()
                .with_message("Functions are not JSON values")
                .into());
        }
        let Some(object) = value.as_object() else {
            return value.to_json(context);
        };
        if !seen.insert(object.clone()) {
            return Err(JsNativeError::typ()
                .with_message("cyclic object value")
                .into());
        }
        let result = if object.is_array() {
            let length = object.get(js_string!("length"), context)?.to_u32(context)? as usize;
            if length > *remaining {
                return Err(JsNativeError::range()
                    .with_message("JSON array exceeds the item limit")
                    .into());
            }
            let mut array = Vec::with_capacity(length);
            for index in 0..length {
                let item = object.get(index as u32, context)?;
                array.push(
                    convert(&item, context, seen, remaining, depth + 1)?.unwrap_or(Value::Null),
                );
            }
            Value::Array(array)
        } else {
            let mut map = serde_json::Map::new();
            for key in object.own_property_keys(context)? {
                let name = match &key {
                    PropertyKey::String(name) => name.to_std_string_escaped(),
                    PropertyKey::Index(index) => index.get().to_string(),
                    PropertyKey::Symbol(_) => {
                        return Err(JsNativeError::typ()
                            .with_message("Symbols are not JSON values")
                            .into())
                    }
                };
                let item = object.get(key, context)?;
                if let Some(item) = convert(&item, context, seen, remaining, depth + 1)? {
                    map.insert(name, item);
                }
            }
            Value::Object(map)
        };
        seen.remove(&object);
        Ok(Some(result))
    }
    let mut remaining = JSON_ITEM_LIMIT;
    convert(value, context, &mut HashSet::new(), &mut remaining, 0)
}

/// `tools.call(name, arguments)` — the one way a script reaches a host tool.
async fn call_tool(
    _: &JsValue,
    args: &[JsValue],
    context: &RefCell<&mut Context>,
) -> JsResult<JsValue> {
    let (name, arguments, callback) = {
        let context = &mut context.borrow_mut();
        let name = args
            .get_or_undefined(0)
            .as_string()
            .ok_or_else(|| {
                JsNativeError::typ().with_message(
                    "tools.call requires an exact tool name string; use list_functions to discover names",
                )
            })?
            .to_std_string_escaped();
        let arguments = json_value(args.get_or_undefined(1), context)
            .map_err(|error| {
                JsNativeError::typ()
                    .with_message(format!("{name}: arguments must be JSON: {error}"))
            })?
            .ok_or_else(|| {
                JsNativeError::typ().with_message(format!(
                    "{name}: pass a JSON argument object, using {{}} for no arguments"
                ))
            })?;
        if !arguments.is_object() {
            return Err(JsNativeError::typ()
                .with_message(format!("{name}: arguments must be a JSON object"))
                .into());
        }
        let Some(state) = context.get_data::<HostState>() else {
            return Err(JsNativeError::error()
                .with_message("the Code Mode host state is missing")
                .into());
        };
        let callback = state.callback.clone();
        (name, arguments, callback)
    };
    let result = callback(name.clone(), arguments).await.map_err(|error| {
        JsNativeError::error().with_message(format!("Tool {name} failed: {error}"))
    })?;
    JsValue::from_json(&result, &mut context.borrow_mut())
}

/// `console.log(...)` and friends — captured, bounded, and returned to the model.
fn console(_: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let line = args
        .iter()
        .map(|value| {
            if let Some(string) = value.as_string() {
                Ok(string.to_std_string_escaped())
            } else {
                json_value(value, context).map(|value| {
                    value.map_or_else(|| "undefined".into(), |value| value.to_string())
                })
            }
        })
        .collect::<JsResult<Vec<_>>>()?
        .join(" ");
    let Some(mut state) = context.remove_data::<HostState>() else {
        return Err(JsNativeError::error()
            .with_message("the Code Mode host state is missing")
            .into());
    };
    let result = state
        .output
        .write_all(line.as_bytes())
        .and_then(|()| state.output.write_all(b"\n"));
    context.insert_data(*state);
    result.map_err(|_| JsNativeError::range().with_message(OUTPUT_LIMIT_ERROR))?;
    Ok(JsValue::undefined())
}

/// Run one script to completion on the worker thread.
async fn evaluate(
    code: &str,
    callback: ToolCallback,
    dispatch: CancellationToken,
    output_limit: usize,
) -> Result<String, String> {
    let jobs = Rc::new(Jobs::default());
    let mut context = Context::builder()
        .job_executor(jobs.clone())
        .module_loader(Rc::new(IdleModuleLoader))
        .can_block(false)
        .instructions_remaining(INSTRUCTION_LIMIT)
        .build()
        .map_err(|error| error.to_string())?;
    context
        .runtime_limits_mut()
        .set_loop_iteration_limit(LOOP_ITERATION_LIMIT);
    context
        .runtime_limits_mut()
        .set_recursion_limit(RECURSION_LIMIT);
    context.insert_data(HostState {
        callback,
        output: Output::new(output_limit),
    });
    let tools = ObjectInitializer::new(&mut context)
        .function(
            NativeFunction::from_async_fn(call_tool),
            js_string!("call"),
            2,
        )
        .build();
    context
        .register_global_property(js_string!("tools"), tools, Attribute::READONLY)
        .map_err(|error| error.to_string())?;
    let mut console_object = ObjectInitializer::new(&mut context);
    for method in ["log", "info", "warn", "error", "debug"] {
        console_object.function(NativeFunction::from_fn_ptr(console), js_string!(method), 0);
    }
    let console_object = console_object.build();
    context
        .register_global_property(js_string!("console"), console_object, Attribute::READONLY)
        .map_err(|error| error.to_string())?;

    let source = format!("{code}\n;run();");
    let script = Script::parse(
        Source::from_bytes(&source).with_path(std::path::Path::new(SCRIPT_PATH)),
        None,
        &mut context,
    )
    .map_err(|error| {
        format!("JavaScript syntax error: {error}. Define async function run() {{ ... }}.")
    })?;
    let value = script
        .evaluate_async_with_budget(&mut context, PROMISE_BUDGET)
        .await
        .map_err(|error| error.to_string())?;
    let promise = value
        .as_object()
        .and_then(|object| JsPromise::from_object(object).ok())
        .ok_or("Define async function run() { ... } and await tool calls")?;
    let context = RefCell::new(&mut context);
    let mut pending = FuturesUnordered::new();
    let result = async {
        loop {
            let job = jobs.0.borrow_mut().pop_front();
            if let Some(job) = job {
                let outcome = match job {
                    Job::AsyncJob(job) => {
                        pending.push(job.call(&context));
                        Ok(JsValue::undefined())
                    }
                    Job::PromiseJob(job) => job.call(&mut context.borrow_mut()),
                    Job::GenericJob(job) => job.call(&mut context.borrow_mut()),
                    Job::FinalizationRegistryCleanupJob(_) => Ok(JsValue::undefined()),
                    _ => return Err("Timers are not available in code mode".into()),
                };
                outcome.map_err(|error| error.to_string())?;
            }
            if let Some(Some(outcome)) = pending.next().now_or_never() {
                outcome.map_err(|error| error.to_string())?;
            }
            {
                match promise.state() {
                    PromiseState::Pending => {
                        if jobs.0.borrow().is_empty() && pending.is_empty() {
                            std::future::pending::<()>().await;
                        }
                    }
                    PromiseState::Rejected(value) => {
                        return Err(JsError::from_opaque(value).to_string())
                    }
                    PromiseState::Fulfilled(value) => {
                        let context = &mut context.borrow_mut();
                        let result = json_value(&value, context).map_err(|error| {
                            format!(
                                "Unsupported JavaScript return value; return JSON or undefined: {error}"
                            )
                        })?;
                        let Some(mut state) = context.remove_data::<HostState>() else {
                            return Err("the Code Mode host state is missing".into());
                        };
                        let mut output = std::mem::take(&mut state.output);
                        context.insert_data(*state);
                        if let Some(result) = result {
                            output
                                .write_all(b"Result: ")
                                .map_err(|_| OUTPUT_LIMIT_ERROR)?;
                            serde_json::to_writer(&mut output, &result)
                                .map_err(|_| OUTPUT_LIMIT_ERROR)?;
                        }
                        return String::from_utf8(output.bytes).map_err(|error| error.to_string());
                    }
                }
            }
            if jobs.0.borrow().is_empty() && !pending.is_empty() {
                if let Some(outcome) = pending.next().await {
                    outcome.map_err(|error| error.to_string())?;
                }
            } else {
                tokio::task::yield_now().await;
            }
        }
    }
    .await;
    dispatch.cancel();
    let _ = tokio::time::timeout(DRAIN_TIMEOUT, async {
        while pending.next().await.is_some() {}
    })
    .await;
    result
}

/// Execute one Code Mode script.
///
/// The script runs on its own worker thread so that a script which never yields cannot
/// block the caller's runtime. The worker holds a slot for as long as it runs, so a
/// runaway script cannot exhaust the machine's threads.
pub async fn execute(
    code: String,
    callback: ToolCallback,
    timeout: Duration,
    cancellation: CancellationToken,
    dispatch: CancellationToken,
    output_limit: usize,
    slots: Arc<tokio::sync::Semaphore>,
) -> Result<String, String> {
    let cancel_on_drop = dispatch.clone().drop_guard();
    let deadline = tokio::time::Instant::now() + timeout;
    let permit = tokio::select! {
        biased;
        _ = cancellation.cancelled() => return Err("Execution cancelled".into()),
        _ = tokio::time::sleep_until(deadline) => {
            return Err(format!(
                "Execution timed out after {} seconds while waiting for a JavaScript worker",
                timeout.as_secs_f64()
            ));
        }
        permit = slots.clone().acquire_owned() => permit.map_err(|error| format!("JavaScript workers unavailable: {error}"))?,
    };
    let worker_cancellation = cancellation.child_token();
    let stop_worker = worker_cancellation.clone();
    let _stop_on_drop = stop_worker.clone().drop_guard();
    let worker_dispatch = dispatch.clone();
    let (sender, receiver) = tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name("phoenix-code-mode".into())
        .spawn(move || {
            // The worker keeps its slot even if the caller stops waiting for it.
            let _permit = permit;
            let result = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|error| error.to_string())
                .and_then(|runtime| {
                    runtime.block_on(async {
                        let execution = evaluate(
                            &code,
                            callback,
                            worker_dispatch.clone(),
                            output_limit,
                        );
                        tokio::pin!(execution);
                        let result = tokio::select! {
                            biased;
                            _ = worker_cancellation.cancelled() => Err("Execution cancelled".into()),
                            _ = tokio::time::sleep_until(deadline) => Err(format!("Execution timed out after {} seconds", timeout.as_secs_f64())),
                            result = &mut execution => {
                                worker_dispatch.cancel();
                                return result;
                            }
                        };
                        worker_dispatch.cancel();
                        // Let dispatched tools observe cancellation and clean up before
                        // their futures are dropped.
                        let _ = tokio::time::timeout(DRAIN_TIMEOUT, &mut execution).await;
                        result
                    })
                });
            let _ = sender.send(result);
        })
        .map_err(|error| format!("Could not start JavaScript worker: {error}"))?;
    tokio::pin!(receiver);
    let result = tokio::select! {
        biased;
        _ = cancellation.cancelled() => {
            dispatch.cancel();
            stop_worker.cancel();
            // Synchronous Boa work may not yield; do not wait indefinitely for it.
            let _ = tokio::time::timeout(SHUTDOWN_TIMEOUT, receiver).await;
            Err("Execution cancelled".into())
        }
        _ = tokio::time::sleep_until(deadline) => {
            dispatch.cancel();
            stop_worker.cancel();
            let _ = tokio::time::timeout(SHUTDOWN_TIMEOUT, receiver).await;
            Err(format!("Execution timed out after {} seconds", timeout.as_secs_f64()))
        }
        result = &mut receiver => result.map_err(|error| format!("JavaScript worker failed: {error}"))?,
    };
    drop(cancel_on_drop);
    result.map_err(limit_error)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    fn slots(count: usize) -> Arc<tokio::sync::Semaphore> {
        Arc::new(tokio::sync::Semaphore::new(count))
    }

    fn echo() -> ToolCallback {
        Arc::new(|name, args| {
            Box::pin(async move {
                match name.as_str() {
                    "echo" => Ok(args),
                    "fail" => Err("permission denied".into()),
                    _ => Err("Unknown tool; use list_functions and get_function_details".into()),
                }
            })
        })
    }

    async fn run(code: &str) -> Result<String, String> {
        execute(
            code.into(),
            echo(),
            // The budget is generous on purpose: these tests are about what a program
            // does, not about how fast it does it, and a loaded machine must not turn a
            // semantic assertion into a timing failure.
            Duration::from_secs(10),
            CancellationToken::new(),
            CancellationToken::new(),
            OUTPUT_LIMIT,
            slots(32),
        )
        .await
    }
    #[tokio::test]
    async fn sequential_parallel_and_caught_errors() -> Result<(), String> {
        let result = run(r#"async function run() {
            const a = await tools.call("echo", {value: 1});
            const both = await Promise.all([tools.call("echo", {value: a.value + 1}), tools.call("echo", {value: 3})]);
            try { await tools.call("fail", {}); } catch (e) { console.log(e.message); }
            console.info("done", both);
            return both;
        }"#).await?;
        assert!(
            result.contains("Tool fail failed: permission denied"),
            "{result}"
        );
        assert!(
            result.contains(r#"Result: [{"value":2},{"value":3}]"#),
            "{result}"
        );
        Ok(())
    }

    #[tokio::test]
    async fn calls_are_actually_parallel() -> Result<(), String> {
        let started = Arc::new(AtomicUsize::new(0));
        let callback: ToolCallback = Arc::new(move |_, _| {
            let started = started.clone();
            Box::pin(async move {
                started.fetch_add(1, Ordering::SeqCst);
                while started.load(Ordering::SeqCst) < 2 {
                    tokio::task::yield_now().await;
                }
                Ok(json!(true))
            })
        });
        let result = execute(
            "async function run() { return await Promise.all([tools.call('one', {}), tools.call('two', {})]); }".into(),
            callback,
            Duration::from_secs(2),
            CancellationToken::new(),
            CancellationToken::new(),
            OUTPUT_LIMIT,
            slots(4),
        )
        .await?;
        assert!(result.contains("[true,true]"), "{result}");
        Ok(())
    }

    #[tokio::test]
    async fn mistakes_are_actionable() {
        for (code, expected) in [
            ("async function run() { const = 1; }", "syntax error"),
            (
                "async function run() { throw new Error('failure'); }",
                "failure",
            ),
            ("async function run() { return 1n; }", "bigint"),
            (
                "async function run() { const x = {}; x.x = x; return x; }",
                "cyclic",
            ),
            (
                "async function run() { await tools.call('echo', 1); }",
                "JSON object",
            ),
            (
                "async function run() { await tools.call('missing', {}); }",
                "list_functions",
            ),
        ] {
            let error = run(code).await.unwrap_err();
            assert!(error.contains(expected), "{error}");
        }
    }

    #[tokio::test]
    async fn runaway_scripts_stop_and_next_context_is_fresh() -> Result<(), String> {
        for code in [
            "async function run() { while (true) {} }",
            "async function run() { function recurse() { recurse(); } recurse(); }",
            "async function run() { await new Promise(() => {}); }",
            "async function run() { await Promise.resolve(); while (true) {} }",
            "async function run() { await Promise.resolve().then(() => { while (true) {} }); }",
            "async function run() { while (true) { await Promise.resolve(); } }",
        ] {
            assert!(run(code).await.is_err(), "{code}");
            assert_eq!(
                run("async function run() { return 42; }").await?,
                "Result: 42"
            );
        }
        run("async function run() { globalThis.secret = 42; }").await?;
        assert_eq!(
            run("async function run() { return typeof secret; }").await?,
            "Result: \"undefined\""
        );
        Ok(())
    }

    #[tokio::test]
    async fn host_capabilities_are_absent() -> Result<(), String> {
        let output = run("async function run() { return [typeof fetch, typeof process, typeof Deno, typeof require, typeof setTimeout]; }")
            .await?;
        assert_eq!(
            output,
            "Result: [\"undefined\",\"undefined\",\"undefined\",\"undefined\",\"undefined\"]"
        );
        assert!(
            run("async function run() { return await import('file:///etc/passwd'); }")
                .await
                .is_err()
        );
        Ok(())
    }

    #[tokio::test]
    async fn output_limit_includes_serialized_results_and_console_output() {
        let error = execute(
            "async function run() { return 'xxxxxxxxxxxxxxxx'.repeat(62500); }".into(),
            echo(),
            Duration::from_secs(5),
            CancellationToken::new(),
            CancellationToken::new(),
            OUTPUT_LIMIT,
            slots(4),
        )
        .await
        .unwrap_err();
        assert!(error.contains(OUTPUT_LIMIT_ERROR), "{error}");

        let small = execute(
            "async function run() { return 'xxxxxxxxxxxxxxxx'.repeat(10); }".into(),
            echo(),
            Duration::from_secs(5),
            CancellationToken::new(),
            CancellationToken::new(),
            64,
            slots(4),
        )
        .await
        .unwrap_err();
        assert!(small.contains(OUTPUT_LIMIT_ERROR), "{small}");
    }

    #[tokio::test]
    async fn errors_include_source_locations_and_stacks() {
        let syntax = run("async function run() {\n const = 1;\n }")
            .await
            .unwrap_err();
        assert!(
            syntax.contains("line 2") && syntax.contains("col"),
            "{syntax}"
        );
        let runtime = run(
            "async function run() { function broken() { throw new Error('boom'); } broken(); }",
        )
        .await
        .unwrap_err();
        assert!(
            runtime.contains("broken") && runtime.contains(SCRIPT_PATH),
            "{runtime}"
        );
        assert!(run("async function run() { return () => 1; }")
            .await
            .unwrap_err()
            .contains("Functions are not JSON"));
    }

    #[tokio::test]
    async fn cancellation_releases_callbacks_and_other_sessions_run() -> Result<(), String> {
        let token = CancellationToken::new();
        let dispatch = token.child_token();
        let observed = Arc::new(AtomicBool::new(false));
        let callback: ToolCallback = Arc::new({
            let dispatch = dispatch.clone();
            let observed = observed.clone();
            move |_, _| {
                let dispatch = dispatch.clone();
                let observed = observed.clone();
                Box::pin(async move {
                    dispatch.cancelled().await;
                    observed.store(true, Ordering::SeqCst);
                    Ok(Value::Null)
                })
            }
        });
        let execution = execute(
            "async function run() { await tools.call('wait', {}); await new Promise(() => {}); }"
                .into(),
            callback,
            Duration::from_secs(20),
            token.clone(),
            dispatch,
            OUTPUT_LIMIT,
            slots(4),
        );
        let cancel = async {
            tokio::time::sleep(Duration::from_millis(30)).await;
            token.cancel();
        };
        let (result, _, normal) =
            tokio::join!(execution, cancel, run("async function run() { return 7; }"));
        assert_eq!(result.unwrap_err(), "Execution cancelled");
        assert!(observed.load(Ordering::SeqCst));
        assert_eq!(normal?, "Result: 7");
        Ok(())
    }

    #[tokio::test]
    async fn worker_capacity_bounds_concurrency_and_waiting_is_cancellable() -> Result<(), String> {
        let pool = slots(2);
        let active = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let started = Arc::new(tokio::sync::Notify::new());
        let release = CancellationToken::new();
        let callback: ToolCallback = Arc::new({
            let active = active.clone();
            let started = started.clone();
            let release = release.clone();
            move |_, _| {
                let active = active.clone();
                let started = started.clone();
                let release = release.clone();
                Box::pin(async move {
                    active.fetch_add(1, Ordering::SeqCst);
                    started.notify_one();
                    release.cancelled().await;
                    Ok(json!(true))
                })
            }
        });
        let spawn = || {
            tokio::spawn(execute(
                "async function run() { return await tools.call('wait', {}); }".into(),
                callback.clone(),
                Duration::from_secs(30),
                CancellationToken::new(),
                CancellationToken::new(),
                OUTPUT_LIMIT,
                pool.clone(),
            ))
        };
        let first = spawn();
        let second = spawn();
        tokio::time::timeout(Duration::from_secs(2), async {
            while active.load(Ordering::SeqCst) < 2 {
                started.notified().await;
            }
        })
        .await
        .map_err(|_| "the workers did not start in time".to_string())?;
        assert_eq!(pool.available_permits(), 0);
        let error = execute(
            "async function run() { return 42; }".into(),
            echo(),
            Duration::from_millis(50),
            CancellationToken::new(),
            CancellationToken::new(),
            OUTPUT_LIMIT,
            pool.clone(),
        )
        .await
        .unwrap_err();
        assert!(error.contains("waiting for a JavaScript worker"), "{error}");
        release.cancel();
        assert_eq!(
            first.await.map_err(|error| error.to_string())??,
            "Result: true"
        );
        assert_eq!(
            second.await.map_err(|error| error.to_string())??,
            "Result: true"
        );
        Ok(())
    }
}
