//! Recovered backend-neutral contracts; no database implementation.

use chrono::Utc;
use sha2::{Digest, Sha256};

pub const DEFAULT_CHUNK_CHARS: usize = 1_200;

pub const DEFAULT_CHUNK_OVERLAP: usize = 200;

pub const MAX_CHUNK_CHARS: usize = 8_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chunk {
    pub id: String,
    pub memory_id: String,
    pub position: usize,
    pub content: String,
    pub digest: String,
}

pub fn split(memory_id: &str, content: &str, size: usize, overlap: usize) -> Vec<Chunk> {
    let size = size.clamp(200, MAX_CHUNK_CHARS);
    let overlap = overlap.min(size.saturating_sub(1));
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    if trimmed.chars().count() <= size {
        return vec![chunk(memory_id, 0, trimmed)];
    }
    let characters: Vec<char> = trimmed.chars().collect();
    let step = size.saturating_sub(overlap).max(1);
    let mut chunks = Vec::new();
    let mut start = 0usize;
    let mut position = 0usize;
    while start < characters.len() {
        let end = (start + size).min(characters.len());
        let mut piece: String = characters[start..end].iter().collect();
        if end < characters.len() {
            if let Some(offset) = piece.rfind(' ') {
                if offset > size / 2 {
                    piece.truncate(offset);
                }
            }
        }
        let piece = piece.trim().to_string();
        if !piece.is_empty() {
            chunks.push(chunk(memory_id, position, &piece));
            position += 1;
        }
        if end >= characters.len() {
            break;
        }
        start += step;
    }
    chunks
}

fn chunk(memory_id: &str, position: usize, content: &str) -> Chunk {
    let digest = digest_of(content);
    Chunk {
        id: format!("{memory_id}:{position}:{digest}"),
        memory_id: memory_id.to_string(),
        position,
        content: content.to_string(),
        digest,
    }
}

pub fn digest_of(content: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(content.as_bytes());
    format!("{:x}", hasher.finalize())
}

pub fn day_of(timestamp: chrono::DateTime<Utc>) -> String {
    timestamp.format("%Y-%m-%d").to_string()
}
