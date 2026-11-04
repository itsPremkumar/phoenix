//! Linux bubblewrap (`bwrap`) argument construction.
//!
//! The argv builder is pure and compiled on every platform so it can be unit-tested from any
//! host; only the spawn path is platform-gated. Flags follow the Codex Linux sandbox shape:
//! user/IPC/PID namespaces, a read-only `/`, `--dev`/`--proc`, `--bind` for writable roots,
//! `--perm 000 --tmpfs` masks for deny-read directories, and `--unshare-net` when the policy
//! does not allow network access.

use std::path::{Path, PathBuf};

use crate::policy::{SandboxPolicy, SandboxScope};
use crate::SandboxError;

/// Locate `bwrap` on `PATH`.
pub fn find_bwrap() -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for directory in std::env::split_paths(&path) {
        let candidate = directory.join(if cfg!(windows) { "bwrap.exe" } else { "bwrap" });
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Build the full `bwrap` argument vector for `program args...`.
pub fn bwrap_args(
    policy: &SandboxPolicy,
    program: &str,
    args: &[String],
) -> Result<Vec<String>, SandboxError> {
    policy.validate()?;
    let mut out = vec![
        "--new-session".to_string(),
        "--die-with-parent".to_string(),
        "--cap-drop".to_string(),
        "ALL".to_string(),
        "--unshare-user".to_string(),
        "--unshare-ipc".to_string(),
        "--unshare-pid".to_string(),
    ];
    if !policy.network_access && policy.proxy.is_none() {
        out.push("--unshare-net".to_string());
    }
    // Full-disk read access, then scoped write binds on top of it.
    out.push("--ro-bind".to_string());
    out.push("/".to_string());
    out.push("/".to_string());
    out.push("--dev".to_string());
    out.push("/dev".to_string());
    out.push("--proc".to_string());
    out.push("/proc".to_string());

    if policy.scope == SandboxScope::WorkspaceWrite {
        for root in &policy.writable_roots {
            require_absolute_existing(root, "writable root")?;
            let root = path_string(root);
            out.push("--bind".to_string());
            out.push(root.clone());
            out.push(root);
        }
    }

    for denied in &policy.deny_read {
        require_absolute_existing(denied, "deny-read path")?;
        let denied = path_string(denied);
        if Path::new(&denied).is_dir() {
            out.push("--perms".to_string());
            out.push("000".to_string());
            out.push("--tmpfs".to_string());
            out.push(denied.clone());
            out.push("--remount-ro".to_string());
            out.push(denied);
        } else {
            out.push("--ro-bind".to_string());
            out.push("/dev/null".to_string());
            out.push(denied);
        }
    }

    // The syscall filter is the last thing the sandbox applies: a child that cannot make
    // a forbidden syscall dies instead of escaping the namespace.
    if policy.seccomp {
        out.push("--seccomp".to_string());
        out.push("10".to_string());
    }

    out.push("--".to_string());
    out.push(program.to_string());
    out.extend(args.iter().cloned());
    Ok(out)
}

fn require_absolute_existing(path: &Path, what: &str) -> Result<(), SandboxError> {
    if !path.is_absolute() {
        return Err(SandboxError::Unenforceable(format!(
            "{what} `{}` is not an absolute path",
            path.display()
        )));
    }
    if !path.exists() {
        return Err(SandboxError::Unenforceable(format!(
            "{what} `{}` does not exist",
            path.display()
        )));
    }
    Ok(())
}

fn path_string(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root() -> PathBuf {
        std::env::temp_dir()
    }

    #[test]
    fn workspace_write_binds_roots_and_isolates_network() {
        let workspace = root();
        let mut policy = SandboxPolicy::workspace_write(vec![workspace.clone()]);
        policy.network_access = false;
        let args = bwrap_args(&policy, "cargo", &["test".into()]).unwrap();

        assert!(args.contains(&"--unshare-net".to_string()));
        assert!(args.contains(&"--unshare-user".to_string()));
        let bind = args
            .windows(3)
            .find(|w| w[0] == "--bind")
            .expect("a write bind");
        assert_eq!(bind[1], workspace.to_string_lossy());
        assert_eq!(bind[2], workspace.to_string_lossy());
        let separator = args.iter().position(|arg| arg == "--").unwrap();
        assert_eq!(
            &args[separator + 1..],
            &["cargo".to_string(), "test".into()]
        );
        // A read-only root must never be the target of a write bind.
        assert_eq!(
            args.windows(3).filter(|w| w[0] == "--bind").count(),
            1,
            "exactly one write bind"
        );
    }

    #[test]
    fn read_only_policy_has_no_write_binds() {
        let policy = SandboxPolicy::read_only();
        let args = bwrap_args(&policy, "ls", &[]).unwrap();
        assert!(!args.iter().any(|arg| arg == "--bind"));
    }

    #[test]
    fn the_syscall_filter_is_applied_unless_it_is_turned_off() {
        let policy = SandboxPolicy::read_only();
        let args = bwrap_args(&policy, "ls", &[]).unwrap();
        let seccomp = args
            .windows(2)
            .find(|w| w[0] == "--seccomp")
            .expect("the syscall filter");
        assert_eq!(seccomp[1], "10", "the default filter set");

        let mut without = policy.clone();
        without.seccomp = false;
        let args = bwrap_args(&without, "ls", &[]).unwrap();
        assert!(!args.iter().any(|arg| arg == "--seccomp"));
    }

    #[test]
    fn deny_read_files_are_masked_with_dev_null() {
        let deny = root().join("phoenix-bwrap-deny-file-test");
        std::fs::write(&deny, b"secret").unwrap();
        let mut policy = SandboxPolicy::read_only();
        policy.deny_read.push(deny.clone());
        let args = bwrap_args(&policy, "ls", &[]).unwrap();
        std::fs::remove_file(&deny).ok();

        let mask = args
            .windows(3)
            .find(|w| w[0] == "--ro-bind" && w[1] == "/dev/null")
            .expect("a mask bind");
        assert_eq!(mask[1], "/dev/null");
        assert_eq!(mask[2], deny.to_string_lossy());
    }

    #[test]
    fn relative_writable_roots_are_rejected() {
        let policy = SandboxPolicy::workspace_write(vec![PathBuf::from("relative/dir")]);
        let error = bwrap_args(&policy, "ls", &[]).unwrap_err();
        assert!(error.to_string().contains("not an absolute path"));
    }

    #[test]
    fn missing_writable_roots_are_rejected() {
        let missing = root().join("phoenix-bwrap-missing-root-test");
        std::fs::remove_dir_all(&missing).ok();
        let policy = SandboxPolicy::workspace_write(vec![missing]);
        let error = bwrap_args(&policy, "ls", &[]).unwrap_err();
        assert!(error.to_string().contains("does not exist"));
    }
}
