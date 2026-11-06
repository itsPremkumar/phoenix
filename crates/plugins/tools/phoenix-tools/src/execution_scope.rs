//! One host-owned process group shared only by a ticket and its descendants.

use std::{collections::HashMap, sync::Arc, time::Duration};

use tokio_util::sync::CancellationToken;

use crate::ToolRegistry;

pub struct ToolExecutionScope {
    pub(crate) processes: Arc<phoenix_unified_exec::SessionManager>,
    pub(crate) write_intents: Arc<tokio::sync::Mutex<HashMap<u32, String>>>,
}

impl Default for ToolExecutionScope {
    fn default() -> Self {
        Self::new()
    }
}

impl ToolExecutionScope {
    pub fn new() -> Self {
        Self {
            // Reserve half a second for dispatch/bookkeeping under the 5 s ceiling.
            processes: Arc::new(
                phoenix_unified_exec::SessionManager::with_foreground_budget(4_500),
            ),
            write_intents: Arc::default(),
        }
    }

    pub fn snapshots(&self) -> Vec<phoenix_unified_exec::SessionSnapshot> {
        self.processes.snapshots()
    }

    pub async fn terminate_all(&self) {
        self.processes.terminate_all().await;
    }

    /// Wait in the worker's supervised background phase, not in source intake.
    /// Expiry or cancellation kills only processes in this owned group.
    pub async fn wait_until_idle(
        &self,
        cancellation: &CancellationToken,
        timeout: Duration,
    ) -> Result<Vec<phoenix_unified_exec::SessionSnapshot>, String> {
        let deadline = tokio::time::Instant::now() + timeout.min(Duration::from_secs(1_800));
        let mut interval = tokio::time::interval(Duration::from_millis(100));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            let snapshots = self.snapshots();
            if snapshots.iter().all(|snapshot| !snapshot.running) {
                return Ok(snapshots);
            }
            tokio::select! {
                _ = cancellation.cancelled() => { self.terminate_all().await; return Err("owned background execution was cancelled".into()); },
                _ = tokio::time::sleep_until(deadline) => { self.terminate_all().await; return Err("owned background execution exceeded its hard time budget".into()); },
                _ = interval.tick() => {},
            }
        }
    }
}

impl ToolRegistry {
    pub fn with_execution_scope(mut self, scope: Arc<ToolExecutionScope>) -> Self {
        self.unified_exec = scope.processes.clone();
        self.shell_write_intents = scope.write_intents.clone();
        self.foreground_exec_budget_ms = Some(5_000);
        self
    }

    /// Add a tighter contained process policy; never remove an existing read,
    /// network, or syscall restriction. Workspace rebinding is separate.
    pub fn with_contained_process_policy(
        &self,
        policy: phoenix_sandbox::SandboxPolicy,
    ) -> Result<Self, String> {
        if !policy.is_contained() {
            return Err("a restricted run cannot request uncontained execution".into());
        }
        policy.validate().map_err(|error| error.to_string())?;
        let mut registry = self.clone();
        let mut runtime = registry
            .sandbox
            .as_ref()
            .map(|runtime| (**runtime).clone())
            .unwrap_or_else(|| crate::SandboxRuntime {
                policy: policy.clone(),
                env: Vec::new(),
            });
        if runtime.policy.scope == phoenix_sandbox::SandboxScope::ReadOnly
            || policy.scope == phoenix_sandbox::SandboxScope::ReadOnly
        {
            runtime.policy.scope = phoenix_sandbox::SandboxScope::ReadOnly;
            runtime.policy.writable_roots.clear();
        } else {
            runtime.policy.scope = phoenix_sandbox::SandboxScope::WorkspaceWrite;
            runtime.policy.writable_roots.retain(|root| {
                policy
                    .writable_roots
                    .iter()
                    .any(|allowed| root.starts_with(allowed))
            });
            if runtime.policy.writable_roots.is_empty() {
                runtime.policy.scope = phoenix_sandbox::SandboxScope::ReadOnly;
            }
        }
        runtime.policy.network_access &= policy.network_access;
        runtime.policy.seccomp |= policy.seccomp;
        for path in policy.deny_read {
            if !runtime.policy.deny_read.contains(&path) {
                runtime.policy.deny_read.push(path);
            }
        }
        if !policy.network_access && policy.proxy.is_none() {
            // Turning off a proxy is a restriction. Retaining a wider global
            // proxy here would let a deny-network ticket reach its allowlist.
            runtime.policy.proxy = None;
            runtime.policy.allowed_hosts.clear();
            runtime.env.retain(|(key, _)| {
                !matches!(
                    key.to_ascii_lowercase().as_str(),
                    "http_proxy" | "https_proxy" | "all_proxy"
                )
            });
        } else {
            if runtime.policy.proxy.is_some()
                && policy.proxy.is_some()
                && runtime.policy.proxy != policy.proxy
            {
                return Err("a restricted run cannot replace the host's proxy endpoint".into());
            }
            if !runtime.policy.allowed_hosts.is_empty() {
                runtime
                    .policy
                    .allowed_hosts
                    .retain(|host| policy.allowed_hosts.contains(host));
            } else {
                runtime.policy.allowed_hosts = policy.allowed_hosts;
            }
            if runtime.policy.proxy.is_none() {
                runtime.policy.proxy = policy.proxy;
            }
        }
        registry.sandbox = Some(Arc::new(runtime));
        Ok(registry)
    }
}
