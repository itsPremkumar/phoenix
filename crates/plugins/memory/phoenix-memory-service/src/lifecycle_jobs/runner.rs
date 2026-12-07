use std::sync::Arc;

use crate::context::UNTRUSTED_PREFIX;
use crate::grounding::{ClaimGrounder, Evidence, Grounding};
use crate::storage_backend::MemoryRepository;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};

pub const LIFECYCLE_WATERMARK_SECTION: &str = "_lifecycle_watermark";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LifecycleWatermark {
    #[serde(default)]
    pub owner: String,
    #[serde(default)]
    pub workspace: String,
    #[serde(default)]
    pub last_pass_at: String,
    #[serde(default)]
    pub passes_completed: u64,
    #[serde(default)]
    pub last_dispatched_intentions: Vec<String>,
    #[serde(default)]
    pub last_report: LifecyclePassReport,
}

#[async_trait]
pub trait LifecycleSynthesizer: Send + Sync {
    async fn synthesize_reflection(
        &self,
        topic: &str,
        untrusted_evidence: &[String],
        traced_queries: &[String],
    ) -> Result<String, String>;
}

#[derive(Debug, Clone, Default)]
pub struct GroundedExtractiveSynthesizer;

#[async_trait]
impl LifecycleSynthesizer for GroundedExtractiveSynthesizer {
    async fn synthesize_reflection(
        &self,
        topic: &str,
        untrusted_evidence: &[String],
        traced_queries: &[String],
    ) -> Result<String, String> {
        let mut fragments = Vec::new();
        for raw in untrusted_evidence.iter().take(4) {
            let cleaned = raw
                .trim()
                .strip_prefix(UNTRUSTED_PREFIX)
                .unwrap_or(raw)
                .trim();
            if !cleaned.is_empty() {
                fragments.push(super::truncate_chars(cleaned, 120));
            }
        }
        if fragments.is_empty() {
            return Err("no non-empty evidence available for synthesis".into());
        }
        let query_note = if traced_queries.is_empty() {
            String::new()
        } else {
            let sample: Vec<String> = traced_queries
                .iter()
                .take(3)
                .map(|q| super::truncate_chars(q.trim(), 60))
                .collect();
            format!(" (queries: {})", sample.join(", "))
        };
        Ok(format!(
            "Grounded insight on {}: {}{}",
            super::truncate_chars(topic.trim(), 64),
            fragments.join(" | "),
            query_note
        ))
    }
}

pub async fn should_trigger_reactive_pass(
    repository: Arc<dyn MemoryRepository>,
    owner: &str,
    workspace: &str,
    min_new_episodes: usize,
) -> Result<bool, String> {
    let owner = owner.trim();
    if owner.is_empty() {
        return Err("reactive lifecycle check requires a bound owner".into());
    }
    let substrate = repository
        .memory_substrate()
        .ok_or_else(|| "repository has no canonical SurrealDB memory substrate".to_string())?;
    let threshold = min_new_episodes.max(1);
    let last_pass_dt = read_owner_watermark(repository.clone(), owner, workspace)
        .await?
        .and_then(|wm| chrono::DateTime::parse_from_rfc3339(&wm.last_pass_at).ok())
        .map(|dt| dt.with_timezone(&chrono::Utc));
    let episodes = substrate
        .list_records(phoenix_storage_surrealdb::memory_substrate::RecordQuery {
            owner,
            workspace,
            project: "",
            pillar: None,
            category: Some("episodic"),
            state: Some("active"),
            about: None,
            limit: 128,
        })
        .await
        .map_err(|error| error.to_string())?;
    let new_count = match last_pass_dt {
        Some(cutoff) => episodes
            .iter()
            .filter(|rec| {
                rec.created_at
                    .as_deref()
                    .and_then(|ts| chrono::DateTime::parse_from_rfc3339(ts).ok())
                    .map(|dt| dt.with_timezone(&chrono::Utc) > cutoff)
                    .unwrap_or(false)
            })
            .count(),
        None => episodes.len(),
    };
    Ok(new_count >= threshold)
}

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
    pub dispatched_intention_ids: Vec<String>,
    #[serde(default)]
    pub open_uncertainties: usize,
    #[serde(default)]
    pub watermark_saved: bool,
}

pub async fn read_owner_watermark(
    repository: Arc<dyn MemoryRepository>,
    owner: &str,
    workspace: &str,
) -> Result<Option<LifecycleWatermark>, String> {
    let owner = owner.trim();
    if owner.is_empty() {
        return Err("memory lifecycle watermark requires a bound owner".into());
    }
    let substrate = repository
        .memory_substrate()
        .ok_or_else(|| "repository has no canonical SurrealDB memory substrate".to_string())?;
    let key = if workspace.trim().is_empty() {
        "default"
    } else {
        workspace.trim()
    };
    if let Some(entry) = substrate
        .blackboard_read_key(owner, LIFECYCLE_WATERMARK_SECTION, key)
        .await
        .map_err(|error| error.to_string())?
    {
        if let Some(payload) = entry.payload {
            if let Ok(watermark) = serde_json::from_value::<LifecycleWatermark>(payload) {
                return Ok(Some(watermark));
            }
        }
    }
    Ok(None)
}

pub async fn run_owner_pass(
    repository: Arc<dyn MemoryRepository>,
    owner: &str,
    workspace: &str,
) -> Result<LifecyclePassReport, String> {
    run_owner_pass_with_synthesizer(repository, owner, workspace, None).await
}

pub async fn run_owner_pass_with_synthesizer(
    repository: Arc<dyn MemoryRepository>,
    owner: &str,
    workspace: &str,
    synthesizer: Option<&dyn LifecycleSynthesizer>,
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

    let now_rfc3339 = chrono::Utc::now().to_rfc3339();
    let due_rows = substrate
        .due_intentions(owner, &now_rfc3339)
        .await
        .unwrap_or_default();
    let due_intentions = due_rows.len();
    let mut dispatched_intention_ids = Vec::with_capacity(due_rows.len());
    for intention in &due_rows {
        let interval_secs = intention
            .trigger_when
            .as_ref()
            .and_then(|tw| {
                tw.get("cooldown_secs")
                    .and_then(|v| v.as_u64())
                    .or_else(|| tw.get("min_interval_secs").and_then(|v| v.as_u64()))
                    .or_else(|| {
                        tw.get("cron")
                            .and_then(|v| v.as_str())
                            .filter(|s| !s.trim().is_empty())
                            .map(|_| 3600)
                    })
            })
            .filter(|&secs| secs > 0);
        let handled = if let Some(secs) = interval_secs {
            let next_at =
                (chrono::Utc::now() + chrono::Duration::seconds(secs as i64)).to_rfc3339();
            substrate
                .reschedule_intention(owner, &intention.id, &next_at)
                .await
                .unwrap_or(false)
        } else {
            substrate
                .mark_intention_done_as(owner, &intention.id, super::states::DERIVED)
                .await
                .unwrap_or(false)
        };
        if handled {
            dispatched_intention_ids.push(intention.id.clone());
        }
    }

    let open_uncertainties = substrate
        .list_records(phoenix_storage_surrealdb::memory_substrate::RecordQuery {
            owner,
            workspace,
            project: "",
            pillar: None,
            category: Some("uncertainty"),
            state: Some("uncertain"),
            about: None,
            limit: 200,
        })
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

    let grounder = ClaimGrounder::new().with_support_threshold(0.3);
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
                    .list_records(phoenix_storage_surrealdb::memory_substrate::RecordQuery {
                        owner,
                        workspace,
                        project: "",
                        pillar: Some("reflection"),
                        category: None,
                        state: Some("active"),
                        about: Some(topic),
                        limit: 1,
                    })
                    .await
                    .unwrap_or_default();
                if existing_reflections.is_empty() {
                    let grounded_insight = if let Some(synth) = synthesizer {
                        let untrusted_inputs: Vec<String> = draft
                            .inputs
                            .iter()
                            .map(|item| format!("{UNTRUSTED_PREFIX} {}", item.content))
                            .collect();
                        let evidence: Vec<Evidence> = draft
                            .inputs
                            .iter()
                            .map(|item| {
                                Evidence::new("memory", item.content.clone())
                                    .with_id(item.record_id.clone())
                            })
                            .collect();
                        match synth
                            .synthesize_reflection(topic, &untrusted_inputs, &draft.traced_queries)
                            .await
                        {
                            Ok(candidate) => match grounder.ground(&candidate, &evidence) {
                                Grounding::Supported { .. } => Some(candidate),
                                Grounding::Contradicted { .. } | Grounding::Ungrounded { .. } => {
                                    None
                                }
                            },
                            Err(_) => None,
                        }
                    } else {
                        None
                    };
                    if run_reflection(&jobs, owner, workspace, topic, &window, grounded_insight)
                        .await
                        .is_ok()
                    {
                        reflections_committed += 1;
                    }
                }
            }
        }
    }

    let previous_passes = read_owner_watermark(repository.clone(), owner, workspace)
        .await
        .ok()
        .flatten()
        .map(|wm| wm.passes_completed)
        .unwrap_or(0);

    let mut report = LifecyclePassReport {
        dream,
        consolidation,
        forgetting,
        elaborated_records,
        reflection_candidates,
        reflections_committed,
        due_intentions,
        dispatched_intention_ids: dispatched_intention_ids.clone(),
        open_uncertainties,
        watermark_saved: false,
    };

    let watermark_key = if workspace.trim().is_empty() {
        "default"
    } else {
        workspace.trim()
    };
    // A two-phase save: first write a watermark marked false, then flip the
    // in-memory flag and re-write so the durable record reflects the truth.
    // Previously the stored last_report forever said watermark_saved:false
    // even after a successful save.
    let build_watermark = |report: &LifecyclePassReport| LifecycleWatermark {
        owner: owner.to_string(),
        workspace: watermark_key.to_string(),
        last_pass_at: now_rfc3339.clone(),
        passes_completed: previous_passes.saturating_add(1),
        last_dispatched_intentions: dispatched_intention_ids.clone(),
        last_report: report.clone(),
    };
    if let Ok(payload) = serde_json::to_value(&build_watermark(&report)) {
        if substrate
            .blackboard_post(
                owner,
                LIFECYCLE_WATERMARK_SECTION,
                watermark_key,
                payload,
                "lifecycle_runner",
            )
            .await
            .is_ok()
        {
            report.watermark_saved = true;
            // Re-write with the finalized report so the durable watermark
            // agrees with what we return to the caller.
            if let Ok(final_payload) = serde_json::to_value(&build_watermark(&report)) {
                let _ = substrate
                    .blackboard_post(
                        owner,
                        LIFECYCLE_WATERMARK_SECTION,
                        watermark_key,
                        final_payload,
                        "lifecycle_runner",
                    )
                    .await;
            }
        }
    }

    Ok(report)
}
