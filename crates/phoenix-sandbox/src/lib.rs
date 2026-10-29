//! OS-enforced process sandboxing for Phoenix.
//!
//! Policy first, backend second: a [`SandboxPolicy`] describes what a contained child may read,
//! write and network; a platform backend is selected from a capability probe and either contains
//! the child for real or refuses to run. Backends never silently degrade to `trusted_local` — the
//! caller asked for enforcement, so a missing backend is an error, matching the fail-closed
//! contract in `phoenix-security`.
//!
//! The platform backends are:
//!
//! * **Windows** — [`wrap::wrap_command`] routes the child through the `phoenix-sandbox-run`
//!   helper, which re-launches it with a restricted token (`WRITE_RESTRICTED | LUA_TOKEN |
//!   DISABLE_MAX_PRIVILEGE`) carrying a persisted capability SID. Writes outside the policy's
//!   writable roots fail the restricted write check; the child runs inside a kill-on-close job
//!   object. The backend cannot enforce deny-read or deny-network policies; both are refused
//!   rather than ignored. Configuring a proxy does not prevent direct network access unless the
//!   policy requests deny-network, which Windows then rejects.
//! * **Linux** — [`linux::bwrap_args`] builds a bubblewrap invocation with user/IPC/PID
//!   namespaces, a read-only `/`, writable binds for the policy roots and read masks for
//!   deny-read paths; network isolation uses `--unshare-net` unless the policy allows network.
//! * **macOS** — [`macos::seatbelt_profile`] builds a seatbelt profile (deny default, file-read*,
//!   scoped file-write* and deny-read rules) executed through `/usr/bin/sandbox-exec`.
//!
//! [`detect`] probes the host. `os_enforced` configuration is only accepted when the probe
//! succeeds; every spawn fails closed (an error, never an unsandboxed retry).

mod denial;
mod detect;
pub mod linux;
pub mod macos;
mod policy;
mod state;
mod wrap;

pub mod proxy;

#[cfg(windows)]
pub mod windows;

pub use denial::{classify_denial, SandboxDenial};
pub use detect::{backend_available, detect, SandboxBackend, SandboxCapability};
pub use policy::{ProxySettings, SandboxPolicy, SandboxScope};
pub use state::{phoenix_home, state_path};
pub use wrap::{wrap_command, SandboxCommand};

/// Environment variable carrying the serialized [`SandboxPolicy`] to the Windows helper.
pub const SANDBOX_POLICY_ENV: &str = "PHOENIX_SANDBOX_POLICY";

/// Environment variable overriding the helper binary path (tests, custom installs).
pub const SANDBOX_HELPER_ENV: &str = "PHOENIX_SANDBOX_HELPER";

/// Why a containment request could not be honored. Every variant is fatal for the spawn: the
/// caller must report it instead of running the command unsandboxed.
#[derive(Debug, thiserror::Error)]
pub enum SandboxError {
    /// The platform has no backend.
    #[error("no OS-enforced process sandbox backend is available on this platform")]
    Unsupported,
    /// A backend exists but a required tool is missing.
    #[error("{0}")]
    MissingBackend(String),
    /// The requested policy cannot be enforced by the available backend.
    #[error("{0}")]
    Unenforceable(String),
    /// The platform backend failed.
    #[error("sandbox backend failed: {0}")]
    Backend(String),
}
