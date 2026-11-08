use std::{any::Any, future::Future, pin::Pin, sync::Arc};

use async_trait::async_trait;
use serde_json::Value;

use crate::{PluginContext, PluginManifest};

/// An explicit asynchronous disposer. The host owns invoking and awaiting it.
pub type Cleanup = Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'static>>;
/// Owned work submitted to the host, never an untracked detached task.
pub type PluginTask = Pin<Box<dyn Future<Output = ()> + Send + 'static>>;

#[async_trait]
pub trait PhoenixTool: Send + Sync {
    fn plugin_id(&self) -> &str;
    fn spec(&self) -> phoenix_core::ToolSpec;
    async fn execute(&self, arguments: &Value) -> phoenix_core::ToolOutput;

    async fn execute_with_context(
        &self,
        arguments: &Value,
        _context: &PhoenixToolContext,
    ) -> phoenix_core::ToolOutput {
        self.execute(arguments).await
    }
}

/// A process-local host capability handle. The SDK neither implements its
/// facilities nor exposes a wire constructor for them.
#[derive(Clone)]
pub struct PhoenixToolRuntimeHandle(Arc<dyn Any + Send + Sync>);

impl PhoenixToolRuntimeHandle {
    pub fn new<T: Any + Send + Sync>(runtime: Arc<T>) -> Self {
        Self(runtime)
    }

    pub fn downcast<T: Any + Send + Sync>(&self) -> Option<Arc<T>> {
        self.0.clone().downcast::<T>().ok()
    }
}

impl std::fmt::Debug for PhoenixToolRuntimeHandle {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("PhoenixToolRuntimeHandle(<host-owned>)")
    }
}

impl PartialEq for PhoenixToolRuntimeHandle {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for PhoenixToolRuntimeHandle {}

/// Invocation identity comes from the host, never model-controlled arguments.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PhoenixToolContext {
    pub owner_id: Option<String>,
    pub thread_id: Option<phoenix_core::ThreadId>,
    pub run_id: Option<phoenix_core::RunId>,
    pub call_id: Option<String>,
    /// Host-selected capability scope, never a model argument or wire field.
    pub scope_id: Option<String>,
    /// Host-approved roots for this invocation, not model-controlled paths.
    /// Filesystem providers must preserve their policy while binding to these roots.
    pub workspace_roots: Vec<std::path::PathBuf>,
    /// Typed execution facilities supplied by the host; never wire data.
    pub runtime: Option<PhoenixToolRuntimeHandle>,
}

#[async_trait]
pub trait PhoenixPlugin: Send + Sync {
    fn manifest(&self) -> PluginManifest;

    fn validate_settings(&self, _settings: &Value) -> Result<(), String> {
        Ok(())
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String>;

    async fn health_check(&self) -> Result<(), String> {
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        Ok(())
    }
}

/// Inspectable construction contract. Creation happens after graph/grant/settings preflight.
/// Initializers must own resources through the supplied context, not detached globals.
#[async_trait]
pub trait PluginFactory: Send + Sync {
    fn manifest(&self) -> PluginManifest;
    fn validate_settings(&self, _settings: &Value) -> Result<(), String> {
        Ok(())
    }
    async fn create(&self, context: &PluginContext) -> Result<Arc<dyn PhoenixPlugin>, String>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_handles_are_typed_and_clone_without_exposing_their_payload() {
        let runtime = Arc::new(String::from("private runtime payload"));
        let handle = PhoenixToolRuntimeHandle::new(runtime.clone());
        assert!(Arc::ptr_eq(&handle.downcast::<String>().unwrap(), &runtime));
        assert!(handle.downcast::<u64>().is_none());
        assert_eq!(handle, handle.clone());
        assert!(!format!("{handle:?}").contains("private runtime payload"));
    }

    #[test]
    fn a_default_tool_context_has_no_ambient_execution_facility() {
        let context = PhoenixToolContext::default();
        assert!(context.runtime.is_none());
        assert!(context.scope_id.is_none());
        assert!(context.workspace_roots.is_empty());
        assert_eq!(context, context.clone());
    }
}
