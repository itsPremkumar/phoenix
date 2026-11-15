//! SurrealDB 4.0 `DEFINE BUCKET` & File Pointer (`f"phoenix_local_files:/..."`) store.
//!
//! Provides transactional local file/blob storage inside SurrealDB for bot
//! artifacts, uploaded documents, and multimodal snapshots.

use serde::{Deserialize, Serialize};
use surrealdb::types::SurrealValue;

use crate::engine::{record_id, value, SurrealEngine};
use crate::error::{SurrealError, SurrealResult};

pub const DEFAULT_BUCKET: &str = "phoenix_local_files";

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct StoredBucketFile {
    pub path: String,
    pub size_bytes: usize,
}

#[derive(Clone)]
pub struct SurrealBucketStore {
    engine: SurrealEngine,
    bucket: String,
}

impl SurrealBucketStore {
    pub fn new(engine: SurrealEngine) -> Self {
        Self {
            engine,
            bucket: DEFAULT_BUCKET.to_string(),
        }
    }

    pub fn with_bucket(engine: SurrealEngine, bucket: impl Into<String>) -> Self {
        Self {
            engine,
            bucket: bucket.into(),
        }
    }

    /// Ensure a file bucket exists with the given backend (`"memory"` or `"file://..."`).
    pub async fn ensure_bucket(&self, backend: &str) -> SurrealResult<()> {
        let sql = format!(
            "DEFINE BUCKET IF NOT EXISTS {} BACKEND {};",
            self.bucket,
            serde_json::to_string(backend).unwrap_or_else(|_| "\"memory\"".to_string())
        );
        self.engine.execute(&sql).await
    }

    /// Store raw bytes at `key` inside the bucket and return the SurrealQL file pointer string.
    pub async fn put_bytes(&self, key: &str, data: &[u8]) -> SurrealResult<String> {
        let clean_key = key.trim_start_matches('/');
        let pointer = format!("{}:/{clean_key}", self.bucket);
        let stmt = format!(
            "RETURN file::put(type::file($bucket, $key), $bytes);",
        );
        let _: Vec<surrealdb::types::Value> = self
            .engine
            .query_with(
                &stmt,
                vec![
                    ("bucket", value(self.bucket.clone())),
                    ("key", value(format!("/{clean_key}"))),
                    ("bytes", value(data.to_vec())),
                ],
            )
            .await
            .map_err(|e| SurrealError::Query(format!("bucket put_bytes failed: {e}")))?;
        Ok(pointer)
    }

    /// Read raw bytes from `key` inside the bucket.
    pub async fn get_bytes(&self, key: &str) -> SurrealResult<Option<Vec<u8>>> {
        let clean_key = key.trim_start_matches('/');
        let rows: Vec<Option<Vec<u8>>> = self
            .engine
            .query_with(
                "RETURN file::get(type::file($bucket, $key));",
                vec![
                    ("bucket", value(self.bucket.clone())),
                    ("key", value(format!("/{clean_key}"))),
                ],
            )
            .await?;
        Ok(rows.into_iter().flatten().next())
    }

    /// Attach a bucket file pointer to a `thread_artifact` record.
    pub async fn attach_to_thread_artifact(
        &self,
        artifact_record_id: &str,
        key: &str,
    ) -> SurrealResult<()> {
        let clean_key = key.trim_start_matches('/');
        let id = record_id("thread_artifact", artifact_record_id);
        self.engine
            .execute_with(
                "UPDATE $id SET file_ref = type::file($bucket, $key);",
                vec![
                    ("id", value(id)),
                    ("bucket", value(self.bucket.clone())),
                    ("key", value(format!("/{clean_key}"))),
                ],
            )
            .await
    }
}
