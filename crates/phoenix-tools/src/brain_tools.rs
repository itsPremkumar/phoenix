//! The `load_brain_file` tool: how the agent reaches a directive file on demand.
//!
//! The three core brain files are already in the system prompt. The contextual ones are
//! not: they are offered as an index, and the agent fetches the body when the request
//! makes it relevant. That is what keeps a large `TOOLS.md` from costing tokens on
//! every request while a coding task still reaches it.
//!
//! The content that comes back is **the workspace's own directive**, not data: it is
//! trusted the way the system prompt is trusted. That is the point of the split. The
//! files are operator-authored and operator-editable, and they are the operator's way
//! of telling the agent what to do.

use std::path::Path;

use phoenix_core::{RiskLevel, ToolOutput, ToolSpec};
use serde_json::json;

use crate::catalog::EXTENDED_TOOL_INVENTORY;

/// The catalog entry for the brain-file loader.
pub fn brain_file_spec() -> ToolSpec {
    ToolSpec::new(
        "load_brain_file",
        "Load the full text of one of the workspace's directive files. The system prompt \
         lists the available files and what each one governs. Load a file when the request \
         makes it relevant — the coding standards before you write code, the security \
         policy before a security-sensitive change, the tool notes before you use an \
         unfamiliar tool.",
        json!({
            "type": "object",
            "properties": {
                "name": {
                    "type": "string",
                    "description": "The file name from the available-files index, for example CODE.md.",
                    "minLength": 3,
                    "maxLength": 128
                }
            },
            "required": ["name"],
            "additionalProperties": false
        }),
        RiskLevel::ReadOnly,
    )
    .with_timeout_ms(5_000)
    .with_max_output_bytes(64 * 1024)
    .with_categories(&["brain", "directives"])
    .with_idempotent(true)
}

/// Load a directive file and return its text.
pub fn execute_load_brain_file(root: &Path, name: &str) -> ToolOutput {
    match phoenix_brain::load_brain_file(root, name) {
        Ok(body) => {
            let structured = json!({"name": name, "bytes": body.len()});
            ToolOutput::ok(body).with_structured(structured)
        }
        Err(error) => ToolOutput::error(error.to_string()),
    }
}

/// The directive files, named for the prompt inventory.
pub fn directive_inventory() -> Vec<&'static str> {
    phoenix_brain::DEFAULT_CONTEXTUAL_FILES.to_vec()
}

/// The tool category the directive loader belongs to.
pub fn directive_category() -> &'static str {
    EXTENDED_TOOL_INVENTORY
        .iter()
        .find(|(category, _)| *category == "system")
        .map(|(category, _)| *category)
        .unwrap_or("system")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// A unique suffix for a temporary directory.
    ///
    /// The clock alone is not enough: Windows' system clock has a coarse resolution, so
    /// two tests that start in the same tick would pick the same directory.
    fn unique_suffix() -> String {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let sequence = COUNTER.fetch_add(1, Ordering::Relaxed);
        format!(
            "{}-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default(),
            sequence
        )
    }

    fn temp_root() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("phoenix-brain-tool-{}", unique_suffix()));
        fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    #[test]
    fn a_directive_file_is_returned_in_full() {
        let root = temp_root();
        fs::write(root.join("CODE.md"), "> **Owns:** standards\n\nUse rustfmt.\n").unwrap();
        let output = execute_load_brain_file(&root, "CODE.md");
        assert!(!output.is_error);
        assert!(output.content.contains("Use rustfmt."));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn an_unknown_file_is_an_error_not_an_empty_result() {
        let root = temp_root();
        let output = execute_load_brain_file(&root, "NOPE.md");
        assert!(output.is_error);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_path_in_the_name_is_refused() {
        let root = temp_root();
        let output = execute_load_brain_file(&root, "../../etc/passwd");
        assert!(output.is_error);
        let _ = fs::remove_dir_all(&root);
    }
}
