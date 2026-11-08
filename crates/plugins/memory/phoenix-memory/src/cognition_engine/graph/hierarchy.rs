//! The summary hierarchy: recall with a resolution knob.
//!
//! One flat summary either covers everything or fits the budget — never both.
//! The hierarchy gives recall a resolution: L0 anchors episodes, L1 nodes roll
//! up episodes inside a time window, L2 nodes roll up L1s per thread, and L3 is
//! the lifetime distillation. Recall prefers the *highest* resolution that fits
//! the remaining context budget, so a byte-tight prompt gets the L3 paragraph
//! and a roomy one gets the L1 detail. Dream rollups keep the tree current.

use surrealdb::types::SurrealValue;

use crate::cognition_engine::repo::CognitionRepo;
use crate::cognition_engine::types::{CognitionResult, HierarchyNode, OwnerScope};

fn tokens(text: &str) -> i64 {
    (text.len() as i64) / 4 + 1
}

/// Roll a set of sources into one L1 window node.
///
/// The content is the extractive join — one bullet per source, trimmed —
/// unless a model distills it. Either way the node carries the sources it
/// covers, so a reader can always descend.
pub async fn rollup_window(
    repo: &CognitionRepo,
    owner: &OwnerScope,
    sources: &[(String, String)],
    covers_from: Option<String>,
    covers_to: Option<String>,
    llm: Option<&dyn crate::cognition_engine::graph::CognitionLlm>,
) -> CognitionResult<HierarchyNode> {
    let content = match llm {
        Some(llm) if sources.len() >= 3 => {
            let system = "You roll up agent episodes into one window summary. \
                          Reply with at most 120 words, factual, no preamble.";
            let user = sources
                .iter()
                .map(|(id, text)| {
                    format!(
                        "- {id}: {}",
                        crate::cognition_engine::dream::truncate_for_rollup(text, 200)
                    )
                })
                .collect::<Vec<_>>()
                .join("\n");
            match llm.complete(system, &user).await {
                Ok(answer) if !answer.trim().is_empty() => answer.trim().to_string(),
                _ => extractive_join(sources),
            }
        }
        _ => extractive_join(sources),
    };
    let source_ids: Vec<String> = sources.iter().map(|(id, _)| id.clone()).collect();
    repo.insert_hierarchy_node(
        owner,
        1,
        None,
        &content,
        covers_from,
        covers_to,
        source_ids,
        tokens(&content),
    )
    .await
}

/// Roll L1 nodes up into an L2 node.
pub async fn rollup_level(
    repo: &CognitionRepo,
    owner: &OwnerScope,
    level: i64,
    children: &[HierarchyNode],
    llm: Option<&dyn crate::cognition_engine::graph::CognitionLlm>,
) -> CognitionResult<HierarchyNode> {
    let sources: Vec<(String, String)> = children
        .iter()
        .map(|node| (node.record_id.clone(), node.content.clone()))
        .collect();
    let content = match llm {
        Some(llm) if sources.len() >= 3 => {
            let system = "You roll up memory summaries into one higher-level summary. \
                          Reply with at most 100 words, factual, no preamble.";
            let user = sources
                .iter()
                .map(|(id, text)| format!("- {id}: {text}"))
                .collect::<Vec<_>>()
                .join("\n");
            match llm.complete(system, &user).await {
                Ok(answer) if !answer.trim().is_empty() => answer.trim().to_string(),
                _ => extractive_join(&sources),
            }
        }
        _ => extractive_join(&sources),
    };
    let covers_from = children
        .iter()
        .filter_map(|node| node.covers_from.clone())
        .min();
    let covers_to = children
        .iter()
        .filter_map(|node| node.covers_to.clone())
        .max();
    let source_ids: Vec<String> = children.iter().map(|node| node.record_id.clone()).collect();
    let parent = children.first().and_then(|node| node.parent_id.clone());
    repo.insert_hierarchy_node(
        owner,
        level + 1,
        parent,
        &content,
        covers_from,
        covers_to,
        source_ids,
        tokens(&content),
    )
    .await
}

/// The lifetime distillation: one L3 node over the newest L1/L2 nodes.
pub async fn distill(
    repo: &CognitionRepo,
    owner: &OwnerScope,
    llm: Option<&dyn crate::cognition_engine::graph::CognitionLlm>,
) -> CognitionResult<Option<HierarchyNode>> {
    let children = repo.list_hierarchy(owner, 1, 12).await?;
    if children.len() < 3 {
        return Ok(None);
    }
    let node = rollup_level(repo, owner, 3, &children, llm).await?;
    Ok(Some(node))
}

/// Full-text search over the tree.
pub async fn search(
    repo: &CognitionRepo,
    owner: &OwnerScope,
    query: &str,
    limit: usize,
) -> CognitionResult<Vec<HierarchyNode>> {
    #[derive(surrealdb::types::SurrealValue, serde::Deserialize)]
    struct Row {
        record_id: String,
        level: i64,
        parent_id: Option<String>,
        content: String,
        covers_from: Option<surrealdb::types::Datetime>,
        covers_to: Option<surrealdb::types::Datetime>,
        source_ids: Vec<String>,
        token_count: i64,
        created_at: surrealdb::types::Datetime,
    }
    let rows: Vec<Row> = repo
        .engine()
        .query_with(
            "SELECT record_id, level, parent_id, content, covers_from, covers_to, \
             source_ids, token_count, created_at FROM memory_hierarchy \
             WHERE owner_id = $owner AND scope = $scope AND content @@ $query \
             ORDER BY level DESC, created_at DESC LIMIT $limit;",
            vec![
                (
                    "owner",
                    phoenix_storage_surrealdb::engine::value(owner.owner_id.clone()),
                ),
                (
                    "scope",
                    phoenix_storage_surrealdb::engine::value(owner.scope.clone()),
                ),
                (
                    "query",
                    phoenix_storage_surrealdb::engine::value(query.to_string()),
                ),
                (
                    "limit",
                    phoenix_storage_surrealdb::engine::value(limit as u32),
                ),
            ],
        )
        .await
        .map_err(|error| {
            crate::cognition_engine::types::CognitionError::Storage(error.to_string())
        })?;
    Ok(rows
        .into_iter()
        .map(|row| HierarchyNode {
            record_id: row.record_id,
            level: row.level,
            parent_id: row.parent_id,
            content: row.content,
            covers_from: row.covers_from.map(|value| value.to_string()),
            covers_to: row.covers_to.map(|value| value.to_string()),
            source_ids: row.source_ids,
            token_count: row.token_count,
            created_at: row.created_at.to_string(),
        })
        .collect())
}

/// Render the tree at the highest resolution that fits the budget.
///
/// L3 first (one paragraph), then L2, then L1 detail — the walk stops when the
/// budget is spent, which is exactly the "prefer the highest resolution that
/// fits" rule.
pub fn render(nodes: &[HierarchyNode], budget_bytes: usize) -> String {
    let mut out = String::new();
    for level in [3, 2, 1] {
        for node in nodes.iter().filter(|node| node.level == level) {
            let line = format!("[L{}] {}\n", node.level, node.content.trim());
            if out.len() + line.len() > budget_bytes {
                return out;
            }
            out.push_str(&line);
        }
    }
    out
}

fn extractive_join(sources: &[(String, String)]) -> String {
    sources
        .iter()
        .map(|(id, text)| {
            format!(
                "- {}: {}",
                id,
                crate::cognition_engine::dream::truncate_for_rollup(text, 160)
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(level: i64, content: &str) -> HierarchyNode {
        HierarchyNode {
            record_id: format!("n{level}"),
            level,
            parent_id: None,
            content: content.into(),
            covers_from: None,
            covers_to: None,
            source_ids: vec![],
            token_count: tokens(content),
            created_at: "2026-01-01T00:00:00Z".into(),
        }
    }

    #[test]
    fn render_prefers_the_highest_resolution() {
        let nodes = vec![node(1, "window detail"), node(3, "lifetime paragraph")];
        let text = render(&nodes, 4096);
        let lifetime = text.find("lifetime paragraph").expect("L3 present");
        let window = text.find("window detail").expect("L1 present");
        assert!(lifetime < window, "L3 renders before L1 detail");
    }

    #[test]
    fn render_stops_when_the_budget_is_spent() {
        let nodes = vec![node(3, "compact lifetime"), node(1, &"detail ".repeat(200))];
        let text = render(&nodes, 60);
        assert!(text.contains("compact lifetime"));
        assert!(!text.contains("detail detail detail detail"));
        assert!(text.len() <= 60);
    }

    #[test]
    fn token_estimate_is_rough() {
        assert_eq!(tokens(""), 1);
        assert_eq!(tokens("a".repeat(400).as_str()), 101);
    }
}
