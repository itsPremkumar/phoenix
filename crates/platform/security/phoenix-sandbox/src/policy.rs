//! Sandbox policy: what a contained child may do.

use std::path::PathBuf;

use phoenix_core::ProcessSandboxMode;

/// The requested containment scope, mirroring the CLI's `--sandbox` values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SandboxScope {
    /// No writes anywhere; reads stay available.
    ReadOnly,
    /// Writes are confined to the configured workspace roots.
    WorkspaceWrite,
    /// No containment (the operator asked for it explicitly).
    DangerFullAccess,
}

impl Default for SandboxScope {
    fn default() -> Self {
        Self::WorkspaceWrite
    }
}

impl SandboxScope {
    /// Parse the kebab-case scope used by configuration and the CLI.
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim() {
            "read-only" => Some(Self::ReadOnly),
            "workspace-write" => Some(Self::WorkspaceWrite),
            "danger-full-access" => Some(Self::DangerFullAccess),
            _ => None,
        }
    }
}

/// The local proxy a sandboxed child is told to use. Addresses are already bound; the caller is
/// responsible for keeping the listener alive for as long as the child runs.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ProxySettings {
    /// `http://127.0.0.1:PORT` of the Phoenix proxy.
    pub http_url: String,
    /// `socks5h://127.0.0.1:PORT` when a SOCKS listener exists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub socks_url: Option<String>,
    /// Whether loopback/private destinations are reachable directly.
    #[serde(default)]
    pub allow_local_binding: bool,
}

/// A fully resolved containment policy for one child process tree.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SandboxPolicy {
    pub scope: SandboxScope,
    /// Roots the child may write (empty for [`SandboxScope::ReadOnly`]).
    pub writable_roots: Vec<PathBuf>,
    /// Paths the child may not read even though they are otherwise readable.
    pub deny_read: Vec<PathBuf>,
    /// Whether outbound network access is allowed without the local proxy.
    pub network_access: bool,
    /// Hosts allowed through the local proxy when network access is restricted.
    pub allowed_hosts: Vec<String>,
    /// Proxy the child should route through, when one is running.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy: Option<ProxySettings>,
    /// Whether the backend applies a syscall filter (Linux: `bwrap --seccomp`).
    ///
    /// The filter is on by default: it is the last line of defence when a namespace is
    /// escaped or a bind is misconfigured.
    #[serde(default = "default_seccomp")]
    pub seccomp: bool,
}

fn default_seccomp() -> bool {
    true
}

impl Default for SandboxPolicy {
    /// The uncontained default. Configuration always builds an explicit policy; this exists so
    /// registries and tests can carry a policy field without opting into containment.
    fn default() -> Self {
        Self::unrestricted()
    }
}

impl SandboxPolicy {
    /// The uncontained policy: what `trusted_local` (and `danger-full-access`) already means.
    pub fn unrestricted() -> Self {
        Self {
            scope: SandboxScope::DangerFullAccess,
            writable_roots: Vec::new(),
            deny_read: Vec::new(),
            network_access: true,
            allowed_hosts: Vec::new(),
            proxy: None,
            seccomp: true,
        }
    }

    /// A read-only containment policy.
    pub fn read_only() -> Self {
        Self {
            scope: SandboxScope::ReadOnly,
            writable_roots: Vec::new(),
            deny_read: Vec::new(),
            network_access: true,
            allowed_hosts: Vec::new(),
            proxy: None,
            seccomp: true,
        }
    }

    /// A workspace-write containment policy over `roots`.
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
        }
    }

    /// Whether this policy requires an OS backend to be honest about itself.
    pub fn requires_backend(&self, mode: ProcessSandboxMode) -> bool {
        mode == ProcessSandboxMode::OsEnforced && self.scope != SandboxScope::DangerFullAccess
    }

    /// Whether any containment applies at all.
    pub fn is_contained(&self) -> bool {
        self.scope != SandboxScope::DangerFullAccess
    }

    /// Whether the child may write anywhere under `root`. Used by the Windows helper and by
    /// tests; path comparison is textual after canonicalization at policy build time.
    pub fn allows_write(&self, root: &std::path::Path) -> bool {
        match self.scope {
            SandboxScope::DangerFullAccess => true,
            SandboxScope::ReadOnly => false,
            SandboxScope::WorkspaceWrite => self
                .writable_roots
                .iter()
                .any(|candidate| candidate == root),
        }
    }

    /// Reject policies the platform cannot enforce *instead of* silently weakening them.
    pub fn validate(&self) -> Result<(), crate::SandboxError> {
        use crate::SandboxError;
        if self.scope != SandboxScope::WorkspaceWrite {
            if !self.writable_roots.is_empty() {
                return Err(SandboxError::Unenforceable(format!(
                    "writable roots are only meaningful with workspace-write scope (scope is {:?})",
                    self.scope
                )));
            }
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
        Ok(())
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
}
