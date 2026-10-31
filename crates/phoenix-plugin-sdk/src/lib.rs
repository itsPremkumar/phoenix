//! Contracts shared by Phoenix plugin authors, configuration, and the host.
//!
//! Linked plugins are trusted Rust compiled with the application. These contracts
//! are not a stable native-library ABI and grant no operating-system isolation.
//! The SDK deliberately contains no database, HTTP client, or process launcher.

pub mod composition;
pub mod context;
pub mod error;
pub mod manifest;
pub mod plan;
pub mod plugin;
pub mod validation;

pub use composition::{
    PluginBundle, PluginComposition, PluginPatch, PluginProfile, COMPOSITION_SCHEMA_VERSION,
};
pub use context::{ContextBackend, ErasedService, PluginContext, ServiceKey};
pub use error::PluginError;
pub use manifest::{
    PluginActivation, PluginCategory, PluginHealth, PluginManifest, PluginState, PluginStatus,
    PLUGIN_API_VERSION,
};
pub use plan::plan_activation;
pub use plugin::{
    Cleanup, PhoenixPlugin, PhoenixTool, PhoenixToolContext, PluginFactory, PluginTask,
};
pub use validation::{
    is_valid_plugin_id, risk_level, validate_manifest, validate_service_name, validate_tool_spec,
};
