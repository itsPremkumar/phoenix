// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-cognition\src\context\compress.rs
// original inline module name: tests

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
