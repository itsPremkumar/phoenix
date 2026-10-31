//! Transcript restore options, identifier remapping, and outcome reports.

pub const RESTORABLE_VERSIONS: &[&str] = &["1.0.0"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoreOptions {
    pub dry_run: bool,
    pub title_prefix: Option<String>,
}

impl Default for RestoreOptions {
    fn default() -> Self {
        Self {
            dry_run: false,
            title_prefix: Some("Restored".to_string()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde :: Serialize)]
pub struct RestoreReport {
    pub thread_id: String,
    pub messages_restored: usize,
    pub messages_skipped: usize,
    pub dry_run: bool,
    pub degraded: Vec<String>,
}
