use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Valid,
    Invalid(String),
    NotChecked(&'static str),
}

impl Verdict {
    pub fn as_str(&self) -> &'static str {
        match self {
            Verdict::Valid => "valid",
            Verdict::Invalid(_) => "invalid",
            Verdict::NotChecked(_) => "not_checked",
        }
    }

    pub fn allows(&self) -> bool {
        !matches!(self, Verdict::Invalid(_))
    }
}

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
