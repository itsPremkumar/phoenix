//! Line-ending preserving text handling for patch application.
//!
//! Files are split into logical lines while each line keeps its original terminator
//! (`\n`, `\r\n`, or `\r`). Inserted lines use the first terminator seen in the file
//! (fallback `\n`), and applied updates always leave the file with a trailing newline,
//! matching the apply_patch format's historical behavior.

/// A replacement: `(start_index, lines_to_remove, new_lines)`.
pub(crate) type Replacement = (usize, usize, Vec<String>);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LineEnding {
    Lf,
    CrLf,
    Cr,
}

impl LineEnding {
    fn as_str(self) -> &'static str {
        match self {
            LineEnding::Lf => "\n",
            LineEnding::CrLf => "\r\n",
            LineEnding::Cr => "\r",
        }
    }
}

#[derive(Debug, Clone)]
struct SourceLine {
    text: String,
    ending: Option<LineEnding>,
}

/// One file's contents split into lines that remember their terminators.
#[derive(Debug, Clone)]
pub(crate) struct SourceFile {
    lines: Vec<SourceLine>,
    preferred_ending: LineEnding,
}

impl SourceFile {
    pub(crate) fn parse(contents: &str) -> Self {
        let mut lines = Vec::new();
        let mut preferred_ending = None;
        let mut line_start = 0;
        let mut cursor = 0;
        let bytes = contents.as_bytes();

        while cursor < bytes.len() {
            let (ending, ending_len) = match bytes[cursor] {
                b'\r' if bytes.get(cursor + 1) == Some(&b'\n') => (LineEnding::CrLf, 2),
                b'\r' => (LineEnding::Cr, 1),
                b'\n' => (LineEnding::Lf, 1),
                _ => {
                    cursor += 1;
                    continue;
                }
            };
            preferred_ending.get_or_insert(ending);
            lines.push(SourceLine {
                text: contents[line_start..cursor].to_string(),
                ending: Some(ending),
            });
            cursor += ending_len;
            line_start = cursor;
        }

        if line_start < contents.len() {
            lines.push(SourceLine {
                text: contents[line_start..].to_string(),
                ending: None,
            });
        }

        Self {
            lines,
            preferred_ending: preferred_ending.unwrap_or(LineEnding::Lf),
        }
    }

    pub(crate) fn line_texts(&self) -> Vec<String> {
        self.lines.iter().map(|line| line.text.clone()).collect()
    }

    /// Rebuild the file from source-ordered, non-overlapping replacements. Unchanged
    /// lines keep their original terminators; inserted lines use the preferred terminator.
    pub(crate) fn apply_replacements(&mut self, replacements: &[Replacement]) {
        let mut source_lines = std::mem::take(&mut self.lines).into_iter();
        let mut new_lines = Vec::new();
        let mut source_index = 0usize;

        for (start_index, old_len, new_segment) in replacements {
            for line in source_lines
                .by_ref()
                .take(start_index.saturating_sub(source_index))
            {
                new_lines.push(line);
            }
            for _ in source_lines.by_ref().take(*old_len) {}
            new_lines.extend(new_segment.iter().map(|text| SourceLine {
                text: text.clone(),
                ending: Some(self.preferred_ending),
            }));
            source_index = start_index + old_len;
        }
        new_lines.extend(source_lines);
        self.lines = new_lines;

        // Updates have historically added a trailing newline; this also gives an
        // unterminated last line an ending when an insertion moved it inward.
        for line in &mut self.lines {
            line.ending.get_or_insert(self.preferred_ending);
        }
    }

    pub(crate) fn into_contents(self) -> String {
        let mut contents = String::new();
        for line in self.lines {
            contents.push_str(&line.text);
            if let Some(ending) = line.ending {
                contents.push_str(ending.as_str());
            }
        }
        contents
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crlf_terminators_are_preserved() {
        let mut file = SourceFile::parse("a\r\nb\r\nc");
        let lines = file.line_texts();
        assert_eq!(lines, vec!["a", "b", "c"]);
        file.apply_replacements(&[(1, 1, vec!["B".to_string()])]);
        assert_eq!(file.into_contents(), "a\r\nB\r\nc\r\n");
    }

    #[test]
    fn inserted_lines_use_the_first_seen_ending() {
        let file = SourceFile::parse("a\r\nb\r\n");
        let mut file = file;
        file.apply_replacements(&[(0, 0, vec!["new".to_string()])]);
        assert_eq!(file.into_contents(), "new\r\na\r\nb\r\n");
    }

    #[test]
    fn lf_is_the_fallback_ending() {
        let mut file = SourceFile::parse("");
        file.apply_replacements(&[(0, 0, vec!["new".to_string()])]);
        assert_eq!(file.into_contents(), "new\n");
    }

    #[test]
    fn bare_cr_is_recognized_as_an_ending() {
        let file = SourceFile::parse("a\rb\r");
        assert_eq!(file.line_texts(), vec!["a", "b"]);
        assert_eq!(file.into_contents(), "a\rb\r");
    }

    #[test]
    fn mixed_endings_survive_a_replacement() {
        let mut file = SourceFile::parse("keep\r\nold\nend");
        file.apply_replacements(&[(1, 1, vec!["new".to_string()])]);
        assert_eq!(file.into_contents(), "keep\r\nnew\r\nend\r\n");
    }
}
