use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};
use thiserror::Error;

pub const MAX_KEYWORDS_PER_SKILL: usize = 20;
pub const MAX_EXCLUDE_KEYWORDS_PER_SKILL: usize = 20;
pub const MAX_PATTERNS_PER_SKILL: usize = 5;
pub const MAX_TAGS_PER_SKILL: usize = 10;
pub const MIN_TOKEN_LENGTH: usize = 3;
pub const MIN_KEYWORD_WORD_LENGTH: usize = 2;
pub const MAX_KEYWORD_WORDS: usize = 4;
pub const MAX_COMPILED_PATTERN_BYTES: usize = 64 * 1024;
pub const MAX_PATTERN_SOURCE_BYTES: usize = 4 * 1024;
pub const MIN_MAX_CONTEXT_TOKENS: u32 = 1_000;
pub const MAX_MAX_CONTEXT_TOKENS: u32 = 2_000;
pub const DEFAULT_MAX_CONTEXT_TOKENS: u32 = 1_000;

#[derive(Debug, Error)]
pub enum ActivationError {
    #[error("skill activation `{field}` is invalid: {reason}")]
    Invalid { field: &'static str, reason: String },
    #[error("skill activation pattern is invalid: {0}")]
    Pattern(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ActivationCriteria {
    #[serde(default)]
    pub keywords: Vec<String>,
    #[serde(default)]
    pub exclude_keywords: Vec<String>,
    #[serde(default)]
    pub patterns: Vec<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub max_context_tokens: u32,
}

impl ActivationCriteria {
    #[must_use]
    pub fn never() -> Self {
        Self {
            max_context_tokens: DEFAULT_MAX_CONTEXT_TOKENS,
            ..Default::default()
        }
    }

    #[must_use]
    pub fn with_keywords(mut self, keywords: &[&str]) -> Self {
        self.keywords = keywords.iter().map(ToString::to_string).collect();
        self
    }

    #[must_use]
    pub fn with_exclude_keywords(mut self, keywords: &[&str]) -> Self {
        self.exclude_keywords = keywords.iter().map(ToString::to_string).collect();
        self
    }

    #[must_use]
    pub fn with_patterns(mut self, patterns: &[&str]) -> Self {
        self.patterns = patterns.iter().map(ToString::to_string).collect();
        self
    }

    #[must_use]
    pub fn with_tags(mut self, tags: &[&str]) -> Self {
        self.tags = tags.iter().map(ToString::to_string).collect();
        self
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.keywords.is_empty()
            && self.exclude_keywords.is_empty()
            && self.patterns.is_empty()
            && self.tags.is_empty()
    }

    /// # Errors
    ///
    /// Returns an error when a keyword, pattern, tag or the declared context
    /// budget is invalid.
    pub fn enforce_limits(&self) -> Result<(), ActivationError> {
        if self.keywords.len() > MAX_KEYWORDS_PER_SKILL {
            return Err(ActivationError::Invalid {
                field: "keywords",
                reason: format!(
                    "{} keywords declared, the limit is {MAX_KEYWORDS_PER_SKILL}",
                    self.keywords.len()
                ),
            });
        }
        if self.exclude_keywords.len() > MAX_EXCLUDE_KEYWORDS_PER_SKILL {
            return Err(ActivationError::Invalid {
                field: "exclude_keywords",
                reason: format!(
                    "{} exclude keywords declared, the limit is {MAX_EXCLUDE_KEYWORDS_PER_SKILL}",
                    self.exclude_keywords.len()
                ),
            });
        }
        if self.patterns.len() > MAX_PATTERNS_PER_SKILL {
            return Err(ActivationError::Invalid {
                field: "patterns",
                reason: format!(
                    "{} patterns declared, the limit is {MAX_PATTERNS_PER_SKILL}",
                    self.patterns.len()
                ),
            });
        }
        if self.tags.len() > MAX_TAGS_PER_SKILL {
            return Err(ActivationError::Invalid {
                field: "tags",
                reason: format!(
                    "{} tags declared, the limit is {MAX_TAGS_PER_SKILL}",
                    self.tags.len()
                ),
            });
        }
        for (field, values) in [
            ("keywords", &self.keywords),
            ("exclude_keywords", &self.exclude_keywords),
        ] {
            for value in values {
                let trimmed = value.trim();
                if trimmed.chars().count() < MIN_TOKEN_LENGTH {
                    return Err(ActivationError::Invalid {
                        field,
                        reason: format!(
                            "`{trimmed}` is shorter than {MIN_TOKEN_LENGTH} characters"
                        ),
                    });
                }
                let words: Vec<&str> = trimmed.split_whitespace().collect();
                if words.is_empty() {
                    return Err(ActivationError::Invalid {
                        field,
                        reason: format!("`{trimmed}` is empty"),
                    });
                }
                if words.len() > MAX_KEYWORD_WORDS {
                    return Err(ActivationError::Invalid {
                        field,
                        reason: format!(
                            "`{trimmed}` has {} words, the limit is {MAX_KEYWORD_WORDS}",
                            words.len()
                        ),
                    });
                }
                for word in &words {
                    if word.chars().count() < MIN_KEYWORD_WORD_LENGTH {
                        return Err(ActivationError::Invalid {
                            field,
                            reason: format!("the word `{word}` is too short"),
                        });
                    }
                }
            }
        }
        for value in &self.tags {
            let trimmed = value.trim();
            if trimmed.chars().count() < MIN_TOKEN_LENGTH {
                return Err(ActivationError::Invalid {
                    field: "tags",
                    reason: format!("`{trimmed}` is shorter than {MIN_TOKEN_LENGTH} characters"),
                });
            }
            if trimmed.chars().any(char::is_whitespace) {
                return Err(ActivationError::Invalid {
                    field: "tags",
                    reason: format!("`{trimmed}` contains whitespace"),
                });
            }
        }
        for pattern in &self.patterns {
            if pattern.trim().is_empty() {
                return Err(ActivationError::Invalid {
                    field: "patterns",
                    reason: "an empty pattern was declared".to_string(),
                });
            }
            if pattern.len() > MAX_PATTERN_SOURCE_BYTES {
                return Err(ActivationError::Invalid {
                    field: "patterns",
                    reason: format!(
                        "a pattern is {} bytes, the limit is {MAX_PATTERN_SOURCE_BYTES}",
                        pattern.len()
                    ),
                });
            }
        }
        // Validate the raw declared value: the effective budget is clamped,
        // so checking it can never detect an out-of-range declaration.
        if self.max_context_tokens != 0
            && !(MIN_MAX_CONTEXT_TOKENS..=MAX_MAX_CONTEXT_TOKENS).contains(&self.max_context_tokens)
        {
            return Err(ActivationError::Invalid {
                field: "max_context_tokens",
                reason: format!(
                    "{} is outside the accepted range {MIN_MAX_CONTEXT_TOKENS}..={MAX_MAX_CONTEXT_TOKENS}",
                    self.max_context_tokens
                ),
            });
        }
        Ok(())
    }

    /// The context budget this skill declares, or `None` when it never
    /// configured one.
    ///
    /// `0` means "unset". A configured budget is returned already clamped into
    /// the accepted range.
    #[must_use]
    pub fn configured_max_context_tokens(&self) -> Option<u32> {
        if self.max_context_tokens == 0 {
            None
        } else {
            Some(
                self.max_context_tokens
                    .clamp(MIN_MAX_CONTEXT_TOKENS, MAX_MAX_CONTEXT_TOKENS),
            )
        }
    }

    /// The budget a consumer should use: the configured one, or the default
    /// when the skill never configured one.
    #[must_use]
    pub fn effective_max_context_tokens(&self) -> u32 {
        self.configured_max_context_tokens()
            .unwrap_or(DEFAULT_MAX_CONTEXT_TOKENS)
    }

    /// # Errors
    ///
    /// Returns an error when a configured pattern is too long or is not a valid
    /// regular expression.
    pub fn compile_patterns(&self) -> Result<Vec<Regex>, ActivationError> {
        let mut compiled = Vec::with_capacity(self.patterns.len());
        for pattern in &self.patterns {
            if pattern.len() > MAX_PATTERN_SOURCE_BYTES {
                return Err(ActivationError::Pattern(format!(
                    "the pattern source is {} bytes, the limit is {MAX_PATTERN_SOURCE_BYTES}",
                    pattern.len()
                )));
            }
            let regex = RegexBuilder::new(pattern)
                .size_limit(MAX_COMPILED_PATTERN_BYTES)
                .build()
                .map_err(|error| ActivationError::Pattern(error.to_string()))?;
            compiled.push(regex);
        }
        Ok(compiled)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ActivationBlock {
    pub criteria: ActivationCriteria,
    /// The `auto_activate` declared inside the `activation:` mapping.
    ///
    /// The manifest parser applies it only when no top-level `auto_activate`
    /// key is present.
    pub auto_activate: Option<bool>,
    pub notes: Vec<String>,
}

#[must_use]
pub fn parse_activation_block(front: &str) -> ActivationBlock {
    let mut block = ActivationBlock::default();
    let mut lines = front.lines().enumerate().peekable();
    let mut top_level_indent: Option<usize> = None;

    while let Some((index, line)) = lines.next() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let base_indent = line.len() - line.trim_start().len();
        // Only a key of the outermost mapping is a manifest key: an
        // `activation:` nested under another mapping belongs to that mapping.
        let top_level = *top_level_indent.get_or_insert(base_indent);
        if base_indent != top_level || !trimmed.starts_with("activation:") {
            continue;
        }
        let inline = trimmed.trim_start_matches("activation:").trim();
        if !inline.is_empty() && !inline.starts_with('#') {
            block.notes.push(
                "the `activation:` block must be a nested mapping, not an inline value".to_string(),
            );
            continue;
        }

        let mut nested: Vec<String> = Vec::new();
        while let Some((_, next)) = lines.peek() {
            let next_trimmed = next.trim();
            // Blank lines and comments never end the block: a column-0
            // comment is still part of the nested mapping.
            if next_trimmed.is_empty() || next_trimmed.starts_with('#') {
                lines.next();
                continue;
            }
            let next_indent = next.len() - next.trim_start().len();
            if next_indent <= base_indent {
                break;
            }
            lines.next();
            nested.push(next_trimmed.to_string());
        }

        let mut current_key: Option<String> = None;
        for text in nested {
            if let Some(item) = text.strip_prefix("- ") {
                let value = unquote(item.trim());
                match current_key.as_deref() {
                    Some("keywords") => block.criteria.keywords.push(value),
                    Some("exclude_keywords") => block.criteria.exclude_keywords.push(value),
                    Some("patterns") => block.criteria.patterns.push(value),
                    Some("tags") => block.criteria.tags.push(value),
                    Some(other) => block
                        .notes
                        .push(format!("`{other}` does not accept a list of values")),
                    None => block
                        .notes
                        .push("a list item appeared before any key".to_string()),
                }
                continue;
            }
            let Some((key, value)) = text.split_once(':') else {
                block
                    .notes
                    .push(format!("`{text}` is not a key/value pair"));
                continue;
            };
            let key = key.trim().to_string();
            let value = value.trim();
            current_key = Some(key.clone());
            match key.as_str() {
                "keywords" => block.criteria.keywords.extend(parse_inline_list(value)),
                "exclude_keywords" => block
                    .criteria
                    .exclude_keywords
                    .extend(parse_inline_list(value)),
                "patterns" => block.criteria.patterns.extend(parse_inline_list(value)),
                "tags" => block.criteria.tags.extend(parse_inline_list(value)),
                "max_context_tokens" => match value.parse::<u32>() {
                    Ok(parsed) => block.criteria.max_context_tokens = parsed,
                    Err(_) => block
                        .notes
                        .push(format!("`max_context_tokens` is not a number: `{value}`")),
                },
                "auto_activate" => match unquote(value).as_str() {
                    "true" => block.auto_activate = Some(true),
                    "false" => block.auto_activate = Some(false),
                    other => block.notes.push(format!(
                        "`auto_activate` must be `true` or `false`, not `{other}`"
                    )),
                },
                other => block
                    .notes
                    .push(format!("`{other}` is not an activation key")),
            }
        }
        let _ = index;
    }
    block
}

fn parse_inline_list(value: &str) -> Vec<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let inner = trimmed.trim_start_matches('[').trim_end_matches(']').trim();
    if inner.is_empty() {
        return Vec::new();
    }
    inner
        .split(',')
        .map(unquote)
        .filter(|item| !item.is_empty())
        .collect()
}

fn unquote(value: &str) -> String {
    value
        .trim()
        .trim_matches(|c| c == '"' || c == '\'')
        .to_string()
}

#[cfg(test)]
mod tests {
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
        assert_eq!(block.notes.len(), 0);
    }

    #[test]
    fn an_absent_block_is_empty_and_silent() {
        let block = parse_activation_block("name: demo\ndescription: a demo\n");
        assert!(block.criteria.is_empty());
        assert_eq!(block.notes.len(), 0);
    }

    #[test]
    fn an_inline_activation_value_is_reported_not_guessed() {
        let block = parse_activation_block("activation: {keywords: [a]}\n");
        assert_eq!(block.criteria.keywords.len(), 0);
        assert_eq!(block.notes.len(), 1);
    }

    #[test]
    fn a_nested_activation_key_under_another_mapping_is_ignored() {
        let front = "metadata:\n  activation:\n    keywords: [nested]\n    auto_activate: true\n";
        let block = parse_activation_block(front);
        assert!(block.criteria.is_empty(), "{:?}", block.criteria);
        assert_eq!(block.auto_activate, None);
        assert!(block.notes.is_empty(), "{:?}", block.notes);
    }

    #[test]
    fn a_top_level_activation_block_after_a_nested_one_is_still_parsed() {
        let front = "metadata:\n  activation:\n    keywords: [nested]\nactivation:\n  keywords: [top]\n  tags: [alpha]\n";
        let block = parse_activation_block(front);
        assert_eq!(block.criteria.keywords, vec!["top"]);
        assert_eq!(block.criteria.tags, vec!["alpha"]);
        assert!(block.notes.is_empty(), "{:?}", block.notes);
    }

    #[test]
    fn a_malformed_top_level_activation_block_is_still_noted() {
        let front = "activation:\n  keywords: [alpha]\n  max_context_tokens: many\n";
        let block = parse_activation_block(front);
        assert_eq!(block.criteria.keywords, vec!["alpha"]);
        assert_eq!(block.notes.len(), 1);
        assert!(block.notes[0].contains("max_context_tokens"));
    }

    #[test]
    fn limits_are_enforced_with_the_offending_field_named() {
        let criteria = ActivationCriteria {
            keywords: (0..=MAX_KEYWORDS_PER_SKILL)
                .map(|i| format!("word{i}"))
                .collect(),
            ..Default::default()
        };
        let error = criteria.enforce_limits().unwrap_err();
        assert!(error.to_string().contains("keywords"));
    }

    #[test]
    fn a_short_keyword_is_rejected() {
        let criteria = ActivationCriteria::default().with_keywords(&["ab"]);
        let error = criteria.enforce_limits().unwrap_err();
        assert!(error.to_string().contains("keywords"));
    }

    #[test]
    fn too_many_patterns_are_rejected() {
        let criteria = ActivationCriteria {
            patterns: (0..=MAX_PATTERNS_PER_SKILL)
                .map(|i| format!("p{i}"))
                .collect(),
            ..Default::default()
        };
        assert!(criteria.enforce_limits().is_err());
    }

    #[test]
    fn the_context_budget_is_clamped_into_the_accepted_range() {
        let criteria = ActivationCriteria {
            max_context_tokens: 5,
            ..Default::default()
        };
        assert_eq!(
            criteria.effective_max_context_tokens(),
            MIN_MAX_CONTEXT_TOKENS
        );
        let criteria = ActivationCriteria {
            max_context_tokens: 999_999,
            ..Default::default()
        };
        assert_eq!(
            criteria.effective_max_context_tokens(),
            MAX_MAX_CONTEXT_TOKENS
        );
        let criteria = ActivationCriteria::default();
        assert_eq!(
            criteria.effective_max_context_tokens(),
            DEFAULT_MAX_CONTEXT_TOKENS
        );
    }

    #[test]
    fn an_out_of_range_context_budget_is_rejected_by_limit_enforcement() {
        for value in [
            MIN_MAX_CONTEXT_TOKENS - 1,
            MAX_MAX_CONTEXT_TOKENS + 1,
            u32::MAX,
        ] {
            let criteria = ActivationCriteria {
                max_context_tokens: value,
                ..Default::default()
            };
            let error = criteria.enforce_limits().unwrap_err();
            assert!(error.to_string().contains("max_context_tokens"), "{error}");
        }
    }

    #[test]
    fn the_context_budget_boundaries_and_the_unset_value_are_accepted() {
        for value in [0, MIN_MAX_CONTEXT_TOKENS, MAX_MAX_CONTEXT_TOKENS] {
            let criteria = ActivationCriteria {
                max_context_tokens: value,
                ..Default::default()
            };
            assert!(
                criteria.enforce_limits().is_ok(),
                "{value} must be accepted"
            );
        }
    }

    #[test]
    fn an_oversized_pattern_is_rejected_at_the_source_length_bound() {
        let pattern = format!("(?:{})", "a".repeat(MAX_PATTERN_SOURCE_BYTES + 1));
        let criteria = ActivationCriteria {
            patterns: vec![pattern],
            ..Default::default()
        };
        let error = criteria.enforce_limits().unwrap_err();
        assert!(error.to_string().contains("patterns"));
        assert!(criteria.compile_patterns().is_err());
    }

    #[test]
    fn an_invalid_pattern_is_rejected_rather_than_ignored() {
        let criteria = ActivationCriteria {
            patterns: vec!["(unclosed".to_string()],
            ..Default::default()
        };
        assert!(criteria.compile_patterns().is_err());
    }

    #[test]
    fn an_ordinary_pattern_compiles() {
        let criteria = ActivationCriteria {
            patterns: vec!["(?i)^commitment".to_string()],
            ..Default::default()
        };
        let compiled = criteria.compile_patterns().unwrap();
        assert!(compiled[0].is_match("Commitment digest"));
        assert!(!compiled[0].is_match("a commitment"));
    }

    #[test]
    fn a_column_zero_comment_does_not_end_the_activation_block() {
        let front =
            "activation:\n  keywords: [alpha]\n# a note\n  tags: [beta]\n  auto_activate: true\n";
        let block = parse_activation_block(front);
        assert_eq!(block.criteria.keywords, vec!["alpha"]);
        assert_eq!(block.criteria.tags, vec!["beta"]);
        assert_eq!(block.auto_activate, Some(true));
        assert!(block.notes.is_empty(), "{:?}", block.notes);
    }

    #[test]
    fn an_invalid_nested_auto_activate_is_noted_and_left_unset() {
        let block = parse_activation_block("activation:\n  auto_activate: sometimes\n");
        assert_eq!(block.auto_activate, None);
        assert_eq!(block.notes.len(), 1);
        assert!(block.notes[0].contains("auto_activate"));
    }
}
