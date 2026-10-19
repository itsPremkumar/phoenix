//! Lenient parser for the `apply_patch` patch format.
//!
//! Grammar (with leniency: marker lines are trimmed, and Gpt-style heredoc wrappers
//! (`<<'EOF' … EOF`) around the patch body are unwrapped before parsing):
//!
//! ```text
//! start: begin_patch environment_id? hunk+ end_patch
//! begin_patch: "*** Begin Patch" LF
//! environment_id: "*** Environment ID: " filename LF
//! hunk: add_hunk | delete_hunk | update_hunk
//! add_hunk: "*** Add File: " filename LF add_line+
//! delete_hunk: "*** Delete File: " filename LF
//! update_hunk: "*** Update File: " filename LF change_move? change?
//! change_move: "*** Move to: " filename LF
//! change: (change_context | change_line)+ eof_line?
//! change_context: ("@@" | "@@ " /(.+)/) LF
//! change_line: ("+" | "-" | " ") /(.+)/ LF
//! eof_line: "*** End of File" LF
//! end_patch: "*** End Patch" LF?
//! ```

use std::fmt;

/// Opening marker of a patch body.
pub const BEGIN_PATCH_MARKER: &str = "*** Begin Patch";
/// Closing marker of a patch body.
pub const END_PATCH_MARKER: &str = "*** End Patch";
const ADD_FILE_MARKER: &str = "*** Add File: ";
const DELETE_FILE_MARKER: &str = "*** Delete File: ";
const UPDATE_FILE_MARKER: &str = "*** Update File: ";
const MOVE_TO_MARKER: &str = "*** Move to: ";
const EOF_MARKER: &str = "*** End of File";
const CHANGE_CONTEXT_MARKER: &str = "@@ ";
const EMPTY_CHANGE_CONTEXT_MARKER: &str = "@@";
const ENVIRONMENT_ID_MARKER: &str = "*** Environment ID:";

/// A malformed patch. `InvalidHunk` carries the 1-based line number inside the trimmed
/// patch text so callers can point the model at the offending line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseError {
    InvalidPatch(String),
    InvalidHunk { message: String, line_number: usize },
}

impl fmt::Display for ParseError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ParseError::InvalidPatch(message) => write!(formatter, "invalid patch: {message}"),
            ParseError::InvalidHunk {
                message,
                line_number,
            } => write!(formatter, "invalid hunk at line {line_number}, {message}"),
        }
    }
}

impl std::error::Error for ParseError {}

/// One parsed patch file operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Hunk {
    AddFile {
        path: String,
        contents: String,
    },
    DeleteFile {
        path: String,
    },
    UpdateFile {
        path: String,
        move_path: Option<String>,
        chunks: Vec<UpdateFileChunk>,
    },
}

impl Hunk {
    /// The patch-spelled source path of this hunk (the update source, not the move target).
    pub fn path(&self) -> &str {
        match self {
            Hunk::AddFile { path, .. } | Hunk::DeleteFile { path } => path,
            Hunk::UpdateFile { path, .. } => path,
        }
    }
}

/// One `@@`-delimited block inside an update hunk.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct UpdateFileChunk {
    /// Context line from the `@@` header, usually a class or function definition.
    pub change_context: Option<String>,
    /// Lines to remove (also holds context lines for matching).
    pub old_lines: Vec<String>,
    /// Replacement lines.
    pub new_lines: Vec<String>,
    /// Pairs of `(old_lines, new_lines)` indices for lines that were literal context
    /// (` ` prefix) rather than removals/additions; preserved verbatim on apply.
    pub context_line_indices: Vec<(usize, usize)>,
    /// When set, `old_lines` must match at the end of the file.
    pub is_end_of_file: bool,
}

impl UpdateFileChunk {
    fn push_context_line(&mut self, line: String) {
        self.context_line_indices
            .push((self.old_lines.len(), self.new_lines.len()));
        self.old_lines.push(line.clone());
        self.new_lines.push(line);
    }

    fn is_empty(&self) -> bool {
        self.old_lines.is_empty() && self.new_lines.is_empty()
    }
}

/// A fully parsed patch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedPatch {
    pub hunks: Vec<Hunk>,
    /// `*** Environment ID:` value, when the (optional) marker was present.
    pub environment_id: Option<String>,
}

/// Parse `patch` (already read from the model tool argument).
pub fn parse_patch(patch: &str) -> Result<ParsedPatch, ParseError> {
    let lines: Vec<&str> = patch.trim().lines().collect();
    let body = strip_heredoc_wrapper(&lines)?;
    Parser::default().run(body)
}

/// Validate the first/last lines, unwrapping a `<<EOF`-style heredoc wrapper when the
/// strict check fails.
fn strip_heredoc_wrapper<'a>(lines: &'a [&'a str]) -> Result<&'a [&'a str], ParseError> {
    if let Err(original) = check_boundaries(lines) {
        if let [first, .., last] = lines {
            if matches!(*first, "<<EOF" | "<<'EOF'" | "<<\"EOF\"")
                && last.ends_with("EOF")
                && lines.len() >= 4
            {
                let inner = &lines[1..lines.len() - 1];
                check_boundaries(inner)?;
                return Ok(inner);
            }
        }
        return Err(original);
    }
    Ok(lines)
}

fn check_boundaries(lines: &[&str]) -> Result<(), ParseError> {
    let first = lines.first().map(|line| line.trim());
    let last = lines.last().map(|line| line.trim());
    match (first, last) {
        (Some(first), Some(last)) if first == BEGIN_PATCH_MARKER && last == END_PATCH_MARKER => {
            Ok(())
        }
        (Some(first), _) if first != BEGIN_PATCH_MARKER => Err(ParseError::InvalidPatch(
            "The first line of the patch must be '*** Begin Patch'".to_string(),
        )),
        _ => Err(ParseError::InvalidPatch(
            "The last line of the patch must be '*** End Patch'".to_string(),
        )),
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Mode {
    #[default]
    NotStarted,
    StartedPatch,
    AddFile,
    DeleteFile,
    UpdateFile {
        hunk_line_number: usize,
    },
    EndedPatch,
}

#[derive(Default)]
struct Parser {
    mode: Mode,
    hunks: Vec<Hunk>,
    environment_id: Option<String>,
    line_number: usize,
}

impl Parser {
    fn run(mut self, lines: &[&str]) -> Result<ParsedPatch, ParseError> {
        for (index, line) in lines.iter().enumerate() {
            self.line_number = index + 1;
            self.process_line(line)?;
        }
        if self.mode != Mode::EndedPatch {
            return Err(ParseError::InvalidPatch(
                "The last line of the patch must be '*** End Patch'".to_string(),
            ));
        }
        Ok(ParsedPatch {
            hunks: self.hunks,
            environment_id: self.environment_id,
        })
    }

    fn process_line(&mut self, line: &str) -> Result<(), ParseError> {
        let trimmed = line.trim();
        match self.mode {
            Mode::NotStarted => {
                if trimmed == BEGIN_PATCH_MARKER {
                    self.mode = Mode::StartedPatch;
                    return Ok(());
                }
                Err(ParseError::InvalidPatch(
                    "The first line of the patch must be '*** Begin Patch'".to_string(),
                ))
            }
            Mode::StartedPatch => {
                if self.handle_headers(trimmed)? {
                    return Ok(());
                }
                Err(self.invalid_hunk_header(trimmed))
            }
            Mode::AddFile => {
                if self.handle_headers(trimmed)? {
                    return Ok(());
                }
                if let Some(line_to_add) = line.strip_prefix('+') {
                    if let Some(Hunk::AddFile { contents, .. }) = self.hunks.last_mut() {
                        contents.push_str(line_to_add);
                        contents.push('\n');
                        return Ok(());
                    }
                }
                Err(self.invalid_hunk_header(trimmed))
            }
            Mode::DeleteFile => {
                if self.handle_headers(trimmed)? {
                    return Ok(());
                }
                Err(self.invalid_hunk_header(trimmed))
            }
            Mode::UpdateFile { .. } => self.process_update_line(line),
            Mode::EndedPatch => {
                if trimmed.is_empty() {
                    Ok(())
                } else {
                    Err(ParseError::InvalidPatch(
                        "The last line of the patch must be '*** End Patch'".to_string(),
                    ))
                }
            }
        }
    }

    fn invalid_hunk_header(&self, trimmed: &str) -> ParseError {
        ParseError::InvalidHunk {
            message: format!(
                "'{trimmed}' is not a valid hunk header. Valid hunk headers: '*** Add File: {{path}}', '*** Delete File: {{path}}', '*** Update File: {{path}}'"
            ),
            line_number: self.line_number,
        }
    }

    /// Handle environment id, hunk headers, and the closing marker. Returns `true` when
    /// the line was consumed.
    fn handle_headers(&mut self, trimmed: &str) -> Result<bool, ParseError> {
        if self.mode == Mode::StartedPatch {
            if let Some(environment_id) = trimmed.strip_prefix(ENVIRONMENT_ID_MARKER) {
                if self.environment_id.is_some() {
                    return Err(ParseError::InvalidPatch(
                        "apply_patch environment_id cannot be specified more than once".to_string(),
                    ));
                }
                let environment_id = environment_id.trim();
                if environment_id.is_empty() {
                    return Err(ParseError::InvalidPatch(
                        "apply_patch environment_id cannot be empty".to_string(),
                    ));
                }
                self.environment_id = Some(environment_id.to_string());
                return Ok(true);
            }
        }
        if trimmed == END_PATCH_MARKER {
            self.ensure_update_hunk_has_content(trimmed)?;
            self.mode = Mode::EndedPatch;
            return Ok(true);
        }
        if let Some(path) = trimmed.strip_prefix(ADD_FILE_MARKER) {
            self.ensure_update_hunk_has_content(trimmed)?;
            self.hunks.push(Hunk::AddFile {
                path: path.to_string(),
                contents: String::new(),
            });
            self.mode = Mode::AddFile;
            return Ok(true);
        }
        if let Some(path) = trimmed.strip_prefix(DELETE_FILE_MARKER) {
            self.ensure_update_hunk_has_content(trimmed)?;
            self.hunks.push(Hunk::DeleteFile {
                path: path.to_string(),
            });
            self.mode = Mode::DeleteFile;
            return Ok(true);
        }
        if let Some(path) = trimmed.strip_prefix(UPDATE_FILE_MARKER) {
            self.ensure_update_hunk_has_content(trimmed)?;
            self.hunks.push(Hunk::UpdateFile {
                path: path.to_string(),
                move_path: None,
                chunks: Vec::new(),
            });
            self.mode = Mode::UpdateFile {
                hunk_line_number: self.line_number,
            };
            return Ok(true);
        }
        Ok(false)
    }

    /// Reject a new hunk header (or the closing marker) when the previous update hunk is
    /// empty or its last chunk has no lines yet.
    fn ensure_update_hunk_has_content(&self, line: &str) -> Result<(), ParseError> {
        if let Some(Hunk::UpdateFile { path, chunks, .. }) = self.hunks.last() {
            if chunks.is_empty() {
                if let Mode::UpdateFile { hunk_line_number } = self.mode {
                    return Err(ParseError::InvalidHunk {
                        message: format!("Update file hunk for path '{path}' is empty"),
                        line_number: hunk_line_number,
                    });
                }
            }
            if chunks.last().is_some_and(UpdateFileChunk::is_empty) {
                if line == END_PATCH_MARKER {
                    return Err(ParseError::InvalidHunk {
                        message: "Update hunk does not contain any lines".to_string(),
                        line_number: self.line_number,
                    });
                }
                return Err(ParseError::InvalidHunk {
                    message: format!(
                        "Unexpected line found in update hunk: '{line}'. Every line should start with ' ' (context line), '+' (added line), or '-' (removed line)"
                    ),
                    line_number: self.line_number,
                });
            }
        }
        Ok(())
    }

    fn process_update_line(&mut self, line: &str) -> Result<(), ParseError> {
        // Headers are matched against the line with trailing whitespace ignored; content
        // keeps its exact spelling except for the leading marker character.
        let update_line = line.trim_end();
        if self.handle_headers(update_line)? {
            return Ok(());
        }
        let Some(Hunk::UpdateFile {
            move_path, chunks, ..
        }) = self.hunks.last_mut()
        else {
            return Err(ParseError::InvalidHunk {
                message: format!("Unexpected line found in update hunk: '{line}'"),
                line_number: self.line_number,
            });
        };

        if chunks.last().is_some_and(|chunk| chunk.is_end_of_file) {
            if update_line.is_empty() {
                return Ok(());
            }
            if update_line != EMPTY_CHANGE_CONTEXT_MARKER
                && !update_line.starts_with(CHANGE_CONTEXT_MARKER)
            {
                return Err(ParseError::InvalidHunk {
                    message: format!(
                        "Expected update hunk to start with a @@ context marker, got: '{line}'"
                    ),
                    line_number: self.line_number,
                });
            }
        }

        if chunks.is_empty() && move_path.is_none() {
            if let Some(move_to_path) = update_line.strip_prefix(MOVE_TO_MARKER) {
                *move_path = Some(move_to_path.to_string());
                return Ok(());
            }
        }

        if (update_line == EMPTY_CHANGE_CONTEXT_MARKER
            || update_line.starts_with(CHANGE_CONTEXT_MARKER))
            && chunks.last().is_some_and(UpdateFileChunk::is_empty)
        {
            return Err(ParseError::InvalidHunk {
                message: format!(
                    "Unexpected line found in update hunk: '{line}'. Every line should start with ' ' (context line), '+' (added line), or '-' (removed line)"
                ),
                line_number: self.line_number,
            });
        }

        if update_line == EMPTY_CHANGE_CONTEXT_MARKER {
            chunks.push(UpdateFileChunk::default());
            return Ok(());
        }

        if let Some(change_context) = update_line.strip_prefix(CHANGE_CONTEXT_MARKER) {
            chunks.push(UpdateFileChunk {
                change_context: Some(change_context.to_string()),
                ..UpdateFileChunk::default()
            });
            return Ok(());
        }

        if update_line == EOF_MARKER {
            if chunks.last().is_some_and(UpdateFileChunk::is_empty) {
                return Err(ParseError::InvalidHunk {
                    message: "Update hunk does not contain any lines".to_string(),
                    line_number: self.line_number,
                });
            }
            if let Some(chunk) = chunks.last_mut() {
                chunk.is_end_of_file = true;
            }
            return Ok(());
        }

        if line.is_empty() {
            if chunks.is_empty() {
                chunks.push(UpdateFileChunk::default());
            }
            if let Some(chunk) = chunks.last_mut() {
                chunk.push_context_line(String::new());
            }
            return Ok(());
        }

        if let Some(line_to_add) = line.strip_prefix(' ') {
            if chunks.is_empty() {
                chunks.push(UpdateFileChunk::default());
            }
            if let Some(chunk) = chunks.last_mut() {
                chunk.push_context_line(line_to_add.to_string());
            }
            return Ok(());
        }

        if let Some(line_to_add) = line.strip_prefix('+') {
            if chunks.is_empty() {
                chunks.push(UpdateFileChunk::default());
            }
            if let Some(chunk) = chunks.last_mut() {
                chunk.new_lines.push(line_to_add.to_string());
            }
            return Ok(());
        }

        if let Some(line_to_remove) = line.strip_prefix('-') {
            if chunks.is_empty() {
                chunks.push(UpdateFileChunk::default());
            }
            if let Some(chunk) = chunks.last_mut() {
                chunk.old_lines.push(line_to_remove.to_string());
            }
            return Ok(());
        }

        if chunks.last().is_some_and(|chunk| !chunk.is_empty()) {
            return Err(ParseError::InvalidHunk {
                message: format!(
                    "Expected update hunk to start with a @@ context marker, got: '{line}'"
                ),
                line_number: self.line_number,
            });
        }

        Err(ParseError::InvalidHunk {
            message: format!(
                "Unexpected line found in update hunk: '{line}'. Every line should start with ' ' (context line), '+' (added line), or '-' (removed line)"
            ),
            line_number: self.line_number,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_add_delete_and_update_hunks() {
        let patch = concat!(
            "*** Begin Patch\n",
            "*** Add File: path/add.py\n",
            "+abc\n",
            "+def\n",
            "*** Delete File: path/delete.py\n",
            "*** Update File: path/update.py\n",
            "*** Move to: path/update2.py\n",
            "@@ def f():\n",
            "-    pass\n",
            "+    return 123\n",
            "*** End Patch"
        );
        let parsed = parse_patch(patch).unwrap();
        assert_eq!(
            parsed.hunks,
            vec![
                Hunk::AddFile {
                    path: "path/add.py".into(),
                    contents: "abc\ndef\n".into(),
                },
                Hunk::DeleteFile {
                    path: "path/delete.py".into(),
                },
                Hunk::UpdateFile {
                    path: "path/update.py".into(),
                    move_path: Some("path/update2.py".into()),
                    chunks: vec![UpdateFileChunk {
                        change_context: Some("def f():".into()),
                        old_lines: vec!["    pass".into()],
                        new_lines: vec!["    return 123".into()],
                        context_line_indices: vec![],
                        is_end_of_file: false,
                    }],
                },
            ]
        );
    }

    #[test]
    fn empty_patch_parses_without_hunks() {
        let parsed = parse_patch("*** Begin Patch\n*** End Patch").unwrap();
        assert!(parsed.hunks.is_empty());
    }

    #[test]
    fn empty_update_hunk_reports_the_hunk_line() {
        let error =
            parse_patch("*** Begin Patch\n*** Update File: test.py\n*** End Patch").unwrap_err();
        assert_eq!(
            error,
            ParseError::InvalidHunk {
                message: "Update file hunk for path 'test.py' is empty".into(),
                line_number: 2,
            }
        );
    }

    #[test]
    fn update_hunk_without_lines_reports_end_of_patch() {
        let error =
            parse_patch("*** Begin Patch\n*** Update File: a.txt\n@@\n*** End Patch").unwrap_err();
        assert_eq!(
            error,
            ParseError::InvalidHunk {
                message: "Update hunk does not contain any lines".into(),
                line_number: 4,
            }
        );
    }

    #[test]
    fn rejects_malformed_boundaries() {
        assert_eq!(
            parse_patch("bad").unwrap_err(),
            ParseError::InvalidPatch(
                "The first line of the patch must be '*** Begin Patch'".into()
            )
        );
        assert_eq!(
            parse_patch("*** Begin Patch\nbad").unwrap_err(),
            ParseError::InvalidPatch("The last line of the patch must be '*** End Patch'".into())
        );
    }

    #[test]
    fn unwraps_heredoc_wrappers() {
        let patch = "<<'EOF'\n*** Begin Patch\n*** Add File: a.txt\n+hello\n*** End Patch\nEOF\n";
        let parsed = parse_patch(patch).unwrap();
        assert_eq!(
            parsed.hunks,
            vec![Hunk::AddFile {
                path: "a.txt".into(),
                contents: "hello\n".into(),
            }]
        );
    }

    #[test]
    fn context_lines_are_literal_but_not_changed_lines() {
        let patch = concat!(
            "*** Begin Patch\n",
            "*** Update File: a.txt\n",
            "@@\n",
            " keep\n",
            "-old\n",
            "+new\n",
            " same\n",
            "*** End Patch"
        );
        let parsed = parse_patch(patch).unwrap();
        let Hunk::UpdateFile { chunks, .. } = &parsed.hunks[0] else {
            panic!("expected update hunk");
        };
        let chunk = &chunks[0];
        assert_eq!(chunk.old_lines, vec!["keep", "old", "same"]);
        assert_eq!(chunk.new_lines, vec!["keep", "new", "same"]);
        assert_eq!(chunk.context_line_indices, vec![(0, 0), (2, 2)]);
    }

    #[test]
    fn bare_empty_line_is_an_empty_context_line() {
        let patch = "*** Begin Patch\n*** Update File: a.txt\n@@\n first\n\n last\n*** End Patch";
        let parsed = parse_patch(patch).unwrap();
        let Hunk::UpdateFile { chunks, .. } = &parsed.hunks[0] else {
            panic!("expected update hunk");
        };
        assert_eq!(chunks[0].old_lines, vec!["first", "", "last"]);
    }

    #[test]
    fn end_of_file_marker_requires_content_and_is_recorded() {
        let patch = concat!(
            "*** Begin Patch\n",
            "*** Update File: a.txt\n",
            "@@\n",
            " last\n",
            "*** End of File\n",
            "*** End Patch"
        );
        let parsed = parse_patch(patch).unwrap();
        let Hunk::UpdateFile { chunks, .. } = &parsed.hunks[0] else {
            panic!("expected update hunk");
        };
        assert!(chunks[0].is_end_of_file);

        let error = parse_patch(
            "*** Begin Patch\n*** Update File: a.txt\n@@\n*** End of File\n*** End Patch",
        )
        .unwrap_err();
        assert_eq!(
            error,
            ParseError::InvalidHunk {
                message: "Update hunk does not contain any lines".into(),
                line_number: 4,
            }
        );
    }

    #[test]
    fn stray_update_content_reports_missing_context_marker() {
        let patch = concat!(
            "*** Begin Patch\n",
            "*** Update File: a.txt\n",
            "@@\n",
            "-old\n",
            "stray\n",
            "*** End Patch"
        );
        let error = parse_patch(patch).unwrap_err();
        assert_eq!(
            error,
            ParseError::InvalidHunk {
                message: "Expected update hunk to start with a @@ context marker, got: 'stray'"
                    .into(),
                line_number: 5,
            }
        );
    }

    #[test]
    fn environment_id_is_captured_once() {
        let patch = concat!(
            "*** Begin Patch\n",
            "*** Environment ID: env-1\n",
            "*** Add File: a.txt\n",
            "+x\n",
            "*** End Patch"
        );
        let parsed = parse_patch(patch).unwrap();
        assert_eq!(parsed.environment_id.as_deref(), Some("env-1"));

        let duplicate = concat!(
            "*** Begin Patch\n",
            "*** Environment ID: env-1\n",
            "*** Environment ID: env-2\n",
            "*** End Patch"
        );
        assert!(matches!(
            parse_patch(duplicate).unwrap_err(),
            ParseError::InvalidPatch(message) if message.contains("more than once")
        ));
    }

    #[test]
    fn unknown_marker_inside_add_hunk_is_rejected() {
        let patch = "*** Begin Patch\n*** Add File: a.txt\n+ok\nnot ok\n*** End Patch";
        assert!(matches!(
            parse_patch(patch).unwrap_err(),
            ParseError::InvalidHunk { .. }
        ));
    }
}
