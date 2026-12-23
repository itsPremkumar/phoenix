use std::path::PathBuf;
use std::sync::OnceLock;

use crate::trust::SkillTrustPolicy;
use crate::{Skill, SkillSource};

/// Bundled skills are loaded from persistent storage at startup and cached
/// here. This keeps the synchronous discovery call sites working without
/// embedding any data in the binary.
static BUNDLED_CACHE: OnceLock<Vec<Skill>> = OnceLock::new();

/// Rejected bundled documents (slug, reason), cached next to the accepted
/// skills so `bundled_skills_with_rejects` can report what failed to parse.
static BUNDLED_REJECTS: OnceLock<Vec<(String, String)>> = OnceLock::new();

/// Minimal view of a persisted skill document — enough to parse a Skill.
#[derive(Debug, Clone)]
pub struct BundledSkillDoc {
    pub slug: String,
    pub body_md: String,
}

/// Populate the bundled-skill cache from database rows. Called once at startup.
/// Returns the number of skills accepted, or `0` when the cache was already
/// populated and nothing was installed.
pub fn install_bundled_skills(docs: Vec<BundledSkillDoc>) -> usize {
    let policy = SkillTrustPolicy::standard();
    let mut skills = Vec::with_capacity(docs.len());
    let mut rejects = Vec::new();
    for doc in docs {
        match crate::parse_skill_contents(
            &doc.body_md,
            Some(&doc.slug),
            SkillSource::Bundled,
            policy,
        ) {
            Ok(skill) => skills.push(skill),
            Err(error) => rejects.push((doc.slug, error.to_string())),
        }
    }
    let count = skills.len();
    if BUNDLED_CACHE.set(skills).is_err() {
        // The cache is process-global and populated at most once; a second
        // install changes nothing, so it must not claim to have accepted
        // these documents.
        return 0;
    }
    drop(BUNDLED_REJECTS.set(rejects));
    count
}

fn cached() -> &'static [Skill] {
    BUNDLED_CACHE.get().map_or(&[], Vec::as_slice)
}

#[must_use]
pub fn bundled_names() -> Vec<String> {
    cached().iter().map(|s| s.name.clone()).collect()
}

#[must_use]
pub fn bundled_skills() -> Vec<Skill> {
    cached().to_vec()
}

#[must_use]
pub fn bundled_skills_with_rejects() -> (Vec<Skill>, Vec<(String, String)>) {
    let rejects = BUNDLED_REJECTS.get().cloned().unwrap_or_default();
    (cached().to_vec(), rejects)
}

#[must_use]
pub fn bundled_path(name: &str) -> PathBuf {
    PathBuf::from(format!("bundled://{name}/SKILL.md"))
}

#[must_use]
pub fn is_bundled_path(path: &std::path::Path) -> bool {
    path.to_string_lossy().starts_with("bundled://")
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

    fn doc(slug: &str, body: &str) -> BundledSkillDoc {
        BundledSkillDoc {
            slug: slug.to_string(),
            body_md: body.to_string(),
        }
    }

    // One test covers both halves: the cache is process-global, so two tests
    // racing to install would make each other's result order-dependent.
    #[test]
    fn a_second_install_is_a_no_op_and_rejects_are_reported() {
        let accepted = install_bundled_skills(vec![
            doc(
                "good",
                "---\nname: good\ndescription: a good skill\n---\nbody\n",
            ),
            doc("bad", "---\nname: bad\n---\nbody\n"),
        ]);
        assert_eq!(accepted, 1);
        let (skills, rejects) = bundled_skills_with_rejects();
        assert_eq!(skills.len(), 1);
        assert_eq!(skills[0].name, "good");
        assert_eq!(rejects.len(), 1);
        assert_eq!(rejects[0].0, "bad");
        assert!(!rejects[0].1.is_empty());

        let accepted = install_bundled_skills(vec![doc(
            "later",
            "---\nname: later\ndescription: a later skill\n---\nbody\n",
        )]);
        assert_eq!(accepted, 0, "a populated cache cannot be replaced");
        let (skills, rejects) = bundled_skills_with_rejects();
        assert_eq!(skills.len(), 1);
        assert_eq!(skills[0].name, "good");
        assert_eq!(rejects.len(), 1);
        assert_eq!(rejects[0].0, "bad");
    }
}
