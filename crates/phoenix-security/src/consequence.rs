//! The consequence simulation.
//!
//! Before an irreversible action runs, somebody should be able to say what it touches and
//! what it cannot take back. The simulation is deterministic: it reads the call's arguments
//! and the tool's risk, and it names the paths the call reaches, the ones that are
//! protected, and whether the change can be undone.
//!
//! It does not pretend to know what a shell command will do. A command's effect is
//! unknown until it runs, and the simulation says exactly that.

use phoenix_core::RiskLevel;
use serde::Serialize;
use serde_json::Value;

/// The paths that are protected from a careless edit.
const PROTECTED_NAMES: &[&str] = &[
    ".env",
    ".env.local",
    "id_rsa",
    "id_ed25519",
    "credentials",
    "secrets.yaml",
    "secrets.json",
    "keystore",
];

/// The path fragments that mark a protected file.
const PROTECTED_FRAGMENTS: &[&str] = &["secret", "password", "token", "private_key", ".pem"];

/// What one call would do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Consequence {
    /// The tool that was called.
    pub tool: String,
    /// The risk level of the tool.
    pub level: &'static str,
    /// Whether the change can be taken back.
    pub reversible: bool,
    /// Why the change cannot be taken back, when it cannot.
    pub irreversible_reason: Option<String>,
    /// The paths the call reaches.
    pub touches: Vec<String>,
    /// The protected paths the call reaches.
    pub protected: Vec<String>,
    /// The one-line summary.
    pub summary: String,
}

/// Analyse a call before it runs.
pub fn analyze(tool: &str, risk: RiskLevel, arguments: &Value) -> Consequence {
    let touches = touched_paths(tool, arguments);
    let protected = touches
        .iter()
        .filter(|path| is_protected(path))
        .cloned()
        .collect::<Vec<_>>();
    let (reversible, irreversible_reason) = reversibility(tool, risk);
    let summary = match (touches.is_empty(), protected.is_empty()) {
        (true, _) => format!(
            "`{tool}` is a {} call that reaches no workspace path",
            risk.as_str()
        ),
        (false, true) => format!(
            "`{tool}` is a {} call that reaches {} path(s) and can be taken back",
            risk.as_str(),
            touches.len()
        ),
        (false, false) => format!(
            "`{tool}` is a {} call that reaches {} path(s), {} of them protected",
            risk.as_str(),
            touches.len(),
            protected.len()
        ),
    };
    Consequence {
        tool: tool.to_string(),
        level: risk.as_str(),
        reversible,
        irreversible_reason,
        touches,
        protected,
        summary,
    }
}

/// Whether a path is protected from a careless edit.
pub fn is_protected(path: &str) -> bool {
    let lowered = path.to_lowercase().replace('\\', "/");
    let name = lowered.rsplit('/').next().unwrap_or_default();
    if PROTECTED_NAMES.contains(&name) {
        return true;
    }
    if lowered.contains("/.git/") || lowered.starts_with(".git/") {
        return true;
    }
    PROTECTED_FRAGMENTS
        .iter()
        .any(|fragment| lowered.contains(fragment))
}

/// The paths a call reaches.
fn touched_paths(tool: &str, arguments: &Value) -> Vec<String> {
    let mut paths = Vec::new();
    if let Some(path) = arguments.get("path").and_then(Value::as_str) {
        paths.push(path.to_string());
    }
    if let Some(patch) = arguments.get("patch").and_then(Value::as_str) {
        for path in patch_paths(patch) {
            if !paths.contains(&path) {
                paths.push(path);
            }
        }
    }
    if tool == "fs_copy" {
        for argument in ["source", "destination"] {
            if let Some(path) = arguments.get(argument).and_then(Value::as_str) {
                if !paths.contains(&path.to_string()) {
                    paths.push(path.to_string());
                }
            }
        }
    }
    if tool == "shell_exec" || tool == "exec_command" {
        // A command reaches whatever it names; the arguments are recorded so the reader can
        // see them, but the effect of the command is not guessed.
        if let Some(program) = arguments.get("program").and_then(Value::as_str) {
            paths.push(program.to_string());
        }
    }
    paths
}

/// The paths an `apply_patch` block names.
fn patch_paths(patch: &str) -> Vec<String> {
    let mut paths = Vec::new();
    for line in patch.lines() {
        let trimmed = line.trim();
        for marker in ["*** Add File: ", "*** Update File: ", "*** Delete File: "] {
            if let Some(path) = trimmed.strip_prefix(marker) {
                let path = path.trim();
                if !path.is_empty() {
                    paths.push(path.to_string());
                }
            }
        }
    }
    paths
}

/// Whether a change can be taken back.
fn reversibility(tool: &str, risk: RiskLevel) -> (bool, Option<String>) {
    if risk == RiskLevel::ReadOnly {
        return (true, None);
    }
    match tool {
        "fs_write" | "apply_patch" => (
            true,
            Some(
                "the change is recorded in the artifact lineage and a checkpoint can restore it"
                    .into(),
            ),
        ),
        "memory_write" => (true, Some("the memory record can be deleted".into())),
        "message_agent" | "agent_inbox" | "acknowledge_agent_message" => {
            (true, Some("the message is an audit record and stays".into()))
        }
        "shell_exec" | "exec_command" | "write_stdin" => (
            false,
            Some("a command's effect is not known until it has run".into()),
        ),
        _ => {
            if risk >= RiskLevel::External {
                (
                    false,
                    Some("the effect is outside this process".into()),
                )
            } else {
                (true, None)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_write_reaches_the_path_it_names() {
        let consequence = analyze(
            "fs_write",
            RiskLevel::Mutating,
            &json!({"path": "src/main.rs", "content": "x"}),
        );
        assert_eq!(consequence.touches, vec!["src/main.rs".to_string()]);
        assert!(consequence.protected.is_empty());
        assert!(consequence.reversible);
    }

    #[test]
    fn a_write_to_a_protected_path_is_named() {
        let consequence =
            analyze("fs_write", RiskLevel::Mutating, &json!({"path": ".env"}));
        assert_eq!(consequence.protected, vec![".env".to_string()]);
        assert!(consequence.summary.contains("protected"));
    }

    #[test]
    fn a_shell_command_is_not_claimed_to_be_reversible() {
        let consequence = analyze(
            "shell_exec",
            RiskLevel::Destructive,
            &json!({"program": "rm", "args": ["-rf", "build"]}),
        );
        assert!(!consequence.reversible);
        assert!(consequence
            .irreversible_reason
            .as_deref()
            .unwrap_or_default()
            .contains("not known"));
    }

    #[test]
    fn a_copy_names_its_source_and_destination() {
        let consequence = analyze(
            "fs_copy",
            RiskLevel::Mutating,
            &json!({"source": "templates/app", "destination": "src/app"}),
        );
        assert!(consequence.touches.contains(&"templates/app".to_string()));
        assert!(consequence.touches.contains(&"src/app".to_string()));
    }

    #[test]
    fn a_patch_names_every_file_it_touches() {
        let consequence = analyze(
            "apply_patch",
            RiskLevel::Mutating,
            &json!({"patch": "*** Begin Patch\n*** Add File: a.txt\n+x\n*** Update File: b.txt\n@@\n-a\n+b\n*** End Patch"}),
        );
        assert!(consequence.touches.contains(&"a.txt".to_string()));
        assert!(consequence.touches.contains(&"b.txt".to_string()));
    }

    #[test]
    fn a_git_directory_is_protected() {
        assert!(is_protected(".git/config"));
        assert!(!is_protected("src/main.rs"));
    }
}
