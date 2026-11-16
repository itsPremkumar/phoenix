use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SandboxBackend {
    WindowsRestrictedToken,
    LinuxBwrap,
    MacOsSeatbelt,
    Unsupported,
}

impl SandboxBackend {
    pub fn name(&self) -> &'static str {
        match self {
            Self::WindowsRestrictedToken => "windows-restricted-token",
            Self::LinuxBwrap => "linux-bwrap",
            Self::MacOsSeatbelt => "macos-seatbelt",
            Self::Unsupported => "unsupported",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SandboxCapability {
    pub backend: SandboxBackend,
    pub available: bool,
    pub reason: Option<String>,
    pub program: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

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
