//! The dream orchestrator: sleep-time compute for memory.
//!
//! A waking agent must not stop to reorganize its own mind mid-task, so the
//! reorganization happens asleep. One dream runs the full maintenance sequence —
//! extract facts into the knowledge graph, reflect on the recent episodes, refresh
//! the communities, run the forgetting sweep, re-distill the busiest profiles — and
//! every stage is independently fallible by design: a failure pushes a note into
//! the report and the dream continues, because a dream that died on its first bad
//! sentence would leave every later stage starved.

use crate::cognition_engine::repo::CognitionRepo;
use crate::cognition_engine::types::{CognitionResult, OwnerScope, ProfileKind};

/// What one dream accomplished.
#[derive(Debug, Clone, Default)]
pub struct DreamReport {
    /// Facts asserted into the knowledge graph.
    pub facts_extracted: usize,
    /// Reflections added to the tree.
    pub reflections: usize,
    /// Communities stored by this run.
    pub communities: usize,
    /// Records faded or made dormant by the forgetting sweep.
    pub forgotten: usize,
    /// Profiles whose summary was re-distilled.
    pub profiles_updated: usize,
    /// Skills promoted by the outcome ledger.
    pub skills_promoted: usize,
    /// Skills retired by the outcome ledger.
    pub skills_retired: usize,
    /// Hierarchy nodes written by the rollup stage.
    pub hierarchy_nodes: usize,
    /// Human-readable notes: stage outcomes, failures, skips.
    pub notes: Vec<String>,
}

/// How many of the busiest subjects get their profile re-distilled per dream.
const MAX_PROFILE_SUBJECTS: usize = 8;

/// Run one dream over the given episodes.
///
/// `episode_texts` carries `(record_id, text)` pairs; the id is threaded through to
/// the reflection tree's evidence list so an insight can always be traced back to
/// the episodes it came from.
pub async fn run(
    repo: &CognitionRepo,
    owner: &OwnerScope,
    config: &phoenix_config::CognitionConfig,
    episode_texts: &[(String, String)],
    llm: Option<&dyn crate::cognition_engine::graph::CognitionLlm>,
) -> CognitionResult<DreamReport> {
    let mut report = DreamReport::default();

    // 1. The knowledge graph: extract and relate facts from every episode.
    let mut subjects: Vec<String> = Vec::new();
    if config.knowledge_graph {
        for (record_id, text) in episode_texts {
            match crate::cognition_engine::graph::ingest_text(
                repo,
                owner,
                text,
                Some(record_id.clone()),
                llm,
            )
            .await
            {
                Ok(records) => {
                    report.facts_extracted += records.len();
                    for record in &records {
                        for subject in [&record.from_entity, &record.to_entity] {
                            if !subjects.contains(subject) {
                                subjects.push(subject.clone());
                            }
                        }
                    }
                }
                Err(error) => report
                    .notes
                    .push(format!("graph ingest failed for {record_id}: {error}")),
            }
        }
        report
            .notes
            .push(format!("extracted {} facts", report.facts_extracted));
    }

    // 2. The reflection tree: one new node over the whole batch.
    if config.reflection {
        let summaries: Vec<String> = episode_texts
            .iter()
            .map(|(record_id, text)| format!("{record_id}:{}", truncate_for_rollup(text, 240)))
            .collect();
        match crate::cognition_engine::reflection::maybe_reflect(
            repo, owner, config, &summaries, llm,
        )
        .await
        {
            Ok(Some(_)) => {
                report.reflections += 1;
                report.notes.push("grew one reflection".into());
            }
            Ok(None) => report.notes.push("reflection not due".into()),
            Err(error) => report.notes.push(format!("reflection failed: {error}")),
        }
    }

    // 3. Communities: one label-propagation run over the current graph.
    if config.communities {
        match crate::cognition_engine::communities::detect_and_store(
            repo,
            owner,
            &Default::default(),
        )
        .await
        {
            Ok(communities) => {
                report.communities = communities.len();
                report
                    .notes
                    .push(format!("stored {} communities", communities.len()));
            }
            Err(error) => report
                .notes
                .push(format!("community detection failed: {error}")),
        }
    }

    // 4. Forgetting: the decay sweep over the active records.
    if config.forgetting {
        match crate::cognition_engine::forgetting::sweep_decay(
            repo,
            owner,
            config.default_stability_days,
            500,
        )
        .await
        {
            Ok(sweep) => {
                report.forgotten = sweep.faded + sweep.dormant;
                report.notes.push(format!(
                    "swept {} records: {} faded, {} dormant, {} touched",
                    sweep.scanned, sweep.faded, sweep.dormant, sweep.touched
                ));
            }
            Err(error) => report
                .notes
                .push(format!("forgetting sweep failed: {error}")),
        }
    }

    // 5. Profiles: re-distill the busiest subjects the graph touched.
    if config.profiles {
        let mut updated = 0;
        for subject in subjects.iter().take(MAX_PROFILE_SUBJECTS) {
            match crate::cognition_engine::profiles::summarize(
                repo,
                owner,
                subject,
                ProfileKind::User,
                llm,
            )
            .await
            {
                Ok(_) => updated += 1,
                Err(error) => report.notes.push(format!(
                    "profile distillation failed for {subject}: {error}"
                )),
            }
        }
        report.profiles_updated = updated;
        if updated > 0 {
            report
                .notes
                .push(format!("re-distilled {updated} profiles"));
        }
    }

    // 6. The skill library: promote and retire by the outcome ledger.
    if config.skills {
        match crate::cognition_engine::skills::maintain(
            repo,
            owner,
            config.skill_promote_successes,
            config.skill_retire_failures,
        )
        .await
        {
            Ok((promoted, retired)) => {
                report.skills_promoted = promoted;
                report.skills_retired = retired;
                if promoted + retired > 0 {
                    report
                        .notes
                        .push(format!("skills: {promoted} promoted, {retired} retired"));
                }
            }
            Err(error) => report
                .notes
                .push(format!("skill maintenance failed: {error}")),
        }
    }

    // 7. The hierarchy: roll the newest episodes into one L1 window node.
    if config.hierarchy && !episode_texts.is_empty() {
        let sources: Vec<(String, String)> = episode_texts.to_vec();
        match crate::cognition_engine::hierarchy::rollup_window(
            repo, owner, &sources, None, None, llm,
        )
        .await
        {
            Ok(node) => {
                report.hierarchy_nodes = 1;
                report.notes.push(format!(
                    "rolled up {} episodes into L1 node {}",
                    sources.len(),
                    node.record_id
                ));
            }
            Err(error) => report
                .notes
                .push(format!("hierarchy rollup failed: {error}")),
        }
    }

    Ok(report)
}

/// A public trim helper shared with the hierarchy rollups.
pub fn truncate_for_rollup(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_string();
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_string()
}

/// Render the report for a log line or an operator-facing event.
pub fn render(report: &DreamReport) -> String {
    let mut out = format!(
        "dream: {} facts, {} reflections, {} communities, {} forgotten, {} profiles refreshed, \
         {} skills promoted, {} retired, {} hierarchy nodes",
        report.facts_extracted,
        report.reflections,
        report.communities,
        report.forgotten,
        report.profiles_updated,
        report.skills_promoted,
        report.skills_retired,
        report.hierarchy_nodes
    );
    for note in &report.notes {
        out.push_str("; ");
        out.push_str(note);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncate_respects_char_boundaries() {
        let text = "héllo wörld";
        let cut = truncate_for_rollup(text, 3);
        assert!(text.starts_with(&cut) && cut.len() <= 3);
        assert_eq!(truncate_for_rollup("short", 100), "short");
    }

    #[test]
    fn render_names_every_stage() {
        let report = DreamReport {
            facts_extracted: 4,
            reflections: 1,
            communities: 2,
            forgotten: 7,
            profiles_updated: 3,
            skills_promoted: 0,
            skills_retired: 0,
            hierarchy_nodes: 0,
            notes: vec!["extracted 4 facts".into()],
        };
        let text = render(&report);
        assert!(text.contains("4 facts"));
        assert!(text.contains("7 forgotten"));
        assert!(text.contains("extracted 4 facts"));
    }
}
