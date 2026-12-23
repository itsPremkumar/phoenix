use std::fmt;

use sha2::{Digest, Sha256};

pub const HASH_LENGTH: usize = 8;

#[must_use]
pub fn hash_line(line: &str) -> String {
    let digest = Sha256::digest(line.as_bytes());
    let mut hash = String::with_capacity(HASH_LENGTH);
    for byte in digest.iter().take(HASH_LENGTH.div_euclid(2)) {
        let text = format!("{byte:02x}");
        hash.push_str(&text);
    }
    hash
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HashedLine {
    pub number: usize,
    pub hash: String,
    pub text: String,
}

#[must_use]
pub fn hash_lines(content: &str) -> Vec<HashedLine> {
    split_lines(content)
        .0
        .into_iter()
        .enumerate()
        .map(|(index, text)| HashedLine {
            number: index + 1,
            hash: hash_line(text),
            text: text.to_string(),
        })
        .collect()
}

fn split_lines(content: &str) -> (Vec<&str>, bool) {
    let ends_with_newline = content.ends_with('\n');
    let body = if ends_with_newline {
        &content[..content.len() - 1]
    } else {
        content
    };
    if body.is_empty() {
        return (Vec::new(), ends_with_newline);
    }
    (body.split('\n').collect(), ends_with_newline)
}

fn join_lines(lines: &[String], ends_with_newline: bool, dominant_ending: &str) -> String {
    if lines.is_empty() {
        return if ends_with_newline {
            "\n".to_string()
        } else {
            String::new()
        };
    }
    let mut content = String::new();
    for (index, line) in lines.iter().enumerate() {
        content.push_str(line);
        let is_last = index + 1 == lines.len();
        if is_last && !ends_with_newline {
            break;
        }
        // Untouched CRLF lines keep their '\r'; replacement text has none, so
        // the dominant ending decides how a replacement line is terminated.
        if line.ends_with('\r') {
            content.push('\n');
        } else {
            content.push_str(dominant_ending);
        }
    }
    content
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineEdit {
    pub anchor: String,
    pub replacement: String,
}

impl LineEdit {
    pub fn new(anchor: impl Into<String>, replacement: impl Into<String>) -> Self {
        Self {
            anchor: anchor.into(),
            replacement: replacement.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineChange {
    pub number: usize,
    pub before_hash: String,
    pub after_hash: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HashedEdit {
    pub content: String,
    pub changes: Vec<LineChange>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HashlineError {
    EmptyAnchor,
    LineNotFound {
        anchor: String,
    },
    AmbiguousAnchor {
        anchor: String,
        count: usize,
    },
    DuplicateAnchor {
        anchor: String,
    },
    MalformedAnchor {
        anchor: String,
    },
}

impl fmt::Display for HashlineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HashlineError::EmptyAnchor => write!(f, "the anchor is empty"),
            HashlineError::LineNotFound { anchor } => {
                write!(f, "no line is addressed by `{anchor}`")
            }
            HashlineError::AmbiguousAnchor { anchor, count } => write!(
                f,
                "`{anchor}` is carried by {count} lines, so the edit does not know which one to replace"
            ),
            HashlineError::DuplicateAnchor { anchor } => {
                write!(f, "two edits address `{anchor}`")
            }
            HashlineError::MalformedAnchor { anchor } => {
                write!(f, "`{anchor}` is not an anchor this engine understands")
            }
        }
    }
}

impl std::error::Error for HashlineError {}

enum Target {
    Number(usize),
    Hash(String),
}

fn read_anchor(anchor: &str) -> Result<Target, HashlineError> {
    let anchor = anchor.trim();
    if anchor.is_empty() {
        return Err(HashlineError::EmptyAnchor);
    }
    if let Some(rest) = anchor.strip_prefix("line:") {
        let number = rest
            .trim()
            .parse::<usize>()
            .map_err(|_| HashlineError::MalformedAnchor {
                anchor: anchor.to_string(),
            })?;
        if number == 0 {
            return Err(HashlineError::MalformedAnchor {
                anchor: anchor.to_string(),
            });
        }
        return Ok(Target::Number(number));
    }
    if let Some(rest) = anchor.strip_prefix("hash:") {
        let hash = rest.trim().to_lowercase();
        if hash.is_empty() || !hash.chars().all(|character| character.is_ascii_hexdigit()) {
            return Err(HashlineError::MalformedAnchor {
                anchor: anchor.to_string(),
            });
        }
        return Ok(Target::Hash(hash));
    }
    if anchor.chars().all(|character| character.is_ascii_digit()) {
        let number = anchor
            .parse::<usize>()
            .map_err(|_| HashlineError::MalformedAnchor {
                anchor: anchor.to_string(),
            })?;
        if number == 0 {
            return Err(HashlineError::MalformedAnchor {
                anchor: anchor.to_string(),
            });
        }
        return Ok(Target::Number(number));
    }
    if !anchor
        .chars()
        .all(|character| character.is_ascii_hexdigit())
    {
        return Err(HashlineError::MalformedAnchor {
            anchor: anchor.to_string(),
        });
    }
    Ok(Target::Hash(anchor.to_lowercase()))
}

/// # Errors
///
/// Returns an error when an anchor names no line, is ambiguous, duplicates
/// another edit's anchor, or is malformed.
pub fn apply_line_edits(content: &str, edits: &[LineEdit]) -> Result<HashedEdit, HashlineError> {
    let (lines, ends_with_newline) = split_lines(content);
    let dominant_ending = if content.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut replacements: Vec<Option<String>> = vec![None; lines.len()];
    let mut changed_indices: Vec<usize> = Vec::new();

    for edit in edits {
        let target = read_anchor(&edit.anchor)?;
        let index = match target {
            Target::Number(number) => {
                if number > lines.len() {
                    return Err(HashlineError::LineNotFound {
                        anchor: edit.anchor.clone(),
                    });
                }
                number - 1
            }
            Target::Hash(hash) => {
                let matches: Vec<usize> = lines
                    .iter()
                    .enumerate()
                    .filter(|(_, text)| hash_line(text) == hash)
                    .map(|(index, _)| index)
                    .collect();
                match matches.len() {
                    0 => {
                        return Err(HashlineError::LineNotFound {
                            anchor: edit.anchor.clone(),
                        })
                    }
                    1 => matches.first().copied().unwrap_or_default(),
                    count => {
                        return Err(HashlineError::AmbiguousAnchor {
                            anchor: edit.anchor.clone(),
                            count,
                        })
                    }
                }
            }
        };
        let Some(slot) = replacements.get_mut(index) else {
            return Err(HashlineError::LineNotFound {
                anchor: edit.anchor.clone(),
            });
        };
        if slot.is_some() {
            return Err(HashlineError::DuplicateAnchor {
                anchor: edit.anchor.clone(),
            });
        }
        *slot = Some(edit.replacement.clone());
        changed_indices.push(index);
    }

    changed_indices.sort_unstable();
    let mut out: Vec<String> = lines.iter().map(ToString::to_string).collect();
    let mut changes = Vec::with_capacity(changed_indices.len());
    for index in &changed_indices {
        let replacement = replacements.get(*index).cloned().flatten().unwrap_or_default();
        let before = lines.get(*index).copied().unwrap_or_default();
        changes.push(LineChange {
            number: index + 1,
            before_hash: hash_line(before),
            after_hash: hash_line(&replacement),
            text: replacement.clone(),
        });
        if let Some(slot) = out.get_mut(*index) {
            *slot = replacement;
        }
    }

    Ok(HashedEdit {
        content: join_lines(&out, ends_with_newline, dominant_ending),
        changes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "fn main() {\n    println!(\"hello\");\n}\n";

    #[test]
    fn the_lines_are_hashed_and_numbered() {
        let lines = hash_lines(FILE);
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0].number, 1);
        assert_eq!(lines[0].text, "fn main() {");
        assert_eq!(lines[0].hash.len(), HASH_LENGTH);
    }

    #[test]
    fn an_edit_by_hash_lands_on_that_line() {
        let lines = hash_lines(FILE);
        let edit = LineEdit::new(
            format!("hash:{}", lines[1].hash),
            "    println!(\"goodbye\");",
        );
        let result = apply_line_edits(FILE, &[edit]).unwrap();
        assert_eq!(
            result.content,
            "fn main() {\n    println!(\"goodbye\");\n}\n"
        );
        assert_eq!(result.changes.len(), 1);
        assert_eq!(result.changes[0].number, 2);
    }

    #[test]
    fn an_edit_by_line_number_lands_on_that_line() {
        let result =
            apply_line_edits(FILE, &[LineEdit::new("line:1", "fn main() -> i32 {")]).unwrap();
        assert!(result.content.starts_with("fn main() -> i32 {"));
    }

    #[test]
    fn an_anchor_that_names_nothing_refuses_the_whole_set() {
        let lines = hash_lines(FILE);
        let edit = LineEdit::new(format!("hash:{}", lines[0].hash), "x");
        let second = LineEdit::new("line:99", "y");
        assert!(matches!(
            apply_line_edits(FILE, &[edit, second]),
            Err(HashlineError::LineNotFound { .. })
        ));
    }

    #[test]
    fn two_edits_of_the_same_line_are_refused() {
        let edit = LineEdit::new("line:1", "x");
        let second = LineEdit::new("line:1", "y");
        assert!(matches!(
            apply_line_edits(FILE, &[edit, second]),
            Err(HashlineError::DuplicateAnchor { .. })
        ));
    }

    #[test]
    fn the_trailing_newline_is_kept() {
        let result = apply_line_edits(FILE, &[LineEdit::new("line:3", "}")]).unwrap();
        assert!(result.content.ends_with("}\n"));
    }

    #[test]
    fn a_file_without_a_trailing_newline_keeps_it_that_way() {
        let result = apply_line_edits("a\nb", &[LineEdit::new("line:1", "c")]).unwrap();
        assert_eq!(result.content, "c\nb");
    }

    #[test]
    fn crlf_endings_survive_an_edit() {
        let result = apply_line_edits("a\r\nb\r\n", &[LineEdit::new("line:1", "A")]).unwrap();
        assert_eq!(result.content, "A\r\nb\r\n");
    }

    #[test]
    fn a_single_crlf_line_keeps_its_ending() {
        let result = apply_line_edits("a\r\n", &[LineEdit::new("line:1", "A")]).unwrap();
        assert_eq!(result.content, "A\r\n");
    }

    #[test]
    fn editing_the_last_line_keeps_the_crlf_ending() {
        let result = apply_line_edits("a\r\nb\r\n", &[LineEdit::new("line:2", "B")]).unwrap();
        assert_eq!(result.content, "a\r\nB\r\n");
    }

    #[test]
    fn a_hash_that_two_lines_carry_is_ambiguous() {
        let content = "same\nsame\n";
        let hash = hash_line("same");
        assert!(matches!(
            apply_line_edits(content, &[LineEdit::new(format!("hash:{hash}"), "x")]),
            Err(HashlineError::AmbiguousAnchor { count: 2, .. })
        ));
    }

    #[test]
    fn a_malformed_anchor_is_refused() {
        assert!(matches!(
            apply_line_edits(FILE, &[LineEdit::new("line:zero", "x")]),
            Err(HashlineError::MalformedAnchor { .. })
        ));
        assert!(matches!(
            apply_line_edits(FILE, &[LineEdit::new("  ", "x")]),
            Err(HashlineError::EmptyAnchor)
        ));
    }
}
