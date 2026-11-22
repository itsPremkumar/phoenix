use std::path::PathBuf;

use crate::trust::SkillTrustPolicy;
#[cfg(test)]
use crate::SkillError;
use crate::{Skill, SkillSource};

const BUNDLED: &[(&str, &str)] = &[
    ("coding", include_str!("../../../../../seed/skills/coding/SKILL.md")),
    ("commit", include_str!("../../../../../seed/skills/commit/SKILL.md")),
    (
        "commitment-digest",
        include_str!("../../../../../seed/skills/commitment-digest/SKILL.md"),
    ),
    (
        "commitment-triage",
        include_str!("../../../../../seed/skills/commitment-triage/SKILL.md"),
    ),
    (
        "decision-capture",
        include_str!("../../../../../seed/skills/decision-capture/SKILL.md"),
    ),
    ("delegation", include_str!("../../../../../seed/skills/delegation/SKILL.md")),
    (
        "delegation-tracker",
        include_str!("../../../../../seed/skills/delegation-tracker/SKILL.md"),
    ),
    (
        "idea-parking",
        include_str!("../../../../../seed/skills/idea-parking/SKILL.md"),
    ),
    (
        "office-bootstrap",
        include_str!("../../../../../seed/skills/office-bootstrap/SKILL.md"),
    ),
    (
        "product-prioritization",
        include_str!("../../../../../seed/skills/product-prioritization/SKILL.md"),
    ),
    ("qa-review", include_str!("../../../../../seed/skills/qa-review/SKILL.md")),
    (
        "review-checklist",
        include_str!("../../../../../seed/skills/review-checklist/SKILL.md"),
    ),
    (
        "review-readiness",
        include_str!("../../../../../seed/skills/review-readiness/SKILL.md"),
    ),
    (
        "routine-advisor",
        include_str!("../../../../../seed/skills/routine-advisor/SKILL.md"),
    ),
    (
        "security-review",
        include_str!("../../../../../seed/skills/security-review/SKILL.md"),
    ),
    (
        "tech-debt-tracker",
        include_str!("../../../../../seed/skills/tech-debt-tracker/SKILL.md"),
    ),
];

pub fn bundled_names() -> Vec<&'static str> {
    BUNDLED.iter().map(|(name, _)| *name).collect()
}

pub fn bundled_skills() -> Vec<Skill> {
    bundled_skills_with_rejects().0
}

pub fn bundled_skills_with_rejects() -> (Vec<Skill>, Vec<(String, String)>) {
    let policy = SkillTrustPolicy::standard();
    let mut skills = Vec::with_capacity(BUNDLED.len());
    let mut rejects = Vec::new();
    for (name, manifest) in BUNDLED {
        match crate::parse_skill_contents(manifest, Some(name), SkillSource::Bundled, &policy) {
            Ok(skill) => skills.push(skill),
            Err(error) => rejects.push(((*name).to_string(), error.to_string())),
        }
    }
    (skills, rejects)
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
    fn every_bundled_skill_parses() {
        let (skills, rejects) = bundled_skills_with_rejects();
        assert!(
            rejects.is_empty(),
            "bundled skills failed to parse: {rejects:?}"
        );
        assert_eq!(skills.len(), BUNDLED.len());
        assert_eq!(skills.len(), 16);
    }

    #[test]
    fn every_bundled_skill_has_a_description_and_activation_criteria() {
        for skill in bundled_skills() {
            assert!(
                !skill.description.is_empty(),
                "{} has no description",
                skill.name
            );
            assert!(
                !skill.activation.keywords.is_empty(),
                "{} has no activation keywords",
                skill.name
            );
            assert!(
                skill.activation.enforce_limits().is_ok(),
                "{} breaks an activation limit",
                skill.name
            );
        }
    }

    #[test]
    fn every_bundled_skill_is_trusted_and_first_party() {
        for skill in bundled_skills() {
            assert_eq!(skill.source, SkillSource::Bundled);
            assert!(skill.trust.exposes_body());
        }
    }

    #[test]
    fn the_bundled_names_are_unique() {
        let mut names = bundled_names();
        let count = names.len();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), count);
    }

    #[test]
    fn a_bundled_path_is_recognised() {
        assert!(is_bundled_path(&bundled_path("coding")));
        assert!(!is_bundled_path(std::path::Path::new(
            "/tmp/coding/SKILL.md"
        )));
    }
}
