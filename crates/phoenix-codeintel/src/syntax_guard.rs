//! The pre-commit syntax guardrail.
//!
//! A file that is written with broken syntax is a defect the agent cannot see: the write
//! succeeds, the tool reports success, and the problem only appears when something reads
//! the file later. The guardrail checks the content *before* it reaches the disk.
//!
//! The check is honest about its reach. Phoenix can parse JSON and TOML exactly, so it
//! does. For a format it cannot parse here — YAML and Python — the verdict is
//! `not_checked`, never `valid`: a check that did not run must not be reported as a pass.

use std::path::Path;

/// The verdict of one check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// The content parses as the format the path names.
    Valid,
    /// The content does not parse, with the reason.
    Invalid(String),
    /// The format was not checked because Phoenix cannot parse it here.
    NotChecked(&'static str),
}

impl Verdict {
    /// The stable wire name.
    pub fn as_str(&self) -> &'static str {
        match self {
            Verdict::Valid => "valid",
            Verdict::Invalid(_) => "invalid",
            Verdict::NotChecked(_) => "not_checked",
        }
    }

    /// Whether the write may go ahead.
    pub fn allows(&self) -> bool {
        !matches!(self, Verdict::Invalid(_))
    }
}

/// Check the content of a file against the format its path names.
pub fn check(path: &Path, content: &str) -> Verdict {
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match extension.as_str() {
        "json" => match serde_json::from_str::<serde_json::Value>(content) {
            Ok(_) => Verdict::Valid,
            Err(error) => Verdict::Invalid(format!("the content is not valid JSON: {error}")),
        },
        "toml" => match content.parse::<toml::Value>() {
            Ok(_) => Verdict::Valid,
            Err(error) => Verdict::Invalid(format!("the content is not valid TOML: {error}")),
        },
        "yaml" | "yml" => Verdict::NotChecked(
            "YAML is not parsed by the guardrail; it is checked when the workspace loads it",
        ),
        "py" | "pyi" => Verdict::NotChecked(
            "Python is not parsed by the guardrail; run the interpreter to check it",
        ),
        _ => Verdict::NotChecked("the file has no format the guardrail checks"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn a_valid_json_file_passes() {
        let verdict = check(&PathBuf::from("a.json"), "{\"a\": 1}");
        assert_eq!(verdict, Verdict::Valid);
        assert!(verdict.allows());
    }

    #[test]
    fn a_broken_json_file_is_refused_with_its_reason() {
        let verdict = check(&PathBuf::from("a.json"), "{\"a\": ");
        assert!(matches!(verdict, Verdict::Invalid(_)));
        assert!(!verdict.allows());
    }

    #[test]
    fn a_valid_toml_file_passes() {
        let verdict = check(&PathBuf::from("a.toml"), "a = 1\n");
        assert_eq!(verdict, Verdict::Valid);
    }

    #[test]
    fn a_format_that_is_not_checked_is_never_reported_as_valid() {
        let verdict = check(&PathBuf::from("a.py"), "def broken(:\n");
        assert_eq!(verdict.as_str(), "not_checked");
        assert!(verdict.allows());
    }
}
