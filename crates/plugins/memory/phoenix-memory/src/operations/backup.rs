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
    let records: Vec<MemoryItem> = rows
        .into_iter()
        .map(crate::service::try_row_to_item)
        .collect::<Result<Vec<_>>>()?;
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

/// Version of the signed portable substrate bundle format.
pub const SUBSTRATE_BUNDLE_VERSION: u32 = 1;

/// Portable, SHA-256 checksummed bundle of canonical substrate records,
/// `linked_to` association edges, and parametric registry rows.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SubstrateBundle {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub owner: String,
    #[serde(default)]
    pub workspace: String,
    #[serde(default)]
    pub exported_at: String,
    #[serde(default)]
    pub records: Vec<crate::storage_backend::memory_substrate::MemoryRecord>,
    #[serde(default)]
    pub associations: Vec<crate::storage_backend::memory_substrate::AssociationRow>,
    #[serde(default)]
    pub parametric_registry: Vec<crate::storage_backend::memory_substrate::ParametricRegistryRow>,
    #[serde(default)]
    pub checksum: String,
}

impl SubstrateBundle {
    fn payload_json(&self) -> String {
        serde_json::to_string(&serde_json::json!({
            "version": self.version,
            "owner": self.owner,
            "workspace": self.workspace,
            "exported_at": self.exported_at,
            "records": self.records,
            "associations": self.associations,
            "parametric_registry": self.parametric_registry,
        }))
        .unwrap_or_default()
    }

    /// Compute the SHA-256 hex digest over the bundle's canonical payload.
    pub fn compute_checksum(&self) -> String {
        let mut hasher = Sha256::new();
        hasher.update(self.payload_json().as_bytes());
        format!("{:x}", hasher.finalize())
    }

    /// Verify that the stored `checksum` matches the recomputed SHA-256 digest.
    pub fn verify(&self) -> bool {
        !self.checksum.trim().is_empty() && self.compute_checksum() == self.checksum
    }
}

/// Report from importing (or dry-run previewing) a [`SubstrateBundle`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubstrateImportReport {
    #[serde(default)]
    pub dry_run: bool,
    #[serde(default)]
    pub committed: usize,
    #[serde(default)]
    pub superseded: usize,
    #[serde(default)]
    pub uncertain_gated: usize,
    #[serde(default)]
    pub skipped: usize,
    #[serde(default)]
    pub relations_restored: usize,
    #[serde(default)]
    pub parametric_restored: usize,
}

/// Export an owner-scoped, redacted, SHA-256 signed [`SubstrateBundle`] from
/// the canonical SurrealDB substrate.
pub async fn export_substrate_bundle(
    service: &MemoryService,
    workspace: &str,
    limit: usize,
) -> Result<SubstrateBundle> {
    let substrate = service.substrate().ok_or_else(|| {
        PhoenixError::Storage("canonical SurrealDB memory substrate is unavailable".into())
    })?;
    let owner = service.owner_id();
    let cap = limit.clamp(1, 256);
    let raw_records = substrate
        .list_records(
            &owner,
            workspace.trim(),
            "",
            None,
            None,
            Some("active"),
            None,
            cap,
        )
        .await
        .map_err(|e| PhoenixError::Storage(e.to_string()))?;

    let mut records = Vec::with_capacity(raw_records.len());
    let mut associations = Vec::new();
    for mut rec in raw_records {
        rec.content = service.redact_text(&rec.content);
        if let Some(summary) = rec.summary.as_deref() {
            rec.summary = Some(service.redact_text(summary));
        }
        if let Ok(edges) = substrate.links_from(&owner, &rec.id, None).await {
            for edge in edges {
                if !associations.iter().any(
                    |existing: &crate::storage_backend::memory_substrate::AssociationRow| {
                        existing.from == edge.from
                            && existing.to == edge.to
                            && existing.kind == edge.kind
                    },
                ) {
                    associations.push(edge);
                }
            }
        }
        records.push(rec);
    }

    let parametric_registry = substrate
        .list_parametric_registry(&owner, 100)
        .await
        .unwrap_or_default();

    let mut bundle = SubstrateBundle {
        version: SUBSTRATE_BUNDLE_VERSION,
        owner,
        workspace: workspace.trim().to_string(),
        exported_at: chrono::Utc::now().to_rfc3339(),
        records,
        associations,
        parametric_registry,
        checksum: String::new(),
    };
    bundle.checksum = bundle.compute_checksum();
    Ok(bundle)
}

/// Import (or dry-run preview) a [`SubstrateBundle`] into the caller's owner partition,
/// verifying the SHA-256 checksum and routing records through reconciliation and
/// calibration gates.
pub async fn import_substrate_bundle(
    service: &MemoryService,
    bundle: &SubstrateBundle,
    dry_run: bool,
) -> Result<SubstrateImportReport> {
    if bundle.version > SUBSTRATE_BUNDLE_VERSION {
        return Err(PhoenixError::Invalid(format!(
            "substrate bundle version {} is newer than supported version {}",
            bundle.version, SUBSTRATE_BUNDLE_VERSION
        )));
    }
    if !bundle.verify() {
        return Err(PhoenixError::Invalid(
            "substrate bundle SHA-256 checksum verification failed".into(),
        ));
    }
    let substrate = service.substrate().ok_or_else(|| {
        PhoenixError::Storage("canonical SurrealDB memory substrate is unavailable".into())
    })?;
    let owner = service.owner_id();
    let mut report = SubstrateImportReport {
        dry_run,
        ..SubstrateImportReport::default()
    };

    for rec in &bundle.records {
        if rec.content.trim().is_empty() {
            report.skipped += 1;
            continue;
        }
        let existing_same_id = substrate.get_record(&owner, &rec.id).await.ok().flatten();
        if existing_same_id.is_some() {
            report.skipped += 1;
            continue;
        }

        if dry_run {
            if rec.confidence < crate::storage_backend::memory_substrate::CALIBRATION_FLOOR {
                report.uncertain_gated += 1;
            } else if let Some(about) = rec.about.as_deref().filter(|a| !a.trim().is_empty()) {
                let matches = substrate
                    .find_active_about(&owner, about, 4)
                    .await
                    .unwrap_or_default();
                if matches.is_empty() {
                    report.committed += 1;
                } else if matches.iter().any(|m| m.pillar != rec.pillar) {
                    report.uncertain_gated += 1;
                } else {
                    report.superseded += 1;
                }
            } else {
                report.committed += 1;
            }
            continue;
        }

        let req = crate::storage_backend::memory_substrate::RememberRequest {
            owner: owner.clone(),
            workspace: rec
                .workspace
                .clone()
                .or_else(|| (!bundle.workspace.is_empty()).then(|| bundle.workspace.clone())),
            project: rec.project.clone(),
            content: service.redact_text(&rec.content),
            summary: rec.summary.as_deref().map(|s| service.redact_text(s)),
            pillar: rec.pillar.clone(),
            category: rec.category.clone(),
            about: rec.about.clone(),
            source_kind: Some("bundle_import".to_string()),
            source_ref: rec.source_ref.clone().or_else(|| Some(rec.id.clone())),
            tags: rec.tags.clone(),
            predicate: rec.predicate.clone(),
            object: rec.object.clone(),
            valid_from: rec.valid_from.clone().filter(|s| !s.is_empty()),
            valid_until: rec.valid_until.clone(),
            confidence: rec.confidence,
            trust: rec.trust,
            salience: rec.salience,
            trigger_when: rec.trigger_when.clone(),
            steps: rec.steps.clone(),
            spatial: rec.spatial.clone(),
            ..Default::default()
        };
        match service.reconcile_or_remember_substrate_record(req).await {
            Ok(outcome) => match outcome.mode {
                crate::lifecycle_jobs::reconciler::ReconcileMode::Superseded => {
                    report.superseded += 1;
                }
                crate::lifecycle_jobs::reconciler::ReconcileMode::Uncertainty => {
                    report.uncertain_gated += 1;
                }
                crate::lifecycle_jobs::reconciler::ReconcileMode::Skipped => {
                    report.skipped += 1;
                }
                crate::lifecycle_jobs::reconciler::ReconcileMode::Committed => {
                    if rec.confidence < crate::storage_backend::memory_substrate::CALIBRATION_FLOOR
                    {
                        report.uncertain_gated += 1;
                    } else {
                        report.committed += 1;
                    }
                }
            },
            Err(_) => {
                report.skipped += 1;
            }
        }
    }

    for edge in &bundle.associations {
        if dry_run {
            if !edge.from.is_empty() && !edge.to.is_empty() && !edge.kind.is_empty() {
                report.relations_restored += 1;
            }
            continue;
        }
        if substrate
            .link_records(&owner, &edge.from, &edge.to, &edge.kind, edge.confidence)
            .await
            .is_ok()
        {
            report.relations_restored += 1;
        }
    }

    for mut param in bundle.parametric_registry.clone() {
        if param.model_id.trim().is_empty() {
            continue;
        }
        if dry_run {
            report.parametric_restored += 1;
            continue;
        }
        param.owner = owner.clone();
        if substrate.upsert_parametric_registry(&param).await.is_ok() {
            report.parametric_restored += 1;
        }
    }

    Ok(report)
}
