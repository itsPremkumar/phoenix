use std::fmt;

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use surrealdb::types::{Datetime, RecordId, SurrealValue};

use crate::bucket_store::{durable_backend, SurrealBucketStore};
use crate::engine::SurrealEngine;

use crate::attachment_store::{
    AttachmentMetadata, AttachmentStore, AttachmentStoreError, AttachmentStoreErrorKind,
    AttachmentStoreResult, ResolveRequest, UploadFuture, UploadRequest, UploadResult,
};

pub const ATTACHMENT_TABLE: &str = "attachment";

const SCHEMA_STATEMENTS: &[&str] = &[
    "DEFINE TABLE IF NOT EXISTS attachment SCHEMAFULL PERMISSIONS NONE;",
    "DEFINE FIELD IF NOT EXISTS file_id ON TABLE attachment TYPE string;",
    "DEFINE FIELD IF NOT EXISTS thread_id ON TABLE attachment TYPE string;",
    "DEFINE FIELD IF NOT EXISTS ephemeral ON TABLE attachment TYPE bool DEFAULT false;",
    "DEFINE FIELD IF NOT EXISTS file_name ON TABLE attachment TYPE option<string>;",
    "DEFINE FIELD IF NOT EXISTS tags_json ON TABLE attachment TYPE string DEFAULT '{}';",
    // Bytes live in a durable file bucket; `data` is a base64 fallback that
    // only serves rows written before the bucket existed.
    "DEFINE FIELD IF NOT EXISTS data ON TABLE attachment TYPE string DEFAULT '';",
    "DEFINE FIELD IF NOT EXISTS file_ref ON TABLE attachment TYPE option<string>;",
    "DEFINE FIELD IF NOT EXISTS size_bytes ON TABLE attachment TYPE number;",
    "DEFINE FIELD IF NOT EXISTS created_at ON TABLE attachment TYPE datetime;",
    "DEFINE FIELD IF NOT EXISTS updated_at ON TABLE attachment TYPE datetime;",
    "DEFINE INDEX IF NOT EXISTS attachment_file_id_idx \
         ON TABLE attachment COLUMNS file_id UNIQUE;",
    "DEFINE INDEX IF NOT EXISTS attachment_thread_idx \
         ON TABLE attachment COLUMNS thread_id;",
];

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct AttachmentRecord {
    file_id: String,
    thread_id: String,
    ephemeral: bool,
    file_name: Option<String>,
    tags_json: String,
    #[serde(default)]
    data: String,
    #[serde(default)]
    file_ref: Option<String>,
    size_bytes: i64,
    created_at: Datetime,
    updated_at: Datetime,
}

#[derive(Clone)]
pub struct SurrealAttachmentStore {
    engine: SurrealEngine,
    bucket: SurrealBucketStore,
}

impl SurrealAttachmentStore {
    pub async fn from_engine(engine: SurrealEngine) -> AttachmentStoreResult<Self> {
        for statement in SCHEMA_STATEMENTS {
            engine.execute(statement).await.map_err(|error| {
                AttachmentStoreError::new(
                    AttachmentStoreErrorKind::Backend,
                    format!("cannot prepare the attachment table: {error}"),
                )
            })?;
        }
        let backend = durable_backend();
        let bucket = SurrealBucketStore::new(engine.clone());
        bucket.ensure_bucket(&backend).await.map_err(|error| {
            AttachmentStoreError::new(
                AttachmentStoreErrorKind::Backend,
                format!("cannot prepare the attachment bucket at `{backend}`: {error}"),
            )
        })?;
        Ok(Self { engine, bucket })
    }

    pub fn engine(&self) -> &SurrealEngine {
        &self.engine
    }
}

impl fmt::Debug for SurrealAttachmentStore {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SurrealAttachmentStore")
            .field("namespace", &self.engine.namespace())
            .field("database", &self.engine.database())
            .finish_non_exhaustive()
    }
}

impl AttachmentStore for SurrealAttachmentStore {
    #[tracing::instrument(level = "trace", skip_all)]
    fn upload(&self, request: UploadRequest) -> UploadFuture<'_> {
        Box::pin(async move {
            if request.ephemeral {
                return Ok(UploadResult::Inline {
                    bytes: request.data,
                });
            }

            let file_id = format!("file_{}", uuid::Uuid::new_v4());
            let now = Datetime::now();
            let size_bytes = i64::try_from(request.data.len()).unwrap_or(i64::MAX);

            // Bytes are written to the durable bucket. The base64 column is
            // kept empty for new rows and only serves rows written before the
            // bucket existed; a bucket failure is reported, never hidden by
            // inlining the bytes.
            let bucket_key = format!("{}/{}", request.thread_id, file_id);
            let file_ref = self
                .bucket
                .put_bytes(&bucket_key, &request.data)
                .await
                .map_err(|error| {
                    AttachmentStoreError::new(
                        AttachmentStoreErrorKind::Backend,
                        format!("cannot store the bytes of attachment `{file_id}`: {error}"),
                    )
                })?;

            let record = AttachmentRecord {
                file_id: file_id.clone(),
                thread_id: request.thread_id,
                ephemeral: request.ephemeral,
                file_name: request.file_name,
                tags_json: serde_json::to_string(&request.tags).map_err(|error| {
                    AttachmentStoreError::new(
                        AttachmentStoreErrorKind::InvalidAttachment,
                        format!("attachment tags could not be serialized: {error}"),
                    )
                })?,
                data: String::new(),
                file_ref: Some(file_ref),
                size_bytes,
                created_at: now,
                updated_at: now,
            };

            let id = RecordId::new(ATTACHMENT_TABLE, file_id.clone());
            let _: Option<AttachmentRecord> = self
                .engine
                .db()
                .upsert(id)
                .content(record)
                .await
                .map_err(|error| {
                    AttachmentStoreError::new(
                        AttachmentStoreErrorKind::Backend,
                        format!("cannot store the attachment: {error}"),
                    )
                })?;

            Ok(UploadResult::File { file_id })
        })
    }

    #[tracing::instrument(level = "trace", skip_all)]
    fn resolve<'a>(
        &'a self,
        request: ResolveRequest<'a>,
    ) -> crate::attachment_store::ResolveFuture<'a> {
        Box::pin(async move {
            let id = RecordId::new(ATTACHMENT_TABLE, request.file_id.to_string());
            let record: Option<AttachmentRecord> =
                self.engine.db().select(id).await.map_err(|error| {
                    AttachmentStoreError::new(
                        AttachmentStoreErrorKind::Backend,
                        format!("cannot read the attachment: {error}"),
                    )
                })?;
            let Some(record) = record else {
                return Err(AttachmentStoreError::new(
                    AttachmentStoreErrorKind::NotFound,
                    format!("attachment `{}` was not found", request.file_id),
                ));
            };

            let file_url = match request.download_url_ttl {
                Some(_) => {
                    // A row with a bucket reference must be read from the
                    // bucket: the legacy base64 column is only for rows that
                    // predate the bucket, so a failed read is an error instead
                    // of an empty file.
                    let encoded = if record.file_ref.is_some() {
                        let key = format!("{}/{}", record.thread_id, request.file_id);
                        let bytes = self.bucket.get_bytes(&key).await.map_err(|error| {
                            AttachmentStoreError::new(
                                AttachmentStoreErrorKind::Backend,
                                format!(
                                    "cannot read the bytes of attachment `{}`: {error}",
                                    request.file_id
                                ),
                            )
                        })?;
                        let bytes = bytes.ok_or_else(|| {
                            AttachmentStoreError::new(
                                AttachmentStoreErrorKind::NotFound,
                                format!(
                                    "attachment `{}` references bucket object `{key}` \
                                     which does not exist",
                                    request.file_id
                                ),
                            )
                        })?;
                        base64::engine::general_purpose::STANDARD.encode(bytes)
                    } else {
                        record.data
                    };
                    Some(format!("data:application/octet-stream;base64,{encoded}"))
                }
                None => None,
            };

            Ok(AttachmentMetadata {
                file_name: record.file_name,
                digest: None,
                size_bytes: u64::try_from(record.size_bytes).ok(),
                mime_type: None,
                format_specific: None,
                file_url,
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::time::Duration;

    use crate::bucket_store::DEFAULT_BUCKET;

    use super::*;

    /// The isolated test store does not allowlist a folder for `file:` buckets
    /// (`SURREAL_BUCKET_FOLDER_ALLOWLIST`), so a durable bucket cannot be
    /// defined there. Tests that need working bucket I/O pre-define the default
    /// bucket with the non-durable `memory` backend: `from_engine`'s
    /// `DEFINE BUCKET IF NOT EXISTS` leaves that definition untouched, and the
    /// attachment put/get path under test is the same.
    async fn isolated_engine_with_bucket() -> SurrealEngine {
        let engine = SurrealEngine::open_isolated().await.expect("engine opens");
        SurrealBucketStore::new(engine.clone())
            .ensure_bucket("memory")
            .await
            .expect("the test bucket is defined");
        engine
    }

    async fn store_for_test() -> SurrealAttachmentStore {
        let engine = isolated_engine_with_bucket().await;
        SurrealAttachmentStore::from_engine(engine)
            .await
            .expect("attachment table prepares")
    }

    fn upload_request(data: &[u8]) -> UploadRequest {
        UploadRequest {
            thread_id: "thread-1".to_string(),
            ephemeral: false,
            file_name: Some("image.png".to_string()),
            tags: HashMap::from([("kind".to_string(), "image".to_string())]),
            data: data.to_vec(),
        }
    }

    fn resolve_request(file_id: &str) -> ResolveRequest<'_> {
        ResolveRequest {
            file_id,
            tags: HashMap::new(),
            download_url_ttl: Some(Duration::from_secs(60)),
        }
    }

    fn attachment_record(
        file_id: &str,
        file_ref: Option<String>,
        data: String,
    ) -> AttachmentRecord {
        AttachmentRecord {
            file_id: file_id.to_string(),
            thread_id: "thread-1".to_string(),
            ephemeral: false,
            file_name: Some("payload.bin".to_string()),
            tags_json: "{}".to_string(),
            data,
            file_ref,
            size_bytes: 0,
            created_at: Datetime::now(),
            updated_at: Datetime::now(),
        }
    }

    async fn insert_attachment(store: &SurrealAttachmentStore, record: AttachmentRecord) {
        let id = RecordId::new(ATTACHMENT_TABLE, record.file_id.clone());
        let _: Option<AttachmentRecord> = store
            .engine()
            .db()
            .upsert(id)
            .content(record)
            .await
            .expect("the attachment row is inserted");
    }

    #[tokio::test]
    async fn uploaded_attachments_round_trip_through_the_table() {
        let store = store_for_test().await;

        let payload = b"\x89PNG\r\n\x1a\n binary payload";
        let result = store
            .upload(upload_request(payload))
            .await
            .expect("upload stores the attachment");
        let UploadResult::File { file_id } = result else {
            panic!("durable store returned a file reference");
        };

        let metadata = store
            .resolve(ResolveRequest {
                file_id: &file_id,
                tags: HashMap::new(),
                download_url_ttl: None,
            })
            .await
            .expect("resolve finds the attachment");
        assert_eq!(metadata.file_name.as_deref(), Some("image.png"));
        assert_eq!(metadata.size_bytes, Some(payload.len() as u64));
        assert_eq!(metadata.file_url, None);

        let metadata = store
            .resolve(resolve_request(&file_id))
            .await
            .expect("resolve finds the attachment");
        let url = metadata.file_url.expect("ttl requests a file url");
        let encoded = url
            .strip_prefix("data:application/octet-stream;base64,")
            .expect("data url prefix");
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .expect("data url payload decodes");
        assert_eq!(decoded, payload);
    }

    #[tokio::test]
    async fn ephemeral_uploads_stay_inline_and_unstored() {
        let store = store_for_test().await;

        let request = UploadRequest {
            ephemeral: true,
            ..upload_request(b"scratch bytes")
        };
        let result = store.upload(request).await.expect("ephemeral upload");
        let UploadResult::Inline { bytes } = result else {
            panic!("ephemeral upload stays inline");
        };
        assert_eq!(bytes, b"scratch bytes");

        let error = store
            .resolve(ResolveRequest {
                file_id: "file_does_not_exist",
                tags: HashMap::new(),
                download_url_ttl: None,
            })
            .await
            .expect_err("nothing was stored");
        assert_eq!(error.kind(), AttachmentStoreErrorKind::NotFound);
    }

    #[tokio::test]
    async fn resolve_reports_missing_bucket_object_without_stale_data() {
        let engine = SurrealEngine::open_isolated().await.expect("engine opens");
        let mut store = SurrealAttachmentStore::from_engine(engine.clone())
            .await
            .expect("attachment table prepares");
        let bucket_name = format!("test_bucket_{}", uuid::Uuid::new_v4().simple());
        engine
            .execute(&format!(
                "DEFINE BUCKET IF NOT EXISTS {bucket_name} BACKEND \"memory\";"
            ))
            .await
            .expect("memory bucket is defined");
        store.bucket = SurrealBucketStore::with_bucket(engine.clone(), bucket_name);

        // The row references a bucket object that was never written.
        let file_id = "file_bucket_missing";
        let record = AttachmentRecord {
            file_id: file_id.to_string(),
            thread_id: "thread-1".to_string(),
            ephemeral: false,
            file_name: Some("missing.png".to_string()),
            tags_json: "{}".to_string(),
            data: String::new(),
            file_ref: Some(format!("test_bucket:/thread-1/{file_id}")),
            size_bytes: 4,
            created_at: Datetime::now(),
            updated_at: Datetime::now(),
        };
        let id = RecordId::new(ATTACHMENT_TABLE, file_id);
        let _: Option<AttachmentRecord> = engine
            .db()
            .upsert(id)
            .content(record)
            .await
            .expect("attachment row stored");

        let error = store
            .resolve(ResolveRequest {
                file_id,
                tags: HashMap::new(),
                download_url_ttl: Some(std::time::Duration::from_secs(60)),
            })
            .await
            .expect_err("a missing bucket object must not resolve to empty bytes");
        assert_eq!(error.kind(), AttachmentStoreErrorKind::NotFound);
    }

    #[tokio::test]
    async fn upload_propagates_failures_when_bucket_was_never_defined() {
        let engine = SurrealEngine::open_isolated().await.expect("engine opens");
        let mut store = SurrealAttachmentStore::from_engine(engine.clone())
            .await
            .expect("attachment table prepares");
        // The bucket was never defined, so every write into it fails.
        store.bucket = SurrealBucketStore::with_bucket(
            engine.clone(),
            format!("test_bucket_{}", uuid::Uuid::new_v4().simple()),
        );

        let error = store
            .upload(upload_request(b"bucket payload"))
            .await
            .expect_err("a bucket write failure must surface instead of falling back");
        assert_eq!(error.kind(), AttachmentStoreErrorKind::Backend);
    }

    #[tokio::test]
    async fn resolving_an_unknown_file_id_reports_not_found() {
        let store = store_for_test().await;

        let error = store
            .resolve(ResolveRequest {
                file_id: "file_missing",
                tags: HashMap::new(),
                download_url_ttl: None,
            })
            .await
            .expect_err("unknown attachment");
        assert_eq!(error.kind(), AttachmentStoreErrorKind::NotFound);
    }

    #[tokio::test]
    async fn resolve_does_not_fall_back_to_stale_base64_for_missing_bucket_object() {
        let store = store_for_test().await;
        let file_id = "file_missing_bucket_object";
        // The row references a bucket object that was never written. Its
        // `data` column still holds bytes: a row with a bucket reference must
        // never fall back to it.
        insert_attachment(
            &store,
            attachment_record(
                file_id,
                Some(format!("{DEFAULT_BUCKET}:/thread-1/{file_id}")),
                base64::engine::general_purpose::STANDARD.encode(b"stale fallback bytes"),
            ),
        )
        .await;

        let error = store.resolve(resolve_request(file_id)).await.expect_err(
            "a referenced bucket object that cannot be read must not resolve to the \
                 stale base64 column",
        );
        assert_eq!(error.kind(), AttachmentStoreErrorKind::NotFound);
    }

    #[tokio::test]
    async fn upload_propagates_failures_for_bucket_missing_from_store() {
        // The bucket is defined when the store prepares it, then the store is
        // handed a bucket that does not exist, so the next write fails.
        let engine = isolated_engine_with_bucket().await;
        let store = SurrealAttachmentStore {
            engine: engine.clone(),
            bucket: SurrealBucketStore::with_bucket(engine, "missing_bucket"),
        };

        let error = store
            .upload(upload_request(b"payload"))
            .await
            .expect_err("a failed bucket write must not be reported as a successful upload");
        assert_eq!(error.kind(), AttachmentStoreErrorKind::Backend);
    }

    #[tokio::test]
    async fn rows_without_a_bucket_reference_resolve_from_the_base64_column() {
        let store = store_for_test().await;
        let file_id = "file_legacy_base64";
        let payload = b"legacy bytes";
        insert_attachment(
            &store,
            attachment_record(
                file_id,
                None,
                base64::engine::general_purpose::STANDARD.encode(payload),
            ),
        )
        .await;

        let metadata = store
            .resolve(resolve_request(file_id))
            .await
            .expect("legacy rows resolve from the base64 column");
        let url = metadata.file_url.expect("ttl requests a file url");
        let encoded = url
            .strip_prefix("data:application/octet-stream;base64,")
            .expect("data url prefix");
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .expect("data url payload decodes");
        assert_eq!(decoded, payload);
    }
}
