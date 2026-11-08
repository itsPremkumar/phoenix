//! Orchestrates bounded lifecycle jobs over the canonical repository substrate.

use std::sync::Arc;

use phoenix_storage_surrealdb::MemoryRepository;
use serde::{Deserialize, Serialize};

/// Counts from one owner-scoped lifecycle pass.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LifecyclePassReport {
    #[serde(default)]
    pub dream: super::dreamer::DreamReport,
    #[serde(default)]
    pub consolidation: super::consolidator::ConsolidationReport,
    #[serde(default)]
    pub elaborated_records: usize,
    #[serde(default)]
    pub reflection_candidates: usize,
}

/// Run bounded deterministic jobs using the owner-bound repository and its
/// shared SurrealDB substrate. No alternate storage is opened.
pub async fn run_owner_pass(
    repository: Arc<dyn MemoryRepository>,
    owner: &str,
    workspace: &str,
) -> Result<LifecyclePassReport, String> {
    use super::{
        bridge::EngineSubstrate,
        consolidator::run_consolidation,
        dreamer::{run_dream, DreamPolicy},
        elaborator::run_elaboration,
        reflector::{assemble_reflection, ReflectionWindow},
        RecordSelector, Substrate as JobSubstrate,
    };

    let owner = owner.trim();
    if owner.is_empty() {
        return Err("memory lifecycle requires a bound owner".into());
    }
    let substrate = repository
        .memory_substrate()
        .ok_or_else(|| "repository has no canonical SurrealDB memory substrate".to_string())?;
    let jobs: JobSubstrate = Arc::new(EngineSubstrate::new(substrate, owner));
    let dream = run_dream(&jobs, owner, workspace, &DreamPolicy::default())
        .await
        .map_err(|error| error.to_string())?;
    let consolidation = run_consolidation(&jobs, owner, workspace, 3)
        .await
        .map_err(|error| error.to_string())?;

    let recent = jobs
        .active_records(&RecordSelector::active(owner, workspace).with_limit(64))
        .await
        .map_err(|error| error.to_string())?;
    let mut elaborated_records = 0;
    for record in recent.iter().take(32) {
        let links = run_elaboration(&jobs, record)
            .await
            .map_err(|error| error.to_string())?;
        elaborated_records += usize::from(!links.is_empty());
    }

    let mut reflection_candidates = 0;
    for record in recent.iter().take(4) {
        if !record.content.trim().is_empty() {
            let draft = assemble_reflection(
                &jobs,
                owner,
                record.about.as_deref().unwrap_or(&record.content),
                &ReflectionWindow {
                    limit: 8,
                    ..ReflectionWindow::default()
                },
            )
            .await
            .map_err(|error| error.to_string())?;
            reflection_candidates += usize::from(!draft.inputs.is_empty());
        }
    }

    Ok(LifecyclePassReport {
        dream,
        consolidation,
        elaborated_records,
        reflection_candidates,
    })
}
