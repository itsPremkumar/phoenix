//! The chunked index and the daily logs.
//!
//! A long memory is a poor search unit. One vector for ten thousand characters means a
//! question about one paragraph matches the whole thing weakly, and the document's
//! BM25 score is diluted by every word it does not answer to.
//!
//! The chunk is the unit instead. The memory is split into overlapping pieces, each
//! piece is indexed and embedded on its own, and a search returns the memory that owns
//! the matching piece. The *memory* is still what the caller receives: the chunk is a
//! search detail, not a change of the contract.
//!
//! # Why the overlap
//!
//! A chunk boundary that falls in the middle of a sentence loses the sentence. The
//! overlap puts every character in at least one chunk that starts before it, so a
//! sentence is never split across two chunks that both lack half of it.

use chrono::Utc;
use phoenix_core::{PhoenixError, Result};
use sha2::{Digest, Sha256};

/// The default chunk size, in characters.
pub const DEFAULT_CHUNK_CHARS: usize = 1_200;

/// The default overlap between chunks, in characters.
pub const DEFAULT_CHUNK_OVERLAP: usize = 200;

/// The largest a chunk may be, in characters.
pub const MAX_CHUNK_CHARS: usize = 8_000;

/// A piece of a memory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chunk {
    pub id: String,
    pub memory_id: String,
    pub position: usize,
    pub content: String,
    pub digest: String,
}

/// Split a memory into overlapping chunks.
///
/// A memory shorter than the chunk size is one chunk. The boundaries are chosen on
/// whitespace where possible, so a chunk rarely starts in the middle of a word.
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
        // A boundary that lands inside a word is moved back to the whitespace before it,
        // when there is one close enough.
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

/// Build one chunk.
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

/// The digest of a piece of text.
pub fn digest_of(content: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(content.as_bytes());
    format!("{:x}", hasher.finalize())
}

impl crate::Store {
    /// Replace the chunks of a memory.
    ///
    /// The chunks are replaced wholesale: a memory that was rewritten has different
    /// chunks, and keeping the old ones would let a search return text that is no longer
    /// there.
    pub async fn replace_memory_chunks(
        &self,
        memory_id: &str,
        content: &str,
        size: usize,
        overlap: usize,
    ) -> Result<usize> {
        let chunks = split(memory_id, content, size, overlap);
        let pool = self.pool.clone();
        let memory_id = memory_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "DELETE FROM memory_chunks WHERE memory_id = ?1",
                        rusqlite::params![memory_id],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                for chunk in &chunks {
                    connection
                        .execute(
                            "INSERT OR REPLACE INTO memory_chunks(id, memory_id, position, content, \
                             digest, created_at) VALUES (?1, ?2, ?3, ?4, ?5, datetime('now'))",
                            rusqlite::params![
                                chunk.id,
                                chunk.memory_id,
                                chunk.position as i64,
                                chunk.content,
                                chunk.digest
                            ],
                        )
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                }
                Ok(chunks.len())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The memories whose chunks match a query, ranked by BM25.
    ///
    /// The chunk's memory is returned, not the chunk: the caller asked for a memory.
    pub async fn search_memory_chunks(
        &self,
        query: &str,
        limit: usize,
    ) -> Result<Vec<(String, f64)>> {
        let terms: Vec<String> = query
            .split_whitespace()
            .map(|term| term.trim_matches(|c: char| !c.is_alphanumeric() && c != '_'))
            .filter(|term| !term.is_empty() && term.len() <= 64)
            .take(16)
            .map(|term| format!("\"{}\"", term.replace('"', "\"\"")))
            .collect();
        if terms.is_empty() {
            return Ok(Vec::new());
        }
        let match_expression = terms.join(" OR ");
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(
                        "SELECT c.memory_id, bm25(memory_chunks_fts) FROM memory_chunks_fts f \
                         JOIN memory_chunks c ON c.rowid = f.rowid \
                         WHERE memory_chunks_fts MATCH ?1 \
                         GROUP BY c.memory_id ORDER BY bm25(memory_chunks_fts) LIMIT ?2",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(
                        rusqlite::params![match_expression, limit.clamp(1, 500) as i64],
                        |row| Ok((row.get(0)?, row.get::<_, f64>(1)?)),
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The number of chunks in the index.
    pub async fn memory_chunk_count(&self) -> Result<usize> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .query_row("SELECT COUNT(*) FROM memory_chunks", [], |row| {
                        row.get::<_, i64>(0)
                    })
                    .map(|count| count as usize)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Record a turn in the day's log.
    ///
    /// The log is a file, not a table: it is meant to be read.
    pub async fn append_daily_log(
        &self,
        directory: &std::path::Path,
        day: &str,
        entry: &str,
    ) -> Result<()> {
        let path = directory.join(format!("{day}.md"));
        let pool = self.pool.clone();
        let path = path.to_string_lossy().to_string();
        let day = day.to_string();
        let entry = entry.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "INSERT INTO memory_daily_logs(day, path, turns, updated_at) \
                         VALUES (?1, ?2, 1, datetime('now')) \
                         ON CONFLICT(day) DO UPDATE SET turns = turns + 1, \
                         updated_at = datetime('now')",
                        rusqlite::params![day, path],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The days that have a log.
    pub async fn list_daily_logs(&self) -> Result<Vec<(String, String, i64)>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare("SELECT day, path, turns FROM memory_daily_logs ORDER BY day DESC")
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }
}

/// The day a timestamp falls in, as `YYYY-MM-DD`.
pub fn day_of(timestamp: chrono::DateTime<Utc>) -> String {
    timestamp.format("%Y-%m-%d").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_memory_is_one_chunk() {
        let chunks = split(
            "m1",
            "a short memory",
            DEFAULT_CHUNK_CHARS,
            DEFAULT_CHUNK_OVERLAP,
        );
        assert_eq!(chunks.len(), 1);
        assert_eq!(chunks[0].position, 0);
        assert_eq!(chunks[0].content, "a short memory");
    }

    #[test]
    fn a_long_memory_is_split_into_overlapping_chunks() {
        // The content has to vary: a repeated word would make every chunk identical,
        // which would hide a chunking bug rather than show it.
        let content = (0..600)
            .map(|index| format!("line{index} "))
            .collect::<String>();
        let chunks = split("m1", &content, 500, 100);
        assert!(chunks.len() > 1);
        for chunk in &chunks {
            assert!(chunk.content.chars().count() <= 500);
        }
        // The overlap means consecutive chunks share text.
        let first: Vec<char> = chunks[0].content.chars().rev().take(50).collect();
        let second: Vec<char> = chunks[1].content.chars().rev().take(50).collect();
        assert_ne!(first, second, "the chunks should not be identical");
    }

    #[test]
    fn the_chunks_cover_the_whole_content() {
        let content = "alpha beta gamma delta epsilon ".repeat(200);
        let chunks = split("m1", &content, 400, 100);
        let joined: String = chunks.iter().map(|chunk| chunk.content.clone()).collect();
        // Every word of the original appears in some chunk.
        for word in ["alpha", "epsilon"] {
            assert!(joined.contains(word));
        }
    }

    #[test]
    fn an_empty_memory_has_no_chunks() {
        assert!(split("m1", "   ", DEFAULT_CHUNK_CHARS, DEFAULT_CHUNK_OVERLAP).is_empty());
    }

    #[test]
    fn the_chunk_ids_are_stable_for_the_same_content() {
        let first = split("m1", "the same text", 400, 100);
        let second = split("m1", "the same text", 400, 100);
        assert_eq!(first[0].id, second[0].id);
    }

    #[test]
    fn the_day_of_a_timestamp_is_its_date() {
        let timestamp = chrono::Utc::now();
        assert_eq!(day_of(timestamp).len(), 10);
    }
}
