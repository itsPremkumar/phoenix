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
    pub forgetting: super::forgetter::ForgettingReport,
    #[serde(default)]
    pub elaborated_records: usize,
    #[serde(default)]
    pub reflection_candidates: usize,
    #[serde(default)]
    pub reflections_committed: usize,
    #[serde(default)]
    pub due_intentions: usize,
    #[serde(default)]
    pub open_uncertainties: usize,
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
        forgetter::{run_forgetting, ForgettingPolicy},
        reflector::{assemble_reflection, run_reflection, ReflectionWindow},
        RecordSelector, Substrate as JobSubstrate,
    };

    let owner = owner.trim();
    if owner.is_empty() {
        return Err("memory lifecycle requires a bound owner".into());
    }
    let substrate = repository
        .memory_substrate()
        .ok_or_else(|| "repository has no canonical SurrealDB memory substrate".to_string())?;
    let due_intentions = substrate
        .due_intentions(owner, &chrono::Utc::now().to_rfc3339())
        .await
        .map(|rows| rows.len())
        .unwrap_or(0);
    let open_uncertainties = substrate
        .list_records(
            owner,
            workspace,
            "",
            None,
            Some("uncertainty"),
            Some("uncertain"),
            None,
            200,
        )
        .await
        .map(|rows| rows.len())
        .unwrap_or(0);
    let jobs: JobSubstrate = Arc::new(EngineSubstrate::new(substrate.clone(), owner));
    let dream = run_dream(&jobs, owner, workspace, &DreamPolicy::default())
        .await
        .map_err(|error| error.to_string())?;
    let consolidation = run_consolidation(&jobs, owner, workspace, 3)
        .await
        .map_err(|error| error.to_string())?;
    let forgetting = run_forgetting(&jobs, owner, &ForgettingPolicy::default())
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
    let mut reflections_committed = 0;
    let mut seen_topics = std::collections::HashSet::new();
    for record in recent.iter().take(4) {
        if record.pillar == "reflection" {
            continue;
        }
        let topic = record.about.as_deref().unwrap_or(&record.content).trim();
        if !topic.is_empty() && seen_topics.insert(topic.to_string()) {
            let window = ReflectionWindow {
                limit: 8,
                ..ReflectionWindow::default()
            };
            let draft = assemble_reflection(&jobs, owner, topic, &window)
                .await
                .map_err(|error| error.to_string())?;
            reflection_candidates += usize::from(!draft.inputs.is_empty());
            if draft.inputs.len() >= 2 && !draft.traced_queries.is_empty() {
                let existing_reflections = substrate
                    .list_records(
                        owner,
                        workspace,
                        "",
                        Some("reflection"),
                        None,
                        Some("active"),
                        Some(topic),
                        1,
                    )
                    .await
                    .unwrap_or_default();
                if existing_reflections.is_empty()
                    && run_reflection(&jobs, owner, workspace, topic, &window, None)
                        .await
                        .is_ok()
                {
                    reflections_committed += 1;
                }
            }
        }
    }

    Ok(LifecyclePassReport {
        dream,
        consolidation,
        forgetting,
        elaborated_records,
        reflection_candidates,
        reflections_committed,
        due_intentions,
        open_uncertainties,
    })
}
