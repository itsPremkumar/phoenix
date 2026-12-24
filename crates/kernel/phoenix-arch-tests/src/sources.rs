use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceRule {
    pub file: String,
    pub forbidden: Vec<String>,
    pub because: String,
}

#[must_use]
pub fn rules() -> Vec<SourceRule> {
    vec![SourceRule {
        file: "crates/platform/security/phoenix-security/src/trust/authority.rs".to_string(),
        forbidden: vec![
            "impl<'de> Deserialize<'de> for EffectiveTrustClass".to_string(),
            "Deserialize for EffectiveTrustClass".to_string(),
        ],
        because: "a trust class that can be deserialised can be forged by a manifest".to_string(),
    }]
}

#[must_use]
pub fn check_file(path: &Path, contents: &str) -> Vec<String> {
    let mut problems = Vec::new();
    for (number, line) in contents.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.starts_with("#[derive(") && trimmed.contains("Deserialize") {
            let following = contents
                .lines()
                .skip(number + 1)
                .find(|candidate| !candidate.trim().is_empty())
                .unwrap_or("");
            if following.contains("EffectiveTrustClass") {
                problems.push(format!(
                    "{}:{}: `EffectiveTrustClass` must not derive `Deserialize`",
                    path.display(),
                    number + 1
                ));
            }
        }
        if trimmed.contains("Deserialize for EffectiveTrustClass") {
            problems.push(format!(
                "{}:{}: `EffectiveTrustClass` must not implement `Deserialize`",
                path.display(),
                number + 1
            ));
        }
    }
    problems
}

#[must_use]
pub fn check(files: &[(std::path::PathBuf, String)]) -> Vec<String> {
    let mut problems = Vec::new();
    for (path, contents) in files {
        problems.extend(check_file(path, contents));
    }
    problems
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_deserialize_derive_on_the_guarded_type_is_found() {
        let source = "\
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum EffectiveTrustClass {
    System,
}
";
        let problems = check_file(Path::new("trust.rs"), source);
        assert_eq!(problems.len(), 1);
        assert!(problems[0].contains("EffectiveTrustClass"));
    }

    #[test]
    fn a_serialize_only_derive_is_fine() {
        let source = "\
#[derive(Debug, Clone, Serialize)]
pub enum EffectiveTrustClass {
    System,
}
";
        let problems = check_file(Path::new("trust.rs"), source);
        assert_eq!(problems, Vec::<String>::new());
    }

    #[test]
    fn a_deserialize_derive_on_another_type_is_fine() {
        let source = "\
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum SomethingElse {
    A,
}
";
        let problems = check_file(Path::new("trust.rs"), source);
        assert_eq!(problems, Vec::<String>::new());
    }
}
