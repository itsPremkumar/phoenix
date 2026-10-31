// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-cognition\src\retrieval\zettel.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn keywords_rank_by_frequency_then_appearance() {
        let words =
            keywords("Memory consolidation strengthens memory; memory decays overnight.", 3);
        assert_eq!(words, vec!["memory", "consolidation", "strengthens"]);
    }

    #[test]
    fn keywords_drop_short_and_stopword_tokens() {
        let words = keywords("This is a test of the zen garden", 10);
        // "this" and "the" are stopwords; "is", "a", "of" and "zen" are shorter
        // than four characters.
        assert_eq!(words, vec!["test", "garden"]);
    }

    #[test]
    fn keywords_cap_at_max() {
        let words = keywords("alpha beta gamma delta epsilon", 2);
        assert_eq!(words, vec!["alpha", "beta"]);
    }

    #[test]
    fn keywords_of_empty_text_are_empty() {
        assert!(keywords("", 5).is_empty());
        assert!(keywords("the and but for", 5).is_empty());
    }
