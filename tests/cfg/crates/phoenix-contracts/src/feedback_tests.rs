// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-contracts\src\feedback.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn the_tally_counts_what_was_rated() {
        let stats = FeedbackStats::from_ratings(&[
            (1, Some("speed")),
            (1, Some("speed")),
            (-1, Some("accuracy")),
            (0, Some("speed")),
        ]);
        assert_eq!(stats.positive, 2);
        assert_eq!(stats.negative, 1);
        assert_eq!(stats.by_category["speed"].positive, 2);
        assert_eq!(stats.by_category["speed"].negative, 0);
        assert_eq!(stats.by_category["accuracy"].negative, 1);
    }

    #[test]
    fn a_rating_that_was_not_given_is_counted_nowhere() {
        let stats = FeedbackStats::from_ratings(&[(0, None)]);
        assert_eq!(stats.positive, 0);
        assert_eq!(stats.negative, 0);
        assert!(stats.by_category.is_empty());
    }

    #[test]
    fn a_rating_without_a_category_is_counted_but_names_no_category() {
        let stats = FeedbackStats::from_ratings(&[(1, None)]);
        assert_eq!(stats.positive, 1);
        assert!(stats.by_category.is_empty());
    }
