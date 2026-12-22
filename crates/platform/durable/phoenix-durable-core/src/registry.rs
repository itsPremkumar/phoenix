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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplayPolicy {
    Safe,
    Unsafe,
}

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

    #[must_use]
    pub fn allows(self, by_model: bool) -> bool {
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

#[async_trait]
pub trait DurableRuntime: Send + Sync {
    async fn commit_fn(
        &self,
        build: CommitBuild,
        ctx: &Ctx,
    ) -> Result<crate::commit::Seq, HarnessError>;

    async fn execute_nested_tool(
        &self,
        name: &str,
        arguments: Value,
        key: Option<String>,
        ctx: &Ctx,
    ) -> Result<Value, HarnessError>;

    async fn emit_progress(&self, chunk: Value, ctx: &Ctx);

    fn emit_stream_event(&self, kind: crate::watch::StreamEventKind, payload: Value);

    async fn emit_details(&self, details: Value, ctx: &Ctx);

    fn task_id(&self) -> String;
    fn conversation_id(&self) -> String;

    fn registry(&self) -> Option<Arc<Registry>>;

    fn retained_output(&self) -> Option<Value>;

    fn doc(&self, kind: &str) -> Option<Value>;
    fn entries_since_reset(&self) -> Vec<crate::entry::Entry>;
    fn current_task(&self) -> Option<crate::task::TaskRecord>;
    fn lookup_task(&self, task_id: &str) -> Option<crate::task::TaskRecord>;
    fn lookup_submission(&self, submission_id: &str) -> Option<crate::task::Submission>;
    fn lookup_memo(&self, task_id: &str, key: &str) -> Option<Value>;

    async fn spawn_task(
        &self,
        kind: &str,
        checkpoint: Value,
        owner: crate::task::Ownership,
        conversation_id: Option<String>,
        options: crate::task::TaskOptions,
        ctx: &Ctx,
    ) -> Result<String, HarnessError>;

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

#[derive(Clone)]
pub struct ToolEnv {
    pub env: Option<Arc<dyn ExecutionEnv>>,
    pub conversation_id: String,
    pub cwd: Option<String>,
}

impl std::fmt::Debug for ToolEnv {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ToolEnv")
            .field("conversation_id", &self.conversation_id)
            .field("cwd", &self.cwd)
            .finish_non_exhaustive()
    }
}

#[derive(Clone)]
pub struct DurableTool {
    pub name: String,
    pub description: String,
    pub parameters: Value,
    pub replay: ReplayPolicy,
    pub callers: Callers,
    pub deferred: bool,
    pub structured_output_schema: Option<Value>,
    pub execute: ToolFn,
}

pub type ToolFn = Arc<
    dyn Fn(ToolEnv, Value, ToolApi, Ctx) -> BoxFuture<'static, Result<ToolResult, ToolFailure>>
        + Send
        + Sync,
>;

impl std::fmt::Debug for DurableTool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DurableTool")
            .field("name", &self.name)
            .field("description", &self.description)
            .field("parameters", &self.parameters)
            .field("replay", &self.replay)
            .field("callers", &self.callers)
            .field("deferred", &self.deferred)
            .field("structured_output_schema", &self.structured_output_schema)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Default)]
pub struct ToolResult {
    pub output: String,
    pub structured: Option<Value>,
    pub details: Option<Value>,
    pub control: ToolControl,
}

#[derive(Debug, Clone, Default)]
pub struct ToolControl {
    pub terminate: bool,
    pub handoff: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ToolFailure {
    pub kind: ToolFailureKind,
    pub message: String,
    pub partial_output: Option<Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolFailureKind {
    InvalidArgs,
    Interrupted,
    Error,
}

#[derive(Clone)]
pub struct ToolApi {
    runtime: Arc<dyn DurableRuntime>,
}

impl std::fmt::Debug for ToolApi {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ToolApi").finish_non_exhaustive()
    }
}

impl ToolApi {
    pub fn new(runtime: Arc<dyn DurableRuntime>) -> Self {
        Self { runtime }
    }

    pub async fn output(&self, chunk: impl Into<Value>, ctx: &Ctx) {
        self.runtime.emit_progress(chunk.into(), ctx).await;
    }

    /// Executes a nested tool call through the durable runtime.
    ///
    /// # Errors
    ///
    /// Returns [`HarnessError`] when the nested task cannot be spawned,
    /// awaited or committed.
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

    /// Commits a transaction built by `build`.
    ///
    /// # Errors
    ///
    /// Returns [`HarnessError`] when the batch cannot be built or written.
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

    #[must_use]
    pub fn task_id(&self) -> String {
        self.runtime.task_id()
    }

    #[must_use]
    pub fn conversation_id(&self) -> String {
        self.runtime.conversation_id()
    }

    #[must_use]
    pub fn registry(&self) -> Option<Arc<Registry>> {
        self.runtime.registry()
    }

    #[must_use]
    pub fn doc(&self, kind: &str) -> Option<Value> {
        self.runtime.doc(kind)
    }

    #[must_use]
    pub fn retained_output(&self) -> Option<Value> {
        self.runtime.retained_output()
    }
}

#[derive(Clone)]
pub struct PromptSection {
    pub name: String,
    pub position: i32,
    pub render: Arc<dyn Fn(SectionCtx) -> BoxFuture<'static, Result<String, String>> + Send + Sync>,
}

impl std::fmt::Debug for PromptSection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PromptSection")
            .field("name", &self.name)
            .field("position", &self.position)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug)]
pub struct SectionCtx {
    pub agent: AgentConfig,
    pub conversation_id: String,
    pub tools: Vec<Arc<DurableTool>>,
    pub now: i64,
}

#[derive(Clone, Default)]
pub struct Hooks {
    pub before_tool: Option<BeforeToolHook>,
    pub after_tool: Option<AfterToolHook>,
    pub before_request: Option<ValueHook>,
    pub after_tools: Option<ValueHook>,
    pub before_compact: Option<ValueHook>,
}

impl std::fmt::Debug for Hooks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Hooks")
            .field("before_tool", &self.before_tool.is_some())
            .field("after_tool", &self.after_tool.is_some())
            .field("before_request", &self.before_request.is_some())
            .field("after_tools", &self.after_tools.is_some())
            .field("before_compact", &self.before_compact.is_some())
            .finish()
    }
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

#[derive(Clone, Default, Debug)]
pub struct ExtensionSpec {
    pub name: String,
    pub tools: Vec<Arc<DurableTool>>,
    pub sections: Vec<PromptSection>,
    pub hooks: Hooks,
    pub tasks: Vec<Arc<TaskSpec>>,
}

#[derive(Default, Debug)]
pub struct Registry {
    inner: RwLock<HashMap<String, Arc<ExtensionSpec>>>,
}

impl Registry {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn install(&self, ext: ExtensionSpec) {
        self.inner
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(ext.name.clone(), Arc::new(ext));
    }

    pub fn uninstall(&self, name: &str) {
        self.inner
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(name);
    }

    pub fn get(&self, name: &str) -> Option<Arc<ExtensionSpec>> {
        self.inner
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(name)
            .cloned()
    }

    pub fn names(&self) -> Vec<String> {
        self.inner
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .keys()
            .cloned()
            .collect()
    }

    pub fn task_spec(&self, kind: &str) -> Option<Arc<TaskSpec>> {
        self.inner
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .values()
            .flat_map(|ext| ext.tasks.iter().cloned())
            .find(|spec| spec.name == kind)
    }

    pub fn tool(&self, name: &str) -> Option<(Arc<DurableTool>, String)> {
        let map = self
            .inner
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut found = None;
        for (ext_name, ext) in map.iter() {
            if let Some(tool) = ext.tools.iter().find(|t| t.name == name) {
                found = Some((tool.clone(), ext_name.clone()));
            }
        }
        found
    }

    pub fn model_tools(&self, agent: &AgentConfig) -> Vec<Arc<DurableTool>> {
        let map = self
            .inner
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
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

    pub fn sections(&self, selected: &[String]) -> Vec<PromptSection> {
        let map = self
            .inner
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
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

    pub fn hooks(&self, selected: &[String]) -> Hooks {
        let map = self
            .inner
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut hooks = Hooks::default();
        for name in selected {
            if let Some(ext) = map.get(name) {
                if ext.hooks.before_tool.is_some() {
                    hooks.before_tool.clone_from(&ext.hooks.before_tool);
                }
                if ext.hooks.after_tool.is_some() {
                    hooks.after_tool.clone_from(&ext.hooks.after_tool);
                }
                if ext.hooks.before_request.is_some() {
                    hooks.before_request.clone_from(&ext.hooks.before_request);
                }
                if ext.hooks.after_tools.is_some() {
                    hooks.after_tools.clone_from(&ext.hooks.after_tools);
                }
                if ext.hooks.before_compact.is_some() {
                    hooks.before_compact.clone_from(&ext.hooks.before_compact);
                }
            }
        }
        hooks
    }
}

#[derive(Clone, Default)]
pub struct ServiceMap {
    inner: Arc<RwLock<HashMap<TypeId, Arc<dyn Any + Send + Sync>>>>,
}

impl std::fmt::Debug for ServiceMap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ServiceMap").finish_non_exhaustive()
    }
}

impl ServiceMap {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn put<T: Any + Send + Sync>(&self, value: Arc<T>) {
        self.inner
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(TypeId::of::<T>(), value);
    }

    #[must_use]
    pub fn get<T: Any + Send + Sync>(&self) -> Option<Arc<T>> {
        self.inner
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&TypeId::of::<T>())
            .and_then(|any| any.clone().downcast::<T>().ok())
    }
}
