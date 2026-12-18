mod bot;
mod denial;
mod detect;
pub mod linux;
pub mod macos;
mod policy;
mod state;
mod wrap;

pub use phoenix_sandbox_proxy::proxy;

#[cfg(windows)]
pub mod windows;

pub use bot::{BotSandboxPolicies, SandboxRefusal};
pub use denial::{classify_denial, SandboxDenial};
pub use detect::{backend_available, detect, SandboxBackend, SandboxCapability};
pub use policy::{ProxySettings, SandboxAction, SandboxPolicy, SandboxRefusalReason, SandboxScope};
pub use state::{phoenix_home, state_path};
pub use wrap::{wrap_command, SandboxCommand};

pub const SANDBOX_POLICY_ENV: &str = "PHOENIX_SANDBOX_POLICY";

pub const SANDBOX_HELPER_ENV: &str = "PHOENIX_SANDBOX_HELPER";

#[derive(Debug, thiserror::Error)]
pub enum SandboxError {
    #[error("no OS-enforced process sandbox backend is available on this platform")]
    Unsupported,
    #[error("{0}")]
    MissingBackend(String),
    #[error("{0}")]
    Unenforceable(String),
    #[error("sandbox backend failed: {0}")]
    Backend(String),
}
