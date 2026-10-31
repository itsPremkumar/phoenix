// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-graphrag\src\search.rs
// original inline module name: tests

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
