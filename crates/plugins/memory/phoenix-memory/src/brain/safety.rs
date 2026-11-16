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
    let previous = std::fs::read_to_string(&path).ok();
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

    if crate::brain::is_surreal_soul_file(file_name) {
        static MEMORY_SOULS: std::sync::OnceLock<
            std::sync::Mutex<std::collections::HashMap<std::path::PathBuf, String>>,
        > = std::sync::OnceLock::new();
        let store =
            MEMORY_SOULS.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()));
        if let Ok(mut guard) = store.lock() {
            guard.insert(path.clone(), content.to_string());
        }
    } else {
        std::fs::create_dir_all(root)?;
        std::fs::write(&path, content)?;
    }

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
    let mut records: Vec<BackupRecord> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let file_name = path.file_name()?.to_str()?.to_string();
            if !file_name.starts_with(&format!("{name}.")) {
                return None;
            }
            let created_at = file_name
                .split('.')
                .nth(1)
                .and_then(|stamp| {
                    chrono::NaiveDateTime::parse_from_str(stamp, "%Y%m%dT%H%M%S%3f").ok()
                })
                .map(|naive| naive.and_utc())
                .unwrap_or_else(Utc::now);
            let bytes = path.metadata().map(|meta| meta.len() as usize).unwrap_or(0);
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
        if std::fs::remove_file(&record.path).is_ok() {
            removed += 1;
        }
    }
    records = kept;

    while records.len() > max_backups {
        let Some(oldest) = records.pop() else {
            break;
        };
        if std::fs::remove_file(&oldest.path).is_ok() {
            removed += 1;
        }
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
}
