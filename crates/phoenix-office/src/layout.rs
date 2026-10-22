//! The office workspace convention.
//!
//! Every office record lives at a predictable path inside the workspace. The convention is
//! the API: a skill that knows the convention can find every commitment, decision and
//! debt record without asking the agent where they are.
//!
//! ```text
//! projects/commitments/
//!   open/              tracked commitments
//!   resolved/          completed commitments
//!   signals/pending/   obligations extracted from conversation, awaiting triage
//!   signals/expired/   signals that were dismissed
//!   parked-ideas/      the backburner
//!   decisions/         dated decision records
//!   tech-debt/         the debt backlog
//!   calibration.md     dismissed false positives
//! context/intel/       durable intelligence and summaries
//! tasks/               delegation plans
//! projects/<owner>-<repo>/readiness/<branch-slug>.md
//! ```
//!
//! The layout is a convention *over a directory*, resolved through the workspace jail. A
//! path that would escape the root is rejected, not sanitised into something that looks
//! safe but is not.

use std::path::{Path, PathBuf};

/// The directory that holds every commitment record.
pub const COMMITMENTS: &str = "projects/commitments";
/// Open commitments.
pub const OPEN: &str = "projects/commitments/open";
/// Resolved commitments.
pub const RESOLVED: &str = "projects/commitments/resolved";
/// Signals awaiting triage.
pub const SIGNALS_PENDING: &str = "projects/commitments/signals/pending";
/// Signals that were dismissed.
pub const SIGNALS_EXPIRED: &str = "projects/commitments/signals/expired";
/// Parked ideas.
pub const PARKED_IDEAS: &str = "projects/commitments/parked-ideas";
/// Decision records.
pub const DECISIONS: &str = "projects/commitments/decisions";
/// The technical debt backlog.
pub const TECH_DEBT: &str = "projects/commitments/tech-debt";
/// The file of dismissed false positives.
pub const CALIBRATION: &str = "projects/commitments/calibration.md";
/// Durable intelligence and summaries.
pub const INTEL: &str = "context/intel";
/// Delegation plans.
pub const TASKS: &str = "tasks";

/// The longest a generated slug may be.
pub const MAX_SLUG_LENGTH: usize = 50;

/// The office layout rooted at a workspace directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfficeLayout {
    root: PathBuf,
}

impl OfficeLayout {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The path of a directory in the convention.
    pub fn dir(&self, relative: &str) -> PathBuf {
        self.root.join(relative)
    }

    pub fn open_dir(&self) -> PathBuf {
        self.dir(OPEN)
    }

    pub fn resolved_dir(&self) -> PathBuf {
        self.dir(RESOLVED)
    }

    pub fn signals_pending_dir(&self) -> PathBuf {
        self.dir(SIGNALS_PENDING)
    }

    pub fn signals_expired_dir(&self) -> PathBuf {
        self.dir(SIGNALS_EXPIRED)
    }

    pub fn parked_ideas_dir(&self) -> PathBuf {
        self.dir(PARKED_IDEAS)
    }

    pub fn decisions_dir(&self) -> PathBuf {
        self.dir(DECISIONS)
    }

    pub fn tech_debt_dir(&self) -> PathBuf {
        self.dir(TECH_DEBT)
    }

    pub fn calibration_file(&self) -> PathBuf {
        self.dir(CALIBRATION)
    }

    pub fn intel_dir(&self) -> PathBuf {
        self.dir(INTEL)
    }

    pub fn tasks_dir(&self) -> PathBuf {
        self.dir(TASKS)
    }

    /// The path of the record for `slug` in `directory`.
    pub fn record_path(&self, directory: &str, slug: &str) -> Result<PathBuf, LayoutError> {
        let slug = slugify(slug)?;
        Ok(self.dir(directory).join(format!("{slug}.md")))
    }

    /// The path of a PR readiness record for a branch.
    ///
    /// The owner and repository are joined with a hyphen so the directory sorts by
    /// project, and the branch is slugged so a branch name like `feature/Thing` becomes a
    /// legal file name.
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

    /// Every directory the convention defines, in a stable order.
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

/// Turn a title into a file-name slug.
///
/// The rules are lowercase, hyphen-separated, at most fifty characters, and no character
/// outside `[a-z0-9-]`. A title that reduces to nothing is an error, not an empty file
/// name: an unnamed record is a record nobody can find.
pub fn slugify(title: &str) -> Result<String, LayoutError> {
    let mut slug = String::with_capacity(title.len());
    let mut pending_separator = false;
    for character in title.chars() {
        if character.is_ascii_alphanumeric() {
            if pending_separator && !slug.is_empty() {
                slug.push('-');
            }
            pending_separator = false;
            slug.push(character.to_ascii_lowercase());
        } else {
            pending_separator = true;
        }
    }
    let slug = slug.trim_matches('-').to_string();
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
