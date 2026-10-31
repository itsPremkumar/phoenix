// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-letta\src\search.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_mode_round_trips() {
        for mode in [SearchMode::Lexical, SearchMode::Vector, SearchMode::Hybrid] {
            assert_eq!(SearchMode::parse(mode.as_str()), Some(mode));
        }
        assert_eq!(SearchMode::parse("nonsense"), None);
    }

    #[test]
    fn a_lexical_query_has_no_vector() {
        let query = SearchQuery::lexical("retry", "owner", "workspace", 10);
        assert!(query.vector.is_none());
        assert_eq!(query.mode, SearchMode::Lexical);
        assert_eq!(query.candidate_pool, 64);
    }

    #[test]
    fn a_hybrid_query_carries_the_vector() {
        let query = SearchQuery::hybrid("retry", "owner", "workspace", vec![0.1, 0.2], 10);
        assert!(query.vector.is_some());
        assert_eq!(query.mode, SearchMode::Hybrid);
    }
