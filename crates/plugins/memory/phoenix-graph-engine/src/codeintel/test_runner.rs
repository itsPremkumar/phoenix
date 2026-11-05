//! Opt-in, workspace-scoped test command detection.
//!
//! Test suites execute project-controlled code. This module never accepts a command from the
//! caller: it recognizes a small set of project manifests and selects a fixed argv only when
//! its executable is already on the operator's shell allowlist. Execution remains in the tool
//! registry so the normal approval, workspace jail, process sandbox and audit path apply.

use std::path::Path;

use phoenix_core::{RiskLevel, ToolSpec};
use serde_json::{json, Value};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedTestCommand {
    pub program: &'static str,
    pub args: Vec<String>,
    pub ecosystem: &'static str,
}

/// Return a fixed argv for a recognized project only when the operator already allows its
/// executable. No scripts, custom arguments, shell strings or package-manager fallback are
/// inferred from arbitrary source text.
pub fn detect(root: &Path, allowlist: &[String]) -> Option<DetectedTestCommand> {
    let allowed = |program: &str| {
        allowlist
            .iter()
            .any(|entry| entry.eq_ignore_ascii_case(program))
    };

    // Prefer the common Python test entry point when Python project markers are present.
    if root.join("pytest.ini").is_file()
        || root.join("pyproject.toml").is_file()
        || root.join("tests").is_dir()
    {
        if allowed("python") {
            return Some(DetectedTestCommand {
                program: "python",
                args: vec!["-m".into(), "pytest".into()],
                ecosystem: "python_pytest",
            });
        }
        if allowed("pytest") {
            return Some(DetectedTestCommand {
                program: "pytest",
                args: Vec::new(),
                ecosystem: "python_pytest",
            });
        }
    }

    if let Ok(package) = std::fs::read_to_string(root.join("package.json")) {
        if let Ok(manifest) = serde_json::from_str::<Value>(&package) {
            if manifest
                .get("scripts")
                .and_then(Value::as_object)
                .is_some_and(|scripts| scripts.get("test").is_some())
            {
                // npm and pnpm can execute project-authored lifecycle scripts. They are
                // therefore available only under the same explicit operator shell opt-in.
                if root.join("pnpm-lock.yaml").is_file() && allowed("pnpm") {
                    return Some(DetectedTestCommand {
                        program: "pnpm",
                        args: vec!["test".into()],
                        ecosystem: "node_pnpm",
                    });
                }
                if allowed("npm") {
                    return Some(DetectedTestCommand {
                        program: "npm",
                        args: vec!["test".into()],
                        ecosystem: "node_npm",
                    });
                }
            }
        }
    }

    if root.join("Cargo.toml").is_file() && allowed("cargo") {
        return Some(DetectedTestCommand {
            program: "cargo",
            args: vec!["test".into()],
            ecosystem: "rust_cargo",
        });
    }
    if root.join("go.mod").is_file() && allowed("go") {
        return Some(DetectedTestCommand {
            program: "go",
            args: vec!["test".into(), "./...".into()],
            ecosystem: "go_test",
        });
    }
    None
}

pub fn spec() -> ToolSpec {
    ToolSpec::new(
        "auto_test_and_repair",
        "Detect and run a recognized workspace test suite using a fixed argv. The project test code executes with the configured shell policy; caller-supplied commands and extra test arguments are not accepted. Requires shell execution to be explicitly enabled, an allowlisted test executable and a configured workspace.",
        json!({
            "type":"object",
            "properties":{
                "cwd":{"type":"string","description":"Optional workspace-relative project root; defaults to the primary workspace root"},
                "timeout_seconds":{"type":"integer","minimum":1,"maximum":600,"description":"Maximum runtime, from 1 to 600 seconds; defaults to 60"}
            },
            "additionalProperties":false
        }),
        RiskLevel::Destructive,
    )
    .with_timeout_ms(605_000)
    .with_max_output_bytes(128 * 1024)
    .with_categories(&["workspace", "process", "verification"])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_only_fixed_allowlisted_commands() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("Cargo.toml"), "[package]\nname='sample'\n").unwrap();
        let detected = detect(root.path(), &["cargo".into()]).unwrap();
        assert_eq!(detected.program, "cargo");
        assert_eq!(detected.args, vec!["test".to_owned()]);
        assert!(detect(root.path(), &["git".into()]).is_none());
    }

    #[test]
    fn node_detection_requires_a_test_script_and_lockfile_for_pnpm() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(
            root.path().join("package.json"),
            r#"{"scripts":{"test":"node test.js"}}"#,
        )
        .unwrap();
        std::fs::write(
            root.path().join("pnpm-lock.yaml"),
            "lockfileVersion: '9.0'\n",
        )
        .unwrap();
        assert_eq!(
            detect(root.path(), &["pnpm".into()]).unwrap().program,
            "pnpm"
        );
        assert!(detect(root.path(), &["git".into()]).is_none());
    }

    #[test]
    fn malformed_package_json_does_not_choose_an_execution_command() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("package.json"), "not json").unwrap();
        assert!(detect(root.path(), &["npm".into()]).is_none());
    }
}
