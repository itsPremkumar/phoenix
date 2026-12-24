use std::collections::HashMap;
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
            let size_bytes = i64::try_from(request.data.len()).map_err(|_| {
                AttachmentStoreError::new(
                    AttachmentStoreErrorKind::InvalidAttachment,
                    "the attachment exceeds the supported storage size",
                )
            })?;
            let tags_json = serde_json::to_string(&request.tags).map_err(|error| {
                AttachmentStoreError::new(
                    AttachmentStoreErrorKind::InvalidAttachment,
                    format!("attachment tags could not be serialized: {error}"),
                )
            })?;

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
                tags_json,
                data: String::new(),
                file_ref: Some(file_ref),
                size_bytes,
                created_at: now,
                updated_at: now,
            };

            let write_result: Result<Option<AttachmentRecord>, _> = self
                .engine
                .db()
                .upsert(RecordId::new(ATTACHMENT_TABLE, file_id.clone()))
                .content(record.clone())
                .await;

            if let Err(write_error) = write_result {
                // Bucket writes are not part of SurrealDB record transactions.
                // First reconcile the row in case the server committed it but
                // the response was lost; deleting the object before that read
                // could leave a durable row pointing at missing bytes.
                let persisted: Result<Option<AttachmentRecord>, _> = self
                    .engine
                    .db()
                    .select(RecordId::new(ATTACHMENT_TABLE, file_id.clone()))
                    .await;
                match persisted {
                    Ok(Some(stored)) if same_attachment_record(&stored, &record) => {
                        return Ok(UploadResult::File { file_id });
                    }
                    Ok(Some(_)) => {
                        return Err(AttachmentStoreError::new(
                            AttachmentStoreErrorKind::Backend,
                            format!(
                                "cannot store attachment `{file_id}`: {write_error}; a different row exists and the bucket object was retained for reconciliation"
                            ),
                        ));
                    }
                    Err(read_error) => {
                        return Err(AttachmentStoreError::new(
                            AttachmentStoreErrorKind::Backend,
                            format!(
                                "cannot store attachment `{file_id}`: {write_error}; the commit outcome could not be verified ({read_error}), so the bucket object was retained for reconciliation"
                            ),
                        ));
                    }
                    Ok(None) => {
                        if !write_failure_is_definitive(&write_error) {
                            return Err(AttachmentStoreError::new(
                                AttachmentStoreErrorKind::Backend,
                                format!(
                                    "cannot store attachment `{file_id}`: {write_error}; the commit outcome is ambiguous, so the bucket object was retained for reconciliation"
                                ),
                            ));
                        }
                        let cleanup = self.bucket.delete_file(&bucket_key).await;
                        let detail = match cleanup {
                            Ok(()) => format!(
                                "cannot store attachment `{file_id}`: {write_error}; the uploaded bucket object was removed"
                            ),
                            Err(cleanup_error) => format!(
                                "cannot store attachment `{file_id}`: {write_error}; removing the uploaded bucket object also failed ({cleanup_error})"
                            ),
                        };
                        return Err(AttachmentStoreError::new(
                            AttachmentStoreErrorKind::Backend,
                            detail,
                        ));
                    }
                }
            }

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

            if record.thread_id != request.thread_id {
                return Err(AttachmentStoreError::new(
                    AttachmentStoreErrorKind::NotFound,
                    format!("attachment `{}` was not found", request.file_id),
                ));
            }

            let stored_tags: HashMap<String, String> = serde_json::from_str(&record.tags_json)
                .map_err(|error| {
                    AttachmentStoreError::new(
                        AttachmentStoreErrorKind::Backend,
                        format!(
                            "cannot read tags for attachment `{}`: {error}",
                            request.file_id
                        ),
                    )
                })?;
            if request
                .tags
                .iter()
                .any(|(key, value)| stored_tags.get(key) != Some(value))
            {
                return Err(AttachmentStoreError::new(
                    AttachmentStoreErrorKind::NotFound,
                    format!("attachment `{}` was not found", request.file_id),
                ));
            }
            let size_bytes = u64::try_from(record.size_bytes).map_err(|error| {
                AttachmentStoreError::new(
                    AttachmentStoreErrorKind::Backend,
                    format!(
                        "attachment `{}` has an invalid stored size: {error}",
                        request.file_id
                    ),
                )
            })?;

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
                size_bytes: Some(size_bytes),
                mime_type: None,
                format_specific: None,
                file_url,
            })
        })
    }
}

fn same_attachment_record(stored: &AttachmentRecord, expected: &AttachmentRecord) -> bool {
    stored.file_id == expected.file_id
        && stored.thread_id == expected.thread_id
        && stored.ephemeral == expected.ephemeral
        && stored.file_name == expected.file_name
        && stored.tags_json == expected.tags_json
        && stored.data == expected.data
        && stored.file_ref == expected.file_ref
        && stored.size_bytes == expected.size_bytes
        && stored.created_at == expected.created_at
        && stored.updated_at == expected.updated_at
}

fn write_failure_is_definitive(error: &surrealdb::Error) -> bool {
    use surrealdb::types::{ErrorDetails, QueryError};

    matches!(
        error.details(),
        ErrorDetails::Validation(_)
            | ErrorDetails::Configuration(_)
            | ErrorDetails::NotAllowed(_)
            | ErrorDetails::NotFound(_)
            | ErrorDetails::AlreadyExists(_)
            | ErrorDetails::Thrown
            | ErrorDetails::Query(Some(
                QueryError::NotExecuted | QueryError::TransactionConflict
            ))
    )
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::time::Duration;

    use crate::bucket_store::DEFAULT_BUCKET;

    use super::*;

    #[test]
    fn attachment_cleanup_requires_a_definitive_record_write_failure() {
        use surrealdb::types::QueryError;

        let thrown = surrealdb::Error::thrown("the attachment event rejected the row".to_string());
        let not_executed = surrealdb::Error::query(
            "the attachment write was not executed".to_string(),
            QueryError::NotExecuted,
        );
        let transaction_conflict = surrealdb::Error::query(
            "the attachment transaction conflicted".to_string(),
            QueryError::TransactionConflict,
        );
        let cancelled = surrealdb::Error::query(
            "the attachment write was cancelled".to_string(),
            QueryError::Cancelled,
        );
        let timed_out = surrealdb::Error::query(
            "the attachment write timed out".to_string(),
            QueryError::TimedOut {
                duration: Duration::from_secs(1),
            },
        );

        assert!(write_failure_is_definitive(&thrown));
        assert!(write_failure_is_definitive(&not_executed));
        assert!(write_failure_is_definitive(&transaction_conflict));
        assert!(!write_failure_is_definitive(&cancelled));
        assert!(!write_failure_is_definitive(&timed_out));
    }

    /// The isolated test store does not allowlist a folder for `file:` buckets
    /// (`SURREAL_BUCKET_FOLDER_ALLOWLIST`), so a durable bucket cannot be
    /// defined there. Tests that need working bucket I/O pre-define the default
    /// bucket with the non-durable `memory` backend: `from_engine`'s
    /// `DEFINE BUCKET IF NOT EXISTS` leaves that definition untouched, and the
    /// attachment put/get path under test is the same.
    async fn isolated_engine_with_bucket() -> Result<SurrealEngine, Box<dyn std::error::Error>> {
        let engine = SurrealEngine::open_isolated().await?;
        SurrealBucketStore::new(engine.clone())
            .ensure_bucket("memory")
            .await?;
        Ok(engine)
    }

    async fn store_for_test() -> Result<SurrealAttachmentStore, Box<dyn std::error::Error>> {
        let engine = isolated_engine_with_bucket().await?;
        Ok(SurrealAttachmentStore::from_engine(engine).await?)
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
            thread_id: "thread-1",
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

    async fn insert_attachment(
        store: &SurrealAttachmentStore,
        record: AttachmentRecord,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let id = RecordId::new(ATTACHMENT_TABLE, record.file_id.clone());
        let _: Option<AttachmentRecord> = store.engine().db().upsert(id).content(record).await?;
        Ok(())
    }

    #[tokio::test]
    async fn uploaded_attachments_round_trip_through_the_table(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let store = store_for_test().await?;

        let payload = b"\x89PNG\r\n\x1a\n binary payload";
        let result = store.upload(upload_request(payload)).await?;
        let file_id = match result {
            UploadResult::File { file_id } => file_id,
            UploadResult::Inline { .. } => {
                return Err(std::io::Error::other("durable upload returned inline data").into());
            }
        };

        let metadata = store
            .resolve(ResolveRequest {
                file_id: &file_id,
                thread_id: "thread-1",
                tags: HashMap::from([("kind".to_string(), "image".to_string())]),
                download_url_ttl: None,
            })
            .await?;
        let expected_size = u64::try_from(payload.len())?;
        assert_eq!(metadata.file_name.as_deref(), Some("image.png"));
        assert_eq!(metadata.size_bytes, Some(expected_size));
        assert_eq!(metadata.file_url, None);

        let metadata = store.resolve(resolve_request(&file_id)).await?;
        let url = metadata
            .file_url
            .ok_or_else(|| std::io::Error::other("ttl did not produce a file url"))?;
        let encoded = url
            .strip_prefix("data:application/octet-stream;base64,")
            .ok_or_else(|| std::io::Error::other("file url was not a data url"))?;
        let decoded = base64::engine::general_purpose::STANDARD.decode(encoded)?;
        assert_eq!(decoded, payload);
        Ok(())
    }

    #[tokio::test]
    async fn resolve_rejects_a_file_from_another_thread() -> Result<(), Box<dyn std::error::Error>>
    {
        let store = store_for_test().await?;
        let result = store.upload(upload_request(b"private bytes")).await?;
        let UploadResult::File { file_id } = result else {
            return Err(std::io::Error::other("durable upload returned inline data").into());
        };

        let result = store
            .resolve(ResolveRequest {
                file_id: &file_id,
                thread_id: "thread-2",
                tags: HashMap::new(),
                download_url_ttl: Some(Duration::from_secs(60)),
            })
            .await;
        let error = match result {
            Err(error) => error,
            Ok(_) => {
                return Err(std::io::Error::other("foreign thread resolved the attachment").into());
            }
        };

        assert_eq!(error.kind(), AttachmentStoreErrorKind::NotFound);
        Ok(())
    }

    #[tokio::test]
    async fn resolve_rejects_tags_that_do_not_match() -> Result<(), Box<dyn std::error::Error>> {
        let store = store_for_test().await?;
        let result = store.upload(upload_request(b"tagged bytes")).await?;
        let UploadResult::File { file_id } = result else {
            return Err(std::io::Error::other("durable upload returned inline data").into());
        };

        let result = store
            .resolve(ResolveRequest {
                file_id: &file_id,
                thread_id: "thread-1",
                tags: HashMap::from([("kind".to_string(), "document".to_string())]),
                download_url_ttl: None,
            })
            .await;
        let error = match result {
            Err(error) => error,
            Ok(_) => {
                return Err(std::io::Error::other("mismatched tags resolved the attachment").into())
            }
        };

        assert_eq!(error.kind(), AttachmentStoreErrorKind::NotFound);
        Ok(())
    }

    #[tokio::test]
    async fn resolve_reports_a_negative_stored_size_as_corrupt_metadata(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let store = store_for_test().await?;
        let file_id = "file_negative_size";
        let mut record = attachment_record(file_id, None, String::new());
        record.size_bytes = -1;
        insert_attachment(&store, record).await?;

        let result = store
            .resolve(ResolveRequest {
                file_id,
                thread_id: "thread-1",
                tags: HashMap::new(),
                download_url_ttl: None,
            })
            .await;
        let error = match result {
            Err(error) => error,
            Ok(_) => {
                return Err(std::io::Error::other("negative stored size was accepted").into());
            }
        };

        assert_eq!(error.kind(), AttachmentStoreErrorKind::Backend);
        Ok(())
    }

    #[tokio::test]
    async fn ephemeral_uploads_stay_inline_and_unstored() -> Result<(), Box<dyn std::error::Error>>
    {
        let store = store_for_test().await?;

        let request = UploadRequest {
            ephemeral: true,
            ..upload_request(b"scratch bytes")
        };
        let result = store.upload(request).await?;
        let bytes = match result {
            UploadResult::Inline { bytes } => bytes,
            UploadResult::File { .. } => {
                return Err(
                    std::io::Error::other("ephemeral upload returned a file reference").into(),
                );
            }
        };
        assert_eq!(bytes, b"scratch bytes");

        let result = store
            .resolve(ResolveRequest {
                file_id: "file_does_not_exist",
                thread_id: "thread-1",
                tags: HashMap::new(),
                download_url_ttl: None,
            })
            .await;
        let error = match result {
            Err(error) => error,
            Ok(_) => return Err(std::io::Error::other("ephemeral upload was stored").into()),
        };
        assert_eq!(error.kind(), AttachmentStoreErrorKind::NotFound);
        Ok(())
    }

    #[tokio::test]
    async fn resolve_reports_missing_bucket_object_without_stale_data(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let engine = SurrealEngine::open_isolated().await?;
        let mut store = SurrealAttachmentStore::from_engine(engine.clone()).await?;
        let bucket_name = format!("test_bucket_{}", uuid::Uuid::new_v4().simple());
        engine
            .execute(&format!(
                "DEFINE BUCKET IF NOT EXISTS {bucket_name} BACKEND \"memory\";"
            ))
            .await?;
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
        let _: Option<AttachmentRecord> = engine.db().upsert(id).content(record).await?;

        let result = store
            .resolve(ResolveRequest {
                file_id,
                thread_id: "thread-1",
                tags: HashMap::new(),
                download_url_ttl: Some(std::time::Duration::from_secs(60)),
            })
            .await;
        let error = match result {
            Err(error) => error,
            Ok(_) => {
                return Err(std::io::Error::other(
                    "a missing bucket object resolved to empty bytes",
                )
                .into());
            }
        };
        assert_eq!(error.kind(), AttachmentStoreErrorKind::NotFound);
        Ok(())
    }

    #[tokio::test]
    async fn upload_propagates_failures_when_bucket_was_never_defined(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let engine = SurrealEngine::open_isolated().await?;
        let mut store = SurrealAttachmentStore::from_engine(engine.clone()).await?;
        // The bucket was never defined, so every write into it fails.
        store.bucket = SurrealBucketStore::with_bucket(
            engine.clone(),
            format!("test_bucket_{}", uuid::Uuid::new_v4().simple()),
        );

        let result = store.upload(upload_request(b"bucket payload")).await;
        let error = match result {
            Err(error) => error,
            Ok(_) => {
                return Err(std::io::Error::other(
                    "a bucket write failure was reported as a successful upload",
                )
                .into());
            }
        };
        assert_eq!(error.kind(), AttachmentStoreErrorKind::Backend);
        Ok(())
    }

    #[tokio::test]
    async fn upload_removes_bucket_file_when_the_record_write_fails(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use crate::engine::value;

        let engine = isolated_engine_with_bucket().await?;
        let store = SurrealAttachmentStore::from_engine(engine.clone()).await?;
        engine
            .execute(
                "DEFINE EVENT IF NOT EXISTS injected_attachment_create_failure \
                 ON TABLE attachment WHEN $event = 'CREATE' \
                 THEN { THROW 'injected attachment creation failure'; };",
            )
            .await?;

        let result = store.upload(upload_request(b"orphan cleanup")).await;
        let error = match result {
            Err(error) => error,
            Ok(_) => {
                return Err(std::io::Error::other(
                    "the injected attachment write failure was reported as success",
                )
                .into());
            }
        };
        assert_eq!(error.kind(), AttachmentStoreErrorKind::Backend);
        assert!(
            error.to_string().contains("bucket object was removed"),
            "cleanup success should be included in the upload error: {error}"
        );

        let remaining: Vec<i64> = engine
            .query_with(
                "RETURN array::len(file::list($bucket, {}));",
                vec![("bucket", value(DEFAULT_BUCKET.to_string()))],
            )
            .await?;
        assert_eq!(remaining, [0], "no bucket object should remain orphaned");
        Ok(())
    }

    #[tokio::test]
    async fn resolving_an_unknown_file_id_reports_not_found(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let store = store_for_test().await?;

        let result = store
            .resolve(ResolveRequest {
                file_id: "file_missing",
                thread_id: "thread-1",
                tags: HashMap::new(),
                download_url_ttl: None,
            })
            .await;
        let error = match result {
            Err(error) => error,
            Ok(_) => return Err(std::io::Error::other("unknown attachment resolved").into()),
        };
        assert_eq!(error.kind(), AttachmentStoreErrorKind::NotFound);
        Ok(())
    }

    #[tokio::test]
    async fn resolve_does_not_fall_back_to_stale_base64_for_missing_bucket_object(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let store = store_for_test().await?;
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
        .await?;

        let result = store.resolve(resolve_request(file_id)).await;
        let error = match result {
            Err(error) => error,
            Ok(_) => {
                return Err(std::io::Error::other(
                    "a missing bucket object resolved to stale base64 data",
                )
                .into());
            }
        };
        assert_eq!(error.kind(), AttachmentStoreErrorKind::NotFound);
        Ok(())
    }

    #[tokio::test]
    async fn upload_propagates_failures_for_bucket_missing_from_store(
    ) -> Result<(), Box<dyn std::error::Error>> {
        // The bucket is defined when the store prepares it, then the store is
        // handed a bucket that does not exist, so the next write fails.
        let engine = isolated_engine_with_bucket().await?;
        let store = SurrealAttachmentStore {
            engine: engine.clone(),
            bucket: SurrealBucketStore::with_bucket(engine, "missing_bucket"),
        };

        let result = store.upload(upload_request(b"payload")).await;
        let error = match result {
            Err(error) => error,
            Ok(_) => {
                return Err(std::io::Error::other(
                    "a failed bucket write was reported as a successful upload",
                )
                .into());
            }
        };
        assert_eq!(error.kind(), AttachmentStoreErrorKind::Backend);
        Ok(())
    }

    #[tokio::test]
    async fn rows_without_a_bucket_reference_resolve_from_the_base64_column(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let store = store_for_test().await?;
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
        .await?;

        let metadata = store.resolve(resolve_request(file_id)).await?;
        let url = metadata
            .file_url
            .ok_or_else(|| std::io::Error::other("ttl did not produce a file url"))?;
        let encoded = url
            .strip_prefix("data:application/octet-stream;base64,")
            .ok_or_else(|| std::io::Error::other("file url was not a data url"))?;
        let decoded = base64::engine::general_purpose::STANDARD.decode(encoded)?;
        assert_eq!(decoded, payload);
        Ok(())
    }
}
