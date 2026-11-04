//! Backend capability detection.
//!
//! Detection is a probe, not a promise: it reports what this specific host can enforce, and
//! callers must fail closed when it reports unavailable.

use std::path::PathBuf;

/// The platform containment mechanism Phoenix would use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SandboxBackend {
    /// Windows restricted-token sandbox with ACL-granted write roots.
    WindowsRestrictedToken,
    /// Linux bubblewrap (`bwrap`) with read-only binds and namespace isolation.
    LinuxBwrap,
    /// macOS seatbelt profiles via `sandbox-exec`.
    MacOsSeatbelt,
    /// No OS backend on this host.
    Unsupported,
}

impl SandboxBackend {
    /// Human-readable backend name used by `phoenix sandbox status` and diagnostics.
    pub fn name(&self) -> &'static str {
        match self {
            Self::WindowsRestrictedToken => "windows-restricted-token",
            Self::LinuxBwrap => "linux-bwrap",
            Self::MacOsSeatbelt => "macos-seatbelt",
            Self::Unsupported => "unsupported",
        }
    }
}

/// Probe result for a backend.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SandboxCapability {
    pub backend: SandboxBackend,
    pub available: bool,
    /// Human-readable reason when unavailable.
    pub reason: Option<String>,
    /// Backing tool the backend would execute (helper binary, `bwrap`, `sandbox-exec`).
    pub program: Option<PathBuf>,
    /// Platform caveats that hold even when the backend is available.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

/// Probe the platform backend.
pub fn detect() -> SandboxCapability {
    #[cfg(windows)]
    {
        windows_capability()
    }
    #[cfg(target_os = "linux")]
    {
        linux_capability()
    }
    #[cfg(target_os = "macos")]
    {
        macos_capability()
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        SandboxCapability {
            backend: SandboxBackend::Unsupported,
            available: false,
            reason: Some("phoenix ships no sandbox backend for this platform".into()),
            program: None,
            notes: Vec::new(),
        }
    }
}

/// Convenience for callers that only need the yes/no.
pub fn backend_available() -> bool {
    detect().available
}

#[cfg(windows)]
fn windows_capability() -> SandboxCapability {
    use crate::windows::helper_path;
    let helper = helper_path();
    SandboxCapability {
        backend: SandboxBackend::WindowsRestrictedToken,
        available: true,
        reason: None,
        program: helper,
        notes: vec![
            "writes are restricted by capability-SID ACLs; reads are not restricted without the \
             elevated Windows backend"
                .into(),
            "network traffic is not yet filtered on Windows".into(),
        ],
    }
}

#[cfg(target_os = "linux")]
fn linux_capability() -> SandboxCapability {
    match crate::linux::find_bwrap() {
        Some(path) => SandboxCapability {
            backend: SandboxBackend::LinuxBwrap,
            available: true,
            reason: None,
            program: Some(path),
            notes: vec![
                "sandboxed network access uses a namespaced network unless the policy allows it"
                    .into(),
            ],
        },
        None => SandboxCapability {
            backend: SandboxBackend::LinuxBwrap,
            available: false,
            reason: Some(
                "Phoenix could not find bubblewrap on PATH. Install bubblewrap with your OS \
                 package manager (for example `apt install bubblewrap`)."
                    .into(),
            ),
            program: None,
            notes: Vec::new(),
        },
    }
}

#[cfg(target_os = "macos")]
fn macos_capability() -> SandboxCapability {
    let program = PathBuf::from("/usr/bin/sandbox-exec");
    if program.is_file() {
        SandboxCapability {
            backend: SandboxBackend::MacOsSeatbelt,
            available: true,
            reason: None,
            program: Some(program),
            notes: vec!["deny-read paths are enforced with seatbelt deny rules".into()],
        }
    } else {
        SandboxCapability {
            backend: SandboxBackend::MacOsSeatbelt,
            available: false,
            reason: Some("/usr/bin/sandbox-exec is not present on this macOS system".into()),
            program: None,
            notes: Vec::new(),
        }
    }
}
