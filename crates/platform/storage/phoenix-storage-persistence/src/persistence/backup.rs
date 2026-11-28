use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Wire shape of the canonical `phoenix_storage_backup::backup::BackupManifest`.
///
/// This crate cannot depend on `phoenix-storage-backup` in this lane (its
/// `Cargo.toml` is owned by another agent), so the canonical manifest is
/// mirrored here as a conversion seam instead of re-exported directly. The
/// legacy endpoint manifest below converts to/from this shape losslessly for
/// the fields it owns; `backup_id` and `checksum_sha256` map to `backup_id`
/// and `checksum` respectively.
pub const CANONICAL_MANIFEST_VERSION: u32 = 1;
pub const CANONICAL_SNAPSHOT_NAME: &str = "phoenix.surreal.dump";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CanonicalBackupRowCounts {
    #[serde(default)]
    pub tables: BTreeMap<String, u64>,
    #[serde(default)]
    pub captured: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CanonicalBackupManifest {
    pub version: u32,
    pub snapshot: String,
    pub namespace: String,
    pub database: String,
    pub owner: String,
    pub schema_revision: u32,
    pub bytes: u64,
    pub checksum: String,
    pub created_at: String,
    #[serde(default)]
    pub row_counts: CanonicalBackupRowCounts,
    /// Optional identity carried by the legacy persistence endpoint. The
    /// canonical manifest gains this field as part of the consolidation; the
    /// `#[serde(default)]` keeps older canonical JSON readable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup_id: Option<String>,
    /// Presentation-only count in the legacy endpoint. Canonical manifests do
    /// not carry it; it is kept on the adapter so the conversion round-trips.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artifact_files_count: Option<usize>,
}

impl Default for CanonicalBackupManifest {
    fn default() -> Self {
        Self {
            version: CANONICAL_MANIFEST_VERSION,
            snapshot: CANONICAL_SNAPSHOT_NAME.to_string(),
            namespace: String::new(),
            database: String::new(),
            owner: String::new(),
            schema_revision: 1,
            bytes: 0,
            checksum: String::new(),
            created_at: Utc::now().to_rfc3339(),
            row_counts: CanonicalBackupRowCounts::default(),
            backup_id: None,
            artifact_files_count: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupManifest {
    pub backup_id: String,
    pub created_at: DateTime<Utc>,
    pub surrealdb_tables: Vec<String>,
    pub artifact_files_count: usize,
    pub total_bytes: u64,
    pub checksum_sha256: String,
}

/// Convert the endpoint manifest into the canonical wire shape. The checksum
/// is renamed, not recomputed, and `backup_id` is preserved as the optional
/// canonical identity field.
impl From<&BackupManifest> for CanonicalBackupManifest {
    fn from(manifest: &BackupManifest) -> Self {
        Self {
            version: CANONICAL_MANIFEST_VERSION,
            snapshot: CANONICAL_SNAPSHOT_NAME.to_string(),
            namespace: String::new(),
            database: String::new(),
            owner: String::new(),
            schema_revision: 1,
            bytes: manifest.total_bytes,
            checksum: manifest.checksum_sha256.clone(),
            created_at: manifest.created_at.to_rfc3339(),
            row_counts: CanonicalBackupRowCounts {
                tables: manifest
                    .surrealdb_tables
                    .iter()
                    .cloned()
                    .map(|table| (table, 0_u64))
                    .collect(),
                captured: false,
            },
            backup_id: Some(manifest.backup_id.clone()),
            artifact_files_count: Some(manifest.artifact_files_count),
        }
    }
}

/// Convert a canonical manifest back into the endpoint shape. Parsing the
/// creation timestamp can fail, hence `TryFrom` rather than `From`.
impl TryFrom<&CanonicalBackupManifest> for BackupManifest {
    type Error = String;

    fn try_from(manifest: &CanonicalBackupManifest) -> Result<Self, Self::Error> {
        let created_at = DateTime::parse_from_rfc3339(&manifest.created_at)
            .map_err(|error| format!("invalid canonical manifest timestamp: {error}"))?
            .with_timezone(&Utc);
        Ok(Self {
            backup_id: manifest
                .backup_id
                .clone()
                .unwrap_or_else(|| format!("bkp_{}", uuid::Uuid::now_v7())),
            created_at,
            surrealdb_tables: manifest.row_counts.tables.keys().cloned().collect(),
            artifact_files_count: manifest.artifact_files_count.unwrap_or(0),
            total_bytes: manifest.bytes,
            checksum_sha256: manifest.checksum.clone(),
        })
    }
}

pub struct BackupEngine;

impl BackupEngine {
    pub fn create_manifest(
        tables: Vec<String>,
        artifacts_count: usize,
        total_bytes: u64,
        checksum: &str,
    ) -> BackupManifest {
        BackupManifest {
            backup_id: format!("bkp_{}", uuid::Uuid::now_v7()),
            created_at: Utc::now(),
            surrealdb_tables: tables,
            artifact_files_count: artifacts_count,
            total_bytes,
            checksum_sha256: checksum.to_string(),
        }
    }

    /// The same manifest expressed in the canonical wire shape.
    pub fn create_canonical_manifest(
        tables: Vec<String>,
        artifacts_count: usize,
        total_bytes: u64,
        checksum: &str,
    ) -> CanonicalBackupManifest {
        CanonicalBackupManifest::from(&Self::create_manifest(
            tables,
            artifacts_count,
            total_bytes,
            checksum,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_conversion_renames_the_checksum_without_touching_it() {
        let manifest = BackupEngine::create_manifest(
            vec!["memory_item".into(), "audit_event".into()],
            3,
            4096,
            "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
        );
        let canonical = CanonicalBackupManifest::from(&manifest);

        assert_eq!(canonical.checksum, manifest.checksum_sha256);
        assert_eq!(canonical.backup_id.as_deref(), Some(manifest.backup_id.as_str()));
        assert_eq!(canonical.bytes, manifest.total_bytes);
        assert_eq!(canonical.artifact_files_count, Some(manifest.artifact_files_count));
        assert_eq!(canonical.created_at, manifest.created_at.to_rfc3339());
        let mut expected_tables = manifest.surrealdb_tables.clone();
        expected_tables.sort();
        assert_eq!(
            canonical.row_counts.tables.keys().cloned().collect::<Vec<_>>(),
            expected_tables
        );
        assert!(!canonical.row_counts.captured, "no row counts were captured");
    }

    #[test]
    fn canonical_round_trip_preserves_identity_and_checksum() {
        let manifest = BackupManifest {
            backup_id: "bkp_01900000-0000-7000-8000-000000000001".into(),
            created_at: DateTime::parse_from_rfc3339("2026-01-02T03:04:05Z")
                .unwrap()
                .with_timezone(&Utc),
            surrealdb_tables: vec!["audit_event".into()],
            artifact_files_count: 7,
            total_bytes: 12_345,
            checksum_sha256: "f".repeat(64),
        };
        let canonical = CanonicalBackupManifest::from(&manifest);
        let encoded = serde_json::to_string(&canonical).expect("canonical JSON");
        assert!(encoded.contains("\"checksum\""));
        assert!(encoded.contains("\"backup_id\""));
        let decoded: CanonicalBackupManifest = serde_json::from_str(&encoded).expect("decode");
        let restored = BackupManifest::try_from(&decoded).expect("round trip");

        assert_eq!(restored.backup_id, manifest.backup_id);
        assert_eq!(restored.checksum_sha256, manifest.checksum_sha256);
        assert_eq!(restored.created_at, manifest.created_at);
        assert_eq!(restored.surrealdb_tables, manifest.surrealdb_tables);
        assert_eq!(restored.artifact_files_count, manifest.artifact_files_count);
        assert_eq!(restored.total_bytes, manifest.total_bytes);
    }

    #[test]
    fn an_invalid_canonical_timestamp_is_rejected_not_defaulted() {
        let mut canonical = CanonicalBackupManifest::default();
        canonical.created_at = "not-a-time".into();
        assert!(BackupManifest::try_from(&canonical).is_err());
    }
}
