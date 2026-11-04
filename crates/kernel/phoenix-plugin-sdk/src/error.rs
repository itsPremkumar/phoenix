use thiserror::Error;

/// Existing host errors plus explicit failures for revoked/resource-bound contexts.
#[derive(Debug, Error)]
pub enum PluginError {
    #[error("invalid plugin composition: {0}")]
    InvalidComposition(String),
    #[error("invalid plugin manifest: {0}")]
    InvalidManifest(String),
    #[error("plugin health-check timeout must be greater than zero")]
    InvalidHealthTimeout,
    #[error("duplicate plugin ID `{0}`")]
    DuplicatePlugin(String),
    #[error("configuration refers to unavailable plugin `{0}`")]
    UnknownPluginConfiguration(String),
    #[error("plugin `{plugin}` depends on unavailable or disabled plugin `{dependency}`")]
    MissingDependency { plugin: String, dependency: String },
    #[error("plugin dependency cycle includes `{0}`")]
    DependencyCycle(String),
    #[error("plugin `{plugin}` requested ungranted permission `{permission}`")]
    PermissionDenied { plugin: String, permission: String },
    #[error("plugin `{plugin}` cannot access service `{service}` without an explicit grant")]
    ServiceAccessDenied { plugin: String, service: String },
    #[error("service `{service}` is already registered by `{owner}`")]
    DuplicateService { service: String, owner: String },
    #[error("tool `{0}` is already registered")]
    DuplicateTool(String),
    #[error("service `{service}` does not exist")]
    MissingService { service: String },
    #[error("service `{service}` has a different concrete type")]
    ServiceTypeMismatch { service: String },
    #[error("plugin `{plugin}` activation failed: {message}")]
    Activation { plugin: String, message: String },
    #[error("plugin `{plugin}` shutdown failed: {message}")]
    Shutdown { plugin: String, message: String },
    #[error("plugin `{plugin}` context is no longer accepting work")]
    ContextInactive { plugin: String },
    #[error("plugin `{plugin}` exceeded its {resource} resource limit")]
    ResourceLimit {
        plugin: String,
        resource: &'static str,
    },
    #[error("plugin kernel fault: {0}")]
    Kernel(String),
    #[error("capability seam `{0}` is not declared")]
    UnknownSeam(String),
    #[error("capability seam `{0}` is already declared")]
    DuplicateSeam(String),
    #[error("capability seam `{seam}` is already provided by `{existing}`; `{plugin}` cannot provide it too")]
    DuplicateSeamProvider {
        seam: String,
        plugin: String,
        existing: String,
    },
    #[error("capability seam `{0}` has no provider")]
    MissingSeamProvider(String),
}
