//! The process-owned registry of extensions, tools, task definitions, prompt
//! sections, and hooks. Nothing here is ever stored — conversations store
//! extension *names*, and the host reinstalls definitions at startup.

use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use async_trait::async_trait;
use futures_util::future::BoxFuture;
use serde_json::Value;

use crate::commit::Tx;
use crate::doc::AgentConfig;
use crate::env::ExecutionEnv;
use crate::error::HarnessError;
use crate::taskdef::{TaskCtx, TaskSpec};
use crate::CommitError;
use crate::Ctx;

// ---------------------------------------------------------------------------
// Tools
// ---------------------------------------------------------------------------

/// The author's contract for crash recovery. Declaring [`ReplayPolicy::Safe`]
/// means repeating the call after a crash has no external side effect — the
/// author must justify it. Default is unsafe: the model gets an `interrupted`
/// error result instead of a rerun.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplayPolicy {
    Safe,
    Unsafe,
}

/// Who may call a tool: the model, scripts/nested tool calls, or both.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Callers {
    pub model: bool,
    pub tools: bool,
}

impl Callers {
    pub const MODEL: Self = Self {
        model: true,
        tools: false,
    };
    pub const TOOLS: Self = Self {
        model: false,
        tools: true,
    };
    pub const BOTH: Self = Self {
        model: true,
        tools: true,
    };

    pub fn allows(&self, by_model: bool) -> bool {
        if by_model {
            self.model
        } else {
            self.tools
        }
    }
}

impl Default for Callers {
    fn default() -> Self {
        Self::BOTH
    }
}

/// The runtime services a tool's execute function and task phases can use.
/// Implemented by the harness; keeps this module free of a dependency cycle.
#[async_trait]
pub trait DurableRuntime: Send + Sync {
    /// Commit a batch built from the closure; returns the assigned sequence.
    async fn commit_fn(
        &self,
        build: CommitBuild,
        ctx: &Ctx,
    ) -> Result<crate::commit::Seq, HarnessError>;

    /// Run a nested tool call as its own durable task owned by the caller's
    /// task. Replay-safe callers reattach an interrupted call by `key`.
    async fn execute_nested_tool(
        &self,
        name: &str,
        arguments: Value,
        key: Option<String>,
        ctx: &Ctx,
    ) -> Result<Value, HarnessError>;

    /// Stream a progress chunk (deferred commit at the progress interval).
    async fn emit_progress(&self, chunk: Value, ctx: &Ctx);

    /// Emit a coding-agent-style stream event for the bound conversation.
    fn emit_stream_event(&self, kind: crate::watch::StreamEventKind, payload: Value);

    /// UI-only detail channel (never shown to the model).
    async fn emit_details(&self, details: Value, ctx: &Ctx);

    fn task_id(&self) -> String;
    fn conversation_id(&self) -> String;

    /// The process registry (for tools like `tool_search` that need to
    /// enumerate/defer other tools).
    fn registry(&self) -> Option<Arc<Registry>>;

    /// Committed partial output from an interrupted prior attempt, if any.
    fn retained_output(&self) -> Option<Value>;

    // -- reads (conversation-scoped where applicable) --

    fn doc(&self, kind: &str) -> Option<Value>;
    fn entries_since_reset(&self) -> Vec<crate::entry::Entry>;
    fn current_task(&self) -> Option<crate::task::TaskRecord>;
    fn lookup_task(&self, task_id: &str) -> Option<crate::task::TaskRecord>;
    fn lookup_submission(&self, submission_id: &str) -> Option<crate::task::Submission>;
    fn lookup_memo(&self, task_id: &str, key: &str) -> Option<Value>;

    // -- mutations --

    async fn spawn_task(
        &self,
        kind: &str,
        checkpoint: Value,
        owner: crate::task::Ownership,
        conversation_id: Option<String>,
        options: crate::task::TaskOptions,
        ctx: &Ctx,
    ) -> Result<String, HarnessError>;

    /// Remove queued inbox items of `mode` from the conversation inbox, commit
    /// their `px.user` entries, and return the submissions (still pending).
    async fn drain_inbox(
        &self,
        mode: &str,
        ctx: &Ctx,
    ) -> Result<Vec<crate::task::Submission>, HarnessError>;

    async fn set_submission_status(
        &self,
        submission_id: &str,
        status: crate::task::SubmissionStatus,
        ctx: &Ctx,
    ) -> Result<(), HarnessError>;
}

pub type CommitBuild = Box<dyn FnOnce(&mut Tx) -> Result<(), CommitError> + Send>;

/// Environment handed to a tool execute function.
#[derive(Clone)]
pub struct ToolEnv {
    /// The conversation's execution environment, if the host configured one.
    /// Tools that need the host machine must fail with a clear error when None.
    pub env: Option<Arc<dyn ExecutionEnv>>,
    pub conversation_id: String,
    pub cwd: Option<String>,
}

/// A durable tool definition.
#[derive(Clone)]
pub struct DurableTool {
    pub name: String,
    pub description: String,
    /// JSON Schema (draft 2020-12 subset) validated before `execute`.
    pub parameters: Value,
    pub replay: ReplayPolicy,
    pub callers: Callers,
    /// Not advertised in the prompt; loaded via `tool_search`.
    pub deferred: bool,
    pub structured_output_schema: Option<Value>,
    #[allow(clippy::type_complexity)]
    pub execute: ToolFn,
}

pub type ToolFn = Arc<
    dyn Fn(ToolEnv, Value, ToolApi, Ctx) -> BoxFuture<'static, Result<ToolResult, ToolFailure>>
        + Send
        + Sync,
>;

/// What a tool returns. `output` goes to the model; `structured` goes to
/// programs (schema-validated); `details` goes to the UI only.
#[derive(Debug, Clone, Default)]
pub struct ToolResult {
    pub output: String,
    pub structured: Option<Value>,
    pub details: Option<Value>,
    pub control: ToolControl,
}

#[derive(Debug, Clone, Default)]
pub struct ToolControl {
    /// When every call in a round returns terminate, the run ends.
    pub terminate: bool,
    /// Writes a reset but lets the run continue — tool-initiated handoff.
    pub handoff: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ToolFailure {
    pub kind: ToolFailureKind,
    pub message: String,
    /// Committed partial output preserved across the interruption.
    pub partial_output: Option<Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolFailureKind {
    InvalidArgs,
    Interrupted,
    Error,
}

/// Handle given to a tool's execute function.
#[derive(Clone)]
pub struct ToolApi {
    runtime: Arc<dyn DurableRuntime>,
}

impl ToolApi {
    pub fn new(runtime: Arc<dyn DurableRuntime>) -> Self {
        Self { runtime }
    }

    pub async fn output(&self, chunk: impl Into<Value>, ctx: &Ctx) {
        self.runtime.emit_progress(chunk.into(), ctx).await;
    }

    pub async fn execute_tool(
        &self,
        name: &str,
        arguments: Value,
        key: Option<String>,
        ctx: &Ctx,
    ) -> Result<Value, HarnessError> {
        self.runtime
            .execute_nested_tool(name, arguments, key, ctx)
            .await
    }

    pub async fn commit(
        &self,
        build: CommitBuild,
        ctx: &Ctx,
    ) -> Result<crate::commit::Seq, HarnessError> {
        self.runtime.commit_fn(build, ctx).await
    }

    pub async fn details(&self, details: impl Into<Value>, ctx: &Ctx) {
        self.runtime.emit_details(details.into(), ctx).await;
    }

    pub fn task_id(&self) -> String {
        self.runtime.task_id()
    }

    pub fn conversation_id(&self) -> String {
        self.runtime.conversation_id()
    }

    pub fn registry(&self) -> Option<Arc<Registry>> {
        self.runtime.registry()
    }

    pub fn doc(&self, kind: &str) -> Option<Value> {
        self.runtime.doc(kind)
    }

    pub fn retained_output(&self) -> Option<Value> {
        self.runtime.retained_output()
    }
}

// ---------------------------------------------------------------------------
// Prompt sections
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub struct PromptSection {
    pub name: String,
    /// Lower renders earlier.
    pub position: i32,
    #[allow(clippy::type_complexity)]
    pub render: Arc<dyn Fn(SectionCtx) -> BoxFuture<'static, Result<String, String>> + Send + Sync>,
}

#[derive(Clone)]
pub struct SectionCtx {
    pub agent: AgentConfig,
    pub conversation_id: String,
    pub tools: Vec<Arc<DurableTool>>,
    pub now: i64,
}

// ---------------------------------------------------------------------------
// Hooks — human/programmatic control points
// ---------------------------------------------------------------------------

#[derive(Clone, Default)]
pub struct Hooks {
    /// Block (Err) or rewrite (Some) tool arguments before execution.
    pub before_tool: Option<BeforeToolHook>,
    /// Replace a tool result after execution.
    pub after_tool: Option<AfterToolHook>,
    /// Replace the outgoing model messages before a request.
    pub before_request: Option<ValueHook>,
    /// Observe/adjust state after a tool round completes.
    pub after_tools: Option<ValueHook>,
    /// Decline compaction or supply a custom summary.
    pub before_compact: Option<ValueHook>,
}

pub type BeforeToolHook = Arc<
    dyn Fn(TaskCtx, String, Value) -> BoxFuture<'static, Result<Option<Value>, String>>
        + Send
        + Sync,
>;
pub type AfterToolHook = Arc<
    dyn Fn(TaskCtx, String, ToolResult) -> BoxFuture<'static, Result<Option<ToolResult>, String>>
        + Send
        + Sync,
>;
pub type ValueHook =
    Arc<dyn Fn(TaskCtx, Value) -> BoxFuture<'static, Result<Value, String>> + Send + Sync>;

// ---------------------------------------------------------------------------
// Extensions and the registry
// ---------------------------------------------------------------------------

/// A named bundle of tools, prompt sections, hooks, and task definitions.
#[derive(Clone, Default)]
pub struct ExtensionSpec {
    pub name: String,
    pub tools: Vec<Arc<DurableTool>>,
    pub sections: Vec<PromptSection>,
    pub hooks: Hooks,
    pub tasks: Vec<Arc<TaskSpec>>,
}

/// Process-owned set of installed extensions. Installing under an existing
/// name replaces the definition in place — running calls keep the old `Arc`,
/// later lookups see the new one (hot replace, not a migration system).
#[derive(Default)]
pub struct Registry {
    inner: RwLock<HashMap<String, Arc<ExtensionSpec>>>,
}

impl Registry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn install(&self, ext: ExtensionSpec) {
        self.inner
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(ext.name.clone(), Arc::new(ext));
    }

    pub fn uninstall(&self, name: &str) {
        self.inner
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .remove(name);
    }

    pub fn get(&self, name: &str) -> Option<Arc<ExtensionSpec>> {
        self.inner
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(name)
            .cloned()
    }

    pub fn names(&self) -> Vec<String> {
        self.inner
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .keys()
            .cloned()
            .collect()
    }

    /// Find a task definition by kind across all installed extensions.
    pub fn task_spec(&self, kind: &str) -> Option<Arc<TaskSpec>> {
        self.inner
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .flat_map(|ext| ext.tasks.iter().cloned())
            .find(|spec| spec.name == kind)
    }

    /// Resolve a tool by name. Later-installed extensions win on collisions.
    pub fn tool(&self, name: &str) -> Option<(Arc<DurableTool>, String)> {
        let map = self.inner.read().unwrap_or_else(|e| e.into_inner());
        let mut found = None;
        for (ext_name, ext) in map.iter() {
            if let Some(tool) = ext.tools.iter().find(|t| t.name == name) {
                found = Some((tool.clone(), ext_name.clone()));
            }
        }
        found
    }

    /// All tools, optionally filtered to what the model should see
    /// (non-deferred, minus removals, plus loaded deferred tools).
    pub fn model_tools(&self, agent: &AgentConfig) -> Vec<Arc<DurableTool>> {
        let map = self.inner.read().unwrap_or_else(|e| e.into_inner());
        let mut tools: Vec<Arc<DurableTool>> = Vec::new();
        for ext in map.values() {
            for tool in &ext.tools {
                if tool.deferred && !agent.tools_loaded.contains(&tool.name) {
                    continue;
                }
                if agent.tools_remove.contains(&tool.name) {
                    continue;
                }
                if !tool.callers.allows(true) {
                    continue;
                }
                tools.retain(|t| t.name != tool.name);
                tools.push(tool.clone());
            }
        }
        tools
    }

    /// Sections from the selected extensions, ordered by position.
    pub fn sections(&self, selected: &[String]) -> Vec<PromptSection> {
        let map = self.inner.read().unwrap_or_else(|e| e.into_inner());
        let mut sections: Vec<PromptSection> = Vec::new();
        for name in selected {
            if let Some(ext) = map.get(name) {
                for section in &ext.sections {
                    sections.retain(|s: &PromptSection| s.name != section.name);
                    sections.push(section.clone());
                }
            }
        }
        sections.sort_by_key(|s| s.position);
        sections
    }

    /// Merged hooks from the selected extensions (later extensions win per hook).
    pub fn hooks(&self, selected: &[String]) -> Hooks {
        let map = self.inner.read().unwrap_or_else(|e| e.into_inner());
        let mut hooks = Hooks::default();
        for name in selected {
            if let Some(ext) = map.get(name) {
                if ext.hooks.before_tool.is_some() {
                    hooks.before_tool = ext.hooks.before_tool.clone();
                }
                if ext.hooks.after_tool.is_some() {
                    hooks.after_tool = ext.hooks.after_tool.clone();
                }
                if ext.hooks.before_request.is_some() {
                    hooks.before_request = ext.hooks.before_request.clone();
                }
                if ext.hooks.after_tools.is_some() {
                    hooks.after_tools = ext.hooks.after_tools.clone();
                }
                if ext.hooks.before_compact.is_some() {
                    hooks.before_compact = ext.hooks.before_compact.clone();
                }
            }
        }
        hooks
    }
}

// ---------------------------------------------------------------------------
// Typed service map (the host's extension point for model clients, executors…)
// ---------------------------------------------------------------------------

#[derive(Clone, Default)]
pub struct ServiceMap {
    inner: Arc<RwLock<HashMap<TypeId, Arc<dyn Any + Send + Sync>>>>,
}

impl ServiceMap {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn put<T: Any + Send + Sync>(&self, value: Arc<T>) {
        self.inner
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(TypeId::of::<T>(), value);
    }

    pub fn get<T: Any + Send + Sync>(&self) -> Option<Arc<T>> {
        self.inner
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(&TypeId::of::<T>())
            .and_then(|any| any.clone().downcast::<T>().ok())
    }
}
