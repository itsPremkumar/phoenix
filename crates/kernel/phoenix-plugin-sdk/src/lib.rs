//! Contracts shared by Phoenix plugin authors, configuration, and the host.
//!
//! Linked plugins are trusted Rust compiled with the application. These contracts
//! are not a stable native-library ABI and grant no operating-system isolation.
//! The SDK deliberately contains no database, HTTP client, or process launcher.

pub mod composition;
pub mod context;
pub mod effects;
pub mod error;
pub mod events;
pub mod kernel;
pub mod manifest;
pub mod plan;
pub mod plugin;
pub mod routes;
pub mod seams;
pub mod validation;

pub use composition::{
    PluginBundle, PluginComposition, PluginPatch, PluginProfile, COMPOSITION_SCHEMA_VERSION,
};
pub use context::{ContextBackend, ErasedService, PluginContext, ServiceKey};
pub use effects::{
    EffectDescriptor, EffectDisposer, EffectFailure, EffectId, EffectJournal, EffectKind,
    EffectLimits, UnwindReport, DEFAULT_UNWIND_BUDGET, MAX_EFFECTS_PER_PLUGIN, MAX_EFFECTS_TOTAL,
};
pub use error::PluginError;
pub use events::{
    Dispatch, EventBus, EventHandler, EventLimits, Forward, ListenerDescriptor, ListenerFailure,
    PluginEvent, PublishOutcome, DEFAULT_PUBLISH_BUDGET, MAX_EVENTS, MAX_LISTENERS_PER_EVENT,
};
pub use kernel::{KernelRelease, PluginKernel};
pub use manifest::{
    PluginActivation, PluginCategory, PluginHealth, PluginManifest, PluginState, PluginStatus,
    PLUGIN_API_VERSION,
};
pub use plan::plan_activation;
pub use plugin::{
    Cleanup, PhoenixPlugin, PhoenixTool, PhoenixToolContext, PhoenixToolRuntimeHandle,
    PluginFactory, PluginTask,
};
pub use routes::{ApiRouteContribution, PLUGIN_NAMESPACE_PREFIX, ROUTES_REGISTER_PERMISSION};
pub use seams::{
    SeamBinding, SeamDefinition, SeamRegistry, SeamStatus, MAX_SEAMS, SEAM_SCHEMA_VERSION,
};
pub use validation::{
    is_valid_plugin_id, is_valid_plugin_namespace, risk_level, validate_manifest,
    validate_service_name, validate_tool_spec,
};
