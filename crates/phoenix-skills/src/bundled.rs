//! The bundled office skills.
//!
//! These ship inside the binary. They are the floor of what a Phoenix installation can
//! do, not an optional extra: a workspace with no skills of its own still has a
//! commitment system, a decision log and a review checklist.
//!
//! The skill text is embedded rather than read from disk so that the catalogue cannot
//! be separated from the binary that advertises it. A missing file is a build error, not
//! a runtime surprise.

use std::path::PathBuf;

use crate::trust::SkillTrustPolicy;
use crate::{Skill, SkillError, SkillSource};

/// The bundled skill catalogue: `(name, manifest text)`.
const BUNDLED: &[(&str, &str)] = &[
    ("coding", include_str!("../../../skills/coding/SKILL.md")),
    ("commit", include_str!("../../../skills/commit/SKILL.md")),
    (
        "commitment-digest",
        include_str!("../../../skills/commitment-digest/SKILL.md"),
    ),
    (
        "commitment-triage",
        include_str!("../../../skills/commitment-triage/SKILL.md"),
    ),
    (
        "decision-capture",
        include_str!("../../../skills/decision-capture/SKILL.md"),
    ),
    (
        "delegation",
        include_str!("../../../skills/delegation/SKILL.md"),
    ),
    (
        "delegation-tracker",
        include_str!("../../../skills/delegation-tracker/SKILL.md"),
    ),
    (
        "idea-parking",
        include_str!("../../../skills/idea-parking/SKILL.md"),
    ),
    (
        "office-bootstrap",
        include_str!("../../../skills/office-bootstrap/SKILL.md"),
    ),
    (
        "product-prioritization",
        include_str!("../../../skills/product-prioritization/SKILL.md"),
    ),
    (
        "qa-review",
        include_str!("../../../skills/qa-review/SKILL.md"),
    ),
    (
        "review-checklist",
        include_str!("../../../skills/review-checklist/SKILL.md"),
    ),
    (
        "review-readiness",
        include_str!("../../../skills/review-readiness/SKILL.md"),
    ),
    (
        "routine-advisor",
        include_str!("../../../skills/routine-advisor/SKILL.md"),
    ),
    (
        "security-review",
        include_str!("../../../skills/security-review/SKILL.md"),
    ),
    (
        "tech-debt-tracker",
        include_str!("../../../skills/tech-debt-tracker/SKILL.md"),
    ),
];

/// The names of the bundled skills, in catalogue order.
pub fn bundled_names() -> Vec<&'static str> {
    BUNDLED.iter().map(|(name, _)| *name).collect()
}

/// The bundled skills, parsed.
///
/// A bundled skill that fails to parse is skipped rather than panicking: one broken
/// manifest must not take the whole catalogue down. The count of skipped skills is
/// reported by [`bundled_skills_with_rejects`].
pub fn bundled_skills() -> Vec<Skill> {
    bundled_skills_with_rejects().0
}

/// The bundled skills, and the manifests that did not parse.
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

/// The virtual path of a bundled skill.
///
/// A bundled skill has no file on disk, so it gets a `bundled://` path. Anything that
/// tries to read a skill from disk must notice that prefix and refuse.
pub fn bundled_path(name: &str) -> PathBuf {
    PathBuf::from(format!("bundled://{name}/SKILL.md"))
}

/// Whether a skill path refers to a bundled skill rather than a file.
pub fn is_bundled_path(path: &std::path::Path) -> bool {
    path.to_string_lossy().starts_with("bundled://")
}

/// The parse helper used by both the filesystem loader and the bundled catalogue.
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
        // The bundled catalogue ships with the binary, so it is first-party by
        // construction. It is not "installed", which would withhold its body.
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
