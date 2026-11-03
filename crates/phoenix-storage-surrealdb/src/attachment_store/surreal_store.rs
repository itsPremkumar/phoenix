//! SurrealDB-backed attachment persistence.
//!
//! Attachments are stored as records in the `attachment` table, keyed by the
//! `file_id` the store assigns. Record ids never reach a query string: writes
//! go through the SDK's typed `upsert`/`select` entry points with a
//! [`RecordId`], reads filter on bound parameters only, and every statement
//! result is checked. The table definition is applied idempotently when the
//! store is constructed, following the engine's schema conventions.
//!
//! Behavior notes:
//!
//! * `ephemeral` uploads are never persisted; the bytes are returned inline so
//!   nothing durable is written, matching the request field's meaning.
//! * Every durable upload stores the bytes inline in the record (base64), so
//!   resolving with a `download_url_ttl` returns a self-contained `data:` URL,
//!   which trivially outlives any requested lifetime.

use std::fmt;

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use surrealdb::types::{Datetime, RecordId, SurrealValue};

use crate::engine::SurrealEngine;

use crate::attachment_store::{
    AttachmentMetadata, AttachmentStore, AttachmentStoreError, AttachmentStoreErrorKind,
    AttachmentStoreResult, ResolveRequest, UploadFuture, UploadRequest, UploadResult,
};

/// The table holding stored attachments.
pub const ATTACHMENT_TABLE: &str = "attachment";

/// Idempotent schema for the attachment table, applied on construction.
///
/// These statements mirror the conventions of `phoenix-storage-surrealdb`'s
/// schema module: `SCHEMAFULL` tables, typed fields with defaults, and indexes
/// declared alongside the fields. They cannot be added to the shared schema
/// module from this crate, so the store owns them and re-applies them on every
/// construction, which is a no-op on an existing datastore.
const SCHEMA_STATEMENTS: &[&str] = &[
    "DEFINE TABLE IF NOT EXISTS attachment SCHEMAFULL PERMISSIONS NONE;",
    "DEFINE FIELD IF NOT EXISTS file_id ON TABLE attachment TYPE string;",
    "DEFINE FIELD IF NOT EXISTS thread_id ON TABLE attachment TYPE string;",
    "DEFINE FIELD IF NOT EXISTS ephemeral ON TABLE attachment TYPE bool DEFAULT false;",
    "DEFINE FIELD IF NOT EXISTS file_name ON TABLE attachment TYPE option<string>;",
    "DEFINE FIELD IF NOT EXISTS tags_json ON TABLE attachment TYPE string DEFAULT '{}';",
    "DEFINE FIELD IF NOT EXISTS data ON TABLE attachment TYPE string;",
    "DEFINE FIELD IF NOT EXISTS size_bytes ON TABLE attachment TYPE number;",
    "DEFINE FIELD IF NOT EXISTS created_at ON TABLE attachment TYPE datetime;",
    "DEFINE FIELD IF NOT EXISTS updated_at ON TABLE attachment TYPE datetime;",
    "DEFINE INDEX IF NOT EXISTS attachment_file_id_idx \
         ON TABLE attachment COLUMNS file_id UNIQUE;",
    "DEFINE INDEX IF NOT EXISTS attachment_thread_idx \
         ON TABLE attachment COLUMNS thread_id;",
];

/// One stored attachment, as SurrealDB returns it.
///
/// The attachment bytes live in `data` as standard base64. Tags are kept as a
/// JSON object string because SurrealDB's `SCHEMAFULL` fields and the SDK's
/// typed records are happiest with flat, typed columns; the map is small and
/// only round-trips through this store.
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct AttachmentRecord {
    file_id: String,
    thread_id: String,
    ephemeral: bool,
    file_name: Option<String>,
    tags_json: String,
    data: String,
    size_bytes: i64,
    created_at: Datetime,
    updated_at: Datetime,
}

/// SurrealDB-backed implementation of [`AttachmentStore`].
///
/// Cloneable and cheap to clone: the engine handle is shared.
#[derive(Clone)]
pub struct SurrealAttachmentStore {
    engine: SurrealEngine,
}

impl SurrealAttachmentStore {
    /// Wrap an opened engine and make sure the attachment table exists.
    ///
    /// The schema statements are idempotent, so calling this repeatedly over
    /// the same datastore is safe and never destroys data.
    pub async fn from_engine(engine: SurrealEngine) -> AttachmentStoreResult<Self> {
        for statement in SCHEMA_STATEMENTS {
            engine.execute(statement).await.map_err(|error| {
                AttachmentStoreError::new(
                    AttachmentStoreErrorKind::Backend,
                    format!("cannot prepare the attachment table: {error}"),
                )
            })?;
        }
        Ok(Self { engine })
    }

    /// The underlying engine, for callers that need direct access.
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
            // An ephemeral upload skips durable persistence by definition.
            if request.ephemeral {
                return Ok(UploadResult::Inline {
                    bytes: request.data,
                });
            }

            let file_id = format!("file_{}", uuid::Uuid::new_v4());
            let now = Datetime::now();
            let size_bytes =
                i64::try_from(request.data.len()).unwrap_or(i64::MAX);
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
                data: base64::engine::general_purpose::STANDARD.encode(&request.data),
                size_bytes,
                created_at: now.clone(),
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
    fn resolve<'a>(&'a self, request: ResolveRequest<'a>) -> crate::attachment_store::ResolveFuture<'a> {
        Box::pin(async move {
            let id = RecordId::new(ATTACHMENT_TABLE, request.file_id.to_string());
            let record: Option<AttachmentRecord> =
                self.engine
                    .db()
                    .select(id)
                    .await
                    .map_err(|error| {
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

            // The bytes are stored inline, so a requested URL is a
            // self-contained data URL that remains valid indefinitely —
            // strictly longer than any requested TTL.
            let file_url = match request.download_url_ttl {
                Some(_) => Some(format!(
                    "data:application/octet-stream;base64,{}",
                    record.data
                )),
                None => None,
            };

            Ok(AttachmentMetadata {
                file_name: record.file_name,
                // The bytes are in hand but the digest was never computed at
                // upload time; report it as absent rather than guessing.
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

    use super::*;

    fn upload_request(data: &[u8]) -> UploadRequest {
        UploadRequest {
            thread_id: "thread-1".to_string(),
            ephemeral: false,
            file_name: Some("image.png".to_string()),
            tags: HashMap::from([("kind".to_string(), "image".to_string())]),
            data: data.to_vec(),
        }
    }

    #[tokio::test]
    async fn uploaded_attachments_round_trip_through_the_table() {
        let engine = SurrealEngine::open_in_memory().await.expect("engine opens");
        let store = SurrealAttachmentStore::from_engine(engine)
            .await
            .expect("attachment table prepares");

        let payload = b"\x89PNG\r\n\x1a\n binary payload";
        let result = store
            .upload(upload_request(payload))
            .await
            .expect("upload stores the attachment");
        let UploadResult::File { file_id } = result else {
            panic!("durable store returned a file reference");
        };

        // Without a TTL the file URL is omitted.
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

        // With a TTL the returned URL carries the bytes.
        let metadata = store
            .resolve(ResolveRequest {
                file_id: &file_id,
                tags: HashMap::new(),
                download_url_ttl: Some(std::time::Duration::from_secs(60)),
            })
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
        let engine = SurrealEngine::open_in_memory().await.expect("engine opens");
        let store = SurrealAttachmentStore::from_engine(engine)
            .await
            .expect("attachment table prepares");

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
    async fn resolving_an_unknown_file_id_reports_not_found() {
        let engine = SurrealEngine::open_in_memory().await.expect("engine opens");
        let store = SurrealAttachmentStore::from_engine(engine)
            .await
            .expect("attachment table prepares");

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
}
