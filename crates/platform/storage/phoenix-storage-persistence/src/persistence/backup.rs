//! Wire-only backup adapters for the persistence endpoint.
//!
//! Persistence does not own the canonical backup contract. The canonical
//! manifest, its row counts and its constants are defined in
//! `phoenix-storage-backup` and re-exported here under their historical aliases.
//! This crate owns only the legacy endpoint DTO and the conversion between the
//! two wire shapes; canonical validation and semantics stay in the backup crate.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

pub use phoenix_storage_backup::backup::{
    BackupManifest as CanonicalBackupManifest, BackupRowCounts as CanonicalBackupRowCounts,
    MANIFEST_VERSION as CANONICAL_MANIFEST_VERSION, SNAPSHOT_NAME as CANONICAL_SNAPSHOT_NAME,
};

/// Legacy endpoint manifest. Its JSON shape is part of the HTTP contract and
/// stays exactly as it was; only the conversion to the canonical wire shape is
/// adapted here.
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
/// is renamed, not recomputed; every field the canonical manifest owns is
/// carried across unchanged.
///
/// `backup_id` and `artifact_files_count` belong to the legacy endpoint only:
/// the canonical manifest is owned by `phoenix-storage-backup` and deliberately
/// has no identity or artifact-count fields, so those two values cannot be
/// represented in it.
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
        }
    }
}

/// Convert a canonical manifest back into the endpoint shape. Parsing the
/// creation timestamp can fail, hence `TryFrom` rather than `From`.
///
/// Canonical fields round-trip losslessly. `backup_id` is regenerated and
/// `artifact_files_count` defaults to zero because the canonical contract does
/// not carry endpoint-only identity or presentation counts.
impl TryFrom<&CanonicalBackupManifest> for BackupManifest {
    type Error = String;

    fn try_from(manifest: &CanonicalBackupManifest) -> Result<Self, Self::Error> {
        let created_at = DateTime::parse_from_rfc3339(&manifest.created_at)
            .map_err(|error| format!("invalid canonical manifest timestamp: {error}"))?
            .with_timezone(&Utc);
        Ok(Self {
            backup_id: format!("bkp_{}", uuid::Uuid::now_v7()),
            created_at,
            surrealdb_tables: manifest.row_counts.tables.keys().cloned().collect(),
            artifact_files_count: 0,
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
    use std::any::TypeId;

    fn legacy_manifest() -> BackupManifest {
        BackupManifest {
            backup_id: "bkp_01900000-0000-7000-8000-000000000001".into(),
            created_at: DateTime::parse_from_rfc3339("2026-01-02T03:04:05Z")
                .unwrap()
                .with_timezone(&Utc),
            surrealdb_tables: vec!["audit_event".into()],
            artifact_files_count: 7,
            total_bytes: 12_345,
            checksum_sha256: "f".repeat(64),
        }
    }

    #[test]
    fn canonical_aliases_name_the_backup_crate_types() {
        let canonical: phoenix_storage_backup::backup::BackupManifest =
            CanonicalBackupManifest::from(&legacy_manifest());
        let _alias_use: &CanonicalBackupManifest = &canonical;
        let counts: phoenix_storage_backup::backup::BackupRowCounts =
            CanonicalBackupRowCounts::default();
        let _counts_alias_use: &CanonicalBackupRowCounts = &counts;

        assert_eq!(
            TypeId::of::<CanonicalBackupManifest>(),
            TypeId::of::<phoenix_storage_backup::backup::BackupManifest>()
        );
        assert_eq!(
            TypeId::of::<CanonicalBackupRowCounts>(),
            TypeId::of::<phoenix_storage_backup::backup::BackupRowCounts>()
        );
        assert_eq!(
            CANONICAL_MANIFEST_VERSION,
            phoenix_storage_backup::backup::MANIFEST_VERSION
        );
        assert_eq!(
            CANONICAL_SNAPSHOT_NAME,
            phoenix_storage_backup::backup::SNAPSHOT_NAME
        );
    }

    #[test]
    fn canonical_conversion_renames_the_checksum_without_touching_it() {
        let manifest = BackupEngine::create_manifest(
            vec!["memory_item".into(), "audit_event".into()],
            3,
            4096,
            "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
        );
        let canonical = CanonicalBackupManifest::from(&manifest);

        assert_eq!(canonical.version, CANONICAL_MANIFEST_VERSION);
        assert_eq!(canonical.snapshot, CANONICAL_SNAPSHOT_NAME);
        assert_eq!(canonical.namespace, "");
        assert_eq!(canonical.database, "");
        assert_eq!(canonical.owner, "");
        assert_eq!(canonical.schema_revision, 1);
        assert_eq!(canonical.checksum, manifest.checksum_sha256);
        assert_eq!(canonical.bytes, manifest.total_bytes);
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
    fn canonical_round_trip_preserves_every_canonical_wire_field() {
        let manifest = legacy_manifest();
        let canonical = CanonicalBackupManifest::from(&manifest);
        let encoded = serde_json::to_string(&canonical).expect("canonical JSON");
        assert!(encoded.contains("\"checksum\""));
        assert!(!encoded.contains("checksum_sha256"));
        assert!(encoded.contains("\"row_counts\""));

        let decoded: phoenix_storage_backup::backup::BackupManifest =
            serde_json::from_str(&encoded).expect("decode");
        let _alias_use: &CanonicalBackupManifest = &decoded;
        assert_eq!(decoded, canonical, "canonical wire fields round-trip losslessly");

        let restored = BackupManifest::try_from(&decoded).expect("round trip");
        assert_eq!(restored.checksum_sha256, manifest.checksum_sha256);
        assert_eq!(restored.total_bytes, manifest.total_bytes);
        assert_eq!(restored.created_at, manifest.created_at);
        assert_eq!(restored.surrealdb_tables, manifest.surrealdb_tables);
        // Endpoint-only fields are not part of the canonical contract and are
        // deliberately regenerated/defaulted on the way back.
        assert!(restored.backup_id.starts_with("bkp_"));
        assert_eq!(restored.artifact_files_count, 0);
    }

    #[test]
    fn endpoint_json_shape_is_unchanged() {
        let value = serde_json::to_value(legacy_manifest()).expect("endpoint JSON");
        let object = value.as_object().expect("endpoint manifest is an object");
        for key in [
            "backup_id",
            "created_at",
            "surrealdb_tables",
            "artifact_files_count",
            "total_bytes",
            "checksum_sha256",
        ] {
            assert!(object.contains_key(key), "endpoint must keep `{key}`");
        }
        assert_eq!(object.len(), 6, "no endpoint field was added or removed");
    }

    #[test]
    fn an_invalid_canonical_timestamp_is_rejected_not_defaulted() {
        let mut canonical = CanonicalBackupManifest::from(&legacy_manifest());
        canonical.created_at = "not-a-time".into();
        assert!(BackupManifest::try_from(&canonical).is_err());
    }
}
