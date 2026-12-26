use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use super::forgetter::{run_forgetting, ForgettingPolicy, ForgettingReport};
use super::{
    cosine_similarity, now_rfc3339, storage_error, truncate_chars, JobResult, MemoryRecord,
    RecordSelector, Substrate, DEDUPE_COSINE_THRESHOLD, SCAN_LIMIT,
};

pub const SUMMARY_STALENESS_FLOOR: usize = 5;

pub const REBUILD_SOURCE_LIMIT: usize = 8;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DreamPolicy {
    #[serde(default)]
    pub forgetting: ForgettingPolicy,
    #[serde(default = "default_true")]
    pub rebuild_summaries: bool,
    #[serde(default = "default_true")]
    pub dedupe: bool,
}

fn default_true() -> bool {
    true
}

impl Default for DreamPolicy {
    fn default() -> Self {
        Self {
            forgetting: ForgettingPolicy::default(),
            rebuild_summaries: true,
            dedupe: true,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DreamReport {
    #[serde(default)]
    pub duplicate_groups: usize,
    #[serde(default)]
    pub duplicates_merged: usize,
    #[serde(default)]
    pub canonical_kept: Vec<String>,
    #[serde(default)]
    pub summaries_rebuilt: usize,
    #[serde(default)]
    pub summaries_superseded: usize,
    #[serde(default)]
    pub forgetting: ForgettingReport,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DedupeGroup {
    pub canonical: MemoryRecord,
    pub duplicates: Vec<MemoryRecord>,
}

pub fn dedupe_groups(records: &[MemoryRecord], threshold: f32) -> Vec<DedupeGroup> {
    let mut ordered: Vec<&MemoryRecord> = records.iter().collect();
    ordered.sort_by(|a, b| {
        let confidence = b
            .confidence
            .partial_cmp(&a.confidence)
            .unwrap_or(std::cmp::Ordering::Equal);
        if confidence.is_eq() {
            a.created_at.cmp(&b.created_at)
        } else {
            confidence
        }
    });
    let mut assigned: HashSet<String> = HashSet::new();
    let mut groups: Vec<DedupeGroup> = Vec::new();
    for (index, candidate) in ordered.iter().enumerate() {
        if assigned.contains(&candidate.id) || candidate.embedding.is_none() {
            continue;
        }
        let mut group = DedupeGroup {
            canonical: (*candidate).clone(),
            duplicates: Vec::new(),
        };
        assigned.insert(candidate.id.clone());
        for other in ordered.iter().skip(index + 1) {
            if assigned.contains(&other.id) {
                continue;
            }
            let Some(embedding) = other.embedding.as_deref() else {
                continue;
            };
            let Some(canonical_embedding) = group.canonical.embedding.as_deref() else {
                continue;
            };
            if cosine_similarity(canonical_embedding, embedding) >= threshold {
                assigned.insert(other.id.clone());
                group.duplicates.push((*other).clone());
            }
        }
        if !group.duplicates.is_empty() {
            groups.push(group);
        }
    }
    groups
}

pub fn stale_summaries(
    summaries: &[MemoryRecord],
    recent: &[MemoryRecord],
    floor: usize,
) -> Vec<MemoryRecord> {
    summaries
        .iter()
        .filter(|summary| {
            let newer = recent
                .iter()
                .filter(|record| record.created_at > summary.created_at)
                .count();
            newer >= floor
                || summary
                    .created_at
                    .parse::<chrono::DateTime<chrono::Utc>>()
                    .is_err()
        })
        .cloned()
        .collect()
}

pub fn rebuild_summary_text(
    level: &str,
    old_summary: &MemoryRecord,
    recent: &[MemoryRecord],
) -> String {
    let mut lines: Vec<String> = Vec::new();
    lines.push(format!("{level} summary (rebuilt):"));
    let old_text = truncate_chars(old_summary.content.trim(), 240);
    if !old_text.is_empty() {
        lines.push(old_text);
    }
    let mut newest: Vec<&MemoryRecord> = recent.iter().collect();
    newest.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    for record in newest.iter().take(REBUILD_SOURCE_LIMIT) {
        let text = truncate_chars(record.content.trim(), 160);
        if !text.is_empty() && !lines.contains(&text) {
            lines.push(text);
        }
    }
    lines.join(&super::newline())
}

pub async fn run_dream(
    substrate: &Substrate,
    owner: &str,
    workspace: &str,
    policy: &DreamPolicy,
) -> JobResult<DreamReport> {
    run_dream_with(substrate, owner, workspace, policy, |level, old, recent| {
        rebuild_summary_text(level, old, recent)
    })
    .await
}

pub async fn run_dream_with<F>(
    substrate: &Substrate,
    owner: &str,
    workspace: &str,
    policy: &DreamPolicy,
    mut rebuild_text: F,
) -> JobResult<DreamReport>
where
    F: FnMut(&str, &MemoryRecord, &[MemoryRecord]) -> String,
{
    let mut report = DreamReport::default();
    let now = now_rfc3339();

    if policy.dedupe {
        let active = substrate
            .active_records(&RecordSelector::active(owner, workspace).with_limit(SCAN_LIMIT))
            .await
            .map_err(|error| storage_error(format!("dreamer: active scan: {error}")))?;
        for group in dedupe_groups(&active, DEDUPE_COSINE_THRESHOLD) {
            report.duplicate_groups += 1;
            report.canonical_kept.push(group.canonical.id.clone());
            for duplicate in &group.duplicates {
                let closed = substrate
                    .close_record(&duplicate.id, Some(&group.canonical.id), &now)
                    .await
                    .map_err(|error| {
                        storage_error(format!("dreamer: closing duplicate: {error}"))
                    })?;
                if closed {
                    report.duplicates_merged += 1;
                }
            }
        }
    }

    if policy.rebuild_summaries {
        let summaries = substrate
            .active_records(&RecordSelector::active(owner, workspace).with_limit(SCAN_LIMIT))
            .await
            .map_err(|error| storage_error(format!("dreamer: summary scan: {error}")))?;
        let summaries: Vec<MemoryRecord> = summaries
            .into_iter()
            .filter(|record| record.category == "summary")
            .collect();
        if !summaries.is_empty() {
            let recent: Vec<MemoryRecord> = substrate
                .active_records(&RecordSelector::active(owner, workspace).with_limit(SCAN_LIMIT))
                .await
                .map_err(|error| storage_error(format!("dreamer: recent scan: {error}")))?;
            let recent: Vec<MemoryRecord> = recent
                .into_iter()
                .filter(|record| record.category != "summary")
                .collect();
            for summary in stale_summaries(&summaries, &recent, SUMMARY_STALENESS_FLOOR) {
                let level = summary
                    .about
                    .clone()
                    .unwrap_or_else(|| "session".to_string());
                let text = rebuild_text(&level, &summary, &recent);
                let rebuilt_id = substrate
                    .write_summary(
                        owner,
                        workspace,
                        &level,
                        summary.asserted_at.as_str(),
                        &text,
                        None,
                    )
                    .await
                    .map_err(|error| {
                        storage_error(format!("dreamer: writing rebuilt summary: {error}"))
                    })?;
                report.summaries_rebuilt += 1;
                let closed = substrate
                    .close_record(&summary.id, Some(&rebuilt_id), &now)
                    .await
                    .map_err(|error| {
                        storage_error(format!("dreamer: superseding stale summary: {error}"))
                    })?;
                if closed {
                    report.summaries_superseded += 1;
                }
            }
        }
    }

    report.forgetting = run_forgetting(substrate, owner, &policy.forgetting).await?;

    Ok(report)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::lifecycle_jobs::mock::MockSubstrate;
    use crate::lifecycle_jobs::states;

    const T1: &str = "2026-01-01T00:00:00+00:00";
    const T2: &str = "2026-02-01T00:00:00+00:00";

    fn with_embedding(record: &mut MemoryRecord, vector: Vec<f32>) {
        record.embedding = Some(vector);
    }

    #[test]
    fn near_identical_embeddings_cluster() {
        let mock_state = MockSubstrate::new();
        {
            let mut state = mock_state.lock();
            let mut a = state.insert(
                "a",
                "the same sentence",
                Some("topic"),
                "experiential",
                "knowledge",
                T1,
            );
            let mut b = state.insert(
                "b",
                "the same sentence",
                Some("topic"),
                "experiential",
                "knowledge",
                T2,
            );
            let mut c = state.insert(
                "c",
                "a different sentence entirely",
                Some("other"),
                "experiential",
                "knowledge",
                T2,
            );
            with_embedding(&mut a, vec![1.0, 0.0, 0.0]);
            with_embedding(&mut b, vec![0.99, 0.01, 0.0]);
            with_embedding(&mut c, vec![0.0, 1.0, 0.0]);
            state.records.clear();
            state.records.push(a);
            state.records.push(b);
            state.records.push(c);
        }
        let state = mock_state.lock();
        let groups = dedupe_groups(&state.records, DEDUPE_COSINE_THRESHOLD);
        assert_eq!(groups.len(), 1);
        assert_eq!(
            groups[0].canonical.id, "a",
            "higher confidence, earlier on ties"
        );
        assert_eq!(groups[0].duplicates.len(), 1);
        assert_eq!(groups[0].duplicates[0].id, "b");
    }

    #[test]
    fn records_without_embeddings_never_merge() {
        let mock_state = MockSubstrate::new();
        {
            let mut state = mock_state.lock();
            let mut a = state.insert(
                "a",
                "identical text",
                Some("topic"),
                "experiential",
                "knowledge",
                T1,
            );
            let b = state.insert(
                "b",
                "identical text",
                Some("topic"),
                "experiential",
                "knowledge",
                T2,
            );
            with_embedding(&mut a, vec![1.0, 0.0]);
            state.records.clear();
            state.records.push(a);
            state.records.push(b);
        }
        let state = mock_state.lock();
        assert!(dedupe_groups(&state.records, DEDUPE_COSINE_THRESHOLD).is_empty());
    }

    #[test]
    fn staleness_needs_enough_newer_records() {
        let mock_state = MockSubstrate::new();
        {
            let mut state = mock_state.lock();
            state.insert(
                "sum",
                "week 1 recap",
                Some("week"),
                "experiential",
                "summary",
                T1,
            );
            for index in 0..4 {
                state.insert(
                    &format!("r{index}"),
                    &format!("event {index}"),
                    Some("topic"),
                    "experiential",
                    "knowledge",
                    T2,
                );
            }
        }
        let state = mock_state.lock();
        let summaries: Vec<MemoryRecord> = state
            .records
            .iter()
            .filter(|record| record.category == "summary")
            .cloned()
            .collect();
        let recent: Vec<MemoryRecord> = state
            .records
            .iter()
            .filter(|record| record.category != "summary")
            .cloned()
            .collect();

        assert!(stale_summaries(&summaries, &recent, SUMMARY_STALENESS_FLOOR).is_empty());
        let stale = stale_summaries(&summaries, &recent, 4);
        assert_eq!(stale.len(), 1);
        assert_eq!(stale[0].id, "sum");
    }

    #[tokio::test]
    async fn the_pass_merges_duplicates_and_supersedes_them() {
        let mock = Arc::new(MockSubstrate::new());
        {
            let mut state = mock.lock();
            let mut a = state.insert(
                "a",
                "the same sentence",
                Some("topic"),
                "experiential",
                "knowledge",
                T1,
            );
            let mut b = state.insert(
                "b",
                "the same sentence",
                Some("topic"),
                "experiential",
                "knowledge",
                T2,
            );
            with_embedding(&mut a, vec![1.0, 0.0, 0.0]);
            with_embedding(&mut b, vec![0.99, 0.01, 0.0]);
            state.records.clear();
            state.records.push(a);
            state.records.push(b);
        }
        let substrate: Substrate = mock.clone();
        let report = run_dream(&substrate, "owner-a", "test", &DreamPolicy::default())
            .await
            .unwrap();

        assert_eq!(report.duplicate_groups, 1);
        assert_eq!(report.duplicates_merged, 1);
        assert_eq!(report.canonical_kept, vec!["a".to_string()]);

        let state = mock.lock();
        assert_eq!(state.state_of("a").as_deref(), Some(states::ACTIVE));
        assert_eq!(state.state_of("b").as_deref(), Some(states::SUPERSEDED));
        let closed = state
            .records
            .iter()
            .find(|record| record.id == "b")
            .unwrap();
        assert_eq!(closed.supersedes.as_deref(), Some("a"));
    }

    #[tokio::test]
    async fn the_pass_rebuilds_stale_summaries() {
        let mock = Arc::new(MockSubstrate::new());
        {
            let mut state = mock.lock();
            state.insert(
                "sum",
                "week 1 recap",
                Some("week"),
                "experiential",
                "summary",
                T1,
            );
            for index in 0..6 {
                state.insert(
                    &format!("r{index}"),
                    &format!("event number {index}"),
                    Some("topic"),
                    "experiential",
                    "knowledge",
                    T2,
                );
            }
        }
        let substrate: Substrate = mock.clone();
        let report = run_dream(&substrate, "owner-a", "test", &DreamPolicy::default())
            .await
            .unwrap();

        assert_eq!(report.summaries_rebuilt, 1);
        assert_eq!(report.summaries_superseded, 1);

        let state = mock.lock();
        assert_eq!(state.state_of("sum").as_deref(), Some(states::SUPERSEDED));
        let rebuilt = state
            .records
            .iter()
            .find(|record| record.category == "summary" && record.id != "sum")
            .expect("rebuilt summary written");
        assert_eq!(rebuilt.about.as_deref(), Some("week"));
        assert!(rebuilt.content.contains("event number"));
    }

    #[tokio::test]
    async fn the_pass_triggers_the_forgetter() {
        let mock = Arc::new(MockSubstrate::new());
        {
            let mut state = mock.lock();
            let ancient = MemoryRecord {
                created_at: "2025-01-01T00:00:00+00:00".to_string(),
                asserted_at: "2025-01-01T00:00:00+00:00".to_string(),
                valid_from: "2025-01-01T00:00:00+00:00".to_string(),
                salience: 0.0,
                ..state.insert(
                    "ancient",
                    "a forgotten thought",
                    Some("topic"),
                    "experiential",
                    "knowledge",
                    "2025-01-01T00:00:00+00:00",
                )
            };
            state.records.push(ancient.clone());
            state.stale_rows = vec![ancient];
        }
        let substrate: Substrate = mock.clone();
        let policy = DreamPolicy {
            forgetting: ForgettingPolicy {
                min_keep: 0,
                ..ForgettingPolicy::default()
            },
            ..DreamPolicy::default()
        };
        let report = run_dream(&substrate, "owner-a", "test", &policy)
            .await
            .unwrap();

        assert_eq!(report.forgetting.forgotten, 1);
        assert_eq!(report.forgetting.forgotten_ids, vec!["ancient".to_string()]);
        let state = mock.lock();
        assert_eq!(
            state.state_of("ancient").as_deref(),
            Some(states::FORGOTTEN)
        );
    }

    #[test]
    fn rebuilt_text_is_extractive_deduplicated_and_newest_first() {
        let mock_state = MockSubstrate::new();
        {
            let mut state = mock_state.lock();
            let summary = state.insert(
                "sum",
                "old week recap",
                Some("week"),
                "experiential",
                "summary",
                T1,
            );
            let recent = vec![
                state.insert(
                    "r1",
                    "oldest event",
                    Some("t"),
                    "experiential",
                    "knowledge",
                    T1,
                ),
                state.insert(
                    "r2",
                    "newest event",
                    Some("t"),
                    "experiential",
                    "knowledge",
                    T2,
                ),
            ];
            let _ = summary;
            let text = rebuild_summary_text("week", state.find("sum").unwrap(), &recent);
            assert!(text.starts_with("week summary (rebuilt):"));
            assert!(text.contains("old week recap"), "the old text leads");
            let newest_index = text.find("newest event").expect("newest present");
            let oldest_index = text.find("oldest event").expect("oldest present");
            assert!(newest_index < oldest_index, "newest records come first");
        }
    }
}
