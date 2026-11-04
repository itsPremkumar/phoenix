use std::{future::Future, pin::Pin, sync::Arc};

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

/// Invocation identity comes from the host, never model-controlled arguments.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PhoenixToolContext {
    pub owner_id: Option<String>,
    pub thread_id: Option<phoenix_core::ThreadId>,
    pub run_id: Option<phoenix_core::RunId>,
    pub call_id: Option<String>,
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
