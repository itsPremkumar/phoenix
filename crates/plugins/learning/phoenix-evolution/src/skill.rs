//! Skill documents: parsing, finding and reassembling `SKILL.md` files.
//!
//! The reference implementation parses the frontmatter and body of a `SKILL.md` separately so
//! that only the body is optimized and the frontmatter is preserved. Phoenix's `phoenix-skills`
//! crate discovers skills but does not expose the frontmatter separately, so this module
//! re-parses the raw file. The two agree on the file format.

use std::path::{Path, PathBuf};

use phoenix_skills::default_skill_dirs;

use crate::error::{EvolutionError, Result};

/// A failure while parsing a skill file.
#[derive(Debug, thiserror::Error)]
pub enum SkillParseError {
    #[error("the skill file has no readable content")]
    Empty,
    #[error("the skill file has no frontmatter")]
    MissingFrontmatter,
    #[error("the skill frontmatter has no name")]
    MissingName,
    #[error("the skill path escapes the permitted root")]
    PathTraversal(String),
}

/// A parsed `SKILL.md`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillDocument {
    /// Where the file lives.
    pub path: PathBuf,
    /// The whole file, frontmatter included.
    pub raw: String,
    /// The frontmatter, without the `---` markers.
    pub frontmatter: String,
    /// The body, after the frontmatter.
    pub body: String,
    /// The declared name.
    pub name: String,
    /// The declared description.
    pub description: String,
}

impl SkillDocument {
    /// Parse a skill file's text.
    pub fn parse(path: PathBuf, raw: String) -> std::result::Result<Self, SkillParseError> {
        if raw.trim().is_empty() {
            return Err(SkillParseError::Empty);
        }
        let mut frontmatter = String::new();
        let mut body = raw.clone();
        if raw.trim_start().starts_with("---") {
            let parts: Vec<&str> = raw.splitn(3, "---").collect();
            if parts.len() >= 3 {
                frontmatter = parts[1].trim().to_string();
                body = parts[2].trim().to_string();
            }
        }
        if frontmatter.is_empty() {
            return Err(SkillParseError::MissingFrontmatter);
        }
        let mut name = String::new();
        let mut description = String::new();
        for line in frontmatter.lines() {
            let line = line.trim();
            if let Some(value) = line.strip_prefix("name:") {
                name = value.trim().trim_matches(['"', '\'']).to_string();
            } else if let Some(value) = line.strip_prefix("description:") {
                description = value.trim().trim_matches(['"', '\'']).to_string();
            }
        }
        if name.is_empty() {
            return Err(SkillParseError::MissingName);
        }
        Ok(Self {
            path,
            raw,
            frontmatter,
            body,
            name,
            description,
        })
    }

    /// Read and parse a skill file.
    pub fn load(path: &Path) -> std::result::Result<Self, SkillParseError> {
        let raw = std::fs::read_to_string(path).map_err(|_| SkillParseError::Empty)?;
        Self::parse(path.to_path_buf(), raw)
    }

    /// Reassemble a file from the original frontmatter and a new body.
    ///
    /// The frontmatter is preserved exactly; only the body is replaced.
    pub fn reassemble(&self, evolved_body: &str) -> String {
        format!(
            "---\n{}\n---\n\n{}\n",
            self.frontmatter,
            evolved_body.trim()
        )
    }
}

/// Find a skill by name.
///
/// The search roots are the skill directories Phoenix already uses, so an evolution run operates
/// on exactly the skills the agent can load. When no workspace root is given, the current
/// directory is used: that is the workspace the agent is running in.
///
/// A name is never treated as a path: a name that contains a separator or a parent reference
/// is refused, so a caller cannot use the skill name to read outside the skill roots.
pub fn find_skill(name: &str, workspace_root: Option<&Path>) -> Result<SkillDocument> {
    validate_skill_name(name)?;
    let root = match workspace_root {
        Some(root) => Some(root.to_path_buf()),
        None => std::env::current_dir().ok(),
    };
    let dirs = default_skill_dirs(root.as_deref());
    for dir in dirs {
        if !dir.is_dir() {
            continue;
        }
        let mut stack = vec![dir];
        let mut visited = 0usize;
        while let Some(current) = stack.pop() {
            visited += 1;
            if visited > 10_000 {
                break;
            }
            let Ok(entries) = std::fs::read_dir(&current) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                    continue;
                }
                if path.file_name().and_then(|name| name.to_str()) != Some("SKILL.md") {
                    continue;
                }
                // The parent directory name is the skill's directory name; the declared name in
                // the frontmatter is authoritative.
                let declared = SkillDocument::load(&path)
                    .ok()
                    .map(|document| document.name);
                let directory = path
                    .parent()
                    .and_then(|parent| parent.file_name())
                    .and_then(|name| name.to_str())
                    .unwrap_or_default();
                if declared.as_deref() == Some(name) || directory == name {
                    if let Ok(document) = SkillDocument::load(&path) {
                        return Ok(document);
                    }
                }
            }
        }
    }
    Err(EvolutionError::TargetNotFound(format!("skill `{name}`")))
}

/// Refuse a skill name that could escape the skill roots.
pub fn validate_skill_name(name: &str) -> Result<()> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(EvolutionError::InvalidCandidate(
            "the skill name must not be empty".into(),
        ));
    }
    if trimmed.len() > 128 {
        return Err(EvolutionError::InvalidCandidate(
            "the skill name must not exceed 128 bytes".into(),
        ));
    }
    if trimmed.contains('/') || trimmed.contains('\\') {
        return Err(EvolutionError::PathTraversal(trimmed.to_string()));
    }
    if trimmed == "." || trimmed == ".." || trimmed.contains("..") {
        return Err(EvolutionError::PathTraversal(trimmed.to_string()));
    }
    if trimmed.chars().any(|c| c.is_control()) {
        return Err(EvolutionError::InvalidCandidate(
            "the skill name must not contain control characters".into(),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frontmatter_is_split_from_the_body() {
        let raw =
            "---\nname: release\ndescription: cut a release\n---\n\nStep one.\nStep two.\n".into();
        let document = SkillDocument::parse(PathBuf::from("release/SKILL.md"), raw).unwrap();
        assert_eq!(document.name, "release");
        assert_eq!(document.description, "cut a release");
        assert_eq!(document.body, "Step one.\nStep two.");
        assert!(document.frontmatter.contains("name: release"));
    }

    #[test]
    fn a_quoted_description_is_unquoted() {
        let raw = "---\nname: 'release'\ndescription: \"cut a release\"\n---\n\nbody".into();
        let document = SkillDocument::parse(PathBuf::from("s/SKILL.md"), raw).unwrap();
        assert_eq!(document.name, "release");
        assert_eq!(document.description, "cut a release");
    }

    #[test]
    fn a_skill_without_frontmatter_is_rejected() {
        let raw = "no frontmatter here".into();
        let error = SkillDocument::parse(PathBuf::from("s/SKILL.md"), raw).unwrap_err();
        assert!(matches!(error, SkillParseError::MissingFrontmatter));
    }

    #[test]
    fn a_skill_without_a_name_is_rejected() {
        let raw = "---\ndescription: x\n---\n\nbody".into();
        let error = SkillDocument::parse(PathBuf::from("s/SKILL.md"), raw).unwrap_err();
        assert!(matches!(error, SkillParseError::MissingName));
    }

    #[test]
    fn reassembly_preserves_the_frontmatter() {
        let raw = "---\nname: release\ndescription: cut a release\n---\n\nold body".into();
        let document = SkillDocument::parse(PathBuf::from("s/SKILL.md"), raw).unwrap();
        let reassembled = document.reassemble("new body");
        assert!(reassembled.contains("name: release"));
        assert!(reassembled.contains("new body"));
        assert!(!reassembled.contains("old body"));
    }

    #[test]
    fn a_traversing_skill_name_is_refused() {
        for name in ["../etc/passwd", "a/b", "..", ".", "a\\b"] {
            assert!(
                validate_skill_name(name).is_err(),
                "`{name}` should be refused"
            );
        }
    }

    #[test]
    fn a_plain_skill_name_is_accepted() {
        assert!(validate_skill_name("release").is_ok());
        assert!(validate_skill_name("github-code-review").is_ok());
    }

    #[test]
    fn a_control_character_in_a_skill_name_is_refused() {
        assert!(validate_skill_name("rel\u{0}ease").is_err());
    }
}
