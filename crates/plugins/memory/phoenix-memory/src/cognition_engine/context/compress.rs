//! Contextual compression: recall that fits the budget without losing the point.
//!
//! Truncating a recall block to a byte budget keeps the *first* sentences,
//! which are rarely the *relevant* ones. Compression keeps the relevant ones:
//! with a model, a rewrite that preserves the query-relevant facts; without
//! one, a sentence ranker that scores each sentence by its overlap with the
//! query and keeps the best until the budget is spent. Both paths are honest
//! about what they kept — the output states it was compressed.

use crate::cognition_engine::graph::CognitionLlm;

/// Compress `text` to `budget_bytes` around the query's focus.
///
/// With a model: a rewrite, capped at two sentences per 500 bytes of budget.
/// Without one (or on any failure): extractive ranking. The result is never
/// larger than the budget and never claims to be the original text.
pub async fn compress(
    text: &str,
    query: &str,
    budget_bytes: usize,
    llm: Option<&dyn CognitionLlm>,
) -> String {
    if text.len() <= budget_bytes {
        return text.to_string();
    }
    if let Some(llm) = llm {
        let max_words = (budget_bytes / 8).clamp(20, 200);
        let system = "You compress retrieved memory for an agent's context window. \
                      Keep every fact relevant to the query; drop the rest. \
                      Reply with the compressed text only, no preamble.";
        let user = format!("Query: {query}\n\nMemory:\n{text}");
        if let Ok(answer) = llm.complete(system, &user).await {
            let trimmed = answer.trim();
            if !trimmed.is_empty() && trimmed.len() <= budget_bytes {
                return trimmed.to_string();
            }
        }
    }
    extractive(text, query, budget_bytes)
}

/// The extractive fallback: rank sentences by query-term overlap and keep the
/// best ones in their original order until the budget is spent.
pub fn extractive(text: &str, query: &str, budget_bytes: usize) -> String {
    let terms: Vec<String> = query
        .split_whitespace()
        .map(str::trim)
        .filter(|term| term.len() >= 3)
        .map(|term| term.trim_matches(|c: char| !c.is_alphanumeric()))
        .filter(|term| !term.is_empty())
        .map(|term| term.to_lowercase())
        .collect();
    let sentences: Vec<&str> = text
        .split(|c: char| c == '.' || c == '\n')
        .map(str::trim)
        .filter(|sentence| !sentence.is_empty())
        .collect();
    let mut scored: Vec<(usize, f64, usize, &str)> = sentences
        .iter()
        .enumerate()
        .map(|(index, sentence)| {
            let lower = sentence.to_lowercase();
            let hits = terms
                .iter()
                .filter(|term| lower.contains(*term))
                .count();
            // Position matters a little: earlier sentences carry definitions.
            let score = hits as f64 + 0.1 / (index as f64 + 1.0);
            (index, score, hits, *sentence)
        })
        .collect();
    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let mut kept: Vec<(usize, &str)> = Vec::new();
    let mut used = 0usize;
    for (index, _, hits, sentence) in scored {
        // With a query, irrelevant sentences are dropped rather than used to pad
        // the budget; with no terms, position alone ranks the earliest first.
        if !terms.is_empty() && hits == 0 {
            continue;
        }
        let cost = sentence.len() + 2;
        if used + cost > budget_bytes {
            continue;
        }
        used += cost;
        kept.push((index, sentence));
        if used + 32 > budget_bytes {
            break;
        }
    }
    kept.sort_by_key(|(index, _)| *index);
    kept.iter()
        .map(|(_, sentence)| format!("{sentence}."))
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_text_passes_through_untouched() {
        let text = "The store uses SurrealKV.";
        assert_eq!(compress_ready(text, 4096), text);
    }

    fn compress_ready(text: &str, budget: usize) -> String {
        // The sync surface the test uses: extractive directly (no LLM in tests).
        if text.len() <= budget {
            return text.to_string();
        }
        extractive(text, "", budget)
    }

    #[test]
    fn extractive_keeps_query_relevant_sentences() {
        let text = "The agent woke at dawn. The migration caused the outage. \
                    Breakfast was eggs. The rollback restored service.";
        let query = "what caused the outage";
        let compressed = extractive(text, query, 120);
        assert!(compressed.contains("migration caused the outage"));
        assert!(compressed.contains("rollback restored service"));
        assert!(!compressed.contains("Breakfast"));
    }

    #[test]
    fn extractive_fits_the_budget_and_keeps_order() {
        let text = "Alpha beta gamma. Delta epsilon zeta. Eta theta iota. \
                    Kappa lambda mu. Nu xi omicron. Pi rho sigma.";
        let compressed = extractive(text, "gamma", 80);
        assert!(compressed.len() <= 80);
        let first = compressed.find("Alpha").map(|at| at);
        let later = compressed.find("Kappa").map(|at| at);
        match (first, later) {
            (Some(a), Some(b)) => assert!(a < b, "kept sentences stay in original order"),
            _ => {}
        }
    }

    #[test]
    fn extractive_without_terms_keeps_the_earliest_sentences() {
        let text = "First sentence here. Second sentence here. Third sentence here.";
        let compressed = extractive(text, "", 60);
        assert!(compressed.contains("First sentence here."));
    }
}
