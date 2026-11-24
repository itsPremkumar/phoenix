use crate::cognition_engine::graph::CognitionLlm;
use crate::cognition_engine::repo::CognitionRepo;
use crate::cognition_engine::types::{
    CognitionResult, OwnerScope, ReflectionInput, ReflectionKind, ReflectionRecord,
};

const MAIN_TREE: &str = "main";

pub async fn should_reflect(
    repo: &CognitionRepo,
    owner: &OwnerScope,
    config: &phoenix_config::CognitionConfig,
    episodes_since_last: usize,
) -> CognitionResult<bool> {
    if !config.reflection || episodes_since_last < config.reflection_min_episodes {
        return Ok(false);
    }
    let existing = repo.list_reflections(owner, MAIN_TREE, 50).await?;
    if existing.is_empty() {
        return Ok(true);
    }
    let average = existing.iter().map(|node| node.importance).sum::<f64>() / existing.len() as f64;
    Ok(average >= config.reflection_threshold)
}

pub async fn maybe_reflect(
    repo: &CognitionRepo,
    owner: &OwnerScope,
    config: &phoenix_config::CognitionConfig,
    episode_summaries: &[String],
    llm: Option<&dyn CognitionLlm>,
) -> CognitionResult<Option<ReflectionRecord>> {
    if !config.reflection {
        return Ok(None);
    }
    let Some(llm) = llm else {
        return Ok(None);
    };
    if episode_summaries.len() < config.reflection_min_episodes {
        return Ok(None);
    }
    let system = "You reflect on an agent's recent episodes. \
                  Reply with only JSON: {\"question\": string, \"statement\": string, \"importance\": number 0.0-1.0}. \
                  The statement is one or two sentences of general insight, not a retelling.";
    let user = episode_summaries
        .iter()
        .map(|summary| format!("- {summary}"))
        .collect::<Vec<_>>()
        .join("\n");
    let answer = match llm.complete(system, &user).await {
        Ok(answer) => answer,
        Err(_) => return Ok(None),
    };
    let parsed: serde_json::Value = match serde_json::from_str(answer.trim()) {
        Ok(value) => value,
        Err(_) => return Ok(None),
    };
    let statement = parsed
        .get("statement")
        .and_then(|value| value.as_str())
        .map(str::trim)
        .filter(|statement| !statement.is_empty());
    let Some(statement) = statement else {
        return Ok(None);
    };
    let question = parsed
        .get("question")
        .and_then(|value| value.as_str())
        .map(str::to_string);
    let importance = parsed
        .get("importance")
        .and_then(|value| value.as_f64())
        .unwrap_or(0.5)
        .clamp(0.0, 1.0);
    let existing = repo.list_reflections(owner, MAIN_TREE, 50).await?;
    let parent = existing
        .iter()
        .max_by_key(|node| node.depth)
        .map(|node| (node.record_id.clone(), node.depth))
        .unwrap_or_default();
    let evidence = episode_summaries
        .iter()
        .filter_map(|summary| summary.split_once(':').map(|(id, _)| id.trim().to_string()))
        .filter(|id| !id.is_empty())
        .take(64)
        .collect::<Vec<_>>();
    repo.insert_reflection(
        owner,
        &ReflectionInput {
            tree_id: MAIN_TREE.to_string(),
            parent_id: if parent.0.is_empty() {
                None
            } else {
                Some(parent.0)
            },
            depth: parent.1 + 1,
            question,
            statement: statement.to_string(),
            evidence_ids: evidence,
            importance,
            kind: ReflectionKind::Reflection,
        },
    )
    .await
    .map(Some)
}

pub fn render(nodes: &[ReflectionRecord], budget_bytes: usize) -> String {
    let mut out = String::new();
    for node in nodes {
        let indent = "  ".repeat(node.depth.clamp(0, 8) as usize);
        let line = format!(
            "{indent}- {} (importance {:.2})\n",
            node.statement.trim(),
            node.importance
        );
        if out.len() + line.len() > budget_bytes {
            break;
        }
        out.push_str(&line);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(depth: i64, statement: &str, importance: f64) -> ReflectionRecord {
        ReflectionRecord {
            record_id: format!("r{depth}"),
            tree_id: "main".into(),
            parent_id: None,
            depth,
            question: None,
            statement: statement.into(),
            evidence_ids: Vec::new(),
            importance,
            kind: ReflectionKind::Reflection,
            created_at: "2026-01-01T00:00:00Z".into(),
        }
    }

    #[test]
    fn render_indents_by_depth() {
        let nodes = vec![node(0, "root insight", 0.7), node(1, "deeper", 0.6)];
        let text = render(&nodes, 4096);
        assert!(text.contains("- root insight (importance 0.70)\n"));
        assert!(text.contains("  - deeper (importance 0.60)\n"));
    }

    #[test]
    fn render_fits_the_budget() {
        let nodes: Vec<ReflectionRecord> = (0..30)
            .map(|i| node(0, &format!("insight number {i}"), 0.5))
            .collect();
        let text = render(&nodes, 300);
        assert!(text.len() <= 300);
    }
}
