use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CategoryTally {
    pub positive: u64,
    pub negative: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeedbackStats {
    pub positive: u64,
    pub negative: u64,
    #[serde(default)]
    pub by_category: BTreeMap<String, CategoryTally>,
}

impl FeedbackStats {
    #[must_use]
    pub fn from_ratings(ratings: &[(i64, Option<&str>)]) -> FeedbackStats {
        let mut stats = FeedbackStats::default();
        for (rating, category) in ratings {
            let positive = *rating > 0;
            let negative = *rating < 0;
            if !positive && !negative {
                continue;
            }
            if positive {
                stats.positive += 1;
            } else {
                stats.negative += 1;
            }
            if let Some(category) = category {
                let entry = stats
                    .by_category
                    .entry((*category).to_string())
                    .or_default();
                if positive {
                    entry.positive += 1;
                } else {
                    entry.negative += 1;
                }
            }
        }
        stats
    }
}

#[cfg(test)]
mod tests {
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
}
