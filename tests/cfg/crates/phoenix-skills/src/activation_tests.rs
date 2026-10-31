// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-skills\src\activation.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_block_parsed_from_frontmatter_populates_every_field() {
        let front = "name: demo\nactivation:\n  keywords: [alpha, beta]\n  exclude_keywords: [gamma]\n  patterns:\n    - \"^task\"\n    - \"plan$\"\n  tags: [ops, review]\n  max_context_tokens: 1500\n";
        let block = parse_activation_block(front);
        assert_eq!(block.criteria.keywords, vec!["alpha", "beta"]);
        assert_eq!(block.criteria.exclude_keywords, vec!["gamma"]);
        assert_eq!(block.criteria.patterns, vec!["^task", "plan$"]);
        assert_eq!(block.criteria.tags, vec!["ops", "review"]);
        assert_eq!(block.criteria.max_context_tokens, 1500);
        assert!(block.notes.is_empty());
    }

    #[test]
    fn an_absent_block_is_empty_and_silent() {
        let block = parse_activation_block("name: demo\ndescription: a demo\n");
        assert!(block.criteria.is_empty());
        assert!(block.notes.is_empty());
    }

    #[test]
    fn an_inline_activation_value_is_reported_not_guessed() {
        let block = parse_activation_block("activation: {keywords: [a]}\n");
        assert!(block.criteria.keywords.is_empty());
        assert_eq!(block.notes.len(), 1);
    }

    #[test]
    fn limits_are_enforced_with_the_offending_field_named() {
        let criteria = ActivationCriteria {
            keywords: (0..MAX_KEYWORDS_PER_SKILL + 1)
                .map(|i| format!("word{i}"))
                .collect(),
            ..Default::default()
        };
        let error = criteria.enforce_limits().unwrap_err();
        assert!(error.to_string().contains("keywords"));
