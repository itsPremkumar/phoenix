use serde::{Deserialize, Serialize};
use surrealdb::types::{Bytes, SurrealValue};

use crate::engine::{record_id, value, SurrealEngine};
use crate::error::{SurrealError, SurrealResult};

pub const DEFAULT_BUCKET: &str = "phoenix_local_files";

/// The environment variable that selects the durable folder backing file
/// buckets. The SurrealDB server must be started with
/// `SURREAL_BUCKET_FOLDER_ALLOWLIST` containing this path.
pub const BUCKET_DIR_ENV: &str = "PHOENIX_BUCKET_DIR";

/// Durable backend URL for Phoenix file buckets.
///
/// The old schema used `BACKEND "memory"`, which loses every stored file on
/// restart. Use a real `file:` backend by default so attachments, artifacts
/// and spill survive. Callers can override the folder via `PHOENIX_BUCKET_DIR`.
pub fn durable_backend() -> String {
    let dir = std::env::var(BUCKET_DIR_ENV).unwrap_or_else(|_| "C:/phoenix-bucket".to_string());
    format!("file:/{}", dir.trim_end_matches('/'))
}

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

    pub async fn ensure_bucket(&self, backend: &str) -> SurrealResult<()> {
        let sql = format!(
            "DEFINE BUCKET IF NOT EXISTS {} BACKEND {};",
            self.bucket,
            serde_json::to_string(backend).unwrap_or_else(|_| "\"memory\"".to_string())
        );
        self.engine.execute(&sql).await
    }

    pub async fn put_bytes(&self, key: &str, data: &[u8]) -> SurrealResult<String> {
        let clean_key = key.trim_start_matches('/');
        let pointer = format!("{}:/{clean_key}", self.bucket);
        let _: Vec<surrealdb::types::Value> = self
            .engine
            .query_with(
                "RETURN file::put(type::file($bucket, $key), $bytes);",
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

    pub async fn get_bytes(&self, key: &str) -> SurrealResult<Option<Vec<u8>>> {
        let clean_key = key.trim_start_matches('/');
        // `file::get` returns SurrealDB `bytes`, which only the `Bytes` type
        // decodes; a `Vec<u8>` would expect an `array<number>` and reject a
        // stored object.
        let rows: Vec<Option<Bytes>> = self
            .engine
            .query_with(
                "RETURN file::get(type::file($bucket, $key));",
                vec![
                    ("bucket", value(self.bucket.clone())),
                    ("key", value(format!("/{clean_key}"))),
                ],
            )
            .await?;
        Ok(rows
            .into_iter()
            .flatten()
            .next()
            .map(|bytes| bytes.into_inner().to_vec()))
    }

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
