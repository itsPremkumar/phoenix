//! The consolidator (Wave-4 job 1): repeated observations become one belief.
//!
//! The hippocampal pattern the memory plan describes: when the agent has
//! observed the same subject often enough, the separate experiences are no
//! longer the useful unit — the *belief* about the subject is. The consolidator
//! groups the owner's active experiential records by their subject key
//! (`about`), and for every group that has reached `min_observations` and does
//! not already carry a consolidation belief, writes ONE
//! `pillar = 'consolidation'` record whose confidence grows with the
//! distinct-agent corroboration the sources have accumulated. The belief links
//! `derives_from` every source, and the sources are stamped `state = 'derived'`
//! so later passes know their content has been folded upward.
//!
//! The job never deletes: derived sources stay fully queryable tri-temporally;
//! recall ranks the belief above them because consolidation is the more
//! distilled stream.
//!
//! Decision logic is pure ([`plan_consolidation`],
//! [`consolidated_confidence`], [`merged_summary`]); the runner
//! ([`run_consolidation`]) applies the plan through the substrate.

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};

use super::link_kinds::DERIVES_FROM;
use super::{
    job_request, states, storage_error, truncate_chars, JobResult, MemoryRecord, RecordSelector,
    Substrate, SubstrateCategory, SubstratePillar, JOB_DEFAULT_CONFIDENCE, SCAN_LIMIT,
};

/// The `source_kind` stamp every consolidation belief carries.
pub const CONSOLIDATION_SOURCE_KIND: &str = "consolidation";

/// The lifecycle state the consolidator stamps onto folded sources.
pub const DERIVED_STATE: &str = states::DERIVED;

/// At most this many newest sources feed one belief (bounded work per group).
pub const MAX_SOURCES_PER_BELIEF: usize = 16;

/// The stream trust a consolidation belief carries: distilled, but still grown
/// from experience rather than asserted ground truth.
pub const CONSOLIDATION_TRUST: f64 = 0.6;

/// Confidence gain per corroborated source (a source the substrate counts at
/// least one distinct-agent corroboration for).
pub const CORROBORATION_BOOST: f64 = 0.05;

/// What one consolidation pass produced.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ConsolidationReport {
    /// Active experiential records the pass looked at.
    #[serde(default)]
    pub records_seen: usize,
    /// Distinct `about` groups among them.
    #[serde(default)]
    pub groups_seen: usize,
    /// Groups that reached `min_observations` and had no belief yet.
    #[serde(default)]
    pub groups_eligible: usize,
    /// Beliefs written.
    #[serde(default)]
    pub beliefs_written: usize,
    /// `derives_from` edges written from beliefs to sources.
    #[serde(default)]
    pub sources_linked: usize,
    /// Sources stamped `state = 'derived'`.
    #[serde(default)]
    pub sources_derived: usize,
    /// Groups skipped because a consolidation belief already exists.
    #[serde(default)]
    pub already_consolidated: usize,
    /// The subjects the pass acted on, in deterministic (sorted) order.
    #[serde(default)]
    pub abouts: Vec<String>,
}

/// One eligible `about` cluster, with the belief parameters already computed.
#[derive(Debug, Clone, PartialEq)]
pub struct ConsolidationCandidate {
    /// The subject key the sources share.
    pub about: String,
    /// The newest sources feeding the belief (bounded by
    /// [`MAX_SOURCES_PER_BELIEF`]).
    pub sources: Vec<MemoryRecord>,
    /// The belief's calibration confidence (corroboration-boosted).
    pub confidence: f64,
    /// How many of the sources carry at least one distinct-agent corroboration.
    pub corroborations: u32,
}

/// The belief's confidence: the mean of the sources' confidence, raised by
/// [`CORROBORATION_BOOST`] per distinct-agent corroboration, capped at `0.99`
/// (a belief grown from observations never claims certainty). An empty source
/// list falls back to [`JOB_DEFAULT_CONFIDENCE`].
pub fn consolidated_confidence(source_confidences: &[f64], corroborations: u32) -> f64 {
    if source_confidences.is_empty() {
        return JOB_DEFAULT_CONFIDENCE;
    }
    let mean = source_confidences.iter().sum::<f64>() / source_confidences.len() as f64;
    (mean + CORROBORATION_BOOST * corroborations as f64).clamp(0.05, 0.99)
}

/// The belief text: a deterministic merge of the sources' summaries (falling
/// back to their full content), newest first, bounded so the belief stays a
/// summary rather than a transcript. The caller's model may rewrite the text
/// later; the consolidator's own output must never need one to be correct.
pub fn merged_summary(about: &str, sources: &[MemoryRecord]) -> String {
    let mut parts: Vec<String> = Vec::new();
    for source in sources.iter().take(MAX_SOURCES_PER_BELIEF) {
        let text = source
            .summary
            .as_deref()
            .filter(|text| !text.trim().is_empty())
            .unwrap_or(source.content.as_str());
        let line = truncate_chars(text.trim(), 160);
        if !line.is_empty() && !parts.contains(&line) {
            parts.push(line);
        }
    }
    format!("Consolidated belief about {}: {}", about, parts.join("; "))
}

/// The pure decision: which `about` groups earn a belief this pass.
///
/// A group qualifies when it carries at least `min_observations` records and no
/// consolidation belief for that subject exists yet (the `already_consolidated`
/// set is the runner's prior scan of the consolidation pillar, keyed by
/// `about`). Groups are returned in sorted-`about` order so a pass is
/// deterministic given the same records. Each candidate is capped at
/// [`MAX_SOURCES_PER_BELIEF`] newest sources.
pub fn plan_consolidation(
    groups: &BTreeMap<String, Vec<MemoryRecord>>,
    corroborations: &HashSet<String>,
    already_consolidated: &HashSet<String>,
    min_observations: usize,
) -> Vec<ConsolidationCandidate> {
    let floor = min_observations.max(2);
    let mut candidates = Vec::new();
    for (about, sources) in groups {
        if sources.len() < floor {
            continue;
        }
        if already_consolidated.contains(about) {
            continue;
        }
        // The corroborated set is the runner's per-source scan: a source is in
        // it when the substrate counts at least one distinct-agent
        // corroboration for it. The boost counts corroborated sources, not edges.
        let group_corroborations = sources
            .iter()
            .filter(|source| corroborations.contains(&source.id))
            .count() as u32;
        let bounded: Vec<MemoryRecord> = sources
            .iter()
            .take(MAX_SOURCES_PER_BELIEF)
            .cloned()
            .collect();
        let confidences: Vec<f64> = bounded.iter().map(|record| record.confidence).collect();
        candidates.push(ConsolidationCandidate {
            about: about.clone(),
            sources: bounded,
            confidence: consolidated_confidence(&confidences, group_corroborations),
            corroborations: group_corroborations,
        });
    }
    candidates
}

/// Run one consolidation pass over an owner's workspace.
///
/// Reads the active experiential records (only records carrying an `about`
/// participate — the subject key is what makes a cluster), scans the
/// consolidation pillar for existing beliefs, applies [`plan_consolidation`],
/// then for each candidate writes the belief, links `derives_from` to every
/// source, and stamps the sources `state = 'derived'`.
pub async fn run_consolidation(
    substrate: &Substrate,
    owner: &str,
    workspace: &str,
    min_observations: usize,
) -> JobResult<ConsolidationReport> {
    let mut report = ConsolidationReport::default();

    let experiential = substrate
        .active_records(
            &RecordSelector::active(owner, workspace)
                .with_pillar(SubstratePillar::Experiential)
                .with_limit(SCAN_LIMIT),
        )
        .await?;
    report.records_seen = experiential.len();

    // Group by subject; only records carrying an `about` can cluster.
    let mut groups: BTreeMap<String, Vec<MemoryRecord>> = BTreeMap::new();
    for record in &experiential {
        if let Some(about) = record.about.as_deref() {
            if !about.trim().is_empty() {
                groups
                    .entry(about.to_string())
                    .or_default()
                    .push(record.clone());
            }
        }
    }
    report.groups_seen = groups.len();

    // Which subjects already have a belief?
    let existing_beliefs = substrate
        .active_records(
            &RecordSelector::active(owner, workspace)
                .with_pillar(SubstratePillar::Consolidation)
                .with_limit(SCAN_LIMIT),
        )
        .await?;
    let already: HashSet<String> = existing_beliefs
        .iter()
        .filter_map(|belief| belief.about.clone())
        .collect();
    report.already_consolidated = groups
        .keys()
        .filter(|about| already.contains(*about))
        .count();

    // Per-source corroboration, fetched once per source (bounded by the group
    // caps inside the plan).
    let mut corroborated: HashSet<String> = HashSet::new();
    for sources in groups.values() {
        for source in sources.iter().take(MAX_SOURCES_PER_BELIEF) {
            if corroborated.contains(&source.id) {
                continue;
            }
            if substrate.corroboration_count(&source.id).await.unwrap_or(0) > 0 {
                corroborated.insert(source.id.clone());
            }
        }
    }

    let candidates = plan_consolidation(&groups, &corroborated, &already, min_observations);
    report.groups_eligible = candidates.len();

    for candidate in candidates {
        let content = merged_summary(&candidate.about, &candidate.sources);
        let mut req = job_request(owner, workspace, &content);
        req.pillar = Some(SubstratePillar::Consolidation);
        req.category = Some(SubstrateCategory::Knowledge);
        req.about = Some(candidate.about.clone());
        req.confidence = Some(candidate.confidence);
        req.trust = Some(CONSOLIDATION_TRUST);
        req.source_kind = Some(CONSOLIDATION_SOURCE_KIND.to_string());

        let belief_id = substrate
            .remember(&req)
            .await
            .map_err(|error| storage_error(format!("consolidator: writing belief: {error}")))?;
        report.beliefs_written += 1;
        report.abouts.push(candidate.about.clone());

        for source in &candidate.sources {
            substrate
                .link(&belief_id, &source.id, DERIVES_FROM, candidate.confidence)
                .await
                .map_err(|error| storage_error(format!("consolidator: linking source: {error}")))?;
            report.sources_linked += 1;
        }

        for source in &candidate.sources {
            substrate
                .set_state(&source.id, DERIVED_STATE)
                .await
                .map_err(|error| {
                    storage_error(format!("consolidator: marking source derived: {error}"))
                })?;
            report.sources_derived += 1;
        }
    }

    Ok(report)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::lifecycle_jobs::link_kinds::DERIVES_FROM as DERIVES_KIND;
    use crate::lifecycle_jobs::mock::MockSubstrate;

    const T1: &str = "2026-01-01T09:00:00+00:00";
    const T2: &str = "2026-01-02T09:00:00+00:00";
    const T3: &str = "2026-01-03T09:00:00+00:00";

    async fn substrate_with_observations() -> (Substrate, Arc<MockSubstrate>) {
        let mock = Arc::new(MockSubstrate::new());
        {
            let mut state = mock.lock();
            state.insert(
                "rec_1",
                "the deploy pipeline failed at the integration stage",
                Some("deploy-pipeline"),
                "experiential",
                "knowledge",
                T1,
            );
            state.insert(
                "rec_2",
                "the deploy pipeline failed again at integration",
                Some("deploy-pipeline"),
                "experiential",
                "knowledge",
                T2,
            );
            state.insert(
                "rec_3",
                "integration is where the deploy pipeline keeps failing",
                Some("deploy-pipeline"),
                "experiential",
                "knowledge",
                T3,
            );
        }
        let substrate: Substrate = mock.clone();
        (substrate, mock)
    }

    #[tokio::test]
    async fn three_observations_consolidate_into_one_belief() {
        let (substrate, mock) = substrate_with_observations().await;
        let report = run_consolidation(&substrate, "owner-a", "test", 3)
            .await
            .unwrap();

        assert_eq!(report.groups_seen, 1);
        assert_eq!(report.groups_eligible, 1);
        assert_eq!(report.beliefs_written, 1);
        assert_eq!(report.sources_linked, 3);
        assert_eq!(report.sources_derived, 3);
        assert_eq!(report.abouts, vec!["deploy-pipeline".to_string()]);

        let state = mock.lock();
        // The belief is a consolidation-pillar record with the merged text.
        let belief = state
            .records
            .iter()
            .find(|record| record.pillar == "consolidation")
            .expect("belief written");
        assert!(belief
            .content
            .contains("Consolidated belief about deploy-pipeline"));
        assert_eq!(belief.category, "knowledge");
        assert_eq!(belief.about.as_deref(), Some("deploy-pipeline"));
        // Every source got its derives_from edge and its derived stamp.
        assert_eq!(
            state
                .links
                .iter()
                .filter(|edge| edge.kind == DERIVES_KIND)
                .count(),
            3
        );
        for id in ["rec_1", "rec_2", "rec_3"] {
            assert_eq!(state.state_of(id).as_deref(), Some("derived"));
        }
    }

    #[tokio::test]
    async fn a_sparse_group_is_left_alone() {
        let (substrate, mock) = substrate_with_observations().await;
        let report = run_consolidation(&substrate, "owner-a", "test", 5)
            .await
            .unwrap();

        assert_eq!(report.groups_eligible, 0);
        assert_eq!(report.beliefs_written, 0);
        // Nothing was stamped or linked.
        let state = mock.lock();
        assert!(state.links.is_empty());
        assert_eq!(state.state_of("rec_1").as_deref(), Some("active"));
    }

    #[tokio::test]
    async fn an_existing_belief_suppresses_re_consolidation() {
        let (substrate, mock) = substrate_with_observations().await;
        {
            let mut state = mock.lock();
            state.insert(
                "belief_0",
                "Consolidated belief about deploy-pipeline: earlier pass",
                Some("deploy-pipeline"),
                "consolidation",
                "knowledge",
                T1,
            );
        }
        let report = run_consolidation(&substrate, "owner-a", "test", 3)
            .await
            .unwrap();

        assert_eq!(report.already_consolidated, 1);
        assert_eq!(report.groups_eligible, 0);
        assert_eq!(report.beliefs_written, 0);
        let state = mock.lock();
        assert_eq!(
            state
                .records
                .iter()
                .filter(|r| r.pillar == "consolidation")
                .count(),
            1,
            "no second belief"
        );
    }

    #[test]
    fn confidence_grows_with_corroboration_and_stays_bounded() {
        let base = consolidated_confidence(&[0.5, 0.5, 0.5], 0);
        assert!((base - 0.5).abs() < 1e-9);
        let boosted = consolidated_confidence(&[0.5, 0.5, 0.5], 4);
        assert!((boosted - 0.7).abs() < 1e-9);
        // Never claims certainty.
        assert!(consolidated_confidence(&[1.0, 1.0], 50) <= 0.99);
        assert!((consolidated_confidence(&[], 0) - JOB_DEFAULT_CONFIDENCE).abs() < 1e-9);
    }

    #[test]
    fn plan_is_deterministic_and_respects_the_floor() {
        let mut groups: BTreeMap<String, Vec<MemoryRecord>> = BTreeMap::new();
        let mock_state = MockSubstrate::new();
        let _ =
            mock_state
                .lock()
                .insert("a", "one", Some("alpha"), "experiential", "knowledge", T1);
        let _ = mock_state
            .lock()
            .insert("b", "two", Some("beta"), "experiential", "knowledge", T1);
        let record = mock_state.lock().find("a").cloned().unwrap();
        groups
            .entry("alpha".to_string())
            .or_default()
            .push(record.clone());
        groups
            .entry("beta".to_string())
            .or_default()
            .push(record.clone());
        groups
            .entry("beta".to_string())
            .or_default()
            .push(record.clone());
        groups
            .entry("beta".to_string())
            .or_default()
            .push(record.clone());

        let plan = plan_consolidation(&groups, &HashSet::new(), &HashSet::new(), 3);
        // Sorted about order, only the group at or above the floor.
        assert_eq!(plan.len(), 1);
        assert_eq!(plan[0].about, "beta");

        let suppressed = plan_consolidation(
            &groups,
            &HashSet::new(),
            &HashSet::from(["beta".to_string()]),
            3,
        );
        assert!(suppressed.is_empty());
    }

    #[test]
    fn merged_summary_is_deduplicated_and_bounded() {
        let mock_state = MockSubstrate::new();
        {
            let mut state = mock_state.lock();
            state.insert(
                "a",
                "first observation",
                Some("alpha"),
                "experiential",
                "knowledge",
                T1,
            );
            state.insert(
                "b",
                "first observation",
                Some("alpha"),
                "experiential",
                "knowledge",
                T2,
            );
            state.insert(
                "c",
                "second observation",
                Some("alpha"),
                "experiential",
                "knowledge",
                T3,
            );
        }
        let state = mock_state.lock();
        let sources: Vec<MemoryRecord> = ["a", "b", "c"]
            .iter()
            .filter_map(|id| state.find(id).cloned())
            .collect();
        let summary = merged_summary("alpha", &sources);
        assert!(summary.starts_with("Consolidated belief about alpha:"));
        assert_eq!(
            summary.matches("first observation").count(),
            1,
            "deduplicated"
        );
        assert!(summary.contains("second observation"));
    }
}
