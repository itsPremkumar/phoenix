use std::path::PathBuf;
use std::sync::OnceLock;

use crate::trust::SkillTrustPolicy;
#[cfg(test)]
use crate::SkillError;
use crate::{Skill, SkillSource};

/// Bundled skills are loaded from persistent storage at startup and cached
/// here. This keeps the synchronous discovery call sites working without
/// embedding any data in the binary.
static BUNDLED_CACHE: OnceLock<Vec<Skill>> = OnceLock::new();

/// Minimal view of a persisted skill document — enough to parse a Skill.
#[derive(Debug, Clone)]
pub struct BundledSkillDoc {
    pub slug: String,
    pub body_md: String,
}

/// Populate the bundled-skill cache from database rows. Called once at startup.
/// Returns the number of skills accepted.
pub fn install_bundled_skills(docs: Vec<BundledSkillDoc>) -> usize {
    let policy = SkillTrustPolicy::standard();
    let mut skills = Vec::with_capacity(docs.len());
    for doc in docs {
        if let Ok(skill) = crate::parse_skill_contents(
            &doc.body_md,
            Some(&doc.slug),
            SkillSource::Bundled,
            &policy,
        ) {
            skills.push(skill);
        }
    }
    let count = skills.len();
    let _ = BUNDLED_CACHE.set(skills);
    count
}

fn cached() -> &'static [Skill] {
    BUNDLED_CACHE.get().map(|v| v.as_slice()).unwrap_or(&[])
}

pub fn bundled_names() -> Vec<String> {
    cached().iter().map(|s| s.name.clone()).collect()
}

pub fn bundled_skills() -> Vec<Skill> {
    cached().to_vec()
}

pub fn bundled_skills_with_rejects() -> (Vec<Skill>, Vec<(String, String)>) {
    (cached().to_vec(), Vec::new())
}

pub fn bundled_path(name: &str) -> PathBuf {
    PathBuf::from(format!("bundled://{name}/SKILL.md"))
}

pub fn is_bundled_path(path: &std::path::Path) -> bool {
    path.to_string_lossy().starts_with("bundled://")
}

#[cfg(test)]
pub(crate) fn parse_bundled_manifest(manifest: &str, name: &str) -> Result<Skill, SkillError> {
    crate::parse_skill_contents(
        manifest,
        Some(name),
        SkillSource::Bundled,
        &SkillTrustPolicy::standard(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bundled_path_is_recognised() {
        assert!(is_bundled_path(&bundled_path("coding")));
        assert!(!is_bundled_path(std::path::Path::new(
            "/tmp/coding/SKILL.md"
        )));
    }
}
