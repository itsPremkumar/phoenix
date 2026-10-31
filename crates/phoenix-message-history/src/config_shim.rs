//! Local stand-ins for the `codex-config` types this crate reads.
//!
//! Upstream `message-history` imported `History` and `HistoryPersistence` from
//! the config crate. That crate is not part of this port, so the minimal shape
//! the code actually consumes is reproduced here. When Phoenix's configuration
//! layer adopts this crate, replace these with the real config types.

/// Whether message history persists to disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HistoryPersistence {
    /// History entries are appended to the history file.
    #[default]
    SaveAll,
    /// History persistence is disabled; entries are silently skipped.
    None,
}

/// The subset of history configuration this crate consumes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct History {
    /// Whether entries are persisted.
    pub persistence: HistoryPersistence,
    /// Soft/hard byte cap applied to the history file.
    pub max_bytes: Option<usize>,
}

impl Default for History {
    fn default() -> Self {
        Self {
            persistence: HistoryPersistence::SaveAll,
            max_bytes: None,
        }
    }
}
