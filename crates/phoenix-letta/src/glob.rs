//! Repo-relative glob matching.
//!
//! Phoenix needs a small, predictable glob language in two places: the memory
//! filesystem's read-only protection and its per-file character limits, and the
//! subagent and mod surfaces that name a set of tools.
//!
//! The language is deliberately tiny, because a glob that can do almost anything is a
//! glob nobody can predict:
//!
//! | Pattern | Matches |
//! |---|---|
//! | `persona.md` | exactly that path |
//! | `*.md` | any name in the same directory |
//! | `reference/*.md` | any name one directory down |
//! | `**/notes.md` | `notes.md` at any depth, including the root |
//! | `**` | everything |
//! | `a?c.md` | `a`, any one character, `c.md` |
//!
//! Two rules hold everywhere:
//!
//! * `*` never crosses a `/`. It matches within one path segment.
//! * `**` may only appear as a whole segment, or as a whole segment followed by `/`.
//!   A pattern like `a**b` is rejected rather than guessed at, because a rule that
//!   means two different things to two readers is not a rule.
//!
//! The matcher is written by hand rather than compiled to a regular expression so the
//! semantics are exactly the ones documented above, with no backtracking surprises
//! and no dependency.

/// A compiled glob.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Glob {
    pattern: String,
    source: Vec<PatternPart>,
}

/// One piece of a compiled glob.
#[derive(Debug, Clone, PartialEq, Eq)]
enum PatternPart {
    /// A literal character.
    Literal(char),
    /// `?` — exactly one character, never a separator.
    Single,
    /// `*` — any run of characters within one segment.
    Star,
    /// `**/` — zero or more whole segments.
    Segments,
    /// `**` — any run of characters, separators included.
    Any,
}

impl Glob {
    /// Compile a pattern.
    ///
    /// A pattern that uses `**` inside a segment is refused, because the rule it
    /// expresses is ambiguous.
    pub fn new(pattern: &str) -> Result<Self, String> {
        if pattern.is_empty() {
            return Err("a glob may not be empty".to_string());
        }
        if pattern.starts_with('/') {
            return Err(format!("`{pattern}` must be repo-relative, without a leading `/`"));
        }
        if pattern.contains('\\') {
            return Err(format!("`{pattern}` must not contain a backslash"));
        }
        if pattern.split('/').any(|segment| segment == "..") {
            return Err(format!("`{pattern}` must not contain `..`"));
        }

        let mut source = Vec::new();
        let characters: Vec<char> = pattern.chars().collect();
        let mut index = 0usize;
        while index < characters.len() {
            match characters[index] {
                '*' => {
                    let is_double = characters.get(index + 1) == Some(&'*');
                    if is_double {
                        let after = characters.get(index + 2);
                        let followed_by_separator = after == Some(&'/');
                        let segment_is_whole = {
                            // `**` must be a whole segment: either it is followed by
                            // `/` and preceded by a segment boundary.
                            let preceded_by_boundary = index == 0
                                || characters[index - 1] == '/';
                            preceded_by_boundary
                                && (followed_by_separator
                                    || index + 2 == characters.len())
                        };
                        if !segment_is_whole {
                            return Err(format!(
                                "`{pattern}` may only use `**` as a complete path segment"
                            ));
                        }
                        if followed_by_separator {
                            source.push(PatternPart::Segments);
                            index += 3;
                        } else {
                            source.push(PatternPart::Any);
                            index += 2;
                        }
                    } else {
                        source.push(PatternPart::Star);
                        index += 1;
                    }
                }
                '?' => {
                    source.push(PatternPart::Single);
                    index += 1;
                }
                character => {
                    source.push(PatternPart::Literal(character));
                    index += 1;
                }
            }
        }

        Ok(Self {
            pattern: pattern.to_string(),
            source,
        })
    }

    /// The pattern this glob was compiled from.
    pub fn pattern(&self) -> &str {
        &self.pattern
    }

    /// Whether the path matches.
    ///
    /// A path is matched whole: the pattern must account for every character of the
    /// path, so `*.md` does not match `a/b.md`.
    pub fn matches(&self, path: &str) -> bool {
        let path: Vec<char> = path.chars().collect();
        match_from(&self.source, &path)
    }
}

/// Match a compiled pattern against a path.
fn match_from(pattern: &[PatternPart], path: &[char]) -> bool {
    let Some(head) = pattern.first() else {
        return path.is_empty();
    };

    match head {
        PatternPart::Literal(expected) => {
            if path.first() == Some(expected) {
                match_from(&pattern[1..], &path[1..])
            } else {
                false
            }
        }
        PatternPart::Single => {
            if path.is_empty() || path[0] == '/' {
                return false;
            }
            match_from(&pattern[1..], &path[1..])
        }
        PatternPart::Star => {
            // `*` may take any number of characters, but never a separator.
            let mut taken = 0usize;
            loop {
                if match_from(&pattern[1..], &path[taken..]) {
                    return true;
                }
                if taken >= path.len() || path[taken] == '/' {
                    return false;
                }
                taken += 1;
            }
        }
        PatternPart::Any => {
            for taken in 0..=path.len() {
                if match_from(&pattern[1..], &path[taken..]) {
                    return true;
                }
            }
            false
        }
        PatternPart::Segments => {
            // `**/` matches zero or more whole segments: either the rest of the
            // pattern follows immediately, or the path is consumed up to and
            // including a separator.
            if match_from(&pattern[1..], path) {
                return true;
            }
            for index in 0..path.len() {
                if path[index] == '/' && match_from(&pattern[1..], &path[index + 1..]) {
                    return true;
                }
            }
            false
        }
    }
}

/// Validate a list of glob patterns, reporting every problem at once.
///
/// A caller that reports one bad pattern at a time makes the operator fix them one
/// round trip at a time.
pub fn validate_patterns(patterns: &[String]) -> Result<(), String> {
    let mut errors = Vec::new();
    for pattern in patterns {
        if let Err(error) = Glob::new(pattern) {
            errors.push(error);
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("\n"))
    }
}

/// Whether any of the patterns matches the path.
pub fn any_match(patterns: &[Glob], path: &str) -> bool {
    patterns.iter().any(|pattern| pattern.matches(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literal_matches_only_itself() {
        let glob = Glob::new("persona.md").expect("compiles");
        assert!(glob.matches("persona.md"));
        assert!(!glob.matches("other.md"));
        assert!(!glob.matches("sub/persona.md"));
    }

    #[test]
    fn star_stays_inside_one_segment() {
        let glob = Glob::new("*.md").expect("compiles");
        assert!(glob.matches("persona.md"));
        assert!(!glob.matches("sub/persona.md"));
    }

    #[test]
    fn double_star_crosses_segments() {
        let glob = Glob::new("**/notes.md").expect("compiles");
        assert!(glob.matches("notes.md"));
        assert!(glob.matches("a/notes.md"));
        assert!(glob.matches("a/b/notes.md"));
        assert!(!glob.matches("a/other.md"));
    }

    #[test]
    fn double_star_segment_matches_zero_or_more_segments() {
        let glob = Glob::new("reference/**").expect("compiles");
        assert!(glob.matches("reference/notes.md"));
        assert!(glob.matches("reference/deep/notes.md"));
        assert!(!glob.matches("reference"));
    }

    #[test]
    fn question_mark_matches_exactly_one_character() {
        let glob = Glob::new("a?c.md").expect("compiles");
        assert!(glob.matches("abc.md"));
        assert!(!glob.matches("ac.md"));
        assert!(!glob.matches("a/c.md"));
    }

    #[test]
    fn partial_double_star_is_refused() {
        assert!(Glob::new("a**b").is_err());
    }

    #[test]
    fn parent_segments_are_refused() {
        assert!(Glob::new("../secrets").is_err());
        assert!(Glob::new("a/../b").is_err());
    }

    #[test]
    fn leading_separator_is_refused() {
        assert!(Glob::new("/etc/passwd").is_err());
    }
}
