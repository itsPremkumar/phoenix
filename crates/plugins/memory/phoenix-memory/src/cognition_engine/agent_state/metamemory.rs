use surrealdb::types::{Datetime, SurrealValue};

use phoenix_storage_surrealdb::engine::value;

use crate::cognition_engine::repo::CognitionRepo;
use crate::cognition_engine::types::{
    CognitionError, CognitionResult, MemoryHealthReport, OwnerScope, UnknownRecord, UnknownState,
};

const DEFAULT_STABILITY_DAYS: f64 = 7.0;

const RETENTION_SAMPLE: u32 = 200;

const RESOLVE_SCAN: u32 = 500;

fn storage(error: phoenix_storage_surrealdb::error::SurrealError) -> CognitionError {
    CognitionError::Storage(error.to_string())
}

pub async fn remember_unknown(
    repo: &CognitionRepo,
    owner: &OwnerScope,
    question: &str,
    why: Option<String>,
    salience: f64,
) -> CognitionResult<UnknownRecord> {
    repo.upsert_unknown(owner, question, why, salience).await
}

pub async fn resolve_unknown(
    repo: &CognitionRepo,
    owner: &OwnerScope,
    record_id: &str,
    answer: &str,
) -> CognitionResult<()> {
    let unknowns = repo.list_unknowns(owner, None, RESOLVE_SCAN).await?;
    let Some(mut unknown) = unknowns
        .into_iter()
        .find(|unknown| unknown.record_id == record_id)
    else {
        tracing::debug!(%record_id, "resolve_unknown: record not found, nothing to resolve");
        return Ok(());
    };
    unknown.state = UnknownState::Resolved;
    unknown.answer = Some(answer.to_string());
    repo.save_unknown(owner, &unknown).await
}

pub fn calibration_brier(confidence: f64, was_correct: bool) -> f64 {
    let outcome = if was_correct { 1.0 } else { 0.0 };
    (confidence - outcome) * (confidence - outcome)
}

#[derive(Debug, Clone, SurrealValue, serde::Serialize, serde::Deserialize)]
struct TypeCountRow {
    memory_type: String,
    count: i64,
}

#[derive(Debug, Clone, SurrealValue, serde::Serialize, serde::Deserialize)]
struct RetentionRow {
    last_reinforced_at: Option<Datetime>,
    created_at: Datetime,
}

pub async fn avg_retention(
    repo: &CognitionRepo,
    owner: &OwnerScope,
    stability_days: f64,
) -> CognitionResult<f64> {
    let rows: Vec<RetentionRow> = repo
        .engine()
        .query_with(
            "SELECT last_reinforced_at, created_at FROM memory_item \
             WHERE owner_id = $owner AND scope = $scope AND state = 'active' \
             LIMIT $sample;",
            vec![
                ("owner", value(owner.owner_id.clone())),
                ("scope", value(owner.scope.clone())),
                ("sample", value(RETENTION_SAMPLE)),
            ],
        )
        .await
        .map_err(storage)?;
    if rows.is_empty() {
        return Ok(0.0);
    }
    let now = chrono::Utc::now();
    let total: f64 = rows
        .iter()
        .map(|row| {
            let anchor: chrono::DateTime<chrono::Utc> =
                row.last_reinforced_at.unwrap_or(row.created_at).into();
            crate::cognition_engine::forgetting::retention_between(stability_days, anchor, now)
        })
        .sum();
    Ok(total / rows.len() as f64)
}

pub async fn health_report(
    repo: &CognitionRepo,
    owner: &OwnerScope,
) -> CognitionResult<MemoryHealthReport> {
    let total_items = repo
        .count(owner, "memory_item", Some("state = 'active'"))
        .await?;
    let type_rows: Vec<TypeCountRow> = repo
        .engine()
        .query_with(
            "SELECT memory_type, count() AS count FROM memory_item \
             WHERE owner_id = $owner AND scope = $scope AND state = 'active' \
             GROUP BY memory_type;",
            vec![
                ("owner", value(owner.owner_id.clone())),
                ("scope", value(owner.scope.clone())),
            ],
        )
        .await
        .map_err(storage)?;
    let graph_nodes = repo.count(owner, "memory_entity", None).await?;
    let graph_edges = repo
        .count(owner, "memory_fact", Some("t_invalid IS NONE"))
        .await?;
    let invalidated_facts = repo
        .count(owner, "memory_fact", Some("t_invalid IS NOT NONE"))
        .await?;
    let reflections = repo.count(owner, "memory_reflection", None).await?;
    let unknowns_open = repo
        .count(owner, "memory_unknown", Some("state = 'open'"))
        .await?;
    let communities = repo.count(owner, "memory_community", None).await?;
    let stats = repo.bandit_stats(owner).await?;
    let mut strategy_pulls = std::collections::BTreeMap::new();
    let mut strategy_reward = std::collections::BTreeMap::new();
    for stat in stats {
        strategy_pulls.insert(stat.strategy.as_str().to_string(), stat.pulls);
        let mean = if stat.pulls > 0 {
            stat.reward_sum / stat.pulls as f64
        } else {
            0.0
        };
        strategy_reward.insert(stat.strategy.as_str().to_string(), mean);
    }
    Ok(MemoryHealthReport {
        total_items,
        by_type: type_rows
            .into_iter()
            .map(|row| (row.memory_type, row.count))
            .collect(),
        graph_nodes,
        graph_edges,
        invalidated_facts,
        reflections,
        unknowns_open,
        communities,
        avg_retention: avg_retention(repo, owner, DEFAULT_STABILITY_DAYS).await?,
        strategy_pulls,
        strategy_reward,
    })
}

pub fn render_health(report: &MemoryHealthReport) -> String {
    let mut lines = Vec::new();
    lines.push(format!(
        "memory: {} active items, avg retention {:.2}",
        report.total_items, report.avg_retention
    ));
    if !report.by_type.is_empty() {
        let types = report
            .by_type
            .iter()
            .map(|(memory_type, count)| format!("{memory_type} {count}"))
            .collect::<Vec<_>>()
            .join(", ");
        lines.push(format!("memory by type: {types}"));
    }
    lines.push(format!(
        "knowledge graph: {} entities, {} valid facts, {} invalidated",
        report.graph_nodes, report.graph_edges, report.invalidated_facts
    ));
    lines.push(format!(
        "reflections: {}; open known-unknowns: {}; communities: {}",
        report.reflections, report.unknowns_open, report.communities
    ));
    if !report.strategy_pulls.is_empty() {
        let arms = report
            .strategy_pulls
            .iter()
            .map(|(strategy, pulls)| {
                let reward = report.strategy_reward.get(strategy).copied().unwrap_or(0.0);
                format!("{strategy} {pulls} pulls, reward {reward:.2}")
            })
            .collect::<Vec<_>>()
            .join("; ");
        lines.push(format!("retrieval bandit: {arms}"));
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brier_score_charges_confident_wrong_answers_most() {
        assert_eq!(calibration_brier(1.0, true), 0.0);
        assert_eq!(calibration_brier(0.0, false), 0.0);
        assert!((calibration_brier(0.8, true) - 0.04).abs() < 1e-9);
        assert!((calibration_brier(0.8, false) - 0.64).abs() < 1e-9);
        assert!((calibration_brier(0.5, true) - 0.25).abs() < 1e-9);
        assert!((calibration_brier(0.8, false) - calibration_brier(0.2, true)).abs() < 1e-9);
    }

    #[test]
    fn brier_score_is_proper_for_hedged_answers() {
        assert!(calibration_brier(0.6, false) < calibration_brier(0.9, false));
        assert!(calibration_brier(0.6, true) > calibration_brier(0.9, true));
    }

    fn empty_report() -> MemoryHealthReport {
        MemoryHealthReport::default()
    }

    #[test]
    fn render_health_is_compact_and_deterministic() {
        let rendered = render_health(&empty_report());
        assert!(rendered.contains("memory: 0 active items, avg retention 0.00"));
        assert!(rendered.contains("knowledge graph: 0 entities, 0 valid facts, 0 invalidated"));
        assert!(rendered.contains("reflections: 0; open known-unknowns: 0; communities: 0"));
        assert!(!rendered.contains("memory by type:"));
        assert!(!rendered.contains("retrieval bandit:"));
    }

    #[test]
    fn render_health_orders_types_and_strategies_stably() {
        let mut report = empty_report();
        report.total_items = 42;
        report.avg_retention = 0.834;
        report.by_type.insert("semantic".into(), 20);
        report.by_type.insert("episodic".into(), 22);
        report.graph_nodes = 30;
        report.graph_edges = 48;
        report.invalidated_facts = 6;
        report.reflections = 3;
        report.unknowns_open = 2;
        report.communities = 4;
        report.strategy_pulls.insert("lexical".into(), 10);
        report.strategy_pulls.insert("vector".into(), 8);
        report.strategy_reward.insert("lexical".into(), 0.62);
        report.strategy_reward.insert("vector".into(), 0.75);
        let rendered = render_health(&report);
        assert!(rendered.contains("memory: 42 active items, avg retention 0.83"));
        let types_line = rendered
            .lines()
            .find(|line| line.starts_with("memory by type:"))
            .unwrap();
        assert_eq!(types_line, "memory by type: episodic 22, semantic 20");
        let bandit_line = rendered
            .lines()
            .find(|line| line.starts_with("retrieval bandit:"))
            .unwrap();
        assert_eq!(
            bandit_line,
            "retrieval bandit: lexical 10 pulls, reward 0.62; vector 8 pulls, reward 0.75"
        );
    }
}
