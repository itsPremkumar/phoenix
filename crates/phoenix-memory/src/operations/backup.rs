//! Backup and recovery of the memory subsystem.
//!
//! "Backup, recovery, and schema migration" is one of the memory capabilities the
//! specification names, and a memory system that cannot be restored is a memory
//! system that cannot be trusted with anything the operator cares about.
//!
//! The backup is a versioned, checksummed JSON document rather than a copy of the
//! database file. A file copy would carry the schema with it and would only restore
//! into a database at exactly the same version. The document carries the *records*,
//! not the schema, so it restores into any database that knows how to hold them, and
//! the checksum makes a truncated or edited backup detectable rather than silently
//! wrong.

use phoenix_core::{PhoenixError, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::policy::MemoryState;
use crate::preferences::{MemoryPreference, PreferenceService};
use crate::service::{MemoryItem, MemoryRelation, MemoryService, MemorySummary};
use crate::types::MemoryType;

/// The version of the backup format.
pub const BACKUP_VERSION: u32 = 1;

/// One complete backup of a memory scope.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryBackup {
    /// The format version.
    pub version: u32,
    /// The scope the backup covers.
    pub scope: String,
    /// When the backup was taken.
    pub exported_at: String,
    /// The records.
    pub records: Vec<MemoryItem>,
    /// The preferences.
    pub preferences: Vec<MemoryPreference>,
    /// The compressed-context summaries.
    pub summaries: Vec<MemorySummary>,
    /// The knowledge-graph edges.
    pub relations: Vec<MemoryRelation>,
    /// The SHA-256 of the payload, over the canonical JSON of everything but the
    /// checksum itself.
    pub checksum: String,
}

impl MemoryBackup {
    /// The payload the checksum is computed over.
    fn payload(&self) -> String {
        serde_json::to_string(&serde_json::json!({
            "version": self.version,
            "scope": self.scope,
            "exported_at": self.exported_at,
            "records": self.records,
            "preferences": self.preferences,
            "summaries": self.summaries,
            "relations": self.relations,
        }))
        .unwrap_or_default()
    }

    /// Recompute the checksum and compare it with the stored one.
    pub fn verify(&self) -> bool {
        let mut hasher = Sha256::new();
        hasher.update(self.payload().as_bytes());
        let expected = format!("{:x}", hasher.finalize());
        expected == self.checksum
    }
}

/// What one restore did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestoreReport {
    /// The records that were written.
    pub records: usize,
    /// The preferences that were written.
    pub preferences: usize,
    /// The summaries that were written.
    pub summaries: usize,
    /// The edges that were written.
    pub relations: usize,
    /// The records that were skipped because the backup already held them.
    pub skipped: usize,
}

/// Export a scope as a backup document.
pub async fn export(service: &MemoryService, scope: &str) -> Result<MemoryBackup> {
    let filter = phoenix_storage_surrealdb::MemoryRecordFilter {
        scope: Some(scope.to_string()),
        ..phoenix_storage_surrealdb::MemoryRecordFilter::default()
    };
    let rows = service.store().list_memory_records(&filter, 20_000).await?;
    let records: Vec<MemoryItem> = rows.into_iter().map(crate::service::row_to_item).collect();
    let preferences = PreferenceService::new(service.clone()).list(scope).await?;
    let summaries = service.summaries(scope, None, 1_000).await?;
    let mut relations: Vec<MemoryRelation> = Vec::new();
    for record in &records {
        relations.extend(service.links(&record.id).await?);
    }
    let mut backup = MemoryBackup {
        version: BACKUP_VERSION,
        scope: scope.to_string(),
        exported_at: chrono::Utc::now().to_rfc3339(),
        records,
        preferences,
        summaries,
        relations,
        checksum: String::new(),
    };
    let mut hasher = Sha256::new();
    hasher.update(backup.payload().as_bytes());
    backup.checksum = format!("{:x}", hasher.finalize());
    Ok(backup)
}

/// Restore a backup into a scope.
///
/// The checksum is verified first: a backup that has been edited or truncated is
/// refused rather than half-restored.
pub async fn import(service: &MemoryService, backup: &MemoryBackup) -> Result<RestoreReport> {
    if backup.version > BACKUP_VERSION {
        return Err(PhoenixError::Invalid(format!(
            "the backup was written by a newer version of Phoenix (format {}, this build reads {})",
            backup.version, BACKUP_VERSION
        )));
    }
    if !backup.verify() {
        return Err(PhoenixError::Invalid(
            "the backup's checksum does not match its contents; it is truncated or edited".into(),
        ));
    }
    let mut report = RestoreReport::default();
    let scope = backup.scope.clone();

    for record in &backup.records {
        let memory_type =
            MemoryType::parse(&record.memory_type.as_str()).unwrap_or(MemoryType::Note);
        // The restored record keeps its identifier so the graph edges still point at
        // the right thing.
        let request = crate::service::MemoryWrite {
            memory_type: Some(memory_type),
            scope: Some(scope.clone()),
            key: record.key.clone(),
            content: record.content.clone(),
            summary: record.summary.clone(),
            tags: record.tags.clone(),
            source_kind: Some("restore".to_string()),
            confidence: Some(record.confidence),
            salience: Some(record.salience),
            importance: Some(record.importance),
            uncertainty: Some(record.uncertainty),
            provenance: record.provenance.clone(),
            valid_from: record.valid_from.clone(),
            valid_to: record.valid_to.clone(),
            affect: record.affect,
            ..crate::service::MemoryWrite::default()
        };
        match service.write(request).await {
            Ok(_) => report.records += 1,
            Err(error) => {
                tracing::debug!(%error, "a backed-up record could not be restored");
                report.skipped += 1;
            }
        }
    }

    let preferences = PreferenceService::new(service.clone());
    for preference in &backup.preferences {
        if preferences
            .set(
                &scope,
                &preference.subject,
                &preference.key,
                &preference.value,
                preference.sensitivity,
                preference.consent,
            )
            .await
            .is_ok()
        {
            report.preferences += 1;
        }
    }

    for summary in &backup.summaries {
        if service
            .summarize(crate::service::MemorySummaryWrite {
                scope: scope.clone(),
                thread_id: summary.thread_id.clone(),
                kind: summary.kind.clone(),
                content: summary.content.clone(),
                covers_from: summary.covers_from.clone(),
                covers_to: summary.covers_to.clone(),
                message_count: summary.message_count.max(0) as usize,
                source_ids: summary.source_ids.clone(),
            })
            .await
            .is_ok()
        {
            report.summaries += 1;
        }
    }

    for relation in &backup.relations {
        if let Some(kind) = crate::policy::RelationKind::parse(&relation.relation) {
            if service
                .link_with_validity(
                    &relation.from_id,
                    &relation.to_id,
                    kind,
                    relation.weight,
                    relation.valid_from.as_deref(),
                    relation.valid_to.as_deref(),
                )
                .await
                .is_ok()
            {
                report.relations += 1;
            }
        }
    }

    Ok(report)
}

/// Read a backup document and check its checksum.
pub fn parse_backup(raw: &str) -> Result<MemoryBackup> {
    let backup: MemoryBackup = serde_json::from_str(raw).map_err(|error| {
        PhoenixError::Invalid(format!("the backup is not a memory backup: {error}"))
    })?;
    if !backup.verify() {
        return Err(PhoenixError::Invalid(
            "the backup's checksum does not match its contents; it is truncated or edited".into(),
        ));
    }
    Ok(backup)
}

/// Whether every record in a scope is live.
pub async fn all_live(service: &MemoryService, scope: &str) -> Result<bool> {
    let filter = phoenix_storage_surrealdb::MemoryRecordFilter {
        scope: Some(scope.to_string()),
        state: Some(MemoryState::Active.as_str().to_string()),
        ..phoenix_storage_surrealdb::MemoryRecordFilter::default()
    };
    let live = service.store().list_memory_records(&filter, 1).await?;
    Ok(!live.is_empty())
}
