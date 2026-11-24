#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Glob {
    pattern: String,
    source: Vec<PatternPart>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PatternPart {
    Literal(char),
    Single,
    Star,
    Segments,
    Any,
}

impl Glob {
    pub fn new(pattern: &str) -> Result<Self, String> {
        if pattern.is_empty() {
            return Err("a glob may not be empty".to_string());
        }
        if pattern.starts_with('/') {
            return Err(format!(
                "`{pattern}` must be repo-relative, without a leading `/`"
            ));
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
                            let preceded_by_boundary = index == 0 || characters[index - 1] == '/';
                            preceded_by_boundary
                                && (followed_by_separator || index + 2 == characters.len())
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

    pub fn pattern(&self) -> &str {
        &self.pattern
    }

    pub fn matches(&self, path: &str) -> bool {
        let path: Vec<char> = path.chars().collect();
        match_from(&self.source, &path)
    }
}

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
