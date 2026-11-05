//! SurrealDB as rig's vector/memory backend.
//!
//! [`rig_surrealdb::SurrealVectorStore`] is generic over any `surrealdb`
//! connection; this module wires it to Phoenix's engine handle and to a plain
//! URL, so Phoenix callers store and search rig embeddings in the same
//! SurrealDB that backs everything else. The re-exports are the whole of the
//! store's own surface — the thin layer here only supplies constructors.
//!
//! The embedding model is supplied by the caller, since embedding always
//! reaches a provider: tests use rig's deterministic mock model
//! (`rig_core::test_utils::MockEmbeddings`) and need no API key.

use phoenix_storage_surrealdb::engine::SurrealEngine;
// The embedding *operation* the store's model erases to; the embedding data
// type of the same name lives at `rig_core::embeddings::Embedding`.
use rig_core::DynModel;
use rig_core::operation::Embedding;
pub use rig_surrealdb::{SurrealDistanceFunction, SurrealVectorStore};

/// A vector store over Phoenix's dynamic engine handle.
pub type PhoenixVectorStore = SurrealVectorStore<surrealdb::engine::any::Any>;

/// Build a vector store over an already-open Phoenix engine.
///
/// The engine's handle is cloned (cheap: it is an `Arc` inside the client);
/// writes and searches go to `documents_table`, which defaults to
/// `documents` when `None` is passed through to the store.
pub fn vector_store_from_engine(
    engine: &SurrealEngine,
    embedding_model: impl Into<DynModel<Embedding>>,
    documents_table: Option<String>,
    distance: SurrealDistanceFunction,
) -> PhoenixVectorStore {
    SurrealVectorStore::new(
        embedding_model,
        engine.db().clone(),
        documents_table,
        distance,
    )
}

/// Open `url` as a SurrealDB connection and build a vector store on it.
///
/// `url` is any address `surrealdb::engine::any::connect` reads — `memory`
/// for an in-process store, `ws://host:8000` for a server (the workspace SDK
/// carries the `kv-mem` and `protocol-ws` features this needs). A raw
/// connection selects no namespace, so `namespace` and `database` are chosen
/// here, before any query runs.
pub async fn open_vector_store_from_url(
    url: &str,
    namespace: &str,
    database: &str,
    embedding_model: impl Into<DynModel<Embedding>>,
    documents_table: Option<String>,
    distance: SurrealDistanceFunction,
) -> Result<PhoenixVectorStore, crate::RigAgentError> {
    let db = surrealdb::engine::any::connect(url)
        .await
        .map_err(|error| {
            crate::RigAgentError::Database(format!("cannot connect to {url}: {error}"))
        })?;
    db.use_ns(namespace)
        .use_db(database)
        .await
        .map_err(|error| {
            crate::RigAgentError::Database(format!(
                "cannot select {namespace}/{database} on {url}: {error}"
            ))
        })?;
    Ok(SurrealVectorStore::new(
        embedding_model,
        db,
        documents_table,
        distance,
    ))
}
