//! Adaptive Agentic GraphRAG Query Router.
//!
//! Classifies an incoming agent or user query into the optimal retrieval
//! strategy so Phoenix avoids one-size-fits-all RAG latency and context bloat.

use serde::{Deserialize, Serialize};

/// Retrieval strategy selected by [`classify_query_strategy`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AgenticQueryStrategy {
    /// Simple fact, symbol, or keyword lookup -> `HNSW`/`DISKANN` + `BM25` (`search::rrf`).
    DirectHybrid,
    /// Multi-hop causal, dependency, or impact query -> HippoRAG PPR + `{1..N}` / `+shortest`.
    MultiHopPpr,
    /// Broad thematic or cross-project summary -> Leiden `graph_community` summaries.
    GlobalCommunity,
    /// Point-in-time / belief-audit query -> SurrealKV `VERSION $at` + `supersedes`.
    TemporalAudit,
}

/// Deterministic, zero-LLM-latency query classifier for adaptive GraphRAG routing.
pub fn classify_query_strategy(query: &str) -> AgenticQueryStrategy {
    let lower = query.to_ascii_lowercase();

    if lower.contains("before ")
        || lower.contains("at timestamp")
        || lower.contains("used to")
        || lower.contains("history of")
        || lower.contains("what did we believe")
        || lower.contains("version ")
    {
        return AgenticQueryStrategy::TemporalAudit;
    }

    if lower.contains("overall")
        || lower.contains("across all")
        || lower.contains("main themes")
        || lower.contains("high-level")
        || lower.contains("summarize the company")
        || lower.contains("overarching")
    {
        return AgenticQueryStrategy::GlobalCommunity;
    }

    if lower.contains("how does")
        || lower.contains("impact")
        || lower.contains("depend")
        || lower.contains("root cause")
        || lower.contains("connect")
        || lower.contains("path between")
        || lower.contains("blocker")
        || lower.contains("why did")
    {
        return AgenticQueryStrategy::MultiHopPpr;
    }

    AgenticQueryStrategy::DirectHybrid
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_all_four_agentic_graphrag_strategies() {
        assert_eq!(
            classify_query_strategy("what is the HNSW dimension in schema"),
            AgenticQueryStrategy::DirectHybrid
        );
        assert_eq!(
            classify_query_strategy("how does bug A impact deliverable B"),
            AgenticQueryStrategy::MultiHopPpr
        );
        assert_eq!(
            classify_query_strategy("summarize the main themes across all projects"),
            AgenticQueryStrategy::GlobalCommunity
        );
        assert_eq!(
            classify_query_strategy("what did we believe before step 12"),
            AgenticQueryStrategy::TemporalAudit
        );
    }
}
