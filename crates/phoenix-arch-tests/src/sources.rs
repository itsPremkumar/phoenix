//! Source-level invariants that the type system cannot express.
//!
//! Some properties are about what a file *says*, not about what it can do. The clearest
//! example is `EffectiveTrustClass`: it deliberately does not implement `Deserialize`,
//! so no wire format can turn a string into a privileged trust class. A test cannot
//! assert that, because a test that needed `Deserialize` would not compile.
//!
//! The gate reads the source instead. It is not as strong as a type-level guarantee, and
//! it is honest about that: it catches the mistake of adding the derive, which is the
//! realistic way the property would be lost.

use std::path::Path;

/// A source-level invariant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceRule {
    /// The file the rule applies to, relative to the repository root.
    pub file: String,
    /// A pattern that must **not** appear in the file.
    pub forbidden: Vec<String>,
    /// A human-readable explanation of what the rule protects.
    pub because: String,
}

/// The rules this repository enforces.
pub fn rules() -> Vec<SourceRule> {
    vec![
        SourceRule {
            file: "crates/phoenix-trust/src/trust.rs".to_string(),
            forbidden: vec![
                "impl<'de> Deserialize<'de> for EffectiveTrustClass".to_string(),
                "Deserialize for EffectiveTrustClass".to_string(),
            ],
            because: "a trust class that can be deserialised can be forged by a manifest".to_string(),
        },
    ]
}

/// The problems found in a file.
pub fn check_file(path: &Path, contents: &str) -> Vec<String> {
    let mut problems = Vec::new();
    for (number, line) in contents.lines().enumerate() {
        let trimmed = line.trim();
        // A derive is the realistic way the property is lost, so it is checked for
        // explicitly: `#[derive(Serialize, Deserialize)]` on the type.
        if trimmed.starts_with("#[derive(") && trimmed.contains("Deserialize") {
            // Only the derive that sits directly above the guarded type matters.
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
        for forbidden in &["Deserialize for EffectiveTrustClass"] {
            if trimmed.contains(forbidden) {
                problems.push(format!(
                    "{}:{}: `EffectiveTrustClass` must not implement `Deserialize`",
                    path.display(),
                    number + 1
                ));
            }
        }
    }
    problems
}

/// The problems found across a set of files.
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
        let problems = check_file(std::path::Path::new("trust.rs"), source);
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
        assert!(check_file(std::path::Path::new("trust.rs"), source).is_empty());
    }

    #[test]
    fn a_deserialize_derive_on_another_type_is_fine() {
        let source = "\
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum SomethingElse {
    A,
}
";
        assert!(check_file(std::path::Path::new("trust.rs"), source).is_empty());
    }
}
