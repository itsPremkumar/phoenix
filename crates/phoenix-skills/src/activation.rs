//! Skill activation criteria: when a skill is *offered* to the model.
//!
//! A skill's `SKILL.md` may declare an `activation:` block. That block is **data, not
//! authority**: it can widen *when* a skill is surfaced, never *what* the skill may do.
//! Authority lives in the tool registry and the permission policy.
//!
//! The criteria are deliberately bounded. A skill manifest is untrusted input, and an
//! unbounded regex or an unbounded keyword list is a denial-of-service vector against the
//! prompt. Every limit below is enforced, not advisory.

use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// The most keywords a single skill may declare.
pub const MAX_KEYWORDS_PER_SKILL: usize = 20;
/// The most veto keywords a single skill may declare.
pub const MAX_EXCLUDE_KEYWORDS_PER_SKILL: usize = 20;
/// The most activation patterns a single skill may declare.
pub const MAX_PATTERNS_PER_SKILL: usize = 5;
/// The most tags a single skill may declare.
pub const MAX_TAGS_PER_SKILL: usize = 10;
/// The shortest accepted keyword, tag or pattern token.
pub const MIN_TOKEN_LENGTH: usize = 3;
/// The shortest accepted word inside a multi-word keyword.
pub const MIN_KEYWORD_WORD_LENGTH: usize = 2;
/// The most words a single keyword may contain.
///
/// A keyword is a *phrase*, not a bag of words. "tech debt" is one trigger; "tech" and
/// "debt" as two separate triggers would fire on unrelated sentences.
pub const MAX_KEYWORD_WORDS: usize = 4;
/// The largest compiled activation pattern. A pattern whose compiled program is larger than
/// this is rejected rather than silently truncated.
pub const MAX_COMPILED_PATTERN_BYTES: usize = 64 * 1024;
/// The largest source text of a single activation pattern.
///
/// The compiled-size limit is the real defence, but it measures the *compiled* program and
/// the compiler is free to optimise a pattern into something small. A source-length bound
/// is therefore also enforced: it is a hard guarantee that does not depend on how the
/// regex engine chooses to represent a pattern.
pub const MAX_PATTERN_SOURCE_BYTES: usize = 4 * 1024;
/// The smallest accepted `max_context_tokens`.
pub const MIN_MAX_CONTEXT_TOKENS: u32 = 1_000;
/// The largest accepted `max_context_tokens`.
pub const MAX_MAX_CONTEXT_TOKENS: u32 = 2_000;
/// The default context budget for an activated skill.
pub const DEFAULT_MAX_CONTEXT_TOKENS: u32 = 1_000;

#[derive(Debug, Error)]
pub enum ActivationError {
    #[error("skill activation `{field}` is invalid: {reason}")]
    Invalid { field: &'static str, reason: String },
    #[error("skill activation pattern is invalid: {0}")]
    Pattern(String),
}

/// The activation contract declared by a skill manifest.
///
/// `keywords` are the curated triggers. `exclude_keywords` are vetoes: a single match
/// forces the score to zero no matter how many other keywords matched. `patterns` are
/// regular expressions for the cases a keyword cannot express.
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
    /// Criteria that activate on nothing. A skill with no criteria is only ever offered by
    /// an explicit request.
    pub fn never() -> Self {
        Self {
            max_context_tokens: DEFAULT_MAX_CONTEXT_TOKENS,
            ..Default::default()
        }
    }

    pub fn with_keywords(mut self, keywords: &[&str]) -> Self {
        self.keywords = keywords.iter().map(|value| value.to_string()).collect();
        self
    }

    pub fn with_exclude_keywords(mut self, keywords: &[&str]) -> Self {
        self.exclude_keywords = keywords.iter().map(|value| value.to_string()).collect();
        self
    }

    pub fn with_patterns(mut self, patterns: &[&str]) -> Self {
        self.patterns = patterns.iter().map(|value| value.to_string()).collect();
        self
    }

    pub fn with_tags(mut self, tags: &[&str]) -> Self {
        self.tags = tags.iter().map(|value| value.to_string()).collect();
        self
    }

    /// Whether this skill declares any criterion at all.
    pub fn is_empty(&self) -> bool {
        self.keywords.is_empty()
            && self.exclude_keywords.is_empty()
            && self.patterns.is_empty()
            && self.tags.is_empty()
    }

    /// Enforce every bound. Returns the first violation with the offending field named.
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
        let budget = self.effective_max_context_tokens();
        if !(MIN_MAX_CONTEXT_TOKENS..=MAX_MAX_CONTEXT_TOKENS).contains(&budget) {
            return Err(ActivationError::Invalid {
                field: "max_context_tokens",
                reason: format!(
                    "{budget} is outside the accepted range {MIN_MAX_CONTEXT_TOKENS}..={MAX_MAX_CONTEXT_TOKENS}"
                ),
            });
        }
        Ok(())
    }

    /// The context budget, clamped into the accepted range. An absent value uses the
    /// default rather than zero, so a malformed manifest cannot starve a skill.
    pub fn effective_max_context_tokens(&self) -> u32 {
        if self.max_context_tokens == 0 {
            DEFAULT_MAX_CONTEXT_TOKENS
        } else {
            self.max_context_tokens
                .clamp(MIN_MAX_CONTEXT_TOKENS, MAX_MAX_CONTEXT_TOKENS)
        }
    }

    /// Compile the declared patterns.
    ///
    /// The compiled-size limit is the load-bearing part: a catastrophic pattern is rejected
    /// at load time instead of stalling a turn. The `regex` crate's own size limit does the
    /// measuring, so the bound is on the compiled program rather than on the source text.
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

/// A parsed `activation:` block.
///
/// The frontmatter Phoenix reads is YAML-ish, not YAML: it is a flat key/value dialect with
/// one level of nesting. This parser handles that dialect exactly and nothing more.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ActivationBlock {
    pub criteria: ActivationCriteria,
    /// Keys that were present but not understood. A skill that carries an unknown key is
    /// still loaded; the note exists so a human can see the mismatch.
    pub notes: Vec<String>,
}

/// Parse the `activation:` block out of a frontmatter section.
///
/// An absent block yields empty criteria and no notes. A malformed block yields empty
/// criteria and a note, never a panic: a broken manifest must not stop the skill from
/// loading, it must only stop the skill from auto-activating.
pub fn parse_activation_block(front: &str) -> ActivationBlock {
    let mut block = ActivationBlock::default();
    let mut lines = front.lines().enumerate().peekable();

    while let Some((index, line)) = lines.next() {
        let trimmed = line.trim();
        if !trimmed.starts_with("activation:") {
            continue;
        }
        let base_indent = line.len() - line.trim_start().len();
        let inline = trimmed.trim_start_matches("activation:").trim();
        if !inline.is_empty() && !inline.starts_with('#') {
            block.notes.push(
                "the `activation:` block must be a nested mapping, not an inline value".to_string(),
            );
            continue;
        }

        // Collect the nested block: every following line that is blank or more indented
        // than the `activation:` key.
        let mut nested: Vec<String> = Vec::new();
        while let Some((_, next)) = lines.peek() {
            let next_trimmed = next.trim();
            if next_trimmed.is_empty() {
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
                "auto_activate" => {
                    if value == "false" {
                        block.notes.push("`auto_activate: false`".to_string());
                    }
                }
                other => block
                    .notes
                    .push(format!("`{other}` is not an activation key")),
            }
        }
        let _ = index;
    }
    block
}

/// Parse `key: [a, b, c]` into its members. An empty value yields nothing.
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
            patterns: (0..MAX_PATTERNS_PER_SKILL + 1)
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
    fn an_oversized_pattern_is_rejected_at_the_source_length_bound() {
        // A source-length bound is a hard guarantee: it does not depend on how the regex
        // engine chooses to represent the pattern.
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
}
