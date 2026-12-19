use std::path::{Path, PathBuf};

use chrono::{DateTime, Duration, Utc};
use phoenix_skills::{LibraryError, SkillLibrary};
use serde::{Deserialize, Serialize};

use crate::ledger::{content_hash, LedgerEntry, SkillLedger};

pub const BACKUP_DIR: &str = ".curator_backups";

pub const DEFAULT_INTERVAL_HOURS: i64 = 168;

pub const DEFAULT_STALE_AFTER_DAYS: i64 = 14;

pub const DEFAULT_ARCHIVE_AFTER_DAYS: i64 = 30;

pub const DEFAULT_BACKUP_KEEP: usize = 2;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CuratorConfig {
    pub interval_hours: i64,
    pub stale_after_days: i64,
    pub archive_after_days: i64,
    pub backup_keep: usize,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkillState {
    Active,
    Stale,
    Archived,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CuratorReport {
    pub staled: Vec<String>,
    pub archived: Vec<(String, String)>,
    pub skipped_pinned: Vec<String>,
    pub skipped_not_agent_created: Vec<String>,
    pub backup: Option<PathBuf>,
    pub changed: bool,
}

#[derive(Debug, Clone)]
pub struct Curator {
    library: SkillLibrary,
    config: CuratorConfig,
}

impl Curator {
    pub fn new(library: SkillLibrary, config: CuratorConfig) -> Self {
        Self { library, config }
    }

    pub fn config(&self) -> &CuratorConfig {
        &self.config
    }

    pub fn library(&self) -> &SkillLibrary {
        &self.library
    }

    pub fn is_due(&self, now: DateTime<Utc>) -> bool {
        match self.last_run() {
            Some(last) => now - last >= Duration::hours(self.config.interval_hours),
            None => true,
        }
    }

    pub fn last_run(&self) -> Option<DateTime<Utc>> {
        let path = self.state_path();
        let contents = std::fs::read_to_string(path).ok()?;
        let state: CuratorState = serde_json::from_str(&contents).ok()?;
        state.last_run
    }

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
        let path = self.state_path();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        std::fs::write(path, encoded)?;
        Ok(())
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct CuratorState {
    #[serde(default)]
    last_run: Option<DateTime<Utc>>,
}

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
    fn a_recorded_run_is_seen_by_a_new_curator_instance() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("skills");
        fs::create_dir_all(&root).unwrap();
        let config = CuratorConfig {
            interval_hours: 24,
            ..Default::default()
        };
        let now = Utc::now();
        Curator::new(library(&root), config.clone())
            .run(now)
            .unwrap();
        let restarted = Curator::new(library(&root), config);
        assert!(restarted.last_run().is_some());
        assert!(!restarted.is_due(now));
        assert!(restarted.is_due(now + Duration::hours(25)));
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
