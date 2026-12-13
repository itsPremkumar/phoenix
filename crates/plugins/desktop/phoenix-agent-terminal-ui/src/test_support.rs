//! Shared helpers for the crate's unit tests.

use crate::Line;

/// Flattens rendered lines into plain-text rows with trailing blanks trimmed.
pub(crate) fn plain_rows(rows: &[Line]) -> Vec<String> {
    rows.iter()
        .map(|row| {
            row.iter()
                .map(|span| span.content.as_str())
                .collect::<String>()
                .trim_end()
                .to_string()
        })
        .collect()
}

/// Flattens rendered lines into a newline-joined plain-text frame.
pub(crate) fn frame_text(frame: &[Line]) -> String {
    frame
        .iter()
        .map(|line| {
            line.iter()
                .map(|span| span.content.as_str())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}
