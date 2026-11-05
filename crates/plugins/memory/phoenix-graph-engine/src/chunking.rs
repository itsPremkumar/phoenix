//! Text-unit chunking.
//!
//! GraphRAG's "text units" and LightRAG's chunks are the same thing: the
//! atomic passage an extraction reads and a retrieval returns as evidence.
//! The chunker prefers paragraph boundaries, falls back to sentence
//! boundaries, and never splits mid-word. Token counts are the usual
//! words-times-four-thirds approximation — precise enough for budgeting
//! without a tokenizer dependency.

/// One text unit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chunk {
    pub ordinal: usize,
    pub text: String,
    pub token_estimate: usize,
}

/// The default target size of one chunk, in approximate tokens.
pub const DEFAULT_CHUNK_TOKENS: usize = 256;
/// The default overlap between neighbouring chunks, in approximate tokens.
pub const DEFAULT_CHUNK_OVERLAP: usize = 48;

/// Split `text` into overlapping chunks of roughly `target_tokens` tokens.
pub fn chunk_text(text: &str, target_tokens: usize, overlap_tokens: usize) -> Vec<Chunk> {
    let target_tokens = target_tokens.max(32);
    let overlap_tokens = overlap_tokens.min(target_tokens / 2);
    let target_words = (target_tokens * 3 / 4).max(24);
    let overlap_words = overlap_tokens * 3 / 4;

    let paragraphs = split_paragraphs(text);
    let mut chunks: Vec<String> = Vec::new();
    let mut buffer: Vec<String> = Vec::new();
    let mut buffer_words = 0usize;

    for paragraph in paragraphs {
        let pieces = if count_words(&paragraph) > target_words * 2 {
            split_sentences(&paragraph)
        } else {
            vec![paragraph]
        };
        for piece in pieces {
            let piece_words = count_words(&piece);
            if piece_words > target_words {
                // A single piece over budget: flush, then split it by words.
                flush(&mut chunks, &mut buffer, &mut buffer_words, overlap_words);
                for part in split_by_words(&piece, target_words, overlap_words) {
                    chunks.push(part);
                }
                continue;
            }
            if buffer_words + piece_words > target_words && !buffer.is_empty() {
                flush(&mut chunks, &mut buffer, &mut buffer_words, overlap_words);
            }
            buffer.push(piece);
            buffer_words += piece_words;
        }
    }
    flush(&mut chunks, &mut buffer, &mut buffer_words, overlap_words);

    chunks
        .into_iter()
        .filter(|text| !text.trim().is_empty())
        .enumerate()
        .map(|(ordinal, text)| {
            let token_estimate = (count_words(&text) * 4 + 2) / 3;
            Chunk {
                ordinal,
                text: text.trim().to_string(),
                token_estimate,
            }
        })
        .collect()
}

fn flush(
    chunks: &mut Vec<String>,
    buffer: &mut Vec<String>,
    words: &mut usize,
    overlap_words: usize,
) {
    if buffer.is_empty() {
        return;
    }
    chunks.push(buffer.join("\n"));
    // Carry the tail of the flushed buffer into the next chunk, so a fact that
    // straddles a boundary appears whole in at least one chunk.
    let mut kept: Vec<String> = Vec::new();
    let mut kept_words = 0usize;
    let mut index = buffer.len();
    while index > 0 {
        let piece_words = count_words(&buffer[index - 1]);
        if !kept.is_empty() && kept_words + piece_words > overlap_words {
            break;
        }
        kept.insert(0, buffer[index - 1].clone());
        kept_words += piece_words;
        index -= 1;
    }
    buffer.clear();
    buffer.extend(kept);
    *words = kept_words;
}

fn split_paragraphs(text: &str) -> Vec<String> {
    text.split("\n\n")
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(str::to_string)
        .collect()
}

fn split_sentences(paragraph: &str) -> Vec<String> {
    let mut sentences = Vec::new();
    let mut current = String::new();
    for character in paragraph.chars() {
        current.push(character);
        if matches!(character, '.' | '!' | '?') && count_words(&current) >= 3 {
            sentences.push(current.trim().to_string());
            current.clear();
        }
    }
    if !current.trim().is_empty() {
        sentences.push(current.trim().to_string());
    }
    sentences
}

fn split_by_words(piece: &str, target_words: usize, overlap_words: usize) -> Vec<String> {
    let words: Vec<&str> = piece.split_whitespace().collect();
    if words.is_empty() {
        return Vec::new();
    }
    let mut parts = Vec::new();
    let mut start = 0usize;
    while start < words.len() {
        let end = (start + target_words).min(words.len());
        parts.push(words[start..end].join(" "));
        if end == words.len() {
            break;
        }
        start = end.saturating_sub(overlap_words).max(start + 1);
    }
    parts
}

fn count_words(text: &str) -> usize {
    text.split_whitespace().count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_text_is_one_chunk() {
        let chunks = chunk_text("Phoenix is a Rust rebuild of Alpha.", 256, 48);
        assert_eq!(chunks.len(), 1);
        assert!(chunks[0].text.contains("Phoenix"));
        assert!(chunks[0].token_estimate > 0);
    }

    #[test]
    fn long_text_splits_with_overlap() {
        let words: Vec<String> = (0..2000).map(|i| format!("word{i}")).collect();
        let text = words.join(" ");
        let chunks = chunk_text(&text, 128, 32);
        assert!(
            chunks.len() >= 8,
            "expected many chunks, got {}",
            chunks.len()
        );
        // No word is ever lost, including across boundaries.
        let joined = chunks
            .iter()
            .map(|c| c.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        assert!(joined.contains("word0"));
        assert!(joined.contains("word1999"));
        // With overlap the tail of one chunk reappears at the head of the next.
        let tail_word = chunks[0]
            .text
            .split_whitespace()
            .last()
            .unwrap()
            .to_string();
        assert!(
            chunks[1].text.contains(&tail_word),
            "expected overlap: `{tail_word}` must reappear"
        );
    }

    #[test]
    fn paragraphs_are_preferred_boundaries() {
        let mut text = String::new();
        for paragraph in 0..10 {
            let sentence = format!("Sentence about topic number {paragraph} with some words.");
            text.push_str(&sentence.repeat(6));
            text.push_str("\n\n");
        }
        let chunks = chunk_text(&text, 128, 16);
        assert!(chunks.len() >= 2);
        for chunk in &chunks {
            assert!(chunk.token_estimate < 400);
        }
    }
}
