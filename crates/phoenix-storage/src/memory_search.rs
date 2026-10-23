//! The hybrid retrieval index: the FTS5 lane and the persisted-vector lane.
//!
//! Phoenix used to search its memory with a multi-term keyword scan and an optional
//! cosine rerank of the top few candidates. That misses a document that shares no
//! keyword with the query, and it re-embeds every candidate on every query.
//!
//! Two lanes fix that, and they are fused by rank rather than by score:
//!
//! * **The FTS5 lane** ranks by BM25 over the memory content. The index is maintained
//!   by triggers, so it is never stale.
//! * **The vector lane** holds the persisted embeddings. A vector is computed once, at
//!   write time, and reused for every later query.
//!
//! The fusion is Reciprocal Rank Fusion. BM25 scores and cosine similarities are on
//! different scales and cannot be averaged without calibration, but their *ranks* can.

use chrono::Utc;
use phoenix_core::{PhoenixError, Result};
use rusqlite::params;

use crate::store::MemoryRow;

/// The default number of candidates each lane contributes.
pub const DEFAULT_CANDIDATES: usize = 40;

/// The Reciprocal Rank Fusion constant.
///
/// The larger it is, the more a single lane's top result is favoured; the smaller it
/// is, the more the two lanes have to agree.
pub const DEFAULT_RRF_K: f64 = 60.0;

/// The score a lane's item at rank `rank` contributes.
///
/// Rank 1 is the best, so the contribution is `1 / (k + rank)`.
pub fn rrf_score(rank: usize, k: f64) -> f64 {
    1.0 / (k + rank as f64)
}

/// Fuse two ranked lanes into one ranking.
///
/// The item id is the identity: the same memory may appear in both lanes, and its fused
/// score is the sum of the two contributions. An item in only one lane still appears,
/// with that lane's contribution alone.
pub fn fuse(lanes: &[Vec<String>], k: f64) -> Vec<(String, f64)> {
    let mut scores: std::collections::HashMap<String, f64> = std::collections::HashMap::new();
    for lane in lanes {
        for (index, id) in lane.iter().enumerate() {
            *scores.entry(id.clone()).or_insert(0.0) += rrf_score(index + 1, k);
        }
    }
    let mut fused: Vec<(String, f64)> = scores.into_iter().collect();
    // The tie-break is the id, so the ranking is deterministic: two items with the same
    // score always come back in the same order.
    fused.sort_by(|left, right| {
        right
            .1
            .partial_cmp(&left.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(left.0.cmp(&right.0))
    });
    fused
}

impl crate::Store {
    /// Search the FTS5 index.
    ///
    /// The query is passed through as a phrase query, with the terms OR-ed. The `bm25`
    /// function gives a *lower* number for a better match, so the ordering is inverted.
    pub async fn search_memory_fts_ranked(
        &self,
        query: &str,
        scope: Option<&str>,
        limit: usize,
    ) -> Result<Vec<MemoryRow>> {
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
        let scope = scope.map(|value| value.to_string());

        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let sql = "SELECT m.id, m.kind, m.scope, m.workspace, m.agent_id, m.content, \
                           m.summary, m.source_kind, m.source_ref, m.confidence, m.salience, \
                           m.tags, m.created_at, m.updated_at, m.expires_at, m.content_hash, \
                           m.superseded_by, m.metadata \
                           FROM memory_fts f JOIN memory_items m ON m.rowid = f.rowid \
                           WHERE memory_fts MATCH ?1 AND (?2 IS NULL OR m.scope = ?2) \
                           AND (m.expires_at IS NULL OR julianday(m.expires_at) > julianday(?3)) \
                           AND m.superseded_by IS NULL \
                           ORDER BY bm25(memory_fts) LIMIT ?4";
                let mut statement = connection
                    .prepare(sql)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let now = Utc::now().to_rfc3339();
                let rows = statement
                    .query_map(
                        params![
                            match_expression,
                            scope,
                            now,
                            limit.clamp(1, 500) as i64
                        ],
                        |row| {
                            Ok(MemoryRow {
                                id: row.get(0)?,
                                kind: row.get(1)?,
                                scope: row.get(2)?,
                                workspace: row.get(3)?,
                                agent_id: row.get(4)?,
                                content: row.get(5)?,
                                summary: row.get(6)?,
                                source_kind: row.get(7)?,
                                source_ref: row.get(8)?,
                                confidence: row.get(9)?,
                                salience: row.get(10)?,
                                tags: row.get(11)?,
                                created_at: row.get(12)?,
                                updated_at: row.get(13)?,
                                expires_at: row.get(14)?,
                                content_hash: row.get(15)?,
                                superseded_by: row.get(16)?,
                                metadata: row.get(17)?,
                                memory_key: None,
                                provenance: None,
                                state: Some("active".into()),
                                importance: 0.5,
                                uncertainty: 0.0,
                                valid_from: None,
                                valid_to: None,
                                observed_at: None,
                                accessed_at: None,
                                access_count: 0,
                                embedding: None,
                                embedding_dim: None,
                                embedding_model: None,
                                affect_valence: 0.0,
                                affect_arousal: 0.0,
                                success_count: 0,
                                failure_count: 0,
                                last_reinforced_at: None,
                            })
                        },
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Store the embedding of a memory.
    pub async fn upsert_memory_vector(
        &self,
        memory_id: &str,
        dim: usize,
        vector: &[f32],
        model: Option<&str>,
    ) -> Result<()> {
        let mut bytes = Vec::with_capacity(vector.len() * 4);
        for value in vector {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        let id = memory_id.to_string();
        let dim = dim as i64;
        let model = model.map(|value| value.to_string());
        let pool = self.pool.clone();

        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "INSERT INTO memory_vectors(memory_id, dim, vector, model, updated_at) \
                         VALUES (?1, ?2, ?3, ?4, datetime('now')) \
                         ON CONFLICT(memory_id) DO UPDATE SET dim = ?2, vector = ?3, \
                         model = ?4, updated_at = datetime('now')",
                        params![id, dim, bytes, model],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The stored embeddings of a scope, with their memory rows.
    pub async fn memory_vectors(
        &self,
        scope: Option<&str>,
        limit: usize,
    ) -> Result<Vec<(MemoryRow, Vec<f32>, Option<String>)>> {
        let pool = self.pool.clone();
        let scope = scope.map(|value| value.to_string());

        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let sql = "SELECT m.id, m.kind, m.scope, m.workspace, m.agent_id, m.content, \
                           m.summary, m.source_kind, m.source_ref, m.confidence, m.salience, \
                           m.tags, m.created_at, m.updated_at, m.expires_at, m.content_hash, \
                           m.superseded_by, m.metadata, v.vector, v.dim, v.model \
                           FROM memory_vectors v JOIN memory_items m ON m.id = v.memory_id \
                           WHERE (?1 IS NULL OR m.scope = ?1) \
                           AND (m.expires_at IS NULL OR julianday(m.expires_at) > julianday(?2)) \
                           AND m.superseded_by IS NULL LIMIT ?3";
                let mut statement = connection
                    .prepare(sql)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let now = Utc::now().to_rfc3339();
                let rows = statement
                    .query_map(params![scope, now, limit.clamp(1, 5000) as i64], |row| {
                        let bytes: Vec<u8> = row.get(18)?;
                        let dim: usize = row.get(19)?;
                        let model: Option<String> = row.get(20)?;
                        let mut vector = Vec::with_capacity(dim);
                        for chunk in bytes.chunks_exact(4).take(dim) {
                            let mut buffer = [0u8; 4];
                            buffer.copy_from_slice(chunk);
                            vector.push(f32::from_le_bytes(buffer));
                        }
                        Ok((
                            MemoryRow {
                                id: row.get(0)?,
                                kind: row.get(1)?,
                                scope: row.get(2)?,
                                workspace: row.get(3)?,
                                agent_id: row.get(4)?,
                                content: row.get(5)?,
                                summary: row.get(6)?,
                                source_kind: row.get(7)?,
                                source_ref: row.get(8)?,
                                confidence: row.get(9)?,
                                salience: row.get(10)?,
                                tags: row.get(11)?,
                                created_at: row.get(12)?,
                                updated_at: row.get(13)?,
                                expires_at: row.get(14)?,
                                content_hash: row.get(15)?,
                                superseded_by: row.get(16)?,
                                metadata: row.get(17)?,
                                memory_key: None,
                                provenance: None,
                                state: Some("active".into()),
                                importance: 0.5,
                                uncertainty: 0.0,
                                valid_from: None,
                                valid_to: None,
                                observed_at: None,
                                accessed_at: None,
                                access_count: 0,
                                embedding: None,
                                embedding_dim: None,
                                embedding_model: None,
                                affect_valence: 0.0,
                                affect_arousal: 0.0,
                                success_count: 0,
                                failure_count: 0,
                                last_reinforced_at: None,
                            },
                            vector,
                            model,
                        ))
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Forget the embedding of a memory.
    pub async fn delete_memory_vector(&self, memory_id: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let id = memory_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let removed = connection
                    .execute(
                        "DELETE FROM memory_vectors WHERE memory_id = ?1",
                        params![id],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(removed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Rebuild the FTS5 index from the memory rows.
    ///
    /// The triggers keep the index current, so this is only needed after a restore or a
    /// repair.
    pub async fn rebuild_memory_search(&self) -> Result<usize> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute("INSERT INTO memory_fts(memory_fts) VALUES ('rebuild')", [])
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let count = connection
                    .query_row("SELECT COUNT(*) FROM memory_items", [], |row| {
                        row.get::<_, i64>(0)
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(count as usize)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    /// A memory row for the tests.
    fn row(id: &str, content: &str) -> MemoryRow {
        MemoryRow {
            id: id.into(),
            kind: "semantic".into(),
            scope: "workspace".into(),
            workspace: Some("main".into()),
            agent_id: None,
            content: content.into(),
            summary: None,
            source_kind: None,
            source_ref: None,
            confidence: 0.8,
            salience: 0.5,
            tags: "infra".to_string(),
            created_at: Utc::now().to_rfc3339(),
            updated_at: Utc::now().to_rfc3339(),
            expires_at: None,
            content_hash: None,
            superseded_by: None,
            metadata: None,
        }
    }

    #[tokio::test]
    async fn the_fts_lane_finds_a_memory_by_its_words() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("memory.db")).unwrap();
        store
            .insert_memory(&row("m1", "The staging host is acme-staging.internal"))
            .await
            .unwrap();

        let hits = store
            .search_memory_fts_ranked("staging host", None, 10)
            .await
            .unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, "m1");
    }

    #[tokio::test]
    async fn a_vector_round_trips() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("vectors.db")).unwrap();
        store.insert_memory(&row("m1", "a memory")).await.unwrap();
        store
            .upsert_memory_vector("m1", 3, &[0.5, -0.25, 1.0], Some("test-model"))
            .await
            .unwrap();
        let stored = store.memory_vectors(None, 10).await.unwrap();
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].1, vec![0.5, -0.25, 1.0]);
        assert_eq!(stored[0].2.as_deref(), Some("test-model"));
        assert!(store.delete_memory_vector("m1").await.unwrap());
    }

    #[test]
    fn the_fusion_rewards_an_item_that_both_lanes_found() {
        let lanes = vec![
            vec!["a".to_string(), "b".to_string()],
            vec!["b".to_string(), "c".to_string()],
        ];
        let fused = fuse(&lanes, DEFAULT_RRF_K);
        assert_eq!(fused[0].0, "b", "the item both lanes found comes first");
        assert!(fused[0].1 > fused[1].1);
    }

    #[test]
    fn the_fusion_is_deterministic() {
        let lanes = vec![
            vec!["a".to_string(), "b".to_string()],
            vec!["b".to_string(), "a".to_string()],
        ];
        let first = fuse(&lanes, DEFAULT_RRF_K);
        let second = fuse(&lanes, DEFAULT_RRF_K);
        assert_eq!(first, second);
    }

    #[test]
    fn the_rrf_score_falls_with_the_rank() {
        assert!(rrf_score(1, DEFAULT_RRF_K) > rrf_score(2, DEFAULT_RRF_K));
        assert!(rrf_score(2, DEFAULT_RRF_K) > rrf_score(10, DEFAULT_RRF_K));
    }
}
