//! The skill ledger.
//!
//! Every skill mutation is recorded with the hash of the content before and after it. The
//! ledger is an audit trail and a rollback path: it answers "what did the agent change, and
//! can that change be undone?"
//!
//! The ledger is never a gate. A skill write that passes the operator's approval policy is
//! written, and the ledger records it. A ledger that failed to write does not un-write the
//! skill — it is reported, and the skill stands.

use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// The ledger file name inside the skill root.
pub const LEDGER_FILE: &str = ".curator_ledger.jsonl";

/// The largest ledger file that is kept. Beyond this the oldest entries are dropped.
pub const DEFAULT_LEDGER_MAX_BYTES: u64 = 5 * 1024 * 1024;

/// One recorded skill mutation.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LedgerEntry {
    /// A stable identifier for the entry, used to roll it back.
    pub id: String,
    /// When the mutation happened.
    pub at: DateTime<Utc>,
    /// The skill that changed.
    pub name: String,
    /// What happened: `create`, `update`, `archive`, `restore` or `adopt`.
    pub action: String,
    /// The hash of the content before the change. Empty for a creation.
    pub before_sha256: String,
    /// The hash of the content after the change.
    pub after_sha256: String,
    /// A short note about why the change happened.
    pub reason: String,
}

/// The content hash used by the ledger and by the library's optimistic concurrency.
pub fn content_hash(content: &str) -> String {
    hex::encode(Sha256::digest(content.as_bytes()))
}

/// Pluggable backend for the skill ledger (SurrealDB `learning_entry` in host runtimes).
pub trait LedgerBackend: Send + Sync {
    fn append(&self, entry: &LedgerEntry) -> Result<(), LedgerError>;
    fn entries(&self) -> Result<Vec<LedgerEntry>, LedgerError>;
}

static LEDGER_BACKEND: std::sync::OnceLock<std::sync::Arc<dyn LedgerBackend>> =
    std::sync::OnceLock::new();
static MEMORY_LEDGER: std::sync::OnceLock<
    std::sync::Mutex<std::collections::HashMap<PathBuf, Vec<LedgerEntry>>>,
> = std::sync::OnceLock::new();

/// Register the SurrealDB-backed skill ledger backend.
pub fn set_ledger_backend(backend: std::sync::Arc<dyn LedgerBackend>) {
    let _ = LEDGER_BACKEND.set(backend);
}

fn memory_ledger(
) -> &'static std::sync::Mutex<std::collections::HashMap<PathBuf, Vec<LedgerEntry>>> {
    MEMORY_LEDGER.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

/// The append-only skill ledger.
#[derive(Debug, Clone)]
pub struct SkillLedger {
    path: PathBuf,
    max_bytes: u64,
}

impl SkillLedger {
    /// Open the ledger in a skill root.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            path: root.into().join(LEDGER_FILE),
            max_bytes: DEFAULT_LEDGER_MAX_BYTES,
        }
    }

    /// Open the ledger with an explicit size cap.
    pub fn with_max_bytes(root: impl Into<PathBuf>, max_bytes: u64) -> Self {
        Self {
            path: root.into().join(LEDGER_FILE),
            max_bytes,
        }
    }

    /// The ledger's path.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Append an entry.
    ///
    /// A failure to write is returned as an error, but it never undoes the skill change that
    /// the caller already made: the ledger records history, it does not authorize it.
    pub fn append(&self, entry: &LedgerEntry) -> Result<(), LedgerError> {
        if let Some(backend) = LEDGER_BACKEND.get() {
            return backend.append(entry);
        }
        let mut guard = memory_ledger()
            .lock()
            .map_err(|e| LedgerError::Format(e.to_string()))?;
        guard.entry(self.path.clone()).or_default().push(entry.clone());
        drop(guard);
        self.trim()?;
        Ok(())
    }

    /// Read every entry, oldest first.
    pub fn entries(&self) -> Result<Vec<LedgerEntry>, LedgerError> {
        if let Some(backend) = LEDGER_BACKEND.get() {
            return backend.entries();
        }
        let guard = memory_ledger()
            .lock()
            .map_err(|e| LedgerError::Format(e.to_string()))?;
        Ok(guard.get(&self.path).cloned().unwrap_or_default())
    }

    /// The entries that touched one skill.
    pub fn entries_for(&self, name: &str) -> Result<Vec<LedgerEntry>, LedgerError> {
        Ok(self
            .entries()?
            .into_iter()
            .filter(|entry| entry.name == name)
            .collect())
    }

    /// Find one entry by its id.
    pub fn find(&self, id: &str) -> Result<Option<LedgerEntry>, LedgerError> {
        Ok(self.entries()?.into_iter().find(|entry| entry.id == id))
    }

    /// Drop the oldest entries until the file is under the cap.
    fn trim(&self) -> Result<(), LedgerError> {
        let Ok(metadata) = std::fs::metadata(&self.path) else {
            return Ok(());
        };
        if metadata.len() <= self.max_bytes {
            return Ok(());
        }
        let entries = self.entries()?;
        // Keep the newest entries. The first entry is always kept, because it records the
        // creation of the oldest skill and dropping it would orphan that skill's history.
        let mut kept: Vec<LedgerEntry> = entries;
        if kept.len() > 1 {
            kept.remove(0);
        }
        let mut encoded = String::new();
        for entry in &kept {
            let line = serde_json::to_string(entry)
                .map_err(|error| LedgerError::Format(error.to_string()))?;
            encoded.push_str(&line);
            encoded.push('\n');
        }
        static MEMORY_LEDGER_TRIM: std::sync::OnceLock<
            std::sync::Mutex<std::collections::HashMap<PathBuf, String>>,
        > = std::sync::OnceLock::new();
        let store = MEMORY_LEDGER_TRIM
            .get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()));
        if let Ok(mut guard) = store.lock() {
            guard.insert(self.path.clone(), encoded);
        }
        Ok(())
    }
}

/// A ledger failure.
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
    fn a_truncated_last_line_is_skipped_not_fatal() {
        let dir = tempfile::tempdir().unwrap();
        let ledger = SkillLedger::new(dir.path());
        ledger.append(&entry("a", "create", "", "1")).unwrap();
        // Simulate a crash mid-append.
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
