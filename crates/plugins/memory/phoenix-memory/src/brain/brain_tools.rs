use std::path::Path;

use phoenix_core::{RiskLevel, ToolOutput, ToolSpec};
use serde_json::json;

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

pub fn execute_load_brain_file(root: &Path, name: &str) -> ToolOutput {
    match crate::brain::load_brain_file(root, name) {
        Ok(body) => {
            let structured = json!({"name": name, "bytes": body.len()});
            ToolOutput::ok(body).with_structured(structured)
        }
        Err(error) => ToolOutput::error(error.to_string()),
    }
}

pub fn directive_inventory() -> Vec<&'static str> {
    crate::brain::DEFAULT_CONTEXTUAL_FILES.to_vec()
}

pub fn directive_category() -> &'static str {
    "system"
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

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
        fs::write(
            root.join("CODE.md"),
            "> **Owns:** standards\n\nUse rustfmt.\n",
        )
        .unwrap();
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
