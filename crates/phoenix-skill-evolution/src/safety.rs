use std::path::{Component, Path, PathBuf};

use phoenix_skills::{discover_skills, Skill};
use thiserror::Error;

#[derive(Debug, Clone)]
pub struct SkillConstraints {
    pub max_bytes: usize,
    pub max_growth_ratio: f64,
}

impl Default for SkillConstraints {
    fn default() -> Self {
        Self {
            max_bytes: 15_000,
            max_growth_ratio: 0.20,
        }
    }
}

#[derive(Debug, Error)]
pub enum SkillValidationError {
    #[error("skill name must be a single safe path component")]
    UnsafeName,
    #[error("skill `{0}` was not found under the configured skill root")]
    NotFound(String),
    #[error("candidate is {actual} bytes; configured limit is {limit}")]
    TooLarge { actual: usize, limit: usize },
    #[error("candidate grew by {actual:.1}%; configured maximum is {limit:.1}%")]
    GrowthExceeded { actual: f64, limit: f64 },
    #[error("candidate skill is invalid: {0}")]
    Invalid(String),
    #[error("unsafe skill path: {0}")]
    UnsafePath(String),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

/// Resolve a skill in a trusted root and reject traversal and symlink escapes.
pub fn resolve_skill_file(
    root: &Path,
    name: &str,
) -> Result<(PathBuf, Skill), SkillValidationError> {
    let name_path = Path::new(name);
    if name.trim().is_empty()
        || name_path.components().count() != 1
        || !matches!(name_path.components().next(), Some(Component::Normal(_)))
    {
        return Err(SkillValidationError::UnsafeName);
    }
    let root = std::fs::canonicalize(root)?;
    let skills = discover_skills(std::slice::from_ref(&root));
    let skill = skills
        .into_iter()
        .find(|skill| skill.name == name)
        .ok_or_else(|| SkillValidationError::NotFound(name.to_owned()))?;
    let canonical_file = std::fs::canonicalize(&skill.path)?;
    if !canonical_file.starts_with(&root)
        || canonical_file.file_name().and_then(|v| v.to_str()) != Some("SKILL.md")
    {
        return Err(SkillValidationError::UnsafePath(
            canonical_file.display().to_string(),
        ));
    }
    Ok((canonical_file, skill))
}

pub fn validate_skill_candidate(
    name: &str,
    original: &str,
    candidate: &str,
    constraints: &SkillConstraints,
) -> Result<(), SkillValidationError> {
    if candidate.trim().is_empty() {
        return Err(SkillValidationError::Invalid("content is empty".into()));
    }
    if candidate.len() > constraints.max_bytes {
        return Err(SkillValidationError::TooLarge {
            actual: candidate.len(),
            limit: constraints.max_bytes,
        });
    }
    let growth = (candidate.len() as f64 - original.len() as f64) / original.len().max(1) as f64;
    if growth > constraints.max_growth_ratio {
        return Err(SkillValidationError::GrowthExceeded {
            actual: growth * 100.0,
            limit: constraints.max_growth_ratio * 100.0,
        });
    }
    let dir = tempfile::tempdir().map_err(SkillValidationError::Io)?;
    let path = dir.path().join(name);
    std::fs::create_dir_all(&path)?;
    let file = path.join("SKILL.md");
    std::fs::write(&file, candidate)?;
    let parsed = discover_skills(&[dir.path().to_path_buf()])
        .into_iter()
        .find(|s| s.name == name)
        .ok_or_else(|| {
            SkillValidationError::Invalid("missing valid name/description frontmatter".into())
        })?;
    if parsed.description.trim().is_empty() || parsed.body.trim().is_empty() {
        return Err(SkillValidationError::Invalid(
            "description and markdown body must remain non-empty".into(),
        ));
    }
    let original_skill = {
        let original_dir = tempfile::tempdir().map_err(SkillValidationError::Io)?;
        let skill_dir = original_dir.path().join(name);
        std::fs::create_dir_all(&skill_dir)?;
        std::fs::write(skill_dir.join("SKILL.md"), original)?;
        discover_skills(&[original_dir.path().to_path_buf()])
            .into_iter()
            .find(|s| s.name == name)
            .ok_or_else(|| {
                SkillValidationError::Invalid("baseline has invalid skill metadata".into())
            })?
    };
    if parsed.name != original_skill.name || parsed.description != original_skill.description {
        return Err(SkillValidationError::Invalid(
            "candidate must preserve the skill name and description".into(),
        ));
    }
    Ok(())
}
