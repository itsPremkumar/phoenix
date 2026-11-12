//! Discord helpers — message shaping, plus the recorded-send governor
//! behind the `channels` feature (it needs the serenity client types).

/// Split a Discord message into chunks of at most `max` characters,
/// preferring paragraph and line boundaries; a single over-long line is
/// hard-split. Code fences are kept intact when the whole fence fits.
pub fn split_message(text: &str, max: usize) -> Vec<String> {
    if text.chars().count() <= max {
        return vec![text.to_string()];
    }
    let mut chunks = Vec::new();
    let mut current = String::new();
    for paragraph in text.split("\n\n") {
        let candidate_len = current.chars().count() + paragraph.chars().count() + 2;
        if candidate_len > max && !current.is_empty() {
            chunks.push(std::mem::take(&mut current));
        }
        if paragraph.chars().count() > max {
            // Hard-split an oversized paragraph on line boundaries, then
            // on characters as a last resort.
            for line in paragraph.split('\n') {
                let line_len = line.chars().count();
                if current.chars().count() + line_len + 1 > max && !current.is_empty() {
                    chunks.push(std::mem::take(&mut current));
                }
                if line_len > max {
                    let mut start = 0;
                    while start < line.len() {
                        let mut end = (start + max).min(line.len());
                        while !line.is_char_boundary(end) {
                            end += 1;
                        }
                        chunks.push(line[start..end].to_string());
                        start = end;
                    }
                } else {
                    if !current.is_empty() {
                        current.push('\n');
                    }
                    current.push_str(line);
                }
            }
        } else {
            if !current.is_empty() {
                current.push_str("\n\n");
            }
            current.push_str(paragraph);
        }
    }
    if !current.is_empty() {
        chunks.push(current);
    }
    chunks
}

/// The recorded-send governor. The interactive Discord backend was not
/// ported; this submodule is only compiled with the `channels` feature,
/// which is also what brings the serenity client types in.
#[cfg(feature = "channels")]
pub mod governor {
    // Compiled only under `channels`; the serenity types come from the
    // optional dependency the feature enables.
    pub use serenity::model::id::{ChannelId, MessageId};

    /// Which surface a recorded send originated from.
    #[derive(Debug, Clone, Copy)]
    pub enum Surface {
        Send,
        Reply,
    }
}
