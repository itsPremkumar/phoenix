// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-cognition\src\graph\graph.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn trigram_scores_identical_names_full() {
        assert!((trigram_similarity("surreal", "surreal") - 1.0).abs() < f32::EPSILON);
        assert!((trigram_similarity("Surreal", "surreal") - 1.0).abs() < f32::EPSILON);
        // Too short for trigrams, but equal: identity is identity.
        assert!((trigram_similarity("ab", "ab") - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn trigram_scores_short_unequal_names_zero() {
        assert!(trigram_similarity("ab", "cd").abs() < f32::EPSILON);
        assert!(trigram_similarity("ab", "abc").abs() < f32::EPSILON);
    }

    #[test]
    fn trigram_scores_partial_overlap_between() {
        let score = trigram_similarity("memory graph", "memory grab");
        assert!(score > 0.3 && score < 1.0);
    }

    #[test]
    fn heuristic_extracts_pattern_facts() {
        let text = "Alice works on Project Phoenix. Bob is a senior engineer. \
                    The outage caused the rollback. The server is located in Frankfurt. \
                    Alice owns the build pipeline.";
        let facts = extract_heuristic(text, Some("turn-1".into()));
        assert_eq!(facts.len(), 5);
        assert_eq!(facts[0].kind, FactKind::WorksOn);
        assert_eq!(facts[0].from_name, "alice");
        assert_eq!(facts[0].to_name, "project phoenix");
        assert!((facts[0].confidence - PATTERN_CONFIDENCE).abs() < 1e-9);
        assert_eq!(facts[1].kind, FactKind::PartOf);
        assert_eq!(facts[1].from_name, "bob");
        assert_eq!(facts[1].to_name, "senior engineer");
        assert_eq!(facts[2].kind, FactKind::Causes);
        assert_eq!(facts[2].from_name, "outage");
        assert_eq!(facts[2].to_name, "rollback");
        assert_eq!(facts[3].kind, FactKind::LocatedIn);
        assert_eq!(facts[3].to_name, "frankfurt");
        assert_eq!(facts[4].kind, FactKind::Owns);
        assert_eq!(facts[4].to_name, "build pipeline");
        assert!(facts.iter().all(|fact| fact.t_valid.is_none()));
        assert!(
            facts
                .iter()
                .all(|fact| fact.source_refs == vec!["turn-1".to_string()])
        );
    }

    #[test]
    fn heuristic_adds_one_cooccurrence_fact_per_sentence() {
        let facts = extract_heuristic("Alice met Carol at the offsite.", None);
        assert_eq!(facts.len(), 1);
        assert_eq!(facts[0].kind, FactKind::Related);
        assert_eq!(facts[0].from_name, "alice");
        assert_eq!(facts[0].to_name, "carol");
        assert!((facts[0].confidence - COOCCURRENCE_CONFIDENCE).abs() < 1e-9);
        assert!(facts[0].source_refs.is_empty());
    }

    #[test]
    fn heuristic_skips_long_sentences_and_stopword_phrases() {
        let long = format!("Alice {} Bob. Alice met Carol.", "word ".repeat(120));
        let facts = extract_heuristic(&long, None);
        assert_eq!(facts.len(), 1);
        assert_eq!(facts[0].kind, FactKind::Related);
    }

    #[test]
    fn heuristic_caps_fact_count() {
        let sentence = "Alice met Carol at the offsite. ";
        let text = sentence.repeat(30);
        assert_eq!(extract_heuristic(&text, None).len(), MAX_FACTS);
    }
