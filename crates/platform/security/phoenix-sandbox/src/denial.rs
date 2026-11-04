//! Sandbox-denial classification for child output.
//!
//! A contained child that tries to escape its policy usually fails with an ordinary permission
//! error. Reporting that as a sandbox denial (instead of a generic tool failure) is what lets the
//! agent ask for escalation instead of retrying blindly. The keyword list mirrors Codex's
//! heuristic; classification is best-effort and never authorizes anything by itself.

/// One classified denial.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SandboxDenial {
    /// Stable reason id (`operation_not_permitted`, `permission_denied`, ...).
    pub reason: &'static str,
    /// Backend that produced the failure.
    pub backend: &'static str,
}

const KEYWORDS: &[(&str, &str)] = &[
    ("operation not permitted", "operation_not_permitted"),
    ("permission denied", "permission_denied"),
    ("access is denied", "permission_denied"),
    ("read-only file system", "read_only_file_system"),
    ("failed to write file", "failed_to_write_file"),
    ("seccomp", "policy_denied"),
    ("landlock", "policy_denied"),
    ("sandbox", "policy_denied"),
];

/// Exit codes that mean "the command itself was wrong" and never a sandbox denial.
const QUICK_REJECT_CODES: &[i32] = &[2, 126, 127];

/// Classify combined child output. `exit_code` is the raw exit status when known.
pub fn classify_denial(output: &str, exit_code: Option<i32>) -> Option<SandboxDenial> {
    if let Some(code) = exit_code {
        if QUICK_REJECT_CODES.contains(&code) {
            return None;
        }
    }
    let lowered = output.to_ascii_lowercase();
    let (_, reason) = KEYWORDS
        .iter()
        .find(|(keyword, _)| lowered.contains(keyword))?;
    Some(SandboxDenial {
        reason,
        backend: current_backend(),
    })
}

fn current_backend() -> &'static str {
    #[cfg(windows)]
    {
        "windows_sandbox"
    }
    #[cfg(target_os = "linux")]
    {
        "linux_sandbox"
    }
    #[cfg(target_os = "macos")]
    {
        "seatbelt"
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        "unknown"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_common_denials() {
        let denial = classify_denial("mkdir: cannot create directory: Permission denied", Some(1))
            .expect("denied");
        assert_eq!(denial.reason, "permission_denied");

        let denial = classify_denial("Operation not permitted\n", Some(1)).expect("not permitted");
        assert_eq!(denial.reason, "operation_not_permitted");

        let denial =
            classify_denial("bash: /x: Read-only file system", Some(1)).expect("ro file system");
        assert_eq!(denial.reason, "read_only_file_system");
    }

    #[test]
    fn quick_reject_codes_are_not_denials() {
        assert!(classify_denial("permission denied", Some(127)).is_none());
        assert!(classify_denial("permission denied", Some(2)).is_none());
        assert!(classify_denial("all good", Some(0)).is_none());
    }
}
