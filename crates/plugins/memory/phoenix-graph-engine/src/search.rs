//! Pure retrieval helpers: fusion, keyword extraction and prompt rendering.
//!
//! The database already fuses BM25 and vector candidates with `search::rrf`;
//! these helpers cover the fusions that happen *outside* the database —
//! combining ranked lists the graph walk produced, enriching a query with its
//! salient terms, and rendering a context bundle into prompt sections.

use std::collections::HashMap;

use crate::types::GraphContextBundle;

/// Reciprocal rank fusion over ranked id lists. `k` is the smoothing constant.
pub fn rrf_fuse(lists: &[Vec<String>], k: f64) -> Vec<(String, f64)> {
    let mut scores: HashMap<String, f64> = HashMap::new();
    for list in lists {
        for (rank, id) in list.iter().enumerate() {
            *scores.entry(id.clone()).or_default() += 1.0 / (k + rank as f64 + 1.0);
        }
    }
    let mut fused: Vec<(String, f64)> = scores.into_iter().collect();
    fused.sort_by(|a, b| {
        b.1.partial_cmp(&a.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.0.cmp(&b.0))
    });
    fused
}

/// The words of a query worth matching, with stopwords removed. Used to
/// enrich the BM25 text when the raw query is too conversational.
pub fn extract_keywords(query: &str, limit: usize) -> Vec<String> {
    const STOPWORDS: &[&str] = &[
        "the",
        "a",
        "an",
        "of",
        "in",
        "on",
        "at",
        "to",
        "for",
        "with",
        "by",
        "from",
        "as",
        "is",
        "are",
        "was",
        "were",
        "be",
        "been",
        "has",
        "have",
        "had",
        "do",
        "does",
        "did",
        "will",
        "would",
        "should",
        "could",
        "can",
        "may",
        "might",
        "must",
        "what",
        "which",
        "who",
        "whom",
        "whose",
        "how",
        "why",
        "when",
        "where",
        "that",
        "this",
        "these",
        "those",
        "it",
        "its",
        "and",
        "or",
        "but",
        "if",
        "then",
        "than",
        "so",
        "such",
        "there",
        "here",
        "not",
        "no",
        "about",
        "into",
        "over",
        "under",
        "between",
        "against",
        "during",
        "without",
        "within",
        "tell",
        "me",
        "give",
        "show",
        "find",
        "list",
        "explain",
        "describe",
        "summarize",
        "please",
    ];
    let mut counts: HashMap<String, i64> = HashMap::new();
    for word in query.to_lowercase().split(|c: char| !c.is_alphanumeric()) {
        if word.chars().count() < 2 || STOPWORDS.contains(&word) {
            continue;
        }
        *counts.entry(word.to_string()).or_default() += 1;
    }
    let mut words: Vec<(String, i64)> = counts.into_iter().collect();
    words.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    words.truncate(limit);
    words.into_iter().map(|(word, _)| word).collect()
}

/// Render a bundle into the prompt sections an answering pass consumes.
pub fn render_context(bundle: &GraphContextBundle) -> String {
    let mut sections = Vec::new();
    if !bundle.communities.is_empty() {
        let mut block = String::from("### Communities\n");
        for community in &bundle.communities {
            block.push_str(&format!(
                "- [{}] {} — {}\n",
                community.level, community.title, community.summary
            ));
        }
        sections.push(block);
    }
    if !bundle.entities.is_empty() {
        let mut block = String::from("### Entities\n");
        for entity in &bundle.entities {
            block.push_str(&format!(
                "- {} ({}, degree {}) — {}\n",
                entity.name, entity.entity_type, entity.degree, entity.description
            ));
        }
        sections.push(block);
    }
    if !bundle.relations.is_empty() {
        let mut block = String::from("### Relations\n");
        for relation in &bundle.relations {
            block.push_str(&format!(
                "- {} —{}→ {}: {}\n",
                relation.from_name, relation.predicate, relation.to_name, relation.fact
            ));
        }
        sections.push(block);
    }
    if !bundle.claims.is_empty() {
        let mut block = String::from("### Claims\n");
        for claim in &bundle.claims {
            block.push_str(&format!("- [{}] {}\n", claim.claim_type, claim.claim_text));
        }
        sections.push(block);
    }
    if !bundle.chunks.is_empty() {
        let mut block = String::from("### Sources\n");
        for (index, chunk) in bundle.chunks.iter().enumerate() {
            block.push_str(&format!("[source {index}] {}\n", chunk.text));
        }
        sections.push(block);
    }
    sections.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fusion_prefers_ids_ranked_high_everywhere() {
        let a = vec!["x".to_string(), "y".to_string(), "z".to_string()];
        let b = vec!["y".to_string(), "x".to_string(), "w".to_string()];
        let fused = rrf_fuse(&[a, b], 60.0);
        assert_eq!(fused[0].0, "x");
        assert_eq!(fused[1].0, "y");
    }

    #[test]
    fn keywords_drop_stopwords() {
        let keywords = extract_keywords("Tell me about the Phoenix knowledge graph", 5);
        assert!(keywords.contains(&"phoenix".to_string()));
        assert!(keywords.contains(&"knowledge".to_string()));
        assert!(!keywords.contains(&"the".to_string()));
        assert!(!keywords.contains(&"me".to_string()));
    }
}
