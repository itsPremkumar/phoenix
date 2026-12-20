use serde::{Deserialize, Serialize};

use crate::activation::ActivationCriteria;

pub const KEYWORD_EXACT_SCORE: u32 = 10;
pub const PATTERN_SCORE: u32 = 12;
pub const NAME_WORD_SCORE: u32 = 8;
pub const DESCRIPTION_WORD_SCORE: u32 = 2;
pub const MAX_FALLBACK_SCORE: u32 = 20;

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "strategy", rename_all = "snake_case")]
pub enum ActivationStrategy {
    #[default]
    CriteriaOnly,
    NameAndDescription,
    Disabled,
    ThirdParty { extension_id: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivationScore {
    pub name: String,
    pub score: u32,
    pub vetoed: bool,
    pub matched_keywords: Vec<String>,
    pub matched_patterns: Vec<String>,
    pub reasons: Vec<String>,
}

impl ActivationScore {
    pub fn is_active(&self) -> bool {
        !self.vetoed && self.score > 0
    }
}

const STOP_WORDS: &[&str] = &[
    "a", "an", "and", "any", "are", "as", "at", "be", "but", "by", "can", "do", "for", "from",
    "has", "have", "how", "i", "if", "in", "is", "it", "its", "me", "my", "not", "of", "on", "or",
    "our", "should", "so", "that", "the", "their", "them", "then", "there", "these", "they",
    "this", "to", "was", "we", "were", "what", "when", "which", "who", "will", "with", "you",
    "your",
];

fn tokenize(text: &str) -> Vec<String> {
    text.split(|character: char| !character.is_alphanumeric() && character != '_')
        .filter(|token| !token.is_empty())
        .map(|token| token.to_lowercase())
        .collect()
}

fn normalise_phrase(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn contains_phrase(haystack: &str, phrase: &str) -> bool {
    let haystack = normalise_phrase(haystack);
    let phrase = normalise_phrase(phrase);
    if phrase.is_empty() {
        return false;
    }
    let mut start = 0;
    while let Some(index) = haystack[start..].find(&phrase) {
        let absolute = start + index;
        let before_ok = absolute == 0
            || !haystack[..absolute]
                .chars()
                .next_back()
                .map(char::is_alphanumeric)
                .unwrap_or(false);
        let after = absolute + phrase.len();
        let after_ok = after >= haystack.len()
            || !haystack[after..]
                .chars()
                .next()
                .map(char::is_alphanumeric)
                .unwrap_or(false);
        if before_ok && after_ok {
            return true;
        }
        start = absolute + phrase.len();
    }
    false
}

fn contains_word(haystack: &[String], needle: &str) -> bool {
    let needle = needle.to_lowercase();
    haystack.iter().any(|token| token == &needle)
}

pub fn score_skill(
    name: &str,
    description: &str,
    criteria: &ActivationCriteria,
    query: &str,
    strategy: &ActivationStrategy,
) -> ActivationScore {
    let mut result = ActivationScore {
        name: name.to_string(),
        score: 0,
        vetoed: false,
        matched_keywords: Vec::new(),
        matched_patterns: Vec::new(),
        reasons: Vec::new(),
    };

    if matches!(strategy, ActivationStrategy::Disabled) {
        result
            .reasons
            .push("the strategy disables automatic activation".to_string());
        return result;
    }
    if let ActivationStrategy::ThirdParty { extension_id } = strategy {
        result.reasons.push(format!(
            "the skill belongs to the third-party extension `{extension_id}`"
        ));
        return result;
    }

    let query_tokens = tokenize(query);

    for veto in &criteria.exclude_keywords {
        if contains_phrase(query, veto) {
            result.vetoed = true;
            result.score = 0;
            result
                .reasons
                .push(format!("the veto keyword `{veto}` matched"));
            return result;
        }
    }

    for keyword in &criteria.keywords {
        if contains_phrase(query, keyword) {
            result.score += KEYWORD_EXACT_SCORE;
            result.matched_keywords.push(keyword.clone());
            result
                .reasons
                .push(format!("the keyword `{keyword}` matched"));
        }
    }
    for tag in &criteria.tags {
        if contains_phrase(query, tag) {
            result.score += KEYWORD_EXACT_SCORE;
            result.reasons.push(format!("the tag `{tag}` matched"));
        }
    }
    if !criteria.patterns.is_empty() {
        match criteria.compile_patterns() {
            Ok(patterns) => {
                for (source, pattern) in criteria.patterns.iter().zip(patterns.iter()) {
                    if pattern.is_match(query) {
                        result.score += PATTERN_SCORE;
                        result.matched_patterns.push(source.clone());
                        result
                            .reasons
                            .push(format!("the pattern `{source}` matched"));
                    }
                }
            }
            Err(error) => {
                result
                    .reasons
                    .push(format!("the activation patterns were rejected: {error}"));
            }
        }
    }

    if matches!(strategy, ActivationStrategy::NameAndDescription) {
        let name_tokens = tokenize(name);
        let description_tokens = tokenize(description);
        let mut fallback = 0u32;
        for token in &name_tokens {
            if STOP_WORDS.contains(&token.as_str()) {
                continue;
            }
            if contains_word(&query_tokens, token) {
                fallback += NAME_WORD_SCORE;
                result
                    .reasons
                    .push(format!("the name word `{token}` matched"));
            }
        }
        for token in &description_tokens {
            if STOP_WORDS.contains(&token.as_str()) {
                continue;
            }
            if contains_word(&query_tokens, token) {
                fallback += DESCRIPTION_WORD_SCORE;
                result
                    .reasons
                    .push(format!("the description word `{token}` matched"));
            }
        }
        result.score += fallback.min(MAX_FALLBACK_SCORE);
    }

    result
}

pub fn select_activated(
    skills: &[(String, String, ActivationCriteria)],
    query: &str,
    strategy: &ActivationStrategy,
) -> Vec<ActivationScore> {
    let mut scored: Vec<ActivationScore> = skills
        .iter()
        .map(|(name, description, criteria)| {
            score_skill(name, description, criteria, query, strategy)
        })
        .filter(|score| score.is_active())
        .collect();
    scored.sort_by(|left, right| {
        right
            .score
            .cmp(&left.score)
            .then_with(|| left.name.cmp(&right.name))
    });
    scored
}

#[cfg(test)]
mod tests {
    use super::*;

    fn criteria(keywords: &[&str], excludes: &[&str]) -> ActivationCriteria {
        ActivationCriteria::default()
            .with_keywords(keywords)
            .with_exclude_keywords(excludes)
    }

    #[test]
    fn a_matching_keyword_activates_the_skill() {
        let score = score_skill(
            "commitment-digest",
            "compose a dashboard of open commitments",
            &criteria(&["commitment", "digest"], &[]),
            "please give me a commitment digest",
            &ActivationStrategy::CriteriaOnly,
        );
        assert!(score.is_active());
        assert!(score.score >= KEYWORD_EXACT_SCORE * 2);
        assert!(score.matched_keywords.contains(&"commitment".to_string()));
    }

    #[test]
    fn a_veto_keyword_forces_the_score_to_zero() {
        let score = score_skill(
            "coding",
            "edit source files",
            &criteria(&["code", "edit"], &["code"]),
            "please edit the code",
            &ActivationStrategy::CriteriaOnly,
        );
        assert!(score.vetoed);
        assert_eq!(score.score, 0);
        assert!(!score.is_active());
    }

    #[test]
    fn the_criteria_only_strategy_ignores_the_name() {
        let score = score_skill(
            "commitment-digest",
            "compose a dashboard",
            &ActivationCriteria::default(),
            "tell me about a commitment digest",
            &ActivationStrategy::CriteriaOnly,
        );
        assert!(!score.is_active());
    }

    #[test]
    fn the_name_and_description_strategy_is_a_rescue_not_a_compromise() {
        let score = score_skill(
            "commitment-digest",
            "compose a dashboard of open commitments",
            &ActivationCriteria::default(),
            "tell me about a commitment digest",
            &ActivationStrategy::NameAndDescription,
        );
        assert!(score.is_active());
        assert!(score.score <= MAX_FALLBACK_SCORE);
    }

    #[test]
    fn a_curated_keyword_outranks_the_name_fallback() {
        let curated = score_skill(
            "helper",
            "a helper",
            &criteria(&["digest"], &[]),
            "digest",
            &ActivationStrategy::NameAndDescription,
        );
        assert!(curated.score >= KEYWORD_EXACT_SCORE);
    }

    #[test]
    fn a_multi_word_keyword_matches_as_a_phrase() {
        let score = score_skill(
            "tech-debt-tracker",
            "track technical debt",
            &criteria(&["tech debt"], &[]),
            "we have some tech debt to pay down",
            &ActivationStrategy::CriteriaOnly,
        );
        assert!(score.is_active());
        assert_eq!(score.matched_keywords, vec!["tech debt"]);
    }

    #[test]
    fn a_phrase_does_not_match_inside_a_longer_word() {
        let score = score_skill(
            "x",
            "x",
            &criteria(&["pr"], &[]),
            "the program is running",
            &ActivationStrategy::CriteriaOnly,
        );
        assert!(!score.is_active());
    }

    #[test]
    fn a_tag_scores_like_a_keyword() {
        let criteria = ActivationCriteria::default().with_tags(&["deploy"]);
        let scored = score_skill(
            "x",
            "x",
            &criteria,
            "how do I deploy this",
            &ActivationStrategy::NameAndDescription,
        );
        let without_tag = score_skill(
            "x",
            "x",
            &criteria,
            "how do I ship this",
            &ActivationStrategy::NameAndDescription,
        );
        assert!(scored.score > without_tag.score);
    }

    #[test]
    fn a_tag_inside_another_word_does_not_score() {
        let criteria = ActivationCriteria::default().with_tags(&["deploy"]);
        let scored = score_skill(
            "x",
            "x",
            &criteria,
            "redeployment notes",
            &ActivationStrategy::NameAndDescription,
        );
        assert_eq!(scored.score, 0);
    }

    #[test]
    fn a_veto_keyword_overrides_a_matching_tag() {
        let criteria = ActivationCriteria::default()
            .with_tags(&["deploy"])
            .with_exclude_keywords(&["deploy"]);
        let scored = score_skill(
            "deploy-helper",
            "helps with deploy",
            &criteria,
            "deploy",
            &ActivationStrategy::NameAndDescription,
        );
        assert!(scored.vetoed);
        assert_eq!(scored.score, 0);
        assert!(!scored.is_active());
    }

    #[test]
    fn the_stop_words_do_not_activate_a_skill() {
        let score = score_skill(
            "the commit helper",
            "a helper for tasks",
            &ActivationCriteria::default(),
            "the are here",
            &ActivationStrategy::NameAndDescription,
        );
        assert!(!score.is_active());
    }

    #[test]
    fn the_disabled_strategy_never_activates() {
        let score = score_skill(
            "anything",
            "anything",
            &criteria(&["anything"], &[]),
            "anything",
            &ActivationStrategy::Disabled,
        );
        assert!(!score.is_active());
        assert_eq!(score.score, 0);
    }

    #[test]
    fn the_third_party_strategy_is_scored_by_its_owner() {
        let score = score_skill(
            "anything",
            "anything",
            &criteria(&["anything"], &[]),
            "anything",
            &ActivationStrategy::ThirdParty {
                extension_id: "acme".to_string(),
            },
        );
        assert!(!score.is_active());
        assert!(score.reasons[0].contains("acme"));
    }

    #[test]
    fn selection_is_stable_and_best_first() {
        let skills = vec![
            (
                "b-skill".to_string(),
                "second".to_string(),
                criteria(&["alpha"], &[]),
            ),
            (
                "a-skill".to_string(),
                "first".to_string(),
                criteria(&["alpha", "beta"], &[]),
            ),
        ];
        let selected = select_activated(&skills, "alpha beta", &ActivationStrategy::CriteriaOnly);
        assert_eq!(selected[0].name, "a-skill");
        assert_eq!(selected[1].name, "b-skill");
    }
}
