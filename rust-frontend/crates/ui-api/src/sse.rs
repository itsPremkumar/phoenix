//! Incremental decoder for server-sent events.

use std::error::Error;
use std::fmt;

/// Largest data payload the decoder keeps for a single frame.
///
/// Mirrors the ceiling the browser frontend applied, so a hostile or broken
/// stream cannot grow the buffer without a bound.
const MAX_FRAME_BYTES: usize = 1_048_576;

/// Error produced while decoding a server-sent event stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SseError {
    /// A frame could not be decoded or exceeded the decoder's size bound.
    MalformedFrame {
        /// The offending line, kept for diagnostics.
        line: String,
    },
    /// A chunk was not valid UTF-8.
    Utf8 {
        /// Human-readable decoding failure.
        message: String,
    },
}

impl fmt::Display for SseError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MalformedFrame { line } => write!(formatter, "malformed SSE frame: {line}"),
            Self::Utf8 { message } => write!(formatter, "invalid UTF-8 in SSE stream: {message}"),
        }
    }
}

impl Error for SseError {}

/// One dispatched server-sent event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SseFrame {
    /// Event name from the `event:` field; `None` means the default `message`.
    pub event: Option<String>,
    /// `data:` fields joined with newlines.
    pub data: String,
    /// Event id from the `id:` field, when the server sent one.
    pub id: Option<String>,
}

/// Incremental decoder for a server-sent event stream.
///
/// Chunks may split lines anywhere, including between `\r` and `\n`; the
/// decoder keeps the unfinished tail until the rest arrives and never drops
/// bytes between calls.
#[derive(Debug, Default)]
pub struct SseDecoder {
    /// Text received but not yet terminated by a line break.
    buffer: String,
    /// Event name accumulated for the frame being built.
    event: Option<String>,
    /// Event id accumulated for the frame being built.
    id: Option<String>,
    /// Data lines accumulated for the frame being built.
    data: Vec<String>,
    /// Total data bytes accumulated for the frame being built.
    data_bytes: usize,
}

impl SseDecoder {
    /// Creates an empty decoder.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Feeds `chunk` and returns every frame completed by it.
    ///
    /// # Errors
    ///
    /// Returns [`SseError::MalformedFrame`] when one frame's data exceeds the
    /// decoder's size bound.
    pub fn push(&mut self, chunk: &str) -> Result<Vec<SseFrame>, SseError> {
        self.buffer.push_str(chunk);
        let mut frames = Vec::new();
        while let Some(end) = self.buffer.find(['\r', '\n']) {
            let terminator = self.buffer.as_bytes()[end];
            let skip = if terminator == b'\r' {
                match self.buffer.as_bytes().get(end + 1) {
                    Some(b'\n') => 2,
                    Some(_) => 1,
                    // A trailing `\r` may be the first half of `\r\n`.
                    None => break,
                }
            } else {
                1
            };
            let line = self.buffer[..end].to_owned();
            self.buffer.drain(..end + skip);
            if let Some(frame) = self.line(&line)? {
                frames.push(frame);
            }
        }
        Ok(frames)
    }

    /// Handles one complete line, returning a frame when it dispatches one.
    fn line(&mut self, line: &str) -> Result<Option<SseFrame>, SseError> {
        if line.is_empty() {
            let frame = self.dispatch();
            self.event = None;
            self.id = None;
            self.data.clear();
            self.data_bytes = 0;
            return Ok(frame);
        }
        if line.starts_with(':') {
            return Ok(None);
        }
        let (field, value) = match line.split_once(':') {
            Some((field, value)) => (field, value.strip_prefix(' ').unwrap_or(value)),
            None => (line, ""),
        };
        match field {
            "event" => self.event = Some(value.to_owned()),
            "data" => {
                self.data_bytes += value.len();
                if self.data_bytes > MAX_FRAME_BYTES {
                    return Err(SseError::MalformedFrame {
                        line: line.to_owned(),
                    });
                }
                self.data.push(value.to_owned());
            }
            "id" if !value.contains('\0') => self.id = Some(value.to_owned()),
            // `retry` and unknown fields carry nothing the chat stream uses.
            _ => {}
        }
        Ok(None)
    }

    /// Builds the pending frame, if any data was accumulated.
    fn dispatch(&mut self) -> Option<SseFrame> {
        if self.data.is_empty() {
            return None;
        }
        Some(SseFrame {
            event: self.event.clone(),
            data: self.data.join("\n"),
            id: self.id.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_FRAME_BYTES, SseDecoder, SseError, SseFrame};

    #[test]
    fn joins_multiple_data_lines() -> Result<(), SseError> {
        let mut decoder = SseDecoder::new();
        let frames = decoder.push("event: messages\ndata: first\ndata: second\n\n")?;
        assert_eq!(
            frames,
            vec![SseFrame {
                event: Some("messages".to_owned()),
                data: "first\nsecond".to_owned(),
                id: None,
            }]
        );
        Ok(())
    }

    #[test]
    fn keeps_incomplete_lines_across_chunks() -> Result<(), SseError> {
        let mut decoder = SseDecoder::new();
        assert_eq!(decoder.push("data: par")?, Vec::new());
        assert_eq!(decoder.push("tial\n")?, Vec::new());
        let frames = decoder.push("\n")?;
        assert_eq!(
            frames,
            vec![SseFrame {
                event: None,
                data: "partial".to_owned(),
                id: None,
            }]
        );
        Ok(())
    }

    #[test]
    fn handles_crlf_split_between_chunks() -> Result<(), SseError> {
        let mut decoder = SseDecoder::new();
        assert_eq!(decoder.push("data: value\r")?, Vec::new());
        let frames = decoder.push("\n\r\n")?;
        assert_eq!(frames.len(), 1);
        assert_eq!(
            frames.first().map(|frame| frame.data.as_str()),
            Some("value")
        );
        Ok(())
    }

    #[test]
    fn ignores_comments_and_records_id() -> Result<(), SseError> {
        let mut decoder = SseDecoder::new();
        let frames = decoder.push(": heartbeat\nid: 7-1\ndata: x\n\n")?;
        assert_eq!(
            frames,
            vec![SseFrame {
                event: None,
                data: "x".to_owned(),
                id: Some("7-1".to_owned()),
            }]
        );
        Ok(())
    }

    #[test]
    fn oversized_frame_is_malformed() {
        let mut decoder = SseDecoder::new();
        let chunk = format!("data: {}\n", "x".repeat(MAX_FRAME_BYTES + 1));
        assert!(matches!(
            decoder.push(&chunk),
            Err(SseError::MalformedFrame { .. })
        ));
    }
}
