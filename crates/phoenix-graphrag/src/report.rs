//! Community reports, after GraphRAG.
//!
//! Every community gets a structural report — deterministic, offline, and
//! already useful for retrieval: its leading entities by degree, its dominant
//! predicates, and its highest-weight facts. When a language model is
//! configured, [`narrate`] replaces the structural summary with a written one;
//! the structural report always survives inside the JSON.

use phoenix_core::Result;
use phoenix_storage_surrealdb::{GraphEntityRow, GraphRelationRow};
use serde_json::json;

/// The report of one community.
#[derive(Debug, Clone)]
pub struct CommunityReport {
    pub title: String,
    pub summary: String,
    pub report: String,
}

/// Build the structural report of one community.
///
/// `edges` are the relations whose endpoints both sit in the community.
pub fn structural_report(
    members: &[&GraphEntityRow],
    edges: &[&GraphRelationRow],
) -> CommunityReport {
    let mut ordered: Vec<&&GraphEntityRow> = members.iter().collect();
    ordered.sort_by(|a, b| {
        b.degree
            .cmp(&a.degree)
            .then_with(|| b.pagerank.total_cmp(&a.pagerank))
            .then_with(|| a.name.cmp(&b.name))
    });
    let title = if ordered.is_empty() {
        "Empty community".to_string()
    } else {
        ordered
            .iter()
            .take(3)
            .map(|entity| entity.name.clone())
            .collect::<Vec<_>>()
            .join(" · ")
    };

    let mut predicates: std::collections::BTreeMap<String, i64> = Default::default();
    for edge in edges {
        *predicates.entry(edge.predicate.clone()).or_default() += 1;
    }
    let mut top_predicates: Vec<(String, i64)> = predicates.into_iter().collect();
    top_predicates.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    top_predicates.truncate(8);

    let mut facts: Vec<&GraphRelationRow> = edges.iter().copied().collect();
    facts.sort_by(|a, b| {
        b.weight
            .total_cmp(&a.weight)
            .then_with(|| a.relation_id.cmp(&b.relation_id))
    });
    facts.truncate(12);

    let leading = ordered
        .iter()
        .take(5)
        .map(|entity| entity.name.clone())
        .collect::<Vec<_>>()
        .join(", ");
    let summary = format!(
        "{} entities and {} relations. Leading entities: {}.",
        members.len(),
        edges.len(),
        if leading.is_empty() { "none" } else { &leading }
    );

    let report = json!({
        "entities": ordered
            .iter()
            .take(20)
            .map(|entity| json!({
                "name": entity.name,
                "type": entity.entity_type,
                "degree": entity.degree,
                "pagerank": entity.pagerank,
            }))
            .collect::<Vec<_>>(),
        "predicates": top_predicates
            .iter()
            .map(|(predicate, count)| json!({"predicate": predicate, "count": count}))
            .collect::<Vec<_>>(),
        "facts": facts
            .iter()
            .map(|edge| json!({
                "from": edge.from_entity,
                "to": edge.to_entity,
                "predicate": edge.predicate,
                "fact": edge.fact,
                "weight": edge.weight,
            }))
            .collect::<Vec<_>>(),
    })
    .to_string();

    CommunityReport {
        title,
        summary,
        report,
    }
}

/// The system prompt for narrated community reports.
pub const NARRATE_SYSTEM: &str = "You write knowledge-graph community reports. \
You receive one community's entities, predicates and top facts as JSON. \
Answer with a title line (max 8 words) and one summary paragraph (max 80 words) \
that states what this cluster is about and how its members relate. No other text.";

/// Replace a structural summary with an LLM narration. The structural JSON
/// stays as the report body; only the prose is rewritten.
pub async fn narrate(llm: &dyn crate::extract::GraphLlm, report: &str) -> Result<String> {
    let answer = llm.complete(NARRATE_SYSTEM, report).await?;
    let text = answer.trim();
    if text.is_empty() {
        return Err(phoenix_core::PhoenixError::Invalid(
            "community narration was empty".into(),
        ));
    }
    Ok(text.to_string())
}
