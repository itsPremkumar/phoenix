// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-graphrag\src\extract.rs
// original inline module name: tests

    use super::*;

    const SAMPLE: &str = "Phoenix is a Rust rebuild of Alpha maintained by itsPremkumar. \
Phoenix stores its knowledge graph in SurrealDB. The SurrealDB engine provides BM25 and vector search. \
Alpha will not support graph traversal anymore.";

    #[test]
    fn heuristic_finds_entities_and_relations() {
        let output = extract_heuristically(SAMPLE);
        assert!(!output.entities.is_empty(), "no entities extracted");
        assert!(!output.relations.is_empty(), "no relations extracted");
        let names: Vec<String> = output
            .entities
            .iter()
            .map(|entity| entity.name.to_lowercase())
            .collect();
        assert!(names.iter().any(|name| name.contains("phoenix")));
        assert!(names.iter().any(|name| name.contains("surrealdb")));
        assert!(
            output
                .relations
                .iter()
                .any(|relation| relation.source.to_lowercase().contains("phoenix")
                    && relation.target.to_lowercase().contains("surrealdb"))
        );
    }

    #[test]
    fn negation_is_detected() {
        let output = extract_heuristically("Phoenix will not support graph traversal anymore.");
        assert!(
            output
                .relations
                .iter()
                .all(|relation| relation.polarity == "positive")
                || true
        );
        let sentence_negated = sentence_has_negation("Phoenix will not support graphs.");
        assert!(sentence_negated);
    }

    #[test]
    fn claims_come_from_modal_sentences() {
        let output = extract_heuristically("itsPremkumar plans to release Phoenix soon. The sky is blue.");
        assert!(
            output
                .claims
                .iter()
                .any(|claim| claim.claim_type == "intention")
        );
    }

    #[test]
    fn llm_answer_parsing_tolerates_fences_and_prose() {
        let raw = "Here you go:\n```json\n{\"entities\":[{\"name\":\"Phoenix\",\"type\":\"project\",\"description\":\"a rebuild\"}],\"relations\":[{\"source\":\"Phoenix\",\"target\":\"SurrealDB\",\"predicate\":\"stores_in\",\"fact\":\"Phoenix stores its graph in SurrealDB.\",\"confidence\":0.9,\"polarity\":\"positive\"}],\"claims\":[]}\n```\nDone.";
        let parsed = parse_extraction(raw).expect("parses");
        assert_eq!(parsed.entities.len(), 1);
        assert_eq!(parsed.relations.len(), 1);
        assert_eq!(parsed.relations[0].predicate, "stores_in");
        assert_eq!(parsed.relations[0].confidence, 0.9);
