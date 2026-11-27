use std::path::{Path, PathBuf};

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

use crate::brain::{BrainError, MAX_BRAIN_FILE_BYTES};

pub const DEFAULT_MAX_BACKUPS: usize = 5;

pub const DEFAULT_MAX_BACKUP_AGE_DAYS: u64 = 7;

pub const BACKUP_DIR: &str = ".backups";

#[derive(Debug, thiserror::Error)]
pub enum SafetyError {
    #[error("the brain file {0:?} is not allowed")]
    InvalidName(String),
    #[error("writing {name:?} would remove {removed} bytes; set `cleanup_intent` to confirm the removal")]
    ShrinkRefused { name: String, removed: usize },
    #[error("the brain file {0:?} is larger than the 262144-byte limit")]
    TooLarge(String),
    #[error("the brain file {0:?} is not valid UTF-8")]
    NotUtf8(String),
    #[error("{0}")]
    Io(String),
}

impl From<BrainError> for SafetyError {
    fn from(error: BrainError) -> Self {
        match error {
            BrainError::Io(message) => SafetyError::Io(message),
            other => SafetyError::Io(other.to_string()),
        }
    }
}

impl From<std::io::Error> for SafetyError {
    fn from(error: std::io::Error) -> Self {
        SafetyError::Io(error.to_string())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BackupRecord {
    pub name: String,
    pub path: PathBuf,
    pub created_at: DateTime<Utc>,
    pub bytes: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WriteOutcome {
    pub name: String,
    pub bytes: usize,
    pub digest: String,
    pub backup: Option<BackupRecord>,
    pub shrank: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WriteOptions {
    pub cleanup_intent: bool,
    pub backup: bool,
    pub max_backups: usize,
    pub max_backup_age_days: u64,
}

impl Default for WriteOptions {
    fn default() -> Self {
        Self {
            cleanup_intent: false,
            backup: true,
            max_backups: DEFAULT_MAX_BACKUPS,
            max_backup_age_days: DEFAULT_MAX_BACKUP_AGE_DAYS,
        }
    }
}

pub fn write_brain_file(
    root: &Path,
    name: &str,
    content: &str,
    options: WriteOptions,
) -> Result<WriteOutcome, SafetyError> {
    let file_name = name.trim();
    if file_name.is_empty()
        || file_name.contains('/')
        || file_name.contains('\\')
        || file_name.contains("..")
        || file_name.starts_with('.')
        || !file_name.to_ascii_lowercase().ends_with(".md")
    {
        return Err(SafetyError::InvalidName(name.to_string()));
    }
    if content.len() > MAX_BRAIN_FILE_BYTES {
        return Err(SafetyError::TooLarge(file_name.to_string()));
    }

    let path = root.join(file_name);
    // A missing file means "no previous version". Every other read failure
    // (permissions, invalid UTF-8, a directory at the target path) must be an
    // error: treating it as absence would silently discard a backup and report
    // an overwrite as an ordinary first write.
    let previous = match std::fs::read_to_string(&path) {
        Ok(text) => Some(text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => {
            return Err(SafetyError::Io(format!(
                "the existing brain file {file_name:?} could not be read: {error}"
            )))
        }
    };
    let previous_len = previous.as_ref().map(|text| text.len()).unwrap_or(0);
    let shrank = previous_len > content.len();

    if shrank && !options.cleanup_intent {
        return Err(SafetyError::ShrinkRefused {
            name: file_name.to_string(),
            removed: previous_len - content.len(),
        });
    }

    let backup = if options.backup && previous.is_some() {
        Some(take_backup(
            root,
            file_name,
            previous.as_deref().unwrap_or_default(),
        )?)
    } else {
        None
    };

    // Every brain file write must be durable. A previous version stored
    // SOUL.md/USER.md only in a process-local map and still returned Ok with a
    // digest, while every read path (load_brain_file, render_core) reads from
    // disk: the reported success and digest described bytes nobody could read
    // and that vanished on restart. Write all brain files through the same
    // durable path.
    std::fs::create_dir_all(root)?;
    std::fs::write(&path, content)?;

    if backup.is_some() {
        rotate_backups(
            root,
            file_name,
            options.max_backups,
            options.max_backup_age_days,
        )?;
    }

    Ok(WriteOutcome {
        name: file_name.to_string(),
        bytes: content.len(),
        digest: crate::brain::content_digest(content),
        backup,
        shrank,
    })
}

pub fn take_backup(root: &Path, name: &str, content: &str) -> Result<BackupRecord, SafetyError> {
    let directory = root.join(BACKUP_DIR);
    std::fs::create_dir_all(&directory)?;
    let stamp = Utc::now().format("%Y%m%dT%H%M%S%3f");
    let path = directory.join(format!("{name}.{stamp}.bak"));
    std::fs::write(&path, content)?;
    Ok(BackupRecord {
        name: name.to_string(),
        path,
        created_at: Utc::now(),
        bytes: content.len(),
    })
}

pub fn list_backups(root: &Path, name: &str) -> Vec<BackupRecord> {
    let directory = root.join(BACKUP_DIR);
    let Ok(entries) = std::fs::read_dir(&directory) else {
        return Vec::new();
    };
    let prefix = format!("{name}.");
    let mut records: Vec<BackupRecord> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let file_name = path.file_name()?.to_str()?.to_string();
            let rest = file_name.strip_prefix(&prefix)?;
            // Filenames are `{name}.{stamp}.bak`; `name` itself can contain a
            // dot (SOUL.md), so splitting on '.' and taking segment 1 used to
            // pick "md" and fall back to Utc::now() for every backup. That
            // invented a fresh creation time and made age-based rotation
            // impossible. An unparseable stamp is now excluded rather than
            // assigned a fabricated timestamp.
            let stamp = rest.strip_suffix(".bak")?;
            let created_at = chrono::NaiveDateTime::parse_from_str(stamp, "%Y%m%dT%H%M%S%3f")
                .ok()?
                .and_utc();
            let bytes = path.metadata().ok()?.len() as usize;
            Some(BackupRecord {
                name: name.to_string(),
                path,
                created_at,
                bytes,
            })
        })
        .collect();
    records.sort_by(|left, right| right.created_at.cmp(&left.created_at));
    records
}

pub fn rotate_backups(
    root: &Path,
    name: &str,
    max_backups: usize,
    max_backup_age_days: u64,
) -> Result<usize, SafetyError> {
    let mut records = list_backups(root, name);
    let mut removed = 0usize;
    let cutoff = Utc::now() - Duration::days(max_backup_age_days as i64);

    let (expired, kept): (Vec<BackupRecord>, Vec<BackupRecord>) = records
        .drain(..)
        .partition(|record| record.created_at < cutoff);
    for record in expired {
        std::fs::remove_file(&record.path)?;
        removed += 1;
    }
    records = kept;

    while records.len() > max_backups {
        let Some(oldest) = records.pop() else {
            break;
        };
        std::fs::remove_file(&oldest.path)?;
        removed += 1;
    }
    Ok(removed)
}

pub fn restore_backup(backup: &BackupRecord) -> Result<String, SafetyError> {
    let text = std::fs::read_to_string(&backup.path)?;
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn unique_suffix() -> String {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let sequence = COUNTER.fetch_add(1, Ordering::Relaxed);
        format!(
            "{}-{}-{}",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap_or_default(),
            sequence
        )
    }

    fn temp_root() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("phoenix-brain-safety-{}", unique_suffix()));
        fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    #[test]
    fn a_shrinking_write_is_refused_without_cleanup_intent() {
        let root = temp_root();
        fs::write(root.join("AGENTS.md"), "a long original body\n").unwrap();
        let error = write_brain_file(&root, "AGENTS.md", "short\n", WriteOptions::default())
            .expect_err("the shrink must be refused");
        assert!(matches!(error, SafetyError::ShrinkRefused { .. }));
        assert_eq!(
            fs::read_to_string(root.join("AGENTS.md")).unwrap(),
            "a long original body\n"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_shrinking_write_is_allowed_with_cleanup_intent() {
        let root = temp_root();
        fs::write(root.join("AGENTS.md"), "a long original body\n").unwrap();
        let outcome = write_brain_file(
            &root,
            "AGENTS.md",
            "short\n",
            WriteOptions {
                cleanup_intent: true,
                ..WriteOptions::default()
            },
        )
        .expect("written");
        assert!(outcome.shrank);
        assert_eq!(
            fs::read_to_string(root.join("AGENTS.md")).unwrap(),
            "short\n"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_growing_write_keeps_the_previous_contents_in_a_backup() {
        let root = temp_root();
        fs::write(root.join("AGENTS.md"), "first\n").unwrap();
        let outcome = write_brain_file(
            &root,
            "AGENTS.md",
            "first\nsecond\n",
            WriteOptions::default(),
        )
        .expect("written");
        let backup = outcome.backup.expect("a backup was taken");
        assert_eq!(fs::read_to_string(&backup.path).unwrap(), "first\n");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn the_backup_count_is_capped() {
        let root = temp_root();
        fs::write(root.join("AGENTS.md"), "0\n").unwrap();
        for index in 1..12 {
            write_brain_file(
                &root,
                "AGENTS.md",
                &format!("{index}\n"),
                WriteOptions {
                    max_backups: 3,
                    ..WriteOptions::default()
                },
            )
            .expect("written");
        }
        let backups = list_backups(&root, "AGENTS.md");
        assert!(backups.len() <= 3, "backups must be rotated");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_name_with_a_path_is_refused() {
        let root = temp_root();
        let error = write_brain_file(&root, "../evil.md", "x", WriteOptions::default())
            .expect_err("the path must be refused");
        assert!(matches!(error, SafetyError::InvalidName(_)));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn soul_files_are_persisted_not_only_held_in_a_process_local_map() {
        let root = temp_root();
        let outcome = write_brain_file(&root, "SOUL.md", "Be direct.\n", WriteOptions::default())
            .expect("the write must succeed");
        assert_eq!(
            fs::read_to_string(root.join("SOUL.md")).unwrap(),
            "Be direct.\n"
        );
        assert_eq!(
            crate::brain::load_brain_file(&root, "SOUL.md").unwrap(),
            "Be direct.\n",
            "the read path must see what the write reported"
        );
        assert_eq!(outcome.digest, crate::brain::content_digest("Be direct.\n"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn an_existing_file_that_cannot_be_read_is_an_error_not_an_absent_one() {
        let root = temp_root();
        fs::create_dir(root.join("CODE.md")).unwrap();
        let error = write_brain_file(&root, "CODE.md", "replacement\n", WriteOptions::default())
            .expect_err("an unreadable target must not be silently overwritten");
        assert!(matches!(error, SafetyError::Io(_)));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn backup_timestamps_come_from_the_filename_not_from_the_current_clock() {
        let root = temp_root();
        let directory = root.join(BACKUP_DIR);
        fs::create_dir_all(&directory).unwrap();
        let stamp = (Utc::now() - Duration::days(400)).format("%Y%m%dT%H%M%S%3f");
        let old = directory.join(format!("SOUL.md.{stamp}.bak"));
        fs::write(&old, "old").unwrap();
        fs::write(directory.join("SOUL.md.not-a-stamp.bak"), "unknown").unwrap();

        let backups = list_backups(&root, "SOUL.md");
        assert_eq!(
            backups.len(),
            1,
            "an unparseable stamp is unknown, not a freshly created backup"
        );
        assert_eq!(backups[0].path, old);
        assert!(
            backups[0].created_at < Utc::now() - Duration::days(300),
            "the timestamp must come from the filename, not from the current clock"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn age_based_rotation_removes_a_genuinely_old_backup() {
        let root = temp_root();
        let directory = root.join(BACKUP_DIR);
        fs::create_dir_all(&directory).unwrap();
        let stamp = (Utc::now() - Duration::days(400)).format("%Y%m%dT%H%M%S%3f");
        let old = directory.join(format!("CODE.md.{stamp}.bak"));
        fs::write(&old, "old").unwrap();
        let removed = rotate_backups(&root, "CODE.md", 5, 1).expect("rotation succeeds");
        assert!(removed >= 1, "a year-old backup is expired");
        assert!(!old.exists());
        let _ = fs::remove_dir_all(&root);
    }
}
