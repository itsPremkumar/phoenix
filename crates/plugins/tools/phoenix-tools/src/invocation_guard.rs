//! Additional host-owned constraints for a restricted agent or delegated run.
//!
//! A guard can only refuse an invocation. It cannot grant a tool, override an
//! approval, or replace the registry's sandbox and output bounds. Cloned
//! registries retain every guard, including nested Code Mode tool calls.

use async_trait::async_trait;
use phoenix_core::ToolSpec;

use crate::ToolInvocation;
use crate::ToolRegistry;

#[async_trait]
pub trait ToolInvocationGuard: Send + Sync {
    /// Pure preflight; may be called more than once for a single invocation.
    /// Identity comes from `invocation`, never the model's argument payload.
    fn check(&self, invocation: &ToolInvocation, spec: &ToolSpec) -> Result<(), String>;

    /// Persist a metadata-only exercise/refusal before the provider is called.
    /// A required audit failure is a refusal, not permission to proceed.
    async fn record_attempt(
        &self,
        _invocation: &ToolInvocation,
        _allowed: bool,
    ) -> Result<(), String> {
        Ok(())
    }
}

impl ToolRegistry {
    /// Apply the same inherited guard to agent-owned tools (clarification,
    /// delegation, mode changes) that do not have a registry provider body.
    /// This adds constraints only; the caller still owns normal authorization.
    pub async fn guard_host_call(
        &self,
        invocation: &ToolInvocation,
        spec: &ToolSpec,
    ) -> Result<(), String> {
        let checked = self.check_host_constraints(invocation, spec);
        self.record_host_attempt(invocation, checked.is_ok())
            .await?;
        checked
    }

    pub(crate) fn check_host_constraints(
        &self,
        invocation: &ToolInvocation,
        spec: &ToolSpec,
    ) -> Result<(), String> {
        for guard in &self.invocation_guards {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                guard.check(invocation, spec)
            }))
            .unwrap_or_else(|_| Err("host invocation guard failed closed".into()))?;
        }
        Ok(())
    }

    pub(crate) async fn record_host_attempt(
        &self,
        invocation: &ToolInvocation,
        allowed: bool,
    ) -> Result<(), String> {
        use futures_util::FutureExt;
        for guard in &self.invocation_guards {
            let recorded = std::panic::AssertUnwindSafe(guard.record_attempt(invocation, allowed))
                .catch_unwind()
                .await;
            if !matches!(recorded, Ok(Ok(()))) {
                return Err("required host invocation audit is unavailable".into());
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::{ApprovalState, FilesystemPlugin, ToolCallResult, ToolPolicyConfig, ToolRegistry};
    use serde_json::json;

    struct Guard {
        deny: bool,
        audit_fails: bool,
        attempts: Arc<Mutex<Vec<bool>>>,
    }

    #[async_trait]
    impl ToolInvocationGuard for Guard {
        fn check(&self, invocation: &ToolInvocation, _spec: &ToolSpec) -> Result<(), String> {
            if self.deny || invocation.owner_id.as_deref() != Some("owner-one") {
                Err("restricted run does not authorize this invocation".into())
            } else {
                Ok(())
            }
        }

        async fn record_attempt(
            &self,
            _invocation: &ToolInvocation,
            allowed: bool,
        ) -> Result<(), String> {
            self.attempts.lock().unwrap().push(allowed);
            if self.audit_fails {
                Err("audit provider is unavailable".into())
            } else {
                Ok(())
            }
        }
    }

    fn invocation() -> ToolInvocation {
        ToolInvocation::new("call-one", "fs_read", json!({"path":"proof.txt"}))
            .with_owner_id(Some("owner-one".into()))
    }

    #[tokio::test]
    async fn guard_checks_preflight_and_dispatch_and_records_a_refusal() {
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(directory.path().join("proof.txt"), "private proof").unwrap();
        let attempts = Arc::new(Mutex::new(Vec::new()));
        let registry = ToolRegistry::new(&[directory.path().into()], true, &[])
            .unwrap()
            .with_invocation_guard(Arc::new(Guard {
                deny: true,
                audit_fails: false,
                attempts: attempts.clone(),
            }));
        assert!(registry.preflight(&invocation()).is_some());
        assert!(attempts.lock().unwrap().is_empty(), "preflight is pure");
        let outcome = registry.invoke(invocation()).await;
        assert!(matches!(outcome.result, ToolCallResult::Denied { .. }));
        assert!(!outcome.output().content.contains("private proof"));
        assert_eq!(*attempts.lock().unwrap(), [false]);
    }

    #[tokio::test]
    async fn an_approval_cannot_override_a_run_guard() {
        let directory = tempfile::tempdir().unwrap();
        let registry = ToolRegistry::new(&[directory.path().into()], false, &[])
            .unwrap()
            .with_invocation_guard(Arc::new(Guard {
                deny: true,
                audit_fails: false,
                attempts: Arc::default(),
            }));
        let outcome = registry
            .invoke(invocation().with_approval(ApprovalState::ApprovedOnce))
            .await;
        assert!(matches!(outcome.result, ToolCallResult::Denied { .. }));
    }

    #[tokio::test]
    async fn audit_failure_refuses_before_a_tool_body_runs() {
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(directory.path().join("proof.txt"), "private proof").unwrap();
        let registry = ToolRegistry::new(&[directory.path().into()], true, &[])
            .unwrap()
            .with_invocation_guard(Arc::new(Guard {
                deny: false,
                audit_fails: true,
                attempts: Arc::default(),
            }));
        let outcome = registry.invoke(invocation()).await;
        assert!(matches!(outcome.result, ToolCallResult::Denied { .. }));
        assert!(!outcome.output().content.contains("private proof"));
    }

    #[tokio::test]
    async fn registry_clones_preserve_guards_and_trusted_owner_checks() {
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(directory.path().join("proof.txt"), "proof").unwrap();
        let attempts = Arc::new(Mutex::new(Vec::new()));
        let registry = ToolRegistry::new(&[directory.path().into()], true, &[])
            .unwrap()
            .with_invocation_guard(Arc::new(Guard {
                deny: false,
                audit_fails: false,
                attempts: attempts.clone(),
            }));
        assert!(
            !registry
                .clone()
                .invoke(invocation())
                .await
                .output()
                .is_error
        );
        let mut forged = invocation();
        forged.owner_id = None;
        forged.arguments["owner_id"] = json!("owner-one");
        assert!(matches!(
            registry.clone().invoke(forged).await.result,
            ToolCallResult::Denied { .. }
        ));
        assert_eq!(*attempts.lock().unwrap(), [true, false]);
    }

    struct PanickingGuard;

    #[async_trait]
    impl ToolInvocationGuard for PanickingGuard {
        fn check(&self, _invocation: &ToolInvocation, _spec: &ToolSpec) -> Result<(), String> {
            panic!("broken host guard")
        }
    }

    #[tokio::test]
    async fn a_panicking_security_guard_fails_closed() {
        let directory = tempfile::tempdir().unwrap();
        let registry = ToolRegistry::new(&[directory.path().into()], true, &[])
            .unwrap()
            .with_invocation_guard(Arc::new(PanickingGuard));
        assert!(matches!(
            registry.invoke(invocation()).await.result,
            ToolCallResult::Denied { .. }
        ));
    }

    #[tokio::test]
    async fn plugin_filesystem_reads_and_approved_writes_use_the_bound_worker_root() {
        use phoenix_plugins::{PluginActivation, PluginHost};
        use std::collections::{BTreeMap, BTreeSet};

        let host_root = tempfile::tempdir().unwrap();
        let worker_root = tempfile::tempdir().unwrap();
        std::fs::write(host_root.path().join("proof.txt"), "host-only proof").unwrap();
        std::fs::write(worker_root.path().join("proof.txt"), "worker proof").unwrap();
        let policy = ToolPolicyConfig {
            roots: vec![host_root.path().into()],
            read_only: false,
            ..Default::default()
        };
        let mut host = PluginHost::new();
        host.mount(
            vec![Arc::new(FilesystemPlugin::with_policy(&policy).unwrap())],
            &BTreeMap::from([(
                FilesystemPlugin::ID.into(),
                PluginActivation {
                    grants: BTreeSet::from(["tools.register".into()]),
                    ..Default::default()
                },
            )]),
        )
        .await
        .unwrap();
        let mut registry = ToolRegistry::plugin_host(&policy).unwrap();
        for tool in host.tools() {
            registry.register_plugin_tool(tool).unwrap();
        }
        let isolated = registry
            .with_workspace_roots(vec![worker_root.path().into()])
            .unwrap();
        let read = isolated.invoke(invocation()).await.output();
        assert!(!read.is_error, "{}", read.content);
        assert!(read.content.contains("worker proof"));
        assert!(!read.content.contains("host-only proof"));
        let write = isolated
            .invoke(
                ToolInvocation::new(
                    "write-call",
                    "fs_write",
                    json!({"path":"proof.txt", "content":"bound worker write"}),
                )
                .with_approval(ApprovalState::ApprovedOnce),
            )
            .await
            .output();
        assert!(!write.is_error, "{}", write.content);
        assert_eq!(
            std::fs::read_to_string(worker_root.path().join("proof.txt")).unwrap(),
            "bound worker write"
        );
        assert_eq!(
            std::fs::read_to_string(host_root.path().join("proof.txt")).unwrap(),
            "host-only proof"
        );
        let escaped = isolated
            .invoke(ToolInvocation::new(
                "escape",
                "fs_read",
                json!({"path":host_root.path().join("proof.txt")}),
            ))
            .await
            .output();
        assert!(escaped.is_error);
        host.shutdown().await.unwrap();
    }

    #[test]
    fn re_rooting_the_registry_re_roots_writes_without_widening_sandbox_network_policy() {
        let host_root = tempfile::tempdir().unwrap();
        let worker_root = tempfile::tempdir().unwrap();
        let mut sandbox =
            phoenix_sandbox::SandboxPolicy::workspace_write(vec![host_root.path().into()]);
        sandbox.network_access = false;
        sandbox.deny_read = vec![host_root.path().join("credentials")];
        let registry = ToolRegistry::with_policy(&ToolPolicyConfig {
            roots: vec![host_root.path().into()],
            process_sandbox: phoenix_core::ProcessSandboxMode::OsEnforced,
            sandbox_policy: sandbox,
            ..Default::default()
        })
        .unwrap();
        let isolated = registry
            .with_workspace_roots(vec![worker_root.path().into()])
            .unwrap();
        let sandbox = &isolated.sandbox.as_ref().unwrap().policy;
        assert_eq!(
            sandbox.writable_roots,
            [worker_root.path().canonicalize().unwrap()]
        );
        assert!(!sandbox.network_access);
        assert_eq!(sandbox.deny_read, [host_root.path().join("credentials")]);
    }
}
