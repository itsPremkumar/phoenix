// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-evals\src\compaction.rs
// original inline module name: tests

    use super::*;

    struct FixedModel {
        answer: String,
    }

    impl RecallModel for FixedModel {
        fn answer(&self, _question: &str, _context: &str) -> String {
            self.answer.clone()
        }
    }

    /// A model that answers from the context, so a question the context answers is right.
    struct ContextModel;

    impl RecallModel for ContextModel {
        fn answer(&self, _question: &str, context: &str) -> String {
            context.to_string()
        }
    }

    fn question() -> RecallQuestion {
        RecallQuestion {
            question: "What does the transcript say about the path `src/main.rs`?".into(),
            gold: "the release lives in src/main.rs".into(),
            keywords: vec!["src/main.rs".into()],
        }
    }

    #[test]
    fn a_full_answer_scores_two() {
        assert_eq!(question().score("it is in src/main.rs"), 2);
    }

    #[test]
    fn a_partial_answer_scores_one() {
        // Two keywords, one of which the answer has: a partial answer.
        let question = RecallQuestion {
            question: "What does the transcript say about the path?".into(),
            gold: "the release lives in src/main.rs".into(),
            keywords: vec!["src/main.rs".into(), "release".into()],
        };
        assert_eq!(question.score("the release is somewhere else"), 1);
        assert_eq!(question.score("the release is in src/main.rs"), 2);
    }

    #[test]
    fn a_wrong_answer_scores_zero() {
        assert_eq!(question().score("nowhere"), 0);
    }

    #[test]
    fn a_question_with_no_keywords_is_scored_on_its_gold() {
        let question = RecallQuestion {
            question: "q".into(),
            gold: "the release script".into(),
            keywords: Vec::new(),
        };
        assert_eq!(question.score("we ran the release script"), 2);
        assert_eq!(question.score("something else"), 0);
    }

    #[test]
    fn questions_are_generated_from_the_region_that_will_be_lost() {
        let region = "the build lives in src/main.rs\n$ cargo test --workspace\nnothing here";
        let questions = generate_questions(region, 10);
        assert_eq!(questions.len(), 2);
        assert!(questions[0].keywords.contains(&"src/main.rs".to_string()));
        assert!(questions[1].keywords.contains(&"cargo".to_string()));
    }

    #[test]
    fn a_line_with_no_fact_yields_no_question() {
        assert!(generate_questions("just some prose", 10).is_empty());
    }

    #[test]
    fn the_report_counts_the_scores() {
        let questions = vec![question()];
        let answers = vec![Answer {
            question: question().question,
            answer: "it is in src/main.rs".into(),
        }];
        let report = score(&questions, &answers, 1000, 100);
        assert_eq!(report.correct, 1);
        assert_eq!(report.mean_score, 2.0);
        assert_eq!(report.compression_ratio, 0.1);
    }

    #[test]
    fn an_unanswered_question_is_wrong() {
        let questions = vec![question()];
        let report = score(&questions, &[], 1000, 100);
        assert_eq!(report.wrong, 1);
        assert_eq!(report.mean_score, 0.0);
    }

    #[test]
    fn the_harness_asks_the_model_with_only_the_compacted_context() {
        let questions = vec![question()];
        let model = ContextModel;
        let report = run(&questions, "the file is src/main.rs", 1000, &model);
        // The context mentions the path, so the answer is complete.
        assert_eq!(report.correct, 1);
    }

    #[test]
    fn a_model_that_answers_nothing_scores_zero() {
        let questions = vec![question()];
        let model = FixedModel {
            answer: String::new(),
        };
        let report = run(&questions, "the file is src/main.rs", 1000, &model);
        assert_eq!(report.wrong, 1);
    }
