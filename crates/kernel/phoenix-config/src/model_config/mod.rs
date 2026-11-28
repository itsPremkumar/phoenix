//! Additive runtime model-configuration subsystem.
//!
//! Nothing in this module is wired into `Config::load` yet. The typed schema
//! lives in `phoenix-model-config`; this module owns IO, discovery, watching
//! and the plugin-facing service.

pub mod loader;
pub mod locator;
pub mod service;
pub mod watch;

pub use loader::{
    load, load_from, sha256_hex, LoadError, LoadStatus, ModelConfig, ReloadReport,
    MAX_CONFIG_BYTES,
};
pub use locator::{
    discover, discover_with, bundled_config_dir, phoenix_home_dir, LocatorError, SourceKind,
    SourceSet, SourceStamp, ENV_MODELS, ENV_OPERATOR, ENV_PROVIDERS,
};
pub use service::{
    HealthStatus, ModelConfigHandle, MODEL_CONFIG_SERVICE, MODEL_CONFIG_SERVICE_NAME,
};
pub use watch::{
    spawn_watcher, signature, ReloadSink, Signature, WatchHandle, WatchParams, FileMeta,
    DEFAULT_DEBOUNCE, DEFAULT_POLL_INTERVAL,
};
