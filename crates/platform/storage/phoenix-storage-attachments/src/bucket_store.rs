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
    let dir = match std::env::var(BUCKET_DIR_ENV) {
        Ok(value) if !value.trim().is_empty() => value,
        _ => default_bucket_dir().to_string_lossy().replace('\\', "/"),
    };
    format!("file:/{}", dir.trim_end_matches('/'))
}

/// Default directory for file buckets: under the Phoenix home when it is
/// known, otherwise the platform data directory, and the OS temp directory as
/// a last resort, so the value is always absolute and writable.
fn default_bucket_dir() -> std::path::PathBuf {
    if let Some(home) = std::env::var_os("PHOENIX_HOME") {
        if !home.is_empty() {
            return std::path::PathBuf::from(home).join("bucket");
        }
    }
    #[cfg(windows)]
    {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            return std::path::PathBuf::from(appdata)
                .join("phoenix")
                .join("bucket");
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        return std::path::PathBuf::from(home)
            .join(".phoenix")
            .join("bucket");
    }
    std::env::temp_dir().join("phoenix-bucket")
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

    pub async fn delete_file(&self, key: &str) -> SurrealResult<()> {
        let clean_key = key.trim_start_matches('/');
        self.engine
            .execute_with(
                "RETURN file::delete(type::file($bucket, $key));",
                vec![
                    ("bucket", value(self.bucket.clone())),
                    ("key", value(format!("/{clean_key}"))),
                ],
            )
            .await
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_bucket_is_not_a_machine_specific_literal() {
        if std::env::var(BUCKET_DIR_ENV).is_ok() {
            return;
        }
        let backend = durable_backend();
        assert!(backend.starts_with("file:/"), "{backend}");
        assert!(
            !backend.contains("C:/phoenix-bucket"),
            "the bucket default must resolve from the Phoenix home, got {backend}"
        );
        assert!(default_bucket_dir().is_absolute());
    }
}
