use std::{any::Any, future::Future, pin::Pin, sync::Arc};

use async_trait::async_trait;
use serde_json::Value;

use crate::{PluginContext, PluginManifest};

pub type Cleanup = Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'static>>;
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

#[derive(Clone)]
pub struct PhoenixToolRuntimeHandle(Arc<dyn Any + Send + Sync>);

impl PhoenixToolRuntimeHandle {
    pub fn new<T: Any + Send + Sync>(runtime: Arc<T>) -> Self {
        Self(runtime)
    }

    #[must_use]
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

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PhoenixToolContext {
    pub owner_id: Option<String>,
    pub thread_id: Option<phoenix_core::ThreadId>,
    pub run_id: Option<phoenix_core::RunId>,
    pub call_id: Option<String>,
    pub scope_id: Option<String>,
    pub workspace_roots: Vec<std::path::PathBuf>,
    pub runtime: Option<PhoenixToolRuntimeHandle>,
}

#[async_trait]
pub trait PhoenixPlugin: Send + Sync {
    fn manifest(&self) -> PluginManifest;

    /// # Errors
    ///
    /// Returns an error message when the settings are invalid for this plugin.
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

#[async_trait]
pub trait PluginFactory: Send + Sync {
    fn manifest(&self) -> PluginManifest;
    /// # Errors
    ///
    /// Returns an error message when the settings are invalid for this plugin.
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
        assert_eq!(context.workspace_roots.len(), 0);
        assert_eq!(context, context.clone());
    }
}
