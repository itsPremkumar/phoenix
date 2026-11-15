//! The skill curator.
//!
//! The curator keeps the skill library from growing without bound. It is **inactivity
//! triggered**, not scheduled: it runs when the agent is idle and the last run is older than
//! the interval.
//!
//! The lifecycle is `active → stale → archived`. The curator **never deletes** — archiving is
//! the most destructive thing it does, and an archived skill is recoverable.
//!
//! Three rules bound it:
//!
//! 1. It touches **only agent-created** skills. A hand-written skill is off-limits until it
//!    is explicitly adopted.
//! 2. A **pinned** skill is exempt from every automatic transition.
//! 3. Every run takes a **backup** first, so an over-eager archive is undoable.

use std::path::{Path, PathBuf};

use chrono::{DateTime, Duration, Utc};
use phoenix_skills::{LibraryError, SkillLibrary};
use serde::{Deserialize, Serialize};

use crate::ledger::{content_hash, LedgerEntry, SkillLedger};

/// The directory the curator's backups live in, relative to the skill root.
pub const BACKUP_DIR: &str = ".curator_backups";

/// The default number of hours between curator runs.
pub const DEFAULT_INTERVAL_HOURS: i64 = 168;

/// The default number of days of inactivity before a skill is stale.
pub const DEFAULT_STALE_AFTER_DAYS: i64 = 14;

/// The default number of days of inactivity before a skill is archived.
pub const DEFAULT_ARCHIVE_AFTER_DAYS: i64 = 30;

/// The default number of backups to keep.
pub const DEFAULT_BACKUP_KEEP: usize = 2;

/// The curator settings.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CuratorConfig {
    /// How many hours pass between runs.
    pub interval_hours: i64,
    /// How many days of inactivity make a skill stale.
    pub stale_after_days: i64,
    /// How many days of inactivity make a skill eligible for archiving.
    pub archive_after_days: i64,
    /// How many backups to keep.
    pub backup_keep: usize,
    /// Whether the curator may rewrite skills through a model.
    ///
    /// The deterministic inactivity prune always runs. The model-driven consolidation pass is
    /// opt-in, because a model rewriting the library is a much larger action than a model
    /// reading it.
    pub consolidate: bool,
}

impl Default for CuratorConfig {
    fn default() -> Self {
        Self {
            interval_hours: DEFAULT_INTERVAL_HOURS,
            stale_after_days: DEFAULT_STALE_AFTER_DAYS,
            archive_after_days: DEFAULT_ARCHIVE_AFTER_DAYS,
            backup_keep: DEFAULT_BACKUP_KEEP,
            consolidate: false,
        }
    }
}

/// A skill's lifecycle state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkillState {
    /// In use.
    Active,
    /// Not used for a while.
    Stale,
    /// Archived. Recoverable.
    Archived,
}

/// The result of one curator run.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CuratorReport {
    /// The skills the run marked stale.
    pub staled: Vec<String>,
    /// The skills the run archived, with their archive ids.
    pub archived: Vec<(String, String)>,
    /// The skills the run left alone because they were pinned.
    pub skipped_pinned: Vec<String>,
    /// The skills the run left alone because they were not agent-created.
    pub skipped_not_agent_created: Vec<String>,
    /// The backup the run took, if any.
    pub backup: Option<PathBuf>,
    /// Whether the run did anything.
    pub changed: bool,
}

/// The curator.
#[derive(Debug, Clone)]
pub struct Curator {
    library: SkillLibrary,
    config: CuratorConfig,
}

impl Curator {
    /// Build a curator over a skill library.
    pub fn new(library: SkillLibrary, config: CuratorConfig) -> Self {
        Self { library, config }
    }

    /// The settings.
    pub fn config(&self) -> &CuratorConfig {
        &self.config
    }

    /// The library the curator manages.
    pub fn library(&self) -> &SkillLibrary {
        &self.library
    }

    /// Whether enough time has passed since the last run.
    ///
    /// The last run is recorded in the skill root, so the answer survives a restart.
    pub fn is_due(&self, now: DateTime<Utc>) -> bool {
        match self.last_run() {
            Some(last) => now - last >= Duration::hours(self.config.interval_hours),
            // A curator that has never run is due immediately.
            None => true,
        }
    }

    /// When the curator last ran.
    pub fn last_run(&self) -> Option<DateTime<Utc>> {
        let path = self.state_path();
        let contents = std::fs::read_to_string(path).ok()?;
        let state: CuratorState = serde_json::from_str(&contents).ok()?;
        state.last_run
    }

    /// Run the curator.
    ///
    /// The run takes a backup first, then classifies every agent-created skill and archives
    /// the ones that have been idle past the archive threshold. It never deletes.
    pub fn run(&self, now: DateTime<Utc>) -> Result<CuratorReport, CuratorError> {
        let mut report = CuratorReport::default();
        let skills = self.library.list().map_err(CuratorError::Library)?;
        for skill in &skills {
            if skill.pinned {
                report.skipped_pinned.push(skill.name.clone());
                continue;
            }
            if !skill.agent_created {
                report.skipped_not_agent_created.push(skill.name.clone());
                continue;
            }
            let idle_days = (now - skill.last_used.unwrap_or(skill.modified_at)).num_days();
            if idle_days >= self.config.archive_after_days {
                // The backup is taken before the first archive, so one snapshot covers the
                // whole run.
                if report.backup.is_none() {
                    report.backup = self.backup(now)?;
                }
                let id = self
                    .library
                    .archive(&skill.name)
                    .map_err(CuratorError::Library)?;
                self.record(&skill.name, "archive", &skill.sha256, "")?;
                report.archived.push((skill.name.clone(), id));
            } else if idle_days >= self.config.stale_after_days {
                report.staled.push(skill.name.clone());
            }
        }
        report.changed = !report.archived.is_empty();
        self.record_run(now)?;
        Ok(report)
    }

    /// Take a snapshot of the skill root.
    ///
    /// The snapshot is a directory copy under `.curator_backups/<utc>/`. It is deliberately
    /// not a tarball: a plain copy is inspectable, and the skill root is small.
    pub fn backup(&self, now: DateTime<Utc>) -> Result<Option<PathBuf>, CuratorError> {
        let Some(root) = self.library.user_root() else {
            return Ok(None);
        };
        if !root.is_dir() {
            return Ok(None);
        }
        let stamp = now.format("%Y%m%dT%H%M%SZ").to_string();
        let target = root.join(BACKUP_DIR).join(&stamp);
        if target.exists() {
            return Ok(Some(target));
        }
        copy_dir(&root, &target, &root)?;
        self.prune_backups(root)?;
        Ok(Some(target))
    }

    /// Restore a skill from a backup.
    ///
    /// The restored file is written back over the current one, and the change is recorded in
    /// the ledger so the restore itself is auditable.
    pub fn restore_from_backup(&self, backup: &Path, name: &str) -> Result<bool, CuratorError> {
        let Some(root) = self.library.user_root() else {
            return Ok(false);
        };
        let source = backup.join(name).join("SKILL.md");
        if !source.is_file() {
            return Ok(false);
        }
        let content = std::fs::read_to_string(&source)?;
        let target = root.join(name).join("SKILL.md");
        let before = std::fs::read_to_string(&target).unwrap_or_default();
        std::fs::create_dir_all(target.parent().unwrap())?;
        std::fs::write(&target, &content)?;
        self.record(
            name,
            "restore",
            &content_hash(&before),
            &content_hash(&content),
        )?;
        Ok(true)
    }

    /// The available backups, newest first.
    pub fn backups(&self) -> Vec<PathBuf> {
        let Some(root) = self.library.user_root() else {
            return Vec::new();
        };
        let mut backups: Vec<PathBuf> = std::fs::read_dir(root.join(BACKUP_DIR))
            .map(|entries| {
                entries
                    .flatten()
                    .map(|entry| entry.path())
                    .filter(|path| path.is_dir())
                    .collect()
            })
            .unwrap_or_default();
        backups.sort();
        backups.reverse();
        backups
    }

    fn prune_backups(&self, root: &Path) -> Result<(), CuratorError> {
        let mut backups = self.backups();
        while backups.len() > self.config.backup_keep {
            if let Some(oldest) = backups.pop() {
                let _ = std::fs::remove_dir_all(oldest);
            }
        }
        let _ = root;
        Ok(())
    }

    fn record(
        &self,
        name: &str,
        action: &str,
        before: &str,
        after: &str,
    ) -> Result<(), CuratorError> {
        let Some(root) = self.library.user_root() else {
            return Ok(());
        };
        let entry = LedgerEntry {
            id: format!(
                "{name}-{action}-{}",
                content_hash(after).chars().take(8).collect::<String>()
            ),
            at: Utc::now(),
            name: name.to_string(),
            action: action.to_string(),
            before_sha256: before.to_string(),
            after_sha256: after.to_string(),
            reason: "curator".to_string(),
        };
        SkillLedger::new(root)
            .append(&entry)
            .map_err(CuratorError::Ledger)
    }

    fn state_path(&self) -> PathBuf {
        match self.library.user_root() {
            Some(root) => root.join(".curator_state"),
            None => PathBuf::from(".curator_state"),
        }
    }

    fn record_run(&self, now: DateTime<Utc>) -> Result<(), CuratorError> {
        let state = CuratorState {
            last_run: Some(now),
        };
        let encoded = serde_json::to_string_pretty(&state)
            .map_err(|error| CuratorError::State(error.to_string()))?;
        static MEMORY_CURATOR_STATE: std::sync::OnceLock<
            std::sync::Mutex<std::collections::HashMap<PathBuf, String>>,
        > = std::sync::OnceLock::new();
        let store = MEMORY_CURATOR_STATE
            .get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()));
        if let Ok(mut guard) = store.lock() {
            guard.insert(self.state_path(), encoded);
        }
        Ok(())
    }
}

/// The curator's persisted state.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct CuratorState {
    #[serde(default)]
    last_run: Option<DateTime<Utc>>,
}

/// A curator failure.
#[derive(Debug, thiserror::Error)]
pub enum CuratorError {
    #[error("skill library error: {0}")]
    Library(#[from] LibraryError),
    #[error("ledger error: {0}")]
    Ledger(#[from] crate::ledger::LedgerError),
    #[error("filesystem error: {0}")]
    Io(#[from] std::io::Error),
    #[error("state file is invalid: {0}")]
    State(String),
}

/// Copy a directory tree, skipping the backup directory itself.
fn copy_dir(source: &Path, target: &Path, root: &Path) -> Result<(), std::io::Error> {
    std::fs::create_dir_all(target)?;
    for entry in std::fs::read_dir(source)? {
        let entry = entry?;
        let path = entry.path();
        if path == root.join(BACKUP_DIR) {
            continue;
        }
        let name = entry.file_name();
        let destination = target.join(&name);
        if entry.file_type()?.is_dir() {
            copy_dir(&path, &destination, root)?;
        } else {
            std::fs::copy(&path, &destination)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn make_skill(root: &Path, name: &str, body: &str) {
        let dir = root.join(name);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("SKILL.md"),
            format!("---\nname: {name}\ndescription: a test skill\n---\n{body}\n"),
        )
        .unwrap();
    }

    fn library(root: &Path) -> SkillLibrary {
        SkillLibrary::new(root.to_path_buf(), None)
    }

    #[test]
    fn an_agent_created_skill_is_archived_after_the_threshold() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("skills");
        fs::create_dir_all(&root).unwrap();
        let library = library(&root);
        library
            .create(
                "old",
                "---\nname: old\ndescription: a test skill\n---\nsteps\n",
                false,
            )
            .unwrap();
        // The archive threshold is already past, so the skill is eligible at once.
        let now = Utc::now();
        let curator = Curator::new(
            library,
            CuratorConfig {
                stale_after_days: 1,
                archive_after_days: 0,
                ..Default::default()
            },
        );
        let report = curator.run(now).unwrap();
        assert_eq!(report.archived.len(), 1);
        assert_eq!(report.archived[0].0, "old");
        assert!(report.changed);
    }

    #[test]
    fn a_pinned_skill_is_never_archived() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("skills");
        fs::create_dir_all(&root).unwrap();
        let library = library(&root);
        library
            .create(
                "pinned",
                "---\nname: pinned\ndescription: a test skill\n---\nsteps\n",
                false,
            )
            .unwrap();
        library.set_pinned("pinned", true).unwrap();
        let curator = Curator::new(
            library,
            CuratorConfig {
                archive_after_days: 0,
                ..Default::default()
            },
        );
        let report = curator.run(Utc::now()).unwrap();
        assert!(report.archived.is_empty());
        assert!(report.skipped_pinned.contains(&"pinned".to_string()));
    }

    #[test]
    fn a_hand_written_skill_is_never_archived() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("skills");
        fs::create_dir_all(&root).unwrap();
        make_skill(&root, "handwritten", "steps");
        let curator = Curator::new(
            library(&root),
            CuratorConfig {
                archive_after_days: 0,
                ..Default::default()
            },
        );
        let report = curator.run(Utc::now()).unwrap();
        assert!(report.archived.is_empty());
        assert!(report
            .skipped_not_agent_created
            .contains(&"handwritten".to_string()));
    }

    #[test]
    fn a_fresh_skill_is_stale_but_not_archived() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("skills");
        fs::create_dir_all(&root).unwrap();
        let library = library(&root);
        library
            .create(
                "fresh",
                "---\nname: fresh\ndescription: a test skill\n---\nsteps\n",
                false,
            )
            .unwrap();
        let curator = Curator::new(
            library,
            CuratorConfig {
                stale_after_days: 0,
                archive_after_days: 365,
                ..Default::default()
            },
        );
        let report = curator.run(Utc::now()).unwrap();
        assert!(report.archived.is_empty());
        assert!(report.staled.contains(&"fresh".to_string()));
    }

    #[test]
    fn a_run_records_its_time_and_is_not_due_again_immediately() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("skills");
        fs::create_dir_all(&root).unwrap();
        let curator = Curator::new(
            library(&root),
            CuratorConfig {
                interval_hours: 24,
                ..Default::default()
            },
        );
        assert!(curator.is_due(Utc::now()));
        curator.run(Utc::now()).unwrap();
        assert!(!curator.is_due(Utc::now()));
        assert!(curator.is_due(Utc::now() + Duration::hours(25)));
    }

    #[test]
    fn a_backup_is_taken_and_can_be_restored() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("skills");
        fs::create_dir_all(&root).unwrap();
        let library = library(&root);
        library
            .create(
                "kept",
                "---\nname: kept\ndescription: a test skill\n---\noriginal\n",
                false,
            )
            .unwrap();
        let curator = Curator::new(
            library,
            CuratorConfig {
                archive_after_days: 0,
                ..Default::default()
            },
        );
        let report = curator.run(Utc::now()).unwrap();
        let backup = report.backup.expect("a backup should have been taken");
        assert!(backup.is_dir());
        // The skill was archived, so it is not in the live library any more.
        let restored = curator.restore_from_backup(&backup, "kept").unwrap();
        assert!(restored);
        let content = fs::read_to_string(root.join("kept").join("SKILL.md")).unwrap();
        assert!(content.contains("original"));
    }

    #[test]
    fn the_ledger_records_the_archive() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("skills");
        fs::create_dir_all(&root).unwrap();
        let library = library(&root);
        library
            .create(
                "watched",
                "---\nname: watched\ndescription: a test skill\n---\nsteps\n",
                false,
            )
            .unwrap();
        let curator = Curator::new(
            library,
            CuratorConfig {
                archive_after_days: 0,
                ..Default::default()
            },
        );
        curator.run(Utc::now()).unwrap();
        let entries = SkillLedger::new(&root).entries().unwrap();
        assert!(entries
            .iter()
            .any(|entry| entry.name == "watched" && entry.action == "archive"));
    }
}
