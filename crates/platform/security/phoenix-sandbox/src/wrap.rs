use std::path::PathBuf;

use crate::policy::SandboxPolicy;
use crate::proxy::env::proxy_env;
use crate::SandboxError;
#[cfg(windows)]
use crate::SANDBOX_POLICY_ENV;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SandboxCommand {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
}

fn proxy_environment(policy: &SandboxPolicy) -> Vec<(String, String)> {
    // Only an allowing network policy may use the proxy.
    if !policy.network_access {
        return Vec::new();
    }
    policy.proxy.as_ref().map_or_else(Vec::new, |proxy| {
        proxy_env(
            &proxy.http_url,
            proxy.socks_url.as_deref(),
            proxy.allow_local_binding,
        )
    })
}

pub fn wrap_command(
    policy: &SandboxPolicy,
    program: &str,
    args: &[String],
) -> Result<SandboxCommand, SandboxError> {
    policy.validate()?;
    if !policy.is_contained() {
        return Err(SandboxError::Unenforceable(
            "the policy grants full access; there is nothing to contain".into(),
        ));
    }
    let env = proxy_environment(policy);

    #[cfg(windows)]
    {
        let mut env = env;
        if !policy.network_access {
            return Err(SandboxError::Unenforceable(
                "the Windows restricted-token sandbox cannot enforce deny-network or proxy-only policies; refusing to run without the requested network boundary".into(),
            ));
        }
        if !policy.deny_read.is_empty() {
            return Err(SandboxError::Unenforceable(
                "windows unelevated restricted-token sandbox cannot enforce deny-read \
                 restrictions directly; refusing to run unsandboxed"
                    .into(),
            ));
        }
        let helper = crate::windows::helper_path().ok_or_else(|| {
            SandboxError::MissingBackend(
                "the phoenix-sandbox-run helper binary was not found next to the phoenix \
                 executable; rebuild the workspace or set PHOENIX_SANDBOX_HELPER"
                    .into(),
            )
        })?;
        let payload = serde_json::to_string(policy)
            .map_err(|error| SandboxError::Backend(format!("cannot serialize policy: {error}")))?;
        let mut wrapped = Vec::with_capacity(args.len() + 2);
        wrapped.push("--".to_string());
        wrapped.push(program.to_string());
        wrapped.extend(args.iter().cloned());
        env.push((SANDBOX_POLICY_ENV.to_string(), payload));
        Ok(SandboxCommand {
            program: helper,
            args: wrapped,
            env,
        })
    }

    #[cfg(target_os = "linux")]
    {
        let bwrap = crate::linux::find_bwrap().ok_or_else(|| {
            SandboxError::MissingBackend(
                "Phoenix could not find bubblewrap on PATH. Install bubblewrap with your OS \
                 package manager (for example `apt install bubblewrap`)."
                    .into(),
            )
        })?;
        Ok(SandboxCommand {
            program: bwrap,
            args: crate::linux::bwrap_args(policy, program, args)?,
            env,
        })
    }

    #[cfg(target_os = "macos")]
    {
        let sandbox_exec = PathBuf::from("/usr/bin/sandbox-exec");
        if !sandbox_exec.is_file() {
            return Err(SandboxError::MissingBackend(
                "/usr/bin/sandbox-exec is not present on this macOS system".into(),
            ));
        }
        Ok(SandboxCommand {
            program: sandbox_exec,
            args: crate::macos::seatbelt_args(policy, program, args),
            env,
        })
    }

    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    Err(SandboxError::Unsupported)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_proxy_environment_is_only_used_when_network_is_allowed() {
        let mut policy = SandboxPolicy::read_only();
        policy.proxy = Some(crate::policy::ProxySettings {
            http_url: "http://127.0.0.1:3128".into(),
            socks_url: None,
            allow_local_binding: false,
        });
        assert!(!proxy_environment(&policy).is_empty());
        policy.network_access = false;
        assert!(proxy_environment(&policy).is_empty());
    }

    #[test]
    fn full_access_policies_are_never_wrapped() {
        let error = wrap_command(&SandboxPolicy::unrestricted(), "ls", &[]).unwrap_err();
        assert!(error.to_string().contains("nothing to contain"));
    }

    #[cfg(windows)]
    #[test]
    fn deny_read_is_refused_on_windows() {
        let mut policy = SandboxPolicy::read_only();
        policy
            .deny_read
            .push(PathBuf::from("C:\\Users\\Public\\secrets"));
        let error = wrap_command(&policy, "cmd", &[]).unwrap_err();
        assert!(error.to_string().contains("deny-read"));
        assert!(error.to_string().contains("refusing to run unsandboxed"));
    }

    #[cfg(windows)]
    #[test]
    fn deny_network_is_refused_on_windows() {
        let mut policy = SandboxPolicy::workspace_write(vec![PathBuf::from("C:\\work")]);
        policy.network_access = false;
        let error = wrap_command(&policy, "cmd.exe", &[]).unwrap_err();
        assert!(error.to_string().contains("cannot enforce deny-network"));
        assert!(error.to_string().contains("refusing to run"));
    }

    #[cfg(windows)]
    #[test]
    fn windows_wrap_targets_the_helper_and_ships_the_policy() {
        let policy = SandboxPolicy::read_only();
        let Ok(command) = wrap_command(&policy, "cmd.exe", &["/c".into(), "echo hi".into()]) else {
            return;
        };
        assert!(command.program.ends_with("phoenix-sandbox-run.exe"));
        assert_eq!(command.args[0], "--");
        assert_eq!(command.args[1], "cmd.exe");
        let payload = command
            .env
            .iter()
            .find(|(key, _)| key == SANDBOX_POLICY_ENV)
            .map(|(_, value)| value)
            .expect("policy payload");
        let decoded: SandboxPolicy = serde_json::from_str(payload).unwrap();
        assert_eq!(decoded.scope, policy.scope);
    }
}
