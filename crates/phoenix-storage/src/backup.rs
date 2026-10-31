//! Recovered backend-neutral contracts; no database implementation.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupManifest {
    pub version: u32,
    pub snapshot: String,
    pub schema_version: i64,
    pub bytes: u64,
    pub checksum: String,
    pub created_at: String,
}

pub const MANIFEST_NAME: &str = "manifest.json";

pub const MANIFEST_VERSION: u32 = 1;

/// The removed file-database restore path is not a fallback for SurrealDB.
pub fn restore_database(
    _backup: &std::path::Path,
    _target: &std::path::Path,
) -> phoenix_core::Result<BackupManifest> {
    Err(phoenix_core::PhoenixError::Unavailable(
        "legacy file-database restoration is removed; use the SurrealDB backup/restore command"
            .into(),
    ))
}
