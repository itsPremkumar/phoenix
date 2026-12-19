use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const LEDGER_FILE: &str = ".curator_ledger.jsonl";

pub const DEFAULT_LEDGER_MAX_BYTES: u64 = 5 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LedgerEntry {
    pub id: String,
    pub at: DateTime<Utc>,
    pub name: String,
    pub action: String,
    pub before_sha256: String,
    pub after_sha256: String,
    pub reason: String,
}

pub fn content_hash(content: &str) -> String {
    hex::encode(Sha256::digest(content.as_bytes()))
}

pub trait LedgerBackend: Send + Sync {
    fn append(&self, entry: &LedgerEntry) -> Result<(), LedgerError>;
    fn entries(&self) -> Result<Vec<LedgerEntry>, LedgerError>;
}

static LEDGER_BACKEND: std::sync::OnceLock<std::sync::Arc<dyn LedgerBackend>> =
    std::sync::OnceLock::new();

pub fn set_ledger_backend(backend: std::sync::Arc<dyn LedgerBackend>) {
    let _ = LEDGER_BACKEND.set(backend);
}

#[derive(Debug, Clone)]
pub struct SkillLedger {
    path: PathBuf,
    max_bytes: u64,
}

impl SkillLedger {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            path: root.into().join(LEDGER_FILE),
            max_bytes: DEFAULT_LEDGER_MAX_BYTES,
        }
    }

    pub fn with_max_bytes(root: impl Into<PathBuf>, max_bytes: u64) -> Self {
        Self {
            path: root.into().join(LEDGER_FILE),
            max_bytes,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn append(&self, entry: &LedgerEntry) -> Result<(), LedgerError> {
        if let Some(backend) = LEDGER_BACKEND.get() {
            return backend.append(entry);
        }
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let line = serde_json::to_string(entry)
            .map_err(|error| LedgerError::Format(error.to_string()))?;
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        use std::io::Write;
        writeln!(file, "{line}")?;
        drop(file);
        self.trim()
    }

    pub fn entries(&self) -> Result<Vec<LedgerEntry>, LedgerError> {
        if let Some(backend) = LEDGER_BACKEND.get() {
            return backend.entries();
        }
        let contents = match std::fs::read_to_string(&self.path) {
            Ok(contents) => contents,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error.into()),
        };
        let lines: Vec<&str> = contents
            .lines()
            .filter(|line| !line.trim().is_empty())
            .collect();
        let mut entries = Vec::new();
        for (index, line) in lines.iter().enumerate() {
            match serde_json::from_str::<LedgerEntry>(line) {
                Ok(entry) => entries.push(entry),
                // A truncated last line is expected after a crash mid-append.
                Err(_) if index + 1 == lines.len() => continue,
                Err(error) => return Err(LedgerError::Format(error.to_string())),
            }
        }
        Ok(entries)
    }

    pub fn entries_for(&self, name: &str) -> Result<Vec<LedgerEntry>, LedgerError> {
        Ok(self
            .entries()?
            .into_iter()
            .filter(|entry| entry.name == name)
            .collect())
    }

    pub fn find(&self, id: &str) -> Result<Option<LedgerEntry>, LedgerError> {
        Ok(self.entries()?.into_iter().find(|entry| entry.id == id))
    }

    fn trim(&self) -> Result<(), LedgerError> {
        let Ok(metadata) = std::fs::metadata(&self.path) else {
            return Ok(());
        };
        if metadata.len() <= self.max_bytes {
            return Ok(());
        }
        let mut kept = self.entries()?;
        let mut encoded = encode_entries(&kept)?;
        while encoded.len() as u64 > self.max_bytes && kept.len() > 1 {
            kept.remove(0);
            encoded = encode_entries(&kept)?;
        }
        std::fs::write(&self.path, encoded)?;
        Ok(())
    }
}

fn encode_entries(entries: &[LedgerEntry]) -> Result<String, LedgerError> {
    let mut encoded = String::new();
    for entry in entries {
        let line = serde_json::to_string(entry)
            .map_err(|error| LedgerError::Format(error.to_string()))?;
        encoded.push_str(&line);
        encoded.push('\n');
    }
    Ok(encoded)
}

#[derive(Debug, thiserror::Error)]
pub enum LedgerError {
    #[error("filesystem error: {0}")]
    Io(#[from] std::io::Error),
    #[error("ledger entry is malformed: {0}")]
    Format(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, action: &str, before: &str, after: &str) -> LedgerEntry {
        LedgerEntry {
            id: format!("{name}-{action}-{}", content_hash(after)[..8].to_string()),
            at: Utc::now(),
            name: name.to_string(),
            action: action.to_string(),
            before_sha256: before.to_string(),
            after_sha256: after.to_string(),
            reason: "test".to_string(),
        }
    }

    #[test]
    fn an_entry_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let ledger = SkillLedger::new(dir.path());
        ledger.append(&entry("demo", "create", "", "abc")).unwrap();
        let entries = ledger.entries().unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "demo");
        assert_eq!(entries[0].action, "create");
        assert_eq!(entries[0].after_sha256, "abc");
    }

    #[test]
    fn the_entries_are_appended_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let ledger = SkillLedger::new(dir.path());
        ledger.append(&entry("a", "create", "", "1")).unwrap();
        ledger.append(&entry("b", "create", "", "2")).unwrap();
        let entries = ledger.entries().unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].name, "a");
        assert_eq!(entries[1].name, "b");
    }

    #[test]
    fn the_entries_for_one_skill_are_filtered() {
        let dir = tempfile::tempdir().unwrap();
        let ledger = SkillLedger::new(dir.path());
        ledger.append(&entry("a", "create", "", "1")).unwrap();
        ledger.append(&entry("b", "create", "", "2")).unwrap();
        ledger.append(&entry("a", "update", "1", "3")).unwrap();
        let entries = ledger.entries_for("a").unwrap();
        assert_eq!(entries.len(), 2);
    }

    #[test]
    fn an_entry_can_be_found_by_id() {
        let dir = tempfile::tempdir().unwrap();
        let ledger = SkillLedger::new(dir.path());
        let recorded = entry("a", "create", "", "1");
        ledger.append(&recorded).unwrap();
        let found = ledger.find(&recorded.id).unwrap().unwrap();
        assert_eq!(found.name, "a");
        assert!(ledger.find("nope").unwrap().is_none());
    }

    #[test]
    fn a_missing_ledger_reads_as_empty() {
        let dir = tempfile::tempdir().unwrap();
        let ledger = SkillLedger::new(dir.path());
        assert!(ledger.entries().unwrap().is_empty());
    }

    #[test]
    fn the_size_bound_drops_the_oldest_entries() {
        let dir = tempfile::tempdir().unwrap();
        let ledger = SkillLedger::with_max_bytes(dir.path(), 400);
        for index in 0..5 {
            ledger
                .append(&entry("demo", "update", "", &format!("after-{index}")))
                .unwrap();
        }
        let entries = ledger.entries().unwrap();
        assert!(entries.len() < 5, "the bound must drop old entries");
        assert_eq!(
            entries.last().map(|entry| entry.after_sha256.as_str()),
            Some("after-4")
        );
        let bytes = std::fs::metadata(ledger.path()).unwrap().len();
        assert!(bytes <= 400 || entries.len() == 1);
    }

    #[test]
    fn a_truncated_last_line_is_skipped_not_fatal() {
        let dir = tempfile::tempdir().unwrap();
        let ledger = SkillLedger::new(dir.path());
        ledger.append(&entry("a", "create", "", "1")).unwrap();
        let mut contents = std::fs::read_to_string(ledger.path()).unwrap();
        contents.push_str("{\"id\":\"half\"");
        std::fs::write(ledger.path(), contents).unwrap();
        let entries = ledger.entries().unwrap();
        assert_eq!(entries.len(), 1);
    }

    #[test]
    fn the_content_hash_is_stable() {
        assert_eq!(content_hash("hello"), content_hash("hello"));
        assert_ne!(content_hash("hello"), content_hash("world"));
        assert_eq!(content_hash("hello").len(), 64);
    }
}
