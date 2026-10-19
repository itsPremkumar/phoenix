//! macOS seatbelt profile construction.
//!
//! The profile builder is pure and compiled on every platform so it can be unit-tested from any
//! host. The profile is executed through `/usr/bin/sandbox-exec -p <profile> -- <command>`.
//! It is a bounded subset of Codex's seatbelt policy: `(deny default)`, unrestricted
//! `file-read*` (minus explicit deny-read rules), scoped `file-write*` for the policy roots and
//! network grants that follow the policy.

use crate::policy::{SandboxPolicy, SandboxScope};

/// Render the SBPL profile for a policy.
pub fn seatbelt_profile(policy: &SandboxPolicy) -> String {
    let mut profile = String::new();
    profile.push_str("(version 1)\n");
    profile.push_str("(deny default)\n");
    profile.push_str("(allow process-exec)\n");
    profile.push_str("(allow process-fork)\n");
    profile.push_str("(allow signal (target same-sandbox))\n");
    profile.push_str("(allow process-info* (target same-sandbox))\n");
    profile.push_str("(allow ipc-posix-sem)\n");
    profile.push_str("(allow sysctl-read)\n");
    profile.push_str("(allow file-read*)\n");
    // Children legitimately write to the null device and their own stdout/stderr.
    profile.push_str(
        "(allow file-write-data (require-all (path \"/dev/null\") (vnode-type CHARACTER-DEVICE)))\n",
    );
    profile.push_str(
        "(allow file-write-data (require-all (path \"/dev/stdout\") (vnode-type CHARACTER-DEVICE)))\n",
    );
    profile.push_str(
        "(allow file-write-data (require-all (path \"/dev/stderr\") (vnode-type CHARACTER-DEVICE)))\n",
    );

    for denied in &policy.deny_read {
        let path = sbpl_string(&denied.to_string_lossy());
        profile.push_str(&format!("(deny file-read* (subpath {path}))\n"));
    }

    if policy.scope == SandboxScope::WorkspaceWrite {
        for root in &policy.writable_roots {
            let path = sbpl_string(&root.to_string_lossy());
            profile.push_str(&format!("(allow file-write* (subpath {path}))\n"));
        }
    }

    if policy.network_access {
        profile.push_str("(allow network-outbound)\n");
        profile.push_str("(allow network-inbound)\n");
    } else if let Some(proxy) = &policy.proxy {
        // A proxied child may only reach the local proxy listener.
        if let Some(port) = port_of(&proxy.http_url) {
            profile.push_str(&format!(
                "(allow network-outbound (remote ip \"localhost:{port}\"))\n"
            ));
        }
        if let Some(socks) = &proxy.socks_url {
            if let Some(port) = port_of(socks) {
                profile.push_str(&format!(
                    "(allow network-outbound (remote ip \"localhost:{port}\"))\n"
                ));
            }
        }
        if proxy.allow_local_binding {
            profile.push_str("(allow network-outbound (remote ip \"localhost:*\"))\n");
        }
    }
    profile
}

/// Full `sandbox-exec` argument vector for `program args...`.
pub fn seatbelt_args(policy: &SandboxPolicy, program: &str, args: &[String]) -> Vec<String> {
    let mut out = vec!["-p".to_string(), seatbelt_profile(policy), "--".to_string()];
    out.push(program.to_string());
    out.extend(args.iter().cloned());
    out
}

fn port_of(url: &str) -> Option<u16> {
    let authority = url.split("://").nth(1)?;
    let host_port = authority.split('/').next()?;
    let port = host_port.rsplit(':').next()?;
    port.parse().ok()
}

/// SBPL strings are double-quoted with backslash escapes; the debug format of a Rust string is
/// exactly that for the characters that matter here.
fn sbpl_string(value: &str) -> String {
    format!("{value:?}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn workspace_write_grants_only_the_roots() {
        let policy = SandboxPolicy::workspace_write(vec![PathBuf::from("/Users/dev/project")]);
        let profile = seatbelt_profile(&policy);
        assert!(profile.starts_with("(version 1)\n(deny default)\n"));
        assert!(profile.contains("(allow file-read*)"));
        assert!(profile.contains("(allow file-write* (subpath \"/Users/dev/project\"))"));
        assert!(!profile.contains("(allow file-write*)\n"));
        assert!(profile.contains("(allow network-outbound)\n"));
    }

    #[test]
    fn read_only_grants_no_writes() {
        let policy = SandboxPolicy::read_only();
        let profile = seatbelt_profile(&policy);
        assert!(!profile.contains("(allow file-write* (subpath"));
    }

    #[test]
    fn deny_read_and_proxy_ports_render() {
        let mut policy = SandboxPolicy::read_only();
        policy.deny_read.push(PathBuf::from("/Users/dev/.secrets"));
        policy.allowed_hosts.push("example.com".into());
        policy.proxy = Some(crate::policy::ProxySettings {
            http_url: "http://127.0.0.1:3128".into(),
            socks_url: None,
            allow_local_binding: false,
        });
        policy.network_access = false;
        let profile = seatbelt_profile(&policy);
        assert!(profile.contains("(deny file-read* (subpath \"/Users/dev/.secrets\"))"));
        assert!(profile.contains("(allow network-outbound (remote ip \"localhost:3128\"))"));
        assert!(!profile.contains("(allow network-outbound)\n"));
    }

    #[test]
    fn args_place_the_profile_before_the_command() {
        let policy = SandboxPolicy::read_only();
        let args = seatbelt_args(&policy, "/bin/ls", &["-la".into()]);
        assert_eq!(args[0], "-p");
        assert_eq!(args[2], "--");
        assert_eq!(args[3], "/bin/ls");
        assert_eq!(args[4], "-la");
        assert_eq!(args.len(), 5);
    }
}
