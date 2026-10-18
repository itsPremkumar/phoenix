//! Phoenix-owned process sandbox contract.
//!
//! A configured executable allowlist is not OS isolation. This module makes that distinction
//! explicit and provides a fail-closed boundary for future platform backends. No OS backend is
//! currently shipped by Phoenix.

use std::path::PathBuf;

use async_trait::async_trait;
pub use phoenix_core::ProcessSandboxMode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SandboxCapability {
    Unavailable,
    TrustedLocalOnly,
    OsEnforced,
}

#[derive(Debug, Clone)]
pub struct SandboxRequest {
    pub program: String,
    pub args: Vec<String>,
    pub working_directory: PathBuf,
    pub readable_roots: Vec<PathBuf>,
    pub writable_roots: Vec<PathBuf>,
    pub deny_network: bool,
    pub timeout_ms: u64,
    pub max_output_bytes: usize,
}

#[async_trait]
pub trait SandboxBackend: Send + Sync {
    fn capability(&self) -> SandboxCapability;

    /// Backends must reject requests whose filesystem/network policy they cannot enforce.
    async fn execute(&self, request: SandboxRequest) -> Result<std::process::Output, String>;
}

/// Default backend intentionally refuses process execution; an OS sandbox must be supplied
/// before `OsEnforced` can be selected.
#[derive(Debug, Default, Clone, Copy)]
pub struct UnavailableSandboxBackend;

#[async_trait]
impl SandboxBackend for UnavailableSandboxBackend {
    fn capability(&self) -> SandboxCapability {
        SandboxCapability::Unavailable
    }

    async fn execute(&self, _request: SandboxRequest) -> Result<std::process::Output, String> {
        Err("no OS-enforced process sandbox backend is available".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn unavailable_backend_fails_closed() {
        let backend = UnavailableSandboxBackend;
        assert_eq!(backend.capability(), SandboxCapability::Unavailable);
        let error = backend
            .execute(SandboxRequest {
                program: "echo".into(),
                args: vec![],
                working_directory: PathBuf::new(),
                readable_roots: vec![],
                writable_roots: vec![],
                deny_network: true,
                timeout_ms: 100,
                max_output_bytes: 1024,
            })
            .await
            .unwrap_err();
        assert!(error.contains("no OS-enforced"));
    }
}
