use std::collections::HashSet;
use std::path::{Path, PathBuf};

use phoenix_core::ProcessSandboxMode;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SandboxScope {
    ReadOnly,
    #[default]
    WorkspaceWrite,
    DangerFullAccess,
}

impl SandboxScope {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim() {
            "read-only" => Some(Self::ReadOnly),
            "workspace-write" => Some(Self::WorkspaceWrite),
            "danger-full-access" => Some(Self::DangerFullAccess),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ProxySettings {
    pub http_url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub socks_url: Option<String>,
    #[serde(default)]
    pub allow_local_binding: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SandboxPolicy {
    pub scope: SandboxScope,
    pub writable_roots: Vec<PathBuf>,
    pub deny_read: Vec<PathBuf>,
    pub network_access: bool,
    pub allowed_hosts: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy: Option<ProxySettings>,
    #[serde(default = "default_seccomp")]
    pub seccomp: bool,
    /// Shell programs this policy permits, as bare executable names.
    ///
    /// `None` leaves shell policy to the caller's existing allowlist (the
    /// behavior before per-bot policies). `Some([])` forbids every shell
    /// program, and a non-empty list allows only the named executables,
    /// matched case-insensitively against the program's file name (on Windows
    /// a bare name also matches its native `.exe` form).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shell_allowlist: Option<Vec<String>>,
}

fn default_seccomp() -> bool {
    true
}

/// The extension of a native executable on this platform.
///
/// A bare allowlist entry also names the platform's native executable form:
/// `cargo` admits `cargo.exe` on Windows. Script shims (`.cmd`, `.bat`,
/// `.ps1`) are never implied because they have different execution semantics;
/// they must be allowlisted by their full name.
const NATIVE_EXECUTABLE_EXTENSION: Option<&str> = if cfg!(windows) { Some("exe") } else { None };

/// Resolves `.` and `..` components lexically, without touching the filesystem.
///
/// A `..` removes the preceding normal component. At an absolute root it is a
/// no-op, and a leading `..` of a relative path is kept, so the result names the
/// same location a shell would. This is deliberately not
/// [`std::fs::canonicalize`]: policy checks must work for paths that do not
/// exist yet, and must not follow symlinks.
fn normalize_lexically(path: &Path) -> PathBuf {
    use std::path::Component;

    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => match normalized.components().next_back() {
                Some(Component::Normal(_)) => {
                    normalized.pop();
                }
                // `..` above an absolute root stays at the root.
                Some(Component::RootDir | Component::Prefix(_)) => {}
                // A leading `..` of a relative path cannot be resolved.
                _ => normalized.push(component.as_os_str()),
            },
            other => normalized.push(other.as_os_str()),
        }
    }
    normalized
}

/// Whether `entry` names the native executable form of `path`
/// (`cargo` -> `cargo.exe` on Windows; never on other platforms).
fn matches_native_executable(entry: &str, path: &Path) -> bool {
    let Some(native) = NATIVE_EXECUTABLE_EXTENSION else {
        return false;
    };
    let extension = path.extension().and_then(std::ffi::OsStr::to_str);
    let stem = path.file_stem().and_then(std::ffi::OsStr::to_str);
    extension.is_some_and(|extension| extension.eq_ignore_ascii_case(native))
        && stem.is_some_and(|stem| entry.eq_ignore_ascii_case(stem))
}

impl Default for SandboxPolicy {
    fn default() -> Self {
        Self::unrestricted()
    }
}

impl SandboxPolicy {
    pub fn unrestricted() -> Self {
        Self {
            scope: SandboxScope::DangerFullAccess,
            writable_roots: Vec::new(),
            deny_read: Vec::new(),
            network_access: true,
            allowed_hosts: Vec::new(),
            proxy: None,
            seccomp: true,
            shell_allowlist: None,
        }
    }

    pub fn read_only() -> Self {
        Self {
            scope: SandboxScope::ReadOnly,
            writable_roots: Vec::new(),
            deny_read: Vec::new(),
            network_access: true,
            allowed_hosts: Vec::new(),
            proxy: None,
            seccomp: true,
            shell_allowlist: None,
        }
    }

    pub fn workspace_write(roots: Vec<PathBuf>) -> Self {
        let mut writable_roots: Vec<PathBuf> = Vec::new();
        for root in roots {
            if !writable_roots.contains(&root) {
                writable_roots.push(root);
            }
        }
        Self {
            scope: SandboxScope::WorkspaceWrite,
            writable_roots,
            deny_read: Vec::new(),
            network_access: true,
            allowed_hosts: Vec::new(),
            proxy: None,
            seccomp: true,
            shell_allowlist: None,
        }
    }

    pub fn requires_backend(&self, mode: ProcessSandboxMode) -> bool {
        mode == ProcessSandboxMode::OsEnforced && self.scope != SandboxScope::DangerFullAccess
    }

    pub fn is_contained(&self) -> bool {
        self.scope != SandboxScope::DangerFullAccess
    }

    /// Whether `path` may be written: full access allows everything, read-only
    /// allows nothing, and workspace-write allows a writable root and its
    /// descendants.
    ///
    /// Paths are resolved lexically (`.` and `..` components) before the
    /// containment check, so `root/../outside` is outside `root` even though
    /// it textually starts with it.
    #[must_use]
    pub fn allows_write(&self, path: &Path) -> bool {
        match self.scope {
            SandboxScope::DangerFullAccess => true,
            SandboxScope::ReadOnly => false,
            SandboxScope::WorkspaceWrite => {
                let path = normalize_lexically(path);
                self.writable_roots
                    .iter()
                    .any(|candidate| path.starts_with(normalize_lexically(candidate)))
            }
        }
    }

    /// Whether `path` may be read: reads are open by scope, but every denied
    /// path and its descendants stay denied.
    ///
    /// Paths are resolved lexically (`.` and `..` components) before the
    /// containment check, so `public/../secret` is still denied by a
    /// `deny_read` entry for `secret`.
    #[must_use]
    pub fn allows_read(&self, path: &Path) -> bool {
        let path = normalize_lexically(path);
        !self
            .deny_read
            .iter()
            .any(|denied| path.starts_with(normalize_lexically(denied)))
    }

    /// Whether `program` may run under the shell allowlist.
    ///
    /// `None` means the policy does not constrain shells; `Some([])` allows
    /// none. Entries are bare executable names matched case-insensitively
    /// against the program's file name. On Windows a bare entry also matches
    /// the same name with the native `.exe` extension, so `cargo` matches
    /// `cargo.exe`; script shims (`.cmd`, `.bat`, `.ps1`) only match when they
    /// are the entry itself.
    #[must_use]
    pub fn allows_shell(&self, program: &str) -> bool {
        let Some(allowed) = &self.shell_allowlist else {
            return true;
        };
        let path = Path::new(program);
        let Some(name) = path.file_name().and_then(std::ffi::OsStr::to_str) else {
            return false;
        };
        allowed.iter().any(|entry| {
            let entry = entry.trim();
            entry.eq_ignore_ascii_case(name) || matches_native_executable(entry, path)
        })
    }

    /// Sets the shell allowlist, consuming the policy.
    #[must_use]
    pub fn with_shell_allowlist(mut self, allowlist: Vec<String>) -> Self {
        self.shell_allowlist = Some(allowlist);
        self
    }

    /// Checks one requested action against this policy.
    ///
    /// # Errors
    ///
    /// Returns the typed reason when the action is not permitted.
    pub fn check(&self, action: &SandboxAction) -> Result<(), SandboxRefusalReason> {
        match action {
            SandboxAction::Read { path } => {
                if self.allows_read(path) {
                    Ok(())
                } else {
                    Err(SandboxRefusalReason::ReadDenied { path: path.clone() })
                }
            }
            SandboxAction::Write { path } => {
                if self.allows_write(path) {
                    Ok(())
                } else if self.scope == SandboxScope::ReadOnly {
                    Err(SandboxRefusalReason::WriteDenied { scope: self.scope })
                } else {
                    Err(SandboxRefusalReason::OutsideWritableRoots { path: path.clone() })
                }
            }
            SandboxAction::Shell { program } => {
                if self.allows_shell(program) {
                    Ok(())
                } else {
                    Err(SandboxRefusalReason::ShellNotAllowed {
                        program: program.clone(),
                    })
                }
            }
            SandboxAction::Network { host } => self.check_network(host),
        }
    }

    fn check_network(&self, host: &str) -> Result<(), SandboxRefusalReason> {
        // An explicit deny-network policy wins over a configured proxy: the proxy
        // is a transport for allowed network access, never a way around a denial.
        if !self.network_access {
            return Err(SandboxRefusalReason::NetworkDenied);
        }
        if self.allowed_hosts.is_empty() {
            return Ok(());
        }
        match crate::proxy::HostMatcher::new(&self.allowed_hosts) {
            Ok(matcher) if matcher.allows(host) => Ok(()),
            // A malformed pattern also lands here: fail closed.
            _ => Err(SandboxRefusalReason::HostNotAllowed {
                host: host.to_string(),
            }),
        }
    }

    pub fn validate(&self) -> Result<(), crate::SandboxError> {
        use crate::SandboxError;
        if self.scope != SandboxScope::WorkspaceWrite && !self.writable_roots.is_empty() {
            return Err(SandboxError::Unenforceable(format!(
                "writable roots are only meaningful with workspace-write scope (scope is {:?})",
                self.scope
            )));
        }
        if self.scope == SandboxScope::WorkspaceWrite && self.writable_roots.is_empty() {
            return Err(SandboxError::Unenforceable(
                "workspace-write scope needs at least one writable root".into(),
            ));
        }
        if !self.allowed_hosts.is_empty() && self.proxy.is_none() {
            return Err(SandboxError::Unenforceable(
                "an allowed-hosts list needs the Phoenix network proxy to be running".into(),
            ));
        }
        if let Some(allowlist) = &self.shell_allowlist {
            let mut seen = HashSet::new();
            for command in allowlist {
                let trimmed = command.trim();
                if trimmed.is_empty()
                    || trimmed.chars().any(|c| c.is_whitespace() || c.is_control())
                    || trimmed.contains(['/', '\\'])
                {
                    return Err(SandboxError::Unenforceable(format!(
                        "shell allowlist entries must be bare executable names (no paths or \
                         whitespace); `{command}` is invalid"
                    )));
                }
                if !seen.insert(trimmed.to_ascii_lowercase()) {
                    return Err(SandboxError::Unenforceable(format!(
                        "duplicate shell allowlist entry `{command}`"
                    )));
                }
            }
        }
        Ok(())
    }
}

/// One action a sandbox policy can authorize.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SandboxAction {
    Read { path: PathBuf },
    Write { path: PathBuf },
    Shell { program: String },
    Network { host: String },
}

impl std::fmt::Display for SandboxAction {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Read { path } => write!(formatter, "read `{}`", path.display()),
            Self::Write { path } => write!(formatter, "write `{}`", path.display()),
            Self::Shell { program } => write!(formatter, "run shell program `{program}`"),
            Self::Network { host } => write!(formatter, "reach `{host}`"),
        }
    }
}

/// Why a policy refused an action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SandboxRefusalReason {
    NoPolicy,
    ReadDenied { path: PathBuf },
    WriteDenied { scope: SandboxScope },
    OutsideWritableRoots { path: PathBuf },
    ShellNotAllowed { program: String },
    NetworkDenied,
    HostNotAllowed { host: String },
}

impl std::fmt::Display for SandboxRefusalReason {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoPolicy => formatter.write_str("no sandbox policy is registered for this bot"),
            Self::ReadDenied { path } => {
                write!(formatter, "`{}` is on the deny-read list", path.display())
            }
            Self::WriteDenied { scope } => {
                write!(formatter, "the `{scope:?}` scope does not allow writes")
            }
            Self::OutsideWritableRoots { path } => {
                write!(
                    formatter,
                    "`{}` is outside the writable roots",
                    path.display()
                )
            }
            Self::ShellNotAllowed { program } => {
                write!(formatter, "`{program}` is not in the shell allowlist")
            }
            Self::NetworkDenied => formatter.write_str("the policy denies network access"),
            Self::HostNotAllowed { host } => {
                write!(formatter, "`{host}` is not an allowed host")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_rejects_weakened_policies() {
        let mut policy = SandboxPolicy::workspace_write(Vec::new());
        assert!(policy.validate().is_err());

        policy = SandboxPolicy::workspace_write(vec![PathBuf::from("C:\\work")]);
        policy.validate().unwrap();

        policy.allowed_hosts.push("example.com".into());
        assert!(policy.validate().is_err());
        policy.proxy = Some(ProxySettings {
            http_url: "http://127.0.0.1:3128".into(),
            socks_url: None,
            allow_local_binding: false,
        });
        policy.validate().unwrap();

        let read_only = SandboxPolicy::read_only();
        read_only.clone().validate().unwrap();
        let mut broken = read_only;
        broken.writable_roots.push(PathBuf::from("/tmp"));
        assert!(broken.validate().is_err());
    }

    #[test]
    fn scope_round_trips_through_kebab_case() {
        for scope in [
            SandboxScope::ReadOnly,
            SandboxScope::WorkspaceWrite,
            SandboxScope::DangerFullAccess,
        ] {
            let encoded = serde_json::to_string(&scope).unwrap();
            assert_eq!(
                SandboxScope::parse(encoded.trim_matches('"')).unwrap(),
                scope
            );
        }
        assert_eq!(SandboxScope::parse("nonsense"), None);
    }

    #[test]
    fn workspace_write_deduplicates_roots() {
        let policy = SandboxPolicy::workspace_write(vec![
            PathBuf::from("/a"),
            PathBuf::from("/a"),
            PathBuf::from("/b"),
        ]);
        assert_eq!(policy.writable_roots.len(), 2);
        assert!(policy.allows_write(std::path::Path::new("/a")));
        assert!(!policy.allows_write(std::path::Path::new("/c")));
        assert!(!SandboxPolicy::read_only().allows_write(std::path::Path::new("/a")));
    }

    #[test]
    fn writable_roots_contain_their_descendants() {
        let policy = SandboxPolicy::workspace_write(vec![PathBuf::from("/a")]);
        assert!(policy.allows_write(std::path::Path::new("/a/b/c.txt")));
        assert!(!policy.allows_write(std::path::Path::new("/ab/c.txt")));
    }

    #[test]
    fn parent_components_cannot_escape_a_writable_root() {
        let policy = SandboxPolicy::workspace_write(vec![PathBuf::from("/work")]);
        assert!(!policy.allows_write(std::path::Path::new("/work/../etc/passwd")));
        assert!(!policy.allows_write(std::path::Path::new("/work/../../etc/passwd")));
        assert!(policy.allows_write(std::path::Path::new("/work/sub/../file.txt")));
        assert_eq!(
            policy.check(&SandboxAction::Write {
                path: PathBuf::from("/work/../etc/passwd"),
            }),
            Err(SandboxRefusalReason::OutsideWritableRoots {
                path: PathBuf::from("/work/../etc/passwd"),
            })
        );
    }

    #[test]
    fn parent_components_cannot_evade_deny_read() {
        let mut policy = SandboxPolicy::read_only();
        policy.deny_read.push(PathBuf::from("/secret"));
        assert!(!policy.allows_read(std::path::Path::new("/public/../secret/key")));
        assert!(!policy.allows_read(std::path::Path::new("/secret/deep/../key")));
        assert!(policy.allows_read(std::path::Path::new("/secret/../public/file")));
    }

    #[test]
    fn deny_read_covers_descendants() {
        let mut policy = SandboxPolicy::read_only();
        policy.deny_read.push(PathBuf::from("/secret"));
        assert!(policy.allows_read(std::path::Path::new("/public/file")));
        assert!(!policy.allows_read(std::path::Path::new("/secret")));
        assert!(!policy.allows_read(std::path::Path::new("/secret/deep/key")));
        assert!(policy.allows_read(std::path::Path::new("/secrets-are-not-the-same")));
    }

    #[test]
    fn shell_allowlist_is_explicit() {
        let mut policy = SandboxPolicy::read_only();
        // Unset: shell policy is left to the caller's existing allowlist.
        assert!(policy.allows_shell("anything"));

        policy.shell_allowlist = Some(vec!["cargo".into()]);
        assert!(policy.allows_shell("cargo"));
        assert!(policy.allows_shell("CARGO"));
        // A bare entry names the native executable form only on Windows.
        assert_eq!(policy.allows_shell("cargo.exe"), cfg!(windows));
        // A script shim is not the allowlisted executable.
        assert!(!policy.allows_shell("cargo.cmd"));
        assert!(!policy.allows_shell("cargo.bat"));
        assert!(!policy.allows_shell("cargo.ps1"));
        let nested = std::path::Path::new("tools").join(if cfg!(windows) {
            "cargo.exe"
        } else {
            "cargo"
        });
        assert!(policy.allows_shell(&nested.to_string_lossy()));
        assert!(!policy.allows_shell("git"));

        // A shim can still be allowlisted by its full name.
        policy.shell_allowlist = Some(vec!["npm.cmd".into()]);
        assert!(policy.allows_shell("npm.cmd"));
        assert!(!policy.allows_shell("npm"));

        policy.shell_allowlist = Some(Vec::new());
        assert!(!policy.allows_shell("cargo"));
    }

    #[test]
    fn check_reports_typed_reasons() {
        let read_only = SandboxPolicy::read_only();
        let write = SandboxAction::Write {
            path: PathBuf::from("/a"),
        };
        assert_eq!(
            read_only.check(&write),
            Err(SandboxRefusalReason::WriteDenied {
                scope: SandboxScope::ReadOnly
            })
        );

        let workspace = SandboxPolicy::workspace_write(vec![PathBuf::from("/a")]);
        assert!(workspace.check(&write).is_ok());
        let outside = SandboxAction::Write {
            path: PathBuf::from("/b"),
        };
        assert_eq!(
            workspace.check(&outside),
            Err(SandboxRefusalReason::OutsideWritableRoots {
                path: PathBuf::from("/b")
            })
        );

        let mut denied = SandboxPolicy::read_only().with_shell_allowlist(Vec::new());
        denied.deny_read.push(PathBuf::from("/secret"));
        let read = SandboxAction::Read {
            path: PathBuf::from("/secret/key"),
        };
        assert_eq!(
            denied.check(&read),
            Err(SandboxRefusalReason::ReadDenied {
                path: PathBuf::from("/secret/key")
            })
        );
        assert_eq!(
            denied.check(&SandboxAction::Shell {
                program: "cargo".into()
            }),
            Err(SandboxRefusalReason::ShellNotAllowed {
                program: "cargo".into()
            })
        );
    }

    #[test]
    fn network_policy_reports_denials() {
        let mut policy = SandboxPolicy::read_only();
        policy.network_access = false;
        assert_eq!(
            policy.check(&SandboxAction::Network {
                host: "example.com".into()
            }),
            Err(SandboxRefusalReason::NetworkDenied)
        );

        policy.network_access = true;
        policy.allowed_hosts.push("example.com".into());
        policy.proxy = Some(ProxySettings {
            http_url: "http://127.0.0.1:3128".into(),
            socks_url: None,
            allow_local_binding: false,
        });
        assert!(policy
            .check(&SandboxAction::Network {
                host: "example.com".into()
            })
            .is_ok());
        assert_eq!(
            policy.check(&SandboxAction::Network {
                host: "evil.example".into()
            }),
            Err(SandboxRefusalReason::HostNotAllowed {
                host: "evil.example".into()
            })
        );
    }

    #[test]
    fn deny_network_wins_over_a_configured_proxy() {
        let mut policy = SandboxPolicy::read_only();
        policy.network_access = false;
        policy.proxy = Some(ProxySettings {
            http_url: "http://127.0.0.1:3128".into(),
            socks_url: None,
            allow_local_binding: false,
        });
        assert_eq!(
            policy.check(&SandboxAction::Network {
                host: "example.com".into()
            }),
            Err(SandboxRefusalReason::NetworkDenied)
        );
    }

    #[test]
    fn validate_rejects_malformed_shell_allowlists() {
        let mut policy = SandboxPolicy::read_only();
        policy.shell_allowlist = Some(vec!["cargo".into(), "cargo".into()]);
        assert!(policy.validate().is_err());

        policy.shell_allowlist = Some(vec!["C:\\Windows\\cmd.exe".into()]);
        assert!(policy.validate().is_err());

        policy.shell_allowlist = Some(vec!["cargo".into(), "git".into()]);
        policy.validate().unwrap();
    }
}
