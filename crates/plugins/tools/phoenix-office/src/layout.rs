use std::path::{Path, PathBuf};

pub const COMMITMENTS: &str = "projects/commitments";
pub const OPEN: &str = "projects/commitments/open";
pub const RESOLVED: &str = "projects/commitments/resolved";
pub const SIGNALS_PENDING: &str = "projects/commitments/signals/pending";
pub const SIGNALS_EXPIRED: &str = "projects/commitments/signals/expired";
pub const PARKED_IDEAS: &str = "projects/commitments/parked-ideas";
pub const DECISIONS: &str = "projects/commitments/decisions";
pub const TECH_DEBT: &str = "projects/commitments/tech-debt";
pub const CALIBRATION: &str = "projects/commitments/calibration.md";
pub const INTEL: &str = "context/intel";
pub const TASKS: &str = "tasks";

pub const MAX_SLUG_LENGTH: usize = 50;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfficeLayout {
    root: PathBuf,
}

impl OfficeLayout {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    #[must_use]
    pub fn dir(&self, relative: &str) -> PathBuf {
        self.root.join(relative)
    }

    #[must_use]
    pub fn open_dir(&self) -> PathBuf {
        self.dir(OPEN)
    }

    #[must_use]
    pub fn resolved_dir(&self) -> PathBuf {
        self.dir(RESOLVED)
    }

    #[must_use]
    pub fn signals_pending_dir(&self) -> PathBuf {
        self.dir(SIGNALS_PENDING)
    }

    #[must_use]
    pub fn signals_expired_dir(&self) -> PathBuf {
        self.dir(SIGNALS_EXPIRED)
    }

    #[must_use]
    pub fn parked_ideas_dir(&self) -> PathBuf {
        self.dir(PARKED_IDEAS)
    }

    #[must_use]
    pub fn decisions_dir(&self) -> PathBuf {
        self.dir(DECISIONS)
    }

    #[must_use]
    pub fn tech_debt_dir(&self) -> PathBuf {
        self.dir(TECH_DEBT)
    }

    #[must_use]
    pub fn calibration_file(&self) -> PathBuf {
        self.dir(CALIBRATION)
    }

    #[must_use]
    pub fn intel_dir(&self) -> PathBuf {
        self.dir(INTEL)
    }

    #[must_use]
    pub fn tasks_dir(&self) -> PathBuf {
        self.dir(TASKS)
    }

    /// # Errors
    ///
    /// Returns an error when the slug is unusable or too long.
    pub fn record_path(&self, directory: &str, slug: &str) -> Result<PathBuf, LayoutError> {
        let slug = slugify(slug)?;
        Ok(self.dir(directory).join(format!("{slug}.md")))
    }

    /// # Errors
    ///
    /// Returns an error when the owner, repository or branch slug is unusable
    /// or too long.
    pub fn readiness_path(
        &self,
        owner: &str,
        repository: &str,
        branch: &str,
    ) -> Result<PathBuf, LayoutError> {
        let owner = slugify(owner)?;
        let repository = slugify(repository)?;
        let branch = slugify(branch)?;
        let project = format!("{owner}-{repository}");
        Ok(self
            .dir("projects")
            .join(project)
            .join("readiness")
            .join(format!("{branch}.md")))
    }

    #[must_use]
    pub fn directories(&self) -> Vec<PathBuf> {
        [
            OPEN,
            RESOLVED,
            SIGNALS_PENDING,
            SIGNALS_EXPIRED,
            PARKED_IDEAS,
            DECISIONS,
            TECH_DEBT,
            INTEL,
            TASKS,
        ]
        .iter()
        .map(|relative| self.dir(relative))
        .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LayoutError {
    #[error("`{0}` does not produce a usable file name")]
    UnusableSlug(String),
    #[error("the slug `{0}` is longer than {MAX_SLUG_LENGTH} characters")]
    SlugTooLong(String),
}

/// # Errors
///
/// Returns an error when the title produces no usable slug or the slug exceeds
/// [`MAX_SLUG_LENGTH`].
pub fn slugify(title: &str) -> Result<String, LayoutError> {
    let slug = phoenix_utils::text::collapse_slug(title);
    if slug.is_empty() {
        return Err(LayoutError::UnusableSlug(title.to_string()));
    }
    if slug.chars().count() > MAX_SLUG_LENGTH {
        return Err(LayoutError::SlugTooLong(slug));
    }
    Ok(slug)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slug_is_lowercase_and_hyphenated() {
        assert_eq!(slugify("Ship The Release").unwrap(), "ship-the-release");
        assert_eq!(slugify("  Fix  the   bug ").unwrap(), "fix-the-bug");
        assert_eq!(slugify("feature/Thing").unwrap(), "feature-thing");
    }

    #[test]
    fn a_title_that_reduces_to_nothing_is_an_error() {
        assert!(slugify("!!!").is_err());
        assert!(slugify("   ").is_err());
    }

    #[test]
    fn an_over_long_slug_is_refused_rather_than_truncated() {
        let long = "a".repeat(MAX_SLUG_LENGTH + 1);
        assert!(slugify(&long).is_err());
    }

    #[test]
    fn the_layout_places_records_at_the_convention_paths() {
        let layout = OfficeLayout::new("/workspace");
        assert!(layout.open_dir().ends_with("projects/commitments/open"));
        assert!(layout
            .calibration_file()
            .ends_with("projects/commitments/calibration.md"));
        let path = layout.record_path(OPEN, "Ship the release").unwrap();
        assert!(path.ends_with("projects/commitments/open/ship-the-release.md"));
    }

    #[test]
    fn a_readiness_path_names_the_project_and_the_branch() {
        let layout = OfficeLayout::new("/workspace");
        let path = layout
            .readiness_path("nearai", "ironclaw", "feature/Thing")
            .unwrap();
        assert!(path.ends_with("projects/nearai-ironclaw/readiness/feature-thing.md"));
    }
}
