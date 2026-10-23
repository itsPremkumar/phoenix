//! Deterministic line-level editing.
//!
//! A patch that matches on context drifts: between the moment the context was read and
//! the moment the patch is applied, the file may have moved on, and a context hunk that
//! still "matches" may now match somewhere else. A hashline edit is addressed by the
//! hash of the line it replaces, so it lands on exactly that line or on nothing at all.
//!
//! The anchor is explicit. `line:12` is the twelfth line. `hash:3f9a2b71` is the line
//! whose content hashes to that. A bare anchor that is all digits is a line number and
//! a bare anchor that is not is a hash, so a hash that happens to be all digits is still
//! reachable through the `hash:` prefix.

use std::fmt;

use sha2::{Digest, Sha256};

/// The number of hex characters a line hash carries.
pub const HASH_LENGTH: usize = 8;

/// The hash of one line's content.
///
/// The hash is of the line's bytes without its terminator, so the same line has the
/// same hash on every platform and in every file.
pub fn hash_line(line: &str) -> String {
    let digest = Sha256::digest(line.as_bytes());
    let mut hash = String::with_capacity(HASH_LENGTH);
    for byte in digest.iter().take(HASH_LENGTH / 2) {
        hash.push_str(&format!("{byte:02x}"));
    }
    hash
}

/// One line of a file, with its hash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HashedLine {
    /// The line's number, starting at one.
    pub number: usize,
    /// The hash of the line's content.
    pub hash: String,
    /// The line's content, without its terminator.
    pub text: String,
}

/// The lines of a file, with their hashes.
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

/// Split the content into its lines and say whether it ended with a newline.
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

/// Join the lines back, keeping the trailing newline the content had.
fn join_lines(lines: &[String], ends_with_newline: bool) -> String {
    let mut content = lines.join("\n");
    if ends_with_newline {
        content.push('\n');
    }
    content
}

/// One edit: replace the line the anchor names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineEdit {
    /// The anchor of the line to replace.
    pub anchor: String,
    /// The text the line becomes.
    pub replacement: String,
}

impl LineEdit {
    /// A new edit.
    pub fn new(anchor: impl Into<String>, replacement: impl Into<String>) -> Self {
        Self {
            anchor: anchor.into(),
            replacement: replacement.into(),
        }
    }
}

/// One committed line change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineChange {
    /// The line's number.
    pub number: usize,
    /// The hash of the line before the edit.
    pub before_hash: String,
    /// The hash of the line after the edit.
    pub after_hash: String,
    /// The text the line became.
    pub text: String,
}

/// The result of a set of edits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HashedEdit {
    /// The content after the edits.
    pub content: String,
    /// The changes, in line order.
    pub changes: Vec<LineChange>,
}

/// Why an edit was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HashlineError {
    /// The anchor is empty.
    EmptyAnchor,
    /// The anchor names a line that is not there.
    LineNotFound {
        /// The anchor that was used.
        anchor: String,
    },
    /// The anchor's hash is carried by more than one line.
    AmbiguousAnchor {
        /// The anchor that was used.
        anchor: String,
        /// How many lines carry the hash.
        count: usize,
    },
    /// Two edits name the same line.
    DuplicateAnchor {
        /// The anchor that was used twice.
        anchor: String,
    },
    /// The anchor is not a form this engine understands.
    MalformedAnchor {
        /// The anchor that was used.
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

/// Where an anchor points.
enum Target {
    /// The line with this number.
    Number(usize),
    /// The line with this hash.
    Hash(String),
}

/// Read an anchor.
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
    // A bare anchor that is all digits is a line number; anything else is a hash.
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

/// Apply a set of line edits.
///
/// Every edit is resolved against the content as it was before any edit, so the edits
/// do not chase each other. An edit that cannot be resolved refuses the whole set:
/// half a change is worse than none.
pub fn apply_line_edits(content: &str, edits: &[LineEdit]) -> Result<HashedEdit, HashlineError> {
    let (lines, ends_with_newline) = split_lines(content);
    let mut replacements: Vec<Option<String>> = vec![None; lines.len()];
    let mut changed: Vec<usize> = Vec::new();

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
                    1 => matches[0],
                    count => {
                        return Err(HashlineError::AmbiguousAnchor {
                            anchor: edit.anchor.clone(),
                            count,
                        })
                    }
                }
            }
        };
        if replacements[index].is_some() {
            return Err(HashlineError::DuplicateAnchor {
                anchor: edit.anchor.clone(),
            });
        }
        replacements[index] = Some(edit.replacement.clone());
        changed.push(index);
    }

    changed.sort_unstable();
    let mut out: Vec<String> = lines.iter().map(|line| line.to_string()).collect();
    let mut changes = Vec::with_capacity(changed.len());
    for index in &changed {
        let replacement = replacements[*index].clone().unwrap_or_default();
        changes.push(LineChange {
            number: index + 1,
            before_hash: hash_line(&lines[*index]),
            after_hash: hash_line(&replacement),
            text: replacement.clone(),
        });
        out[*index] = replacement;
    }

    Ok(HashedEdit {
        content: join_lines(&out, ends_with_newline),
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
